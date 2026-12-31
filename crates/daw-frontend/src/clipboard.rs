//! Cut, Copy and Paste for the app: one clipboard for the arrangement and
//! the note editor.
//!
//! The views make and take the [`Clipboard`] (`Arrange::copy`,
//! `PianoRoll::paste` and the like); this keeps it between the two and
//! gives the toolkit its text for the system clipboard, under
//! [`MIME_TYPE`](daw_model::clipboard::MIME_TYPE), so that another Kadence
//! window can paste it. The toolkit says what the system clipboard holds
//! whenever that changes ([`AppState::system_clipboard_changed`]), so that
//! what Paste takes is always what was copied last, here or there, and
//! nothing once something else was copied elsewhere.
//!
//! Paste puts things at the playhead and moves the playhead to their end,
//! so pasting again carries on from there.
//!
//! An audio clip is copied with the whole path of its file, which means
//! the same in every project. Paste names the file for the open project
//! again ([`AppState::for_this_project`]). What needs care is a file in
//! the folder of a project that was never saved: that folder is emptied
//! when the project is saved (its bundle has the audio then) or dropped.
//! So in the project it was copied from, such a file is named by its place
//! in the project, which a save keeps; pasted anywhere else, it is copied
//! into the project it is pasted into; and once it is gone, nothing is
//! pasted. The text another window reads is not written again when a save
//! moves the files, so there the paste may find them gone, and says so.

use std::collections::HashMap;
use std::hash::{BuildHasher, RandomState};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

use daw_arrange::PasteRefusal;
use daw_arrange::clipboard::Cut;
use daw_model::clipboard::Clipboard;
use daw_model::{FormatError, bundle};

use crate::message::Message;
use crate::page::Page;
use crate::state::{AppState, StoredAudio, open_as_audio};

/// What Copy and Cut took, with the text that the system clipboard was
/// given for it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Held {
    /// Audio files by their whole paths: as the text reads, but for the
    /// files a save of their project has moved since.
    clipboard: Clipboard,
    text: String,
    /// The [`AppState::doc_serial`] of the project it was copied from, if
    /// that was here: the clips play that project's own files.
    home: Option<u64>,
    /// The copies a paste made of files that do not last.
    brought: Option<Brought>,
    /// A file of it that went with the unsaved project it was in. Nothing
    /// is pasted from then on: a later recording may take the file's name.
    lost: Option<PathBuf>,
}

impl Held {
    fn new(clipboard: Clipboard, text: String, home: Option<u64>) -> Self {
        Self {
            clipboard,
            text,
            home,
            brought: None,
            lost: None,
        }
    }
}

/// Files copied into a project for a paste, so that pasting there again
/// copies nothing.
#[derive(Clone, Debug, PartialEq)]
struct Brought {
    /// The project's [`AppState::doc_serial`].
    doc: u64,
    /// The name of its copy in that project, by the whole path of each
    /// file copied.
    names: HashMap<PathBuf, PathBuf>,
}

/// A clipboard with its audio files named for the open project, from
/// [`AppState::for_this_project`].
struct Pasting {
    clipboard: Clipboard,
    /// The files copied into the project for it.
    copies: Vec<StoredAudio>,
    /// What [`Held::brought`] is once it is pasted.
    brought: HashMap<PathBuf, PathBuf>,
}

impl Pasting {
    /// Takes the copies away again, when nothing was pasted.
    fn take_back(&self) {
        self.copies.iter().for_each(StoredAudio::remove_copy);
    }
}

/// Text for the system clipboard that stands for a copy only the window
/// that made it can paste: no window reads it as a clipboard, and two
/// copies have the same only by a chance of one in 2^64 (each process has
/// a random number of its own; process IDs repeat between sandboxes).
/// With it on the system clipboard, an older copy's
/// text does not come back as if it were newer, and a copy made in another
/// program still empties this one.
fn text_of_a_copy_kept_here() -> String {
    static PROCESS: OnceLock<u64> = OnceLock::new();
    static COPIES: AtomicU64 = AtomicU64::new(0);
    let process = PROCESS.get_or_init(|| RandomState::new().hash_one(std::process::id()));
    let copy = COPIES.fetch_add(1, Ordering::Relaxed);
    format!("{{\"here\":[{process},{copy}]}}")
}

/// Where a paste goes.
#[derive(Clone, Copy, Debug)]
enum Place {
    /// Where the pointer is over the piano roll, else the playhead.
    Pointer,
    /// At this point of the piano roll, if it is on its timeline.
    Point(f64, f64),
    Playhead,
}

impl AppState {
    /// Copies the selection of `page`. Returns the text for the system
    /// clipboard, or `None` with nothing selected, when the clipboard is
    /// left as it is.
    pub fn copy(&mut self, page: Page) -> Option<String> {
        let project = self.doc.project();
        let copied = match page {
            Page::Arrange => self.arrange.copy(project),
            Page::Notes => self.piano.copy(project),
        };
        self.hold(copied?)
    }

