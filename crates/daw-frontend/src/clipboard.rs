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
//! again ([`AppState::for_this_project`]): by its place in the project
//! where it is the project's own, and with a copy of its own where the
//! file is in the folder of a project that was never saved, which goes
//! away when that project is saved or dropped.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use daw_arrange::PasteRefusal;
use daw_arrange::clipboard::Cut;
use daw_model::FormatError;
use daw_model::clipboard::Clipboard;

use crate::message::Message;
use crate::page::Page;
use crate::state::{AppState, StoredAudio};

/// What Copy and Cut took, with the text of it that the system clipboard
/// was given.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Held {
    /// As the text reads: audio files by their whole paths.
    clipboard: Clipboard,
    text: String,
    /// The project whose own files the clips play, if it was open here.
    home: Option<Home>,
}

/// The project a clipboard's audio files belong to.
#[derive(Clone, Debug, PartialEq)]
struct Home {
    /// Its [`AppState::doc_serial`].
    doc: u64,
    /// Its folder (see [`AppState::media_root`]) when the files' whole
    /// paths were written. It may have another by now: saving moves a
    /// project and its audio, under the same names.
    root: PathBuf,
}

/// A clipboard with its audio files named for the open project, from
/// [`AppState::for_this_project`].
struct Pasting {
    clipboard: Clipboard,
    /// The files copied into the project for it.
    copies: Vec<StoredAudio>,
}

impl Pasting {
    /// Takes the copies away again, when nothing was pasted.
    fn take_back(&self) {
        self.copies.iter().for_each(StoredAudio::remove_copy);
    }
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
            Err(e) => return self.report(Message::PasteAudio(e)),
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
    /// folder is the project's own, wherever that folder is by now. From
    /// anywhere else, a file in the folder of a project that was never
    /// saved is copied into this project, or refused if it is gone
    /// already. Every other file stays where it is, named by its whole
    /// path, as an imported file does.
    fn for_this_project(&self, held: &Held) -> Result<Pasting, FormatError> {
        let home = held.home.as_ref().filter(|h| h.doc == self.doc_serial);
        if let Some(home) = home {
            let own = |file: &Path| file.strip_prefix(&home.root).unwrap_or(file).to_path_buf();
            return Ok(Pasting {
                clipboard: held.clipboard.clone().map_sources(own),
                copies: Vec::new(),
            });
        }
        let root = self.media_root();
        let mut copies = Vec::new();
        let mut names: HashMap<&Path, PathBuf> = HashMap::new();
        for file in held.clipboard.sources() {
            if names.contains_key(file) || !self.is_unsaved_audio(file) {
                continue;
            }
            let name = match file.strip_prefix(&root) {
                // This project's own, unless it was dropped with the
                // project that recorded it.
                Ok(own) => std::fs::metadata(file)
                    .map(|_| own.to_path_buf())
                    .map_err(FormatError::io(file)),
                Err(_) => self.copy_audio_in(file).map(|copy| {
                    copies.push(copy.clone());
                    copy.source
                }),
            };
            match name {
                Ok(name) => names.insert(file, name),
                Err(e) => {
                    copies.iter().for_each(StoredAudio::remove_copy);
                    return Err(e);
                }
            };
        }
        let name = |file: &Path| names.get(file).cloned().unwrap_or(file.to_path_buf());
        Ok(Pasting {
            clipboard: held.clipboard.clone().map_sources(name),
            copies,
        })
    }

    /// After a paste that copied files into the project: what is held
    /// plays those from now on, so pasting again copies nothing.
    fn keep_brought(&mut self, pasted: &Pasting) {
        if pasted.copies.is_empty() {
            return;
        }
        let root = self.media_root();
        if let Some(held) = &mut self.clipboard {
            held.clipboard = pasted.clipboard.clone().map_sources(|file| root.join(file));
            held.home = Some(Home {
                doc: self.doc_serial,
                root,
            });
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
        self.clipboard = read.map(|(clipboard, text)| Held {
            clipboard,
            text: text.to_owned(),
            home: None,
        });
        self.touch();
    }

    fn hold(&mut self, clipboard: Clipboard) -> Option<String> {
        // Whole paths: a relative one means its file only in this project,
        // and another may be open by the time of the paste. So what is
        // held is what the text says, as another window would read it.
        let root = self.media_root();
        let text = clipboard.to_json(Some(&root));
        let clipboard = Clipboard::from_json(&text).unwrap_or(clipboard);
        self.clipboard = Some(Held {
            clipboard,
            text: text.clone(),
            home: Some(Home {
                doc: self.doc_serial,
                root,
            }),
        });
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

#[cfg(test)]
mod tests {
    use daw_core::time::{PPQ, TickTime};
    use daw_model::commands::AddTrack;
    use daw_model::{Note, Track, TrackId, TrackKind};

    use std::path::{Path, PathBuf};

    use daw_core::time::SampleTime;
    use daw_model::Clip;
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

    /// Puts a take's file into the project's folder and a clip of it on a
    /// new audio track, selected.
    fn take(s: &mut AppState) -> TrackId {
        let track = audio_track(s);
        let file = s.media_root().join(TAKE);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, b"RIFF").unwrap();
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
    /// dropped, so there is nothing left for the copy to play.
    #[test]
    fn a_clip_of_a_dropped_unsaved_project_is_not_pasted() {
        let base = tempfile::tempdir().unwrap();
        let mut s = window(base.path());
        take(&mut s);
        assert!(s.copy(Arrange).is_some());

        s.new_document();
        let track = audio_track(&mut s);
        let steps = s.doc.history().undo_len();
        s.paste(Arrange);
        let said = s.status.take().expect("a message");
        assert_eq!(
            (said.context, said.reason),
            (Context::Paste, Reason::FileAccess)
        );
        assert_eq!(sources(&s, track), [] as [PathBuf; 0]);
        assert_eq!(s.doc.history().undo_len(), steps);
    }

    /// Another window's unsaved project may be saved or closed at any
    /// time, so a paste from it brings the audio into this project.
    #[test]
    fn a_clip_of_another_windows_unsaved_project_brings_its_audio_along() {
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
            assert_eq!(gone(&to, track), [] as [PathBuf; 0]);
        }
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