    /// Copies the selection of `page` and deletes it, as one undo step.
    /// Returns as [`copy`](Self::copy) does.
    pub fn cut(&mut self, page: Page) -> Option<String> {
        let mut cut = None;
        self.edit(|s| {
            let (taken, outcome): Cut = match page {
                Page::Arrange => s.arrange.cut(&mut s.doc),
                Page::Notes => s.piano.cut(&mut s.doc),
            };
            s.apply(outcome);
            cut = taken;
        });
        self.hold(cut?)
    }

    /// Whether there is anything to paste. Whether it has a place on a
    /// page [`paste`](Self::paste) finds out, and says if not.
    pub fn holds_clipboard(&self) -> bool {
        self.clipboard.is_some()
    }

    /// Pastes the clipboard on `page`, and reports why not if it has no
    /// place there. Does nothing with an empty clipboard. In the piano roll
    /// it goes where the pointer is, keeping its pitches, which leaves the
    /// playhead alone. Otherwise it goes to the playhead and moves it on,
    /// except while the song plays.
    pub fn paste(&mut self, page: Page) {
        self.paste_placed(page, Place::Pointer, false);
    }

    /// As [`paste`](Self::paste) in the piano roll, with the lowest of the
    /// earliest notes moved to the pointer's row.
    pub fn paste_to_row(&mut self) {
        self.paste_placed(Page::Notes, Place::Pointer, true);
    }

    /// As [`paste`](Self::paste) for a menu, which knows where it was
    /// opened while the pointer is on the menu by now: at that point of the
    /// piano roll, or at the playhead for `None` (opened from the keyboard).
    pub fn paste_at(&mut self, page: Page, point: Option<(f64, f64)>) {
        self.paste_placed(
            page,
            point.map_or(Place::Playhead, |(x, y)| Place::Point(x, y)),
            false,
        );
    }

    fn paste_placed(&mut self, page: Page, place: Place, to_row: bool) {
        let Some(held) = self.clipboard.clone() else {
            return;
        };
        let held = match self.for_this_project(&held) {
            Ok(pasting) => pasting,
            Err(why) => return self.report(why),
        };
        self.edit(|s| {
            let point = match place {
                Place::Pointer => s.piano.pointer,
                Place::Point(x, y) => Some((x, y)),
                Place::Playhead => None,
            };
            let place = point.filter(|_| page == Page::Notes).and_then(|point| {
                let project = s.doc.project();
                s.piano.place_at(project, &held.clipboard, point, to_row)
            });
            let (at, semitones) = place.unwrap_or_else(|| (s.playhead(), 0));
            let pasted = match page {
                Page::Arrange => s.arrange.paste(&mut s.doc, &held.clipboard, at),
                Page::Notes if place.is_some() => {
                    s.piano
                        .paste_at_pointer(&mut s.doc, &held.clipboard, at, semitones)
                }
                Page::Notes => s.piano.paste(&mut s.doc, &held.clipboard, at),
            };
            match pasted {
                Ok(mut outcome) => {
                    if place.is_some() || s.engine.is_playing() {
                        outcome.locate = None;
                    }
                    s.apply(outcome);
                    s.keep_brought(&held);
                }
                Err(refusal) => {
                    held.take_back();
                    s.report_paste(refusal);
                }
            }
        });
    }

    /// `held` with each audio file named for the open project.
    ///
    /// In the project it was copied from, a file inside the project's
    /// folder is the project's own. From anywhere else, a file in the
    /// folder of a project that was never saved gets a copy in this
    /// project (see the module). Every other file stays where it is, named
    /// by its whole path, as an imported file does.
    fn for_this_project(&self, held: &Held) -> Result<Pasting, Message> {
        if let Some(lost) = &held.lost {
            return Err(Message::PasteAudio(FormatError::Io {
                path: lost.clone(),
                source: std::io::ErrorKind::NotFound.into(),
            }));
        }
        let here = self.doc_serial;
        let mut pasting = Pasting {
            clipboard: held.clipboard.clone(),
            copies: Vec::new(),
            brought: HashMap::new(),
        };
        let root = self.media_root();
        if held.home == Some(here) {
            let own = |file: &Path| file.strip_prefix(&root).unwrap_or(file).to_path_buf();
            pasting.clipboard = pasting.clipboard.map_sources(own);
            return Ok(pasting);
        }
        let brought = held.brought.as_ref().filter(|b| b.doc == here);
        let mut names: HashMap<&Path, PathBuf> = HashMap::new();
        for file in held.clipboard.sources() {
            if names.contains_key(file) {
                continue;
            }
            let name = match brought.and_then(|b| b.names.get(file)) {
                Some(copy) => Ok(copy.clone()),
                None if !self.is_unsaved_audio(file) => continue,
                None => match file.strip_prefix(&root) {
                    // The open project's own: text that names it came
                    // back from the system clipboard.
                    Ok(own) => regular_file(file).map(|()| own.to_path_buf()),
                    Err(_) => self.bring_audio_in(file).map(|copy| {
                        let name = copy.source.clone();
                        pasting.copies.push(copy);
                        name
                    }),
                },
            };
            match name {
                Ok(name) => names.insert(file, name),
                Err(why) => {
                    pasting.take_back();
                    return Err(why);
                }
            };
        }
        if !pasting.copies.is_empty() {
            let whole = names
                .iter()
                .map(|(file, name)| (file.to_path_buf(), name.clone()));
            pasting.brought = whole.collect();
        }
        let name = |file: &Path| names.get(file).cloned().unwrap_or(file.to_path_buf());
        pasting.clipboard = pasting.clipboard.map_sources(name);
        Ok(pasting)
    }

    /// Copies `file`, which the clipboard says is another unsaved
    /// project's audio, into this project. The clipboard's text may come
    /// from anywhere, so only a regular file that opens as audio is
    /// copied, as with a file the user picks to import.
    fn bring_audio_in(&self, file: &Path) -> Result<StoredAudio, Message> {
        regular_file(file)?;
        // Nor a file that a link on the way to it puts elsewhere.
        let real = file.canonicalize().map_err(not_found(file))?;
        if !self.is_unsaved_audio(&real) {
            return Err(not_found(file)(std::io::ErrorKind::InvalidInput.into()));
        }
        open_as_audio(file).map_err(|e| Message::PasteDecode(file.to_path_buf(), e))?;
        self.copy_audio_in(file).map_err(Message::PasteAudio)
    }

    /// After a paste: the copies it made are the ones the next paste into
    /// this project plays.
    fn keep_brought(&mut self, pasted: &Pasting) {
        if pasted.copies.is_empty() {
            return;
        }
        if let Some(held) = &mut self.clipboard {
            held.brought = Some(Brought {
                doc: self.doc_serial,
                names: pasted.brought.clone(),
            });
        }
    }

    /// The open project's folder was `old` until now, and its audio folder
    /// came along under the same names (a save, or the session starting):
    /// what the clipboard names there is named in the new folder. That is
    /// what was copied from this project, and anything in the folder it
    /// had before it was ever saved, which was no one else's. A file that
    /// did not come along stays where it was.
    pub(crate) fn rehome_clipboard(&mut self, old: &Path) {
        let root = self.media_root();
        let ours = self.is_unsaved_audio(old);
        let here = self.doc_serial;
        let Some(held) = self.clipboard.as_mut() else {
            return;
        };
        if !ours && held.home != Some(here) {
            return;
        }
        let moved = |file: &Path| {
            let own = file.strip_prefix(old).ok();
            let audio = own.filter(|own| own.starts_with(bundle::AUDIO_DIR));
            let moved = audio
                .map(|own| root.join(own))
                .filter(|file| file.is_file());
            moved.unwrap_or(file.to_path_buf())
        };
        held.clipboard = held.clipboard.clone().map_sources(moved);
    }

    /// Everything in `folder`, an unsaved project's audio, is about to be
    /// deleted: a clipboard that names a file there has lost it.
    pub(crate) fn clipboard_loses(&mut self, folder: &Path) {
        if let Some(held) = self.clipboard.as_mut().filter(|held| held.lost.is_none()) {
            let mut files = held.clipboard.sources();
            held.lost = files
                .find(|file| file.starts_with(folder))
                .map(Path::to_path_buf);
        }
    }

    /// The system clipboard changed: `text` is what it holds under
    /// Kadence's type, if anything. Text that is not a clipboard this
    /// build reads empties ours, like anything else copied elsewhere.
    pub fn system_clipboard_changed(&mut self, text: Option<&str>) {
        if self.clipboard.as_ref().map(|held| held.text.as_str()) == text {
            // Our own copy coming back.
            return;
        }
        let read = text.and_then(|text| Some((Clipboard::from_json(text).ok()?, text)));
        self.clipboard = read.map(|(clipboard, text)| Held::new(clipboard, text.to_owned(), None));
        self.touch();
    }

    fn hold(&mut self, clipboard: Clipboard) -> Option<String> {
        // Whole paths: a relative one means its file only in this project,
        // and another may be open by the time of the paste. So what is
        // held is what the text says, as another window would read it.
        let root = self.media_root();
        let text = clipboard.to_json(Some(&root));
        let read = text.and_then(|text| Some((Clipboard::from_json(&text).ok()?, text)));
        // A copy whose text can't say it (see `to_json`) is for this
        // window alone, and the system clipboard still hears of it.
        let (clipboard, text) = read.unwrap_or_else(|| {
            let whole = clipboard.map_sources(|source| root.join(source));
            (whole, text_of_a_copy_kept_here())
        });
        let home = Some(self.doc_serial);
        self.clipboard = Some(Held::new(clipboard, text.clone(), home));
        self.touch();
        Some(text)
    }

    fn report_paste(&mut self, refusal: PasteRefusal) {
        let track = match &refusal {
            PasteRefusal::WrongTrackKind(id) => self.doc.project().track(*id),
            _ => None,
        };
        let track = track.map(|t| t.name.clone()).unwrap_or_default();
        self.report(Message::Paste { refusal, track });
    }
}

/// Refuses anything but a regular file at `file`: a link or a device is
/// nothing Kadence recorded.
fn regular_file(file: &Path) -> Result<(), Message> {
    let found = std::fs::symlink_metadata(file).and_then(|found| match found.is_file() {
        true => Ok(()),
        false => Err(std::io::ErrorKind::InvalidInput.into()),
    });
    found.map_err(not_found(file))
}

/// The message that a paste did not find `file` as it should be.
fn not_found(file: &Path) -> impl FnOnce(std::io::Error) -> Message {
    let file = file.to_path_buf();
    |e| Message::PasteAudio(FormatError::io(file)(e))
}

#[cfg(test)]
mod tests {
    use daw_core::time::{PPQ, TickTime};
    use daw_model::commands::AddTrack;
    use daw_model::{Note, Track, TrackId, TrackKind};

    use std::path::{Path, PathBuf};

    use daw_core::time::SampleTime;
    use daw_model::Clip;
    use daw_model::clipboard::Clipboard;
    use daw_model::commands::AddClip;

    use crate::engine::StubEngine;
    use crate::message::{Context, Reason};
    use crate::page::Page::{Arrange, Notes};
    use crate::settings::MemoryStore;
    use crate::state::AppState;

    /// Two instruments with a note each on beat 2, keys the current one.
    fn state() -> (AppState, TrackId, TrackId) {
        let mut s = AppState::with_engine(Box::new(StubEngine::default()));
        let mut ids = Vec::new();
        for (i, name) in ["keys", "bass"].into_iter().enumerate() {
            let mut track = Track::new(TrackKind::Instrument, name);
            track.notes = vec![Note::new(TickTime(PPQ), TickTime(PPQ), 60, 0.8)].into();
            ids.push(track.id);
            s.doc.execute(AddTrack::new(i, track)).unwrap();
        }
        s.sync();
        s.arrange.selected_track = Some(ids[0]);
        s.sync_piano();
        (s, ids[0], ids[1])
    }

    fn starts(s: &AppState, track: TrackId) -> Vec<i64> {
        let notes = s.doc.project().track(track).unwrap().notes.iter();
        notes.map(|n| n.start.0).collect()
    }

    #[test]
    fn paste_puts_the_copy_at_the_playhead_and_moves_on() {
        let (mut s, keys, bass) = state();
        assert!(!s.holds_clipboard());
        assert_eq!(s.copy(Notes), None, "nothing is selected");
        s.piano.select_all(s.doc.project());
        let text = s.copy(Notes).expect("two notes are selected");
        assert!(s.holds_clipboard());

        s.locate(TickTime(8 * PPQ));
        s.paste(Notes);
        assert_eq!(starts(&s, keys), [PPQ, 8 * PPQ]);
        assert_eq!(starts(&s, bass), [PPQ, 8 * PPQ]);
        assert_eq!(s.playhead(), TickTime(9 * PPQ));
        s.paste(Notes);
        assert_eq!(starts(&s, keys), [PPQ, 8 * PPQ, 9 * PPQ]);
        assert_eq!(s.doc.history().undo_len(), 4, "two tracks, two pastes");

        // The system clipboard giving our own text back changes nothing;
        // anything else copied elsewhere empties the clipboard.
        s.system_clipboard_changed(Some(&text));
        assert!(s.holds_clipboard());
        s.system_clipboard_changed(None);
        assert!(!s.holds_clipboard());
        s.paste(Notes);
        assert_eq!(starts(&s, keys).len(), 3);
        // Another window's copy arrives as text.
        s.system_clipboard_changed(Some("not a clipboard"));
        assert!(!s.holds_clipboard());
        s.system_clipboard_changed(Some(&text));
        assert!(s.holds_clipboard());
    }

    #[test]
    fn paste_at_the_pointer_leaves_the_playhead() {
        let (mut s, keys, _) = state();
        s.piano.resize(800.0, 600.0);
        s.piano.select_all(s.doc.project());
        s.copy(Notes).unwrap();
        s.locate(TickTime(2 * PPQ));
        let x = s.piano.keyboard_width + s.piano.view.tick_to_x(TickTime(2 * PPQ)) + 1.0;
        s.piano.pointer = Some((x, s.piano.ruler_height + 1.0));
        s.paste(Notes);
        assert_eq!(starts(&s, keys), [PPQ, 2 * PPQ]);
        assert_eq!(s.playhead(), TickTime(2 * PPQ));
    }

    #[test]
    fn a_menus_paste_goes_where_the_menu_says_whatever_the_pointer_does() {
        let (mut s, keys, _) = state();
        s.piano.resize(800.0, 600.0);
        s.piano.select_all(s.doc.project());
        s.copy(Notes).unwrap();
        let x = |s: &AppState, beats: i64| {
            s.piano.keyboard_width + s.piano.view.tick_to_x(TickTime(beats * PPQ)) + 1.0
        };
        let y = s.piano.ruler_height + 1.0;
        let hovered = Some((x(&s, 6), y));
        s.piano.pointer = hovered;

        // Opened by the pointer at beat 2: there, not where it hovers now.
        s.paste_at(Notes, Some((x(&s, 2), y)));
        assert_eq!(starts(&s, keys), [PPQ, 2 * PPQ]);
        assert_eq!(s.piano.pointer, hovered, "the hover is not the menu's");

        // Opened from the keyboard: the playhead, though the pointer rests
        // over the notes.
        s.locate(TickTime(4 * PPQ));
        s.paste_at(Notes, None);
        assert_eq!(starts(&s, keys), [PPQ, 2 * PPQ, 4 * PPQ]);
    }

    #[test]
    fn cut_is_one_undo_step_and_a_paste_without_a_place_says_why() {
        let (mut s, keys, bass) = state();
        s.piano.select_all(s.doc.project());
        let steps = s.doc.history().undo_len();
        assert!(s.cut(Notes).is_some());
        assert_eq!(starts(&s, keys), [] as [i64; 0]);
        assert_eq!(s.doc.history().undo_len(), steps + 1);

        s.status = None;
        s.paste(Arrange);
        let said = s.status.take().expect("a message");
        assert_eq!(
            (said.context, said.reason),
            (Context::Paste, Reason::PasteElsewhere)
        );

        // Notes of two instruments, and one of them is gone.
        s.doc
            .execute(daw_model::commands::RemoveTrack::new(bass))
            .unwrap();
        s.sync();
        s.sync_piano();
        s.paste(Notes);
        let said = s.status.take().expect("a message");
        assert_eq!(
            (said.context, said.reason, said.name.as_str()),
            (Context::Paste, Reason::PasteInstrumentGone, "bass")
        );
        assert_eq!(starts(&s, keys), [] as [i64; 0]);
    }

    /// A state with a session of its own under `base`, as one Kadence
    /// window among others.
    fn window(base: &Path) -> AppState {
        let mut s = AppState::with_engine(Box::new(StubEngine::default()));
        s.start_session(Box::new(MemoryStore::default()), Some(base));
        s
    }

    /// Adds an audio track and selects it.
    fn audio_track(s: &mut AppState) -> TrackId {
        let track = Track::new(TrackKind::Audio, "voice");
        let id = track.id;
        s.doc.execute(AddTrack::new(0, track)).unwrap();
        s.sync();
        s.arrange.selected_track = Some(id);
        id
    }

    const TAKE: &str = "audio/take-1.wav";

    /// Writes a short audio file of samples at `level`.
    fn record(file: &Path, level: f32) {
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        let data = daw_media::AudioData {
            sample_rate: 48_000,
            channels: vec![vec![level; 480]],
        };
        daw_media::write_wav(file, &data, daw_media::WavFormat::Float32).unwrap();
    }

    /// Puts a take's file into the project's folder and a clip of it on a
    /// new audio track, selected.
    fn take(s: &mut AppState) -> TrackId {
        let track = audio_track(s);
        record(&s.media_root().join(TAKE), 0.5);
        let clip = Clip::new("take", TickTime(0), TickTime(PPQ), TAKE, SampleTime(0));
        s.doc.execute(AddClip::new(track, clip)).unwrap();
        s.arrange.select_all(s.doc.project());
        track
    }

    fn sources(s: &AppState, track: TrackId) -> Vec<PathBuf> {
        let clips = &s.doc.project().track(track).unwrap().clips;
        clips.iter().map(|c| c.source.clone()).collect()
    }

    /// The clips' files that are not there to play.
    fn gone(s: &AppState, track: TrackId) -> Vec<PathBuf> {
        let root = s.media_root();
        let mut sources = sources(s, track);
        sources.retain(|source| !root.join(source).is_file());
        sources
    }

    /// What a paste that was refused said, having pasted nothing.
    fn refused(s: &mut AppState, track: TrackId) -> Reason {
        assert_eq!(sources(s, track), [] as [PathBuf; 0]);
        let said = s.status.take().expect("a message");
        assert_eq!(said.context, Context::Paste);
        said.reason
    }

    /// The text of a copied clip that plays `file`.
    fn clip_text(file: &Path) -> String {
        let clip = Clip::new("take", TickTime(0), TickTime(PPQ), file, SampleTime(0));
        let text = Clipboard::clips([(0, clip)]).unwrap().to_json(None);
        text.expect("a path in Unicode")
    }

    /// A home folder whose name is not Unicode holds the takes of unsaved
    /// projects, and the clipboard's text can't name them.
    #[cfg(unix)]
    #[test]
    fn a_clip_whose_path_has_no_text_is_copied_and_pasted_here() {
        use std::os::unix::ffi::OsStrExt;
        let base = tempfile::tempdir().unwrap();
        let home = base.path().join(std::ffi::OsStr::from_bytes(b"caf\xe9"));
        let mut s = window(&home);
        let track = take(&mut s);
        // An earlier copy's text is on the system clipboard.
        let earlier = clip_text(&base.path().join("other.wav"));
        s.system_clipboard_changed(Some(&earlier));

        // The copy's text stands for it without saying it, and it stays
        // when that text comes back.
        let text = s.copy(Arrange).expect("text for the system clipboard");
        assert!(Clipboard::from_json(&text).is_err());
        s.system_clipboard_changed(Some(&text));
        s.locate(TickTime(4 * PPQ));
        s.paste(Arrange);
        assert_eq!(sources(&s, track), [TAKE, TAKE].map(PathBuf::from));
        assert_eq!(gone(&s, track), [] as [PathBuf; 0]);

        // Cut takes the clips, with a text of its own.
        s.arrange.select_all(s.doc.project());
        let cut = s.cut(Arrange).expect("text for the system clipboard");
        assert_ne!(cut, text);
        assert_eq!(sources(&s, track), [] as [PathBuf; 0]);
        s.paste(Arrange);
        assert_eq!(sources(&s, track).len(), 2);

        // Another window does not read the text, and a copy made in
        // another program empties this window's as any other.
        let mut other = window(&base.path().join("other"));
        other.system_clipboard_changed(Some(&cut));
        assert!(!other.holds_clipboard());
        s.system_clipboard_changed(None);
        assert!(!s.holds_clipboard());

        // And an older copy's text, should it come back, is another copy.
        s.arrange.select_all(s.doc.project());
        s.copy(Arrange).expect("text for the system clipboard");
        s.system_clipboard_changed(Some(&earlier));
        s.locate(TickTime(16 * PPQ));
        s.paste(Arrange);
        assert_eq!(
            sources(&s, track).last(),
            Some(&base.path().join("other.wav"))
        );
    }

    /// #318: the copy named the take by its whole path in the unsaved
    /// project's folder, which the first save empties.
    #[test]
    fn a_clip_pasted_in_a_project_never_saved_keeps_its_audio_when_it_is_saved() {
        let base = tempfile::tempdir().unwrap();
        let mut s = window(base.path());
        let track = take(&mut s);
        assert!(s.copy(Arrange).is_some());
        s.locate(TickTime(4 * PPQ));
        s.paste(Arrange);
        assert_eq!(sources(&s, track), [TAKE, TAKE].map(PathBuf::from));

        let dir = tempfile::tempdir().unwrap();
        s.save_as(&dir.path().join("song")).unwrap();
        assert_eq!(gone(&s, track), [] as [PathBuf; 0]);

        // What was copied before the save is still this project's take.
        s.paste(Arrange);
        assert_eq!(sources(&s, track), [TAKE, TAKE, TAKE].map(PathBuf::from));
        // And after Save As to another place, which takes the audio along.
        s.save_as(&dir.path().join("other")).unwrap();
        s.paste(Arrange);
        assert_eq!(sources(&s, track).len(), 4);
        assert_eq!(gone(&s, track), [] as [PathBuf; 0]);
    }

    /// A project that was never saved takes its audio with it when it is
    /// dropped, so there is nothing left for the copy to play: not even
    /// when the next project records a take under the same name.
    #[test]
    fn a_clip_of_a_dropped_unsaved_project_is_not_pasted() {
        let base = tempfile::tempdir().unwrap();
        let mut s = window(base.path());
        take(&mut s);
        let text = s.copy(Arrange).unwrap();
        let whole = s.media_root().join(TAKE);

        s.new_document();
        let track = audio_track(&mut s);
        let steps = s.doc.history().undo_len();
        s.paste(Arrange);
        assert_eq!(refused(&mut s, track), Reason::FileAccess);
        assert_eq!(s.doc.history().undo_len(), steps);

        record(&whole, 0.25);
        s.system_clipboard_changed(Some(&text));
        s.paste(Arrange);
        assert_eq!(refused(&mut s, track), Reason::FileAccess);
    }

    /// Saving moves the takes into the bundle: what was copied before
    /// plays them there, in the next project too.
    #[test]
    fn a_clip_copied_before_the_first_save_is_pasted_into_the_next_project() {
        let base = tempfile::tempdir().unwrap();
        let mut s = window(base.path());
        take(&mut s);
        assert!(s.copy(Arrange).is_some());
        let dir = tempfile::tempdir().unwrap();
        s.save_as(&dir.path().join("song")).unwrap();
        let saved = s.media_root().join(TAKE);

        s.new_document();
        let track = audio_track(&mut s);
        s.paste(Arrange);
        assert_eq!(sources(&s, track), [saved]);
        assert_eq!(gone(&s, track), [] as [PathBuf; 0]);
    }

    /// Save As carries a file outside `audio/` only for a clip that plays
    /// it, so a clip that was cut keeps its file where it was.
    #[test]
    fn a_cut_clip_whose_file_a_save_left_behind_still_plays_it() {
        let base = tempfile::tempdir().unwrap();
        let mut s = window(base.path());
        let dir = tempfile::tempdir().unwrap();
        s.save_as(&dir.path().join("song")).unwrap();
        let track = audio_track(&mut s);
        let file = s.media_root().join("samples/x.wav");
        record(&file, 0.5);
        let clip = Clip::new(
            "x",
            TickTime(0),
            TickTime(PPQ),
            "samples/x.wav",
            SampleTime(0),
        );
        s.doc.execute(AddClip::new(track, clip)).unwrap();
        s.arrange.select_all(s.doc.project());
        assert!(s.cut(Arrange).is_some());

        s.save_as(&dir.path().join("other")).unwrap();
        s.paste(Arrange);
        assert_eq!(sources(&s, track), [file]);
    }

    /// Another window's unsaved project may be saved or closed at any
    /// time, so a paste from it brings the audio into this project.
    #[test]
    fn a_clip_of_another_windows_unsaved_project_brings_its_audio_along() {
        let base = tempfile::tempdir().unwrap();
        let dir = tempfile::tempdir().unwrap();
        // The other window with a scratch folder, and without one.
        for session in [true, false] {
            for saved in [false, true] {
                let mut from = AppState::with_engine(Box::new(StubEngine::default()));
                if session {
                    from.start_session(Box::new(MemoryStore::default()), Some(base.path()));
                }
                take(&mut from);
                let text = from.copy(Arrange).unwrap();
                let taken = std::fs::read(from.media_root().join(TAKE)).unwrap();

                let mut to = window(base.path());
                if saved {
                    let song = format!("song-{session}");
                    to.save_as(&dir.path().join(song)).unwrap();
                }
                to.system_clipboard_changed(Some(&text));

                // Refused for want of a track: nothing is left behind.
                to.paste(Arrange);
                let said = to.status.take().expect("a message");
                assert_eq!(said.reason, Reason::PasteNeedsTrack);
                let audio = crate::recovery::audio_dir(&to.media_root());
                assert!(std::fs::read_dir(audio).map_or(true, |mut files| files.next().is_none()));

                let track = audio_track(&mut to);
                to.paste(Arrange);
                to.paste(Arrange);
                // One copy for both, in the project's own audio folder.
                assert_eq!(sources(&to, track), [TAKE, TAKE].map(PathBuf::from));
                from.new_document();
                assert_eq!(gone(&to, track), [] as [PathBuf; 0]);
                assert_eq!(std::fs::read(to.media_root().join(TAKE)).unwrap(), taken);
            }
        }
    }

    /// The copy a paste made belongs to the project it was pasted into:
    /// the next project gets one of its own from the file that was copied.
    #[test]
    fn a_copy_brought_into_one_project_is_not_the_next_projects() {
        let base = tempfile::tempdir().unwrap();
        let mut from = window(base.path());
        take(&mut from);
        let text = from.copy(Arrange).unwrap();
        let dir = tempfile::tempdir().unwrap();
        for saved in [false, true] {
            let mut to = window(base.path());
            if saved {
                to.save_as(&dir.path().join("song")).unwrap();
            }
            to.system_clipboard_changed(Some(&text));
            audio_track(&mut to);
            to.paste(Arrange);

            to.new_document();
            let track = audio_track(&mut to);
            to.paste(Arrange);
            assert_eq!(sources(&to, track), [PathBuf::from(TAKE)]);
            assert_eq!(gone(&to, track), [] as [PathBuf; 0]);
        }
    }

    /// The clipboard's text may come from anywhere. Only what is in an
    /// unsaved project's folder as written, and is audio, is copied.
    #[test]
    fn text_that_names_other_files_copies_nothing_into_the_project() {
        let base = tempfile::tempdir().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let mut s = window(base.path());
        s.save_as(&dir.path().join("song")).unwrap();
        let track = audio_track(&mut s);
        let audio = crate::recovery::audio_dir(&s.media_root());
        let copied = || std::fs::read_dir(&audio).map_or(0, Iterator::count);

        // A path that climbs out of the scratch folders to a file that
        // is there, and is audio: left as it is.
        let private = dir.path().join("private.wav");
        record(&private, 0.5);
        let other = base.path().join("other/audio");
        std::fs::create_dir_all(&other).unwrap();
        let climbing = other.join("../../..").join(dir.path().file_name().unwrap());
        let climbing = climbing.join("private.wav");
        assert!(climbing.starts_with(base.path()) && climbing.is_file());
        s.system_clipboard_changed(Some(&clip_text(&climbing)));
        s.paste(Arrange);
        assert_eq!(sources(&s, track), [climbing]);
        assert_eq!(copied(), 0);
        s.doc.undo().unwrap();

        // In a scratch folder, and no audio.
        std::fs::write(other.join("notes.wav"), b"SECRET").unwrap();
        // Audio elsewhere, behind a link to the file or to its folder.
        std::os::unix::fs::symlink(&private, other.join("link.wav")).unwrap();
        std::os::unix::fs::symlink(dir.path(), other.join("linked")).unwrap();
        for file in ["notes.wav", "link.wav", "linked/private.wav"] {
            s.system_clipboard_changed(Some(&clip_text(&other.join(file))));
            s.paste(Arrange);
            assert_eq!(refused(&mut s, track), Reason::FileAccess, "{file}");
        }
        assert_eq!(copied(), 0);
    }

    /// Text that came back from the system clipboard (picked from its
    /// history) names the open project's take like the copy it was.
    #[test]
    fn text_naming_the_unsaved_projects_own_take_follows_it_into_the_bundle() {
        let base = tempfile::tempdir().unwrap();
        let mut s = window(base.path());
        let track = take(&mut s);
        let text = s.copy(Arrange).unwrap();
        s.system_clipboard_changed(None);
        s.system_clipboard_changed(Some(&text));
        s.paste(Arrange);

        let dir = tempfile::tempdir().unwrap();
        s.save_as(&dir.path().join("song")).unwrap();
        s.paste(Arrange);
        assert_eq!(sources(&s, track), [TAKE, TAKE, TAKE].map(PathBuf::from));
        assert_eq!(gone(&s, track), [] as [PathBuf; 0]);
    }

    /// A saved project's files stay where they are, and a clip names its
    /// file by its place in its project, which means another file, or
    /// none, once another project is open: so by its whole path.
    #[test]
    fn a_copied_clip_still_plays_its_file_after_another_project_is_opened() {
        let base = tempfile::tempdir().unwrap();
        let mut s = window(base.path());
        let dir = tempfile::tempdir().unwrap();
        s.save_as(&dir.path().join("song")).unwrap();
        take(&mut s);
        let whole = s.media_root().join(TAKE);
        assert!(s.copy(Arrange).is_some());

        s.new_document();
        let track = audio_track(&mut s);
        s.paste(Arrange);
        assert_eq!(sources(&s, track), [whole]);
        assert_eq!(gone(&s, track), [] as [PathBuf; 0]);
    }

    /// Paste asks the page whether the clipboard has a place there, so
    /// each refusal reaches the user as a message.
    #[test]
    fn clips_without_an_audio_track_to_go_to_say_so() {
        let (mut s, keys, _) = state();
        let track = Track::new(TrackKind::Audio, "voice");
        let voice = track.id;
        s.doc.execute(AddTrack::new(2, track)).unwrap();
        let clip = Clip::new("take", TickTime(0), TickTime(PPQ), "a.wav", SampleTime(0));
        s.doc.execute(AddClip::new(voice, clip)).unwrap();
        s.sync();
        s.arrange.select_all(s.doc.project());
        assert!(s.copy(Arrange).is_some() && s.holds_clipboard());

        let steps = s.doc.history().undo_len();
        for (selected, reason) in [
            (None, Reason::PasteNeedsTrack),
            (Some(keys), Reason::PasteNotOnTrack),
        ] {
            s.arrange.selected_track = selected;
            s.status = None;
            s.paste(Arrange);
            let said = s.status.take().expect("a message");
            assert_eq!((said.context, said.reason), (Context::Paste, reason));
        }
        s.paste(Notes);
        let said = s.status.take().expect("a message");
        assert_eq!(said.reason, Reason::PasteElsewhere);
        assert_eq!(s.doc.history().undo_len(), steps);
    }
}
