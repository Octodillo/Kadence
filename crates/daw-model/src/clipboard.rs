//! What Copy and Cut take from a project and Paste puts back: clips, notes
//! or automation points, as plain data no toolkit is needed to hold.
//!
//! The views that select things make a [`Clipboard`] (`daw_arrange::Arrange`
//! and `daw_pianoroll::PianoRoll` have `copy`, `cut` and `paste`), and a
//! front end keeps it between the two calls. To share it between windows it
//! goes on the system clipboard as [`to_json`](Clipboard::to_json) under
//! [`MIME_TYPE`], and comes back through
//! [`from_json`](Clipboard::from_json), which trusts nothing it reads.
//!
//! Times in a clipboard count from the earliest thing copied, so pasting
//! puts that at the paste position and keeps the rest in step. The IDs in it
//! are those of the originals: pasting gives every copy fresh ones, since
//! the originals are usually still in the project.
//!
//! Notes keep the instrument they came from, so that notes of several
//! instruments go back each to its own. A track is found again by its ID
//! and, in another project, by its name.
//!
//! An audio clip names its file as the project it came from does, and a
//! path relative to that project's bundle means the same file only there.
//! So [`to_json`](Clipboard::to_json) takes the folder such paths start
//! from and writes whole paths, which mean the same file in any project;
//! pasting names the file again as the project pasted into would.
//!
//! The constructors take what a project holds, which is valid; only
//! [`from_json`](Clipboard::from_json) reads what may be anything.

use std::path::{Path, PathBuf};

use daw_core::time::TickTime;
use serde::{Deserialize, Serialize};

use crate::error::ModelError;
use crate::id::TrackId;
use crate::model::{
    AutomationPoint, AutomationTarget, Clip, Note, check_length, check_points, invalid,
};

/// The MIME type of [`Clipboard::to_json`] on the system clipboard.
pub const MIME_TYPE: &str = "application/x-kadence-clipboard+json";

/// The most clips, notes or points [`Clipboard::from_json`] takes: far more
/// than anyone selects, and few enough to check and paste at once.
pub const MAX_ITEMS: usize = 1 << 16;

/// The longest text [`Clipboard::from_json`] reads: far more than
/// [`MAX_ITEMS`] items take unless every note holds a lyric of the
/// greatest length, and little enough to read in one go when another
/// program puts something under our type.
pub const MAX_TEXT_BYTES: usize = 1 << 26;

/// The longest instrument name [`Clipboard::from_json`] takes, in bytes.
const MAX_NAME_BYTES: usize = 1 << 12;

/// What [`Envelope::format`] says, so other JSON is told apart at once.
const FORMAT: &str = "kadence-clipboard";
/// Raised when the JSON changes shape. Another version is refused: both
/// ends of a paste are usually the same build.
const VERSION: u32 = 4;

/// A clip on the clipboard.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CopiedClip {
    /// How many tracks below the topmost copied clip's track it was.
    pub row: usize,
    /// The clip, starting as long after the earliest copied clip as it did.
    pub clip: Clip,
}

/// An automation point on the clipboard.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CopiedPoint {
    /// The point, as long after the earliest copied point as it was.
    pub point: AutomationPoint,
    /// How high its value sat in its lane, from 0 (bottom) to 1 (top). A
    /// lane for something else (pan, when this came from a volume lane)
    /// takes the point at this height, as its value would mean nothing
    /// there.
    pub height: f64,
}

/// The automation points on a clipboard.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CopiedPoints {
    /// What their lane automated. A lane for the same thing takes their
    /// values as they are; any other takes their heights.
    pub target: AutomationTarget,
    /// The points, in time order.
    pub points: Vec<CopiedPoint>,
}

/// The notes of one instrument on a clipboard.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CopiedNotes {
    /// The instrument track they were on.
    pub track: TrackId,
    /// That track's name then: how the instrument is found where no track
    /// has the ID (another project), and what a message calls it.
    pub name: String,
    /// The notes, sorted as a track keeps them.
    pub notes: Vec<Note>,
}

impl CopiedNotes {
    pub fn new(track: TrackId, name: impl Into<String>, notes: Vec<Note>) -> Self {
        Self {
            track,
            name: name.into(),
            notes,
        }
    }
}

/// The notes on a clipboard.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CopiedNoteSet {
    /// The length of the stretch of time they were copied with, which they
    /// then count from the start of, however much of it they fill; `None`
    /// for notes copied on their own, which count from the earliest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stretch: Option<TickTime>,
    /// The instruments that had notes copied, in the order of their tracks;
    /// none of them without notes.
    pub instruments: Vec<CopiedNotes>,
}

impl CopiedNoteSet {
    /// Every note, whatever its instrument.
    pub fn notes(&self) -> impl Iterator<Item = &Note> {
        self.instruments.iter().flat_map(|i| i.notes.iter())
    }

    /// The instruments without those that have no notes, each one's notes
    /// sorted and moved `by` ticks earlier.
    fn tidy(instruments: impl IntoIterator<Item = CopiedNotes>, by: i64) -> Vec<CopiedNotes> {
        let mut instruments: Vec<CopiedNotes> = instruments
            .into_iter()
            .filter(|i| !i.notes.is_empty())
            .collect();
        for i in &mut instruments {
            for n in &mut i.notes {
                n.start.0 -= by;
            }
            crate::notes::sort(&mut i.notes);
        }
        instruments
    }
}

/// The things on a clipboard: never none of them, and counted from tick 0
/// and row 0.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "items", rename_all = "snake_case")]
pub enum Content {
    /// Clips of the arrangement, in track and then time order.
    Clips(Vec<CopiedClip>),
    /// Notes, of one instrument or several.
    Notes(CopiedNoteSet),
    /// Points of one automation lane.
    Points(CopiedPoints),
}

/// Something copied or cut, ready to paste any number of times.
#[derive(Clone, Debug, PartialEq)]
pub struct Clipboard(Content);

/// Why text is not a clipboard this build can paste.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum ClipboardError {
    /// It is not Kadence's clipboard JSON at all.
    #[error("not a Kadence clipboard: {0}")]
    Malformed(String),
    #[error("clipboard is from another version of Kadence (format {0})")]
    Version(u32),
    /// It reads as a clipboard, but what it holds could not be in a project.
    #[error("clipboard content is not valid: {0}")]
    Invalid(#[from] ModelError),
}

/// The JSON of a clipboard.
#[derive(Serialize, Deserialize)]
struct Envelope<C> {
    format: String,
    version: u32,
    #[serde(flatten)]
    content: C,
}

impl Clipboard {
    /// Clips with the index of each one's track among the project's tracks.
    /// `None` without any.
    pub fn clips(clips: impl IntoIterator<Item = (usize, Clip)>) -> Option<Self> {
        let mut items: Vec<CopiedClip> = clips
            .into_iter()
            .map(|(row, clip)| CopiedClip { row, clip })
            .collect();
        let top = items.iter().map(|c| c.row).min()?;
        let first = items.iter().map(|c| c.clip.start.0).min()?;
        for c in &mut items {
            c.row -= top;
            c.clip.start.0 -= first;
        }
        items.sort_by_key(|c| (c.row, c.clip.start));
        Some(Self(Content::Clips(items)))
    }

    /// Notes at their song positions, by instrument. `None` without any.
    pub fn notes(instruments: impl IntoIterator<Item = CopiedNotes>) -> Option<Self> {
        let instruments: Vec<CopiedNotes> = instruments.into_iter().collect();
        let starts = instruments.iter().flat_map(|i| i.notes.iter());
        let first = starts.map(|n| n.start.0).min()?;
        Some(Self(Content::Notes(CopiedNoteSet {
            stretch: None,
            instruments: CopiedNoteSet::tidy(instruments, first),
        })))
    }

    /// Notes at their song positions, by instrument, copied with the
    /// stretch of the song from `from` to `to` that they start in: a paste
    /// puts the start of the stretch at the paste position and is as long
    /// as the stretch. `None` without any note, without a stretch, or with
    /// a note that starts outside it.
    pub fn note_stretch(
        from: TickTime,
        to: TickTime,
        instruments: impl IntoIterator<Item = CopiedNotes>,
    ) -> Option<Self> {
        let instruments = CopiedNoteSet::tidy(instruments, from.0);
        let length = to.0.checked_sub(from.0)?;
        let mut starts = instruments.iter().flat_map(|i| i.notes.iter());
        starts.clone().next()?;
        let inside = starts.all(|n| (0..length).contains(&n.start.0));
        inside.then_some(Self(Content::Notes(CopiedNoteSet {
            stretch: Some(TickTime(length)),
            instruments,
        })))
    }

    /// Points of one lane, which automates `target`, each with its
    /// [height](CopiedPoint::height). `None` without any.
    pub fn points(
        target: AutomationTarget,
        points: impl IntoIterator<Item = (AutomationPoint, f64)>,
    ) -> Option<Self> {
        let mut points: Vec<CopiedPoint> = points
            .into_iter()
            .map(|(point, height)| CopiedPoint { point, height })
            .collect();
        let first = points.iter().map(|p| p.point.tick.0).min()?;
        for p in &mut points {
            p.point.tick.0 -= first;
        }
        points.sort_by_key(|p| p.point.tick);
        Some(Self(Content::Points(CopiedPoints { target, points })))
    }

    pub fn content(&self) -> &Content {
        &self.0
    }

    /// How long what was copied is: from the earliest start to the latest
    /// end (for points, to the last point). A paste covers this much from
    /// where it is put.
    pub fn span(&self) -> TickTime {
        let end = match &self.0 {
            Content::Clips(c) => c.iter().map(|c| c.clip.start.0 + c.clip.length.0).max(),
            Content::Notes(n) => match n.stretch {
                Some(stretch) => Some(stretch.0),
                None => n.notes().map(|n| n.start.0 + n.length.0).max(),
            },
            Content::Points(p) => p.points.iter().map(|p| p.point.tick.0).max(),
        };
        TickTime(end.unwrap_or(0))
    }

    /// How many clips, notes or points it holds: at least one.
    #[allow(clippy::len_without_is_empty)]
    pub fn len(&self) -> usize {
        match &self.0 {
            Content::Clips(c) => c.len(),
            Content::Notes(n) => n.notes().count(),
            Content::Points(p) => p.points.len(),
        }
    }

    /// The audio files its clips play, as they are named in it.
    pub fn sources(&self) -> impl Iterator<Item = &Path> {
        let clips = match &self.0 {
            Content::Clips(c) => c.as_slice(),
            _ => &[],
        };
        clips.iter().map(|c| c.clip.source.as_path())
    }

    /// The clipboard with each of its audio clips' files named as `name`
    /// makes of its present name.
    pub fn map_sources(mut self, mut name: impl FnMut(&Path) -> PathBuf) -> Self {
        if let Content::Clips(clips) = &mut self.0 {
            for c in clips {
                c.clip.source = name(&c.clip.source);
            }
        }
        self
    }

    /// The clipboard as text for the system clipboard (see [`MIME_TYPE`]).
    /// `root` is the folder the project's relative audio paths start from
    /// (its bundle), so the text names each file by its whole path and
    /// means the same in another project. Without one, paths are written
    /// as they are. `None` if a path is not Unicode, which the text can't
    /// say (a home folder with such a name holds unsaved projects' takes):
    /// such a copy stays in the window that made it.
    pub fn to_json(&self, root: Option<&Path>) -> Option<String> {
        let whole = match root {
            Some(root) => self.clone().map_sources(|source| root.join(source)),
            None => self.clone(),
        };
        let envelope = Envelope {
            format: FORMAT.to_owned(),
            version: VERSION,
            content: &whole.0,
        };
        serde_json::to_string(&envelope).ok()
    }

    /// Reads [`to_json`](Self::to_json) text. Anything may be on the system
    /// clipboard under our type, so everything is checked as a project
    /// file's content would be, and more than [`MAX_ITEMS`] items are
    /// refused. As in a project file, an audio clip may name any file on
    /// this machine: it is only ever read as audio.
    pub fn from_json(text: &str) -> Result<Self, ClipboardError> {
        let malformed = |e: serde_json::Error| ClipboardError::Malformed(e.to_string());
        if text.len() > MAX_TEXT_BYTES {
            return Err(ClipboardError::Malformed("too long".into()));
        }
        // The header first: another version's content need not parse.
        let header: Envelope<serde::de::IgnoredAny> =
            serde_json::from_str(text).map_err(malformed)?;
        if header.format != FORMAT {
            return Err(ClipboardError::Malformed(format!(
                "format is {:?}",
                header.format
            )));
        }
        if header.version != VERSION {
            return Err(ClipboardError::Version(header.version));
        }
        let envelope: Envelope<Content> = serde_json::from_str(text).map_err(malformed)?;
        Ok(Self::checked(envelope.content)?)
    }

    /// `content` as a clipboard, if every item could be in a project. Goes
    /// through the constructors, so it counts from 0 whatever was read.
    fn checked(content: Content) -> Result<Self, ModelError> {
        let clipboard = match content {
            Content::Clips(items) => {
                for c in &items {
                    c.clip.check()?;
                }
                Self::clips(items.into_iter().map(|c| (c.row, c.clip)))
            }
            Content::Notes(CopiedNoteSet {
                stretch,
                instruments,
            }) => {
                for i in &instruments {
                    crate::notes::check_notes(&i.notes, None)?;
                }
                if instruments.iter().any(|i| i.name.len() > MAX_NAME_BYTES) {
                    return Err(invalid("instrument name is too long"));
                }
                // An instrument has its notes once: a paste gives each
                // one a track of its own.
                let mut tracks = std::collections::BTreeSet::new();
                if !instruments.iter().all(|i| tracks.insert(i.track)) {
                    return Err(invalid("clipboard names an instrument twice"));
                }
                match stretch {
                    Some(stretch) => {
                        check_length(stretch, "clipboard stretch")?;
                        Self::note_stretch(TickTime(0), stretch, instruments)
                    }
                    None => Self::notes(instruments),
                }
            }
            Content::Points(CopiedPoints { target, points }) => {
                if points.iter().any(|p| !(0.0..=1.0).contains(&p.height)) {
                    return Err(invalid("automation point height must be within 0..1"));
                }
                let mut sorted: Vec<AutomationPoint> =
                    points.iter().map(|p| p.point.clone()).collect();
                sorted.sort_by_key(|p| p.tick);
                check_points(&sorted)?;
                Self::points(target, points.into_iter().map(|p| (p.point, p.height)))
            }
        };
        let clipboard = clipboard.ok_or_else(|| invalid("clipboard is empty"))?;
        if clipboard.len() > MAX_ITEMS {
            return Err(invalid("clipboard holds too many items"));
        }
        Ok(clipboard)
    }
}

#[cfg(test)]
mod tests {
    use daw_core::time::PPQ;

    use super::*;
    use daw_core::time::SampleTime;

    fn clip(start: i64, length: i64, source: &str) -> Clip {
        Clip::new(
            "a",
            TickTime(start),
            TickTime(length),
            source,
            SampleTime(0),
        )
    }

    fn audio_clip(start: i64) -> Clip {
        clip(start, 2 * PPQ, "audio/take.wav")
    }

    /// Notes of one instrument, "Keys".
    fn keys(notes: impl IntoIterator<Item = Note>) -> Option<Clipboard> {
        Clipboard::notes([CopiedNotes::new(
            TrackId::new(),
            "Keys",
            notes.into_iter().collect(),
        )])
    }

    fn round_trip(c: &Clipboard) -> Clipboard {
        Clipboard::from_json(&c.to_json(None).unwrap()).expect("reads its own JSON")
    }

    #[test]
    fn clips_count_from_the_earliest_start_and_the_top_row() {
        let other = clip(8 * PPQ, 4 * PPQ, "audio/other.wav");
        let c = Clipboard::clips([(4, audio_clip(9 * PPQ)), (2, other)]).unwrap();
        let Content::Clips(items) = c.content() else {
            panic!("clips");
        };
        let placed: Vec<(usize, i64)> = items.iter().map(|c| (c.row, c.clip.start.0)).collect();
        assert_eq!(placed, [(0, 0), (2, PPQ)]);
        // From the earlier clip's start to its end, the later of the two.
        assert_eq!(c.span(), TickTime(4 * PPQ));
        assert_eq!(
            c.sources().collect::<Vec<_>>(),
            [Path::new("audio/other.wav"), Path::new("audio/take.wav")]
        );
    }

    #[test]
    fn notes_and_points_count_from_the_first() {
        let n = keys([
            Note::new(TickTime(700), TickTime(100), 64, 0.5),
            Note::new(TickTime(500), TickTime(50), 60, 0.8),
        ])
        .unwrap();
        let Content::Notes(notes) = n.content() else {
            panic!("notes");
        };
        let placed: Vec<(i64, u8)> = notes.notes().map(|n| (n.start.0, n.key)).collect();
        assert_eq!(placed, [(0, 60), (200, 64)]);
        assert_eq!(n.span(), TickTime(300));

        let p = Clipboard::points(
            AutomationTarget::Pan,
            [
                (AutomationPoint::new(TickTime(-40), 1.0), 0.25),
                (AutomationPoint::new(TickTime(60), 2.0), 0.5),
            ],
        )
        .unwrap();
        let Content::Points(copied) = p.content() else {
            panic!("points");
        };
        assert_eq!(copied.target, AutomationTarget::Pan);
        assert_eq!(copied.points[0].point.tick, TickTime(0));
        assert_eq!(copied.points[1].point.tick, TickTime(100));
        assert_eq!(p.span(), TickTime(100));
    }

    #[test]
    fn nothing_copied_is_no_clipboard() {
        assert_eq!(Clipboard::clips([]), None);
        assert_eq!(Clipboard::notes([]), None);
        assert_eq!(keys([]), None);
        assert_eq!(Clipboard::points(AutomationTarget::Volume, []), None);
    }

    #[test]
    fn json_round_trips_every_kind() {
        let mut note = Note::new(TickTime(10), TickTime(100), 64, 0.5);
        note.muted = true;
        let mut bent = AutomationPoint::new(TickTime(5), -6.0);
        bent.curve = 0.3;
        bent.step = true;
        for c in [
            Clipboard::clips([(0, audio_clip(0)), (1, audio_clip(PPQ))]).unwrap(),
            keys([note.clone()]).unwrap(),
            Clipboard::note_stretch(
                TickTime(0),
                TickTime(PPQ),
                [CopiedNotes::new(TrackId::new(), "Bass", vec![note])],
            )
            .unwrap(),
            Clipboard::points(AutomationTarget::Volume, [(bent, 0.75)]).unwrap(),
        ] {
            assert_eq!(round_trip(&c), c);
        }
    }

    #[test]
    fn other_text_is_not_a_clipboard() {
        for text in ["", "hello", "{}", r#"{"format":"x","version":1}"#, "[1,2]"] {
            assert!(
                matches!(
                    Clipboard::from_json(text),
                    Err(ClipboardError::Malformed(_))
                ),
                "{text:?}"
            );
        }
        // Another version is named, whatever shape its content has.
        let newer = r#"{"format":"kadence-clipboard","version":5,"kind":"sounds","items":7}"#;
        assert_eq!(Clipboard::from_json(newer), Err(ClipboardError::Version(5)));
        // Version 1 had MIDI clips, which nothing can take any more,
        // version 2 notes without their instruments, and version 3 notes
        // without lyrics, which a build of then would drop on the way.
        let before_lyrics =
            r#"{"format":"kadence-clipboard","version":3,"kind":"notes","items":[]}"#;
        assert_eq!(
            Clipboard::from_json(before_lyrics),
            Err(ClipboardError::Version(3))
        );
        let older = r#"{"format":"kadence-clipboard","version":1,"kind":"notes","items":[]}"#;
        assert_eq!(Clipboard::from_json(older), Err(ClipboardError::Version(1)));
    }

    /// The JSON of `c` with its first `from` replaced by `to`.
    fn tampered(c: &Clipboard, from: &str, to: &str) -> String {
        let json = c.to_json(None).unwrap();
        assert!(json.contains(from), "{json} has no {from}");
        json.replacen(from, to, 1)
    }

    #[test]
    fn content_no_project_could_hold_is_refused() {
        let invalid = |text: String| {
            assert!(
                matches!(Clipboard::from_json(&text), Err(ClipboardError::Invalid(_))),
                "{text}"
            );
        };
        let notes = keys([Note::new(TickTime(0), TickTime(100), 64, 0.5)]).unwrap();
        invalid(tampered(&notes, "\"key\":64", "\"key\":200"));
        invalid(tampered(&notes, "\"length\":100", "\"length\":0"));
        invalid(tampered(&notes, "\"velocity\":0.5", "\"velocity\":7.0"));
        // Every instrument's notes are looked at, not the first one's.
        let two = Clipboard::notes([
            CopiedNotes::new(
                TrackId::new(),
                "Keys",
                vec![Note::new(TickTime(0), TickTime(100), 64, 0.5)],
            ),
            CopiedNotes::new(
                TrackId::new(),
                "Bass",
                vec![Note::new(TickTime(0), TickTime(100), 40, 0.5)],
            ),
        ])
        .unwrap();
        invalid(tampered(&two, "\"key\":40", "\"key\":200"));
        let mut sung = Note::new(TickTime(0), TickTime(100), 64, 0.5);
        sung.lyric = crate::Lyric::new("Glo", "glɔ");
        let sung = keys([sung]).unwrap();
        let long = format!("\"text\":\"{}\"", "o".repeat(crate::MAX_LYRIC_BYTES + 1));
        invalid(tampered(&sung, "\"text\":\"Glo\"", &long));
        invalid(tampered(&sung, "\"ipa\":\"glɔ\"", "\"ipa\":\"gl\\u0007\""));

        let clips = Clipboard::clips([(0, audio_clip(0))]).unwrap();
        invalid(tampered(&clips, "audio/take.wav", ""));
        invalid(tampered(&clips, "\"length\":1920", "\"length\":-5"));

        let points = Clipboard::points(
            AutomationTarget::Pan,
            [
                (AutomationPoint::new(TickTime(0), 1.0), 0.5),
                (AutomationPoint::new(TickTime(10), 1.0), 0.5),
            ],
        )
        .unwrap();
        invalid(tampered(&points, "\"height\":0.5", "\"height\":1.5"));
        // Two points at one time.
        invalid(tampered(&points, "\"tick\":10", "\"tick\":0"));
        // JSON has no way to write a value that isn't finite.
        assert!(matches!(
            Clipboard::from_json(&tampered(&points, "\"value\":1.0", "\"value\":1e999")),
            Err(ClipboardError::Malformed(_))
        ));

        invalid(r#"{"format":"kadence-clipboard","version":4,"kind":"clips","items":[]}"#.into());
        invalid(
            r#"{"format":"kadence-clipboard","version":4,"kind":"notes","items":{"instruments":[]}}"#
                .into(),
        );
        invalid(
            r#"{"format":"kadence-clipboard","version":4,"kind":"points","items":{"target":{"type":"pan"},"points":[]}}"#
                .to_owned(),
        );
    }

    #[test]
    fn more_items_than_anyone_selects_are_refused() {
        let note = |i: usize| Note::new(TickTime(i as i64), TickTime(1), 60, 0.5);
        let most = keys((0..MAX_ITEMS).map(note)).unwrap();
        assert_eq!(round_trip(&most).len(), MAX_ITEMS);
        let more = keys((0..=MAX_ITEMS).map(note)).unwrap();
        assert!(matches!(
            Clipboard::from_json(&more.to_json(None).unwrap()),
            Err(ClipboardError::Invalid(_))
        ));
    }

    #[cfg(unix)]
    #[test]
    fn a_path_that_is_not_unicode_has_no_text() {
        use std::os::unix::ffi::OsStrExt;
        let c = Clipboard::clips([(0, audio_clip(0))]).unwrap();
        let root = Path::new(std::ffi::OsStr::from_bytes(b"/home/caf\xe9"));
        assert_eq!(c.to_json(Some(root)), None);
        assert!(c.to_json(None).is_some());
    }

    #[test]
    fn json_names_audio_files_by_their_whole_path() {
        let outside = clip(0, PPQ, "/samples/kick.wav");
        let c = Clipboard::clips([(0, audio_clip(0)), (1, outside)]).unwrap();
        let root = Path::new("/music/song.kadence");
        let read = Clipboard::from_json(&c.to_json(Some(root)).unwrap()).unwrap();
        assert_eq!(
            read.sources().collect::<Vec<_>>(),
            [
                Path::new("/music/song.kadence/audio/take.wav"),
                Path::new("/samples/kick.wav")
            ]
        );
        // Named back as the project does, it is the clipboard that was copied.
        let back = read.map_sources(|s| s.strip_prefix(root).unwrap_or(s).to_path_buf());
        assert_eq!(back, c);
    }

    #[test]
    fn read_content_counts_from_zero_whatever_it_said() {
        let notes = keys([Note::new(TickTime(0), TickTime(100), 64, 0.5)]).unwrap();
        let moved = tampered(&notes, "\"start\":0", "\"start\":480");
        assert_eq!(Clipboard::from_json(&moved), Ok(notes));

        let clips = Clipboard::clips([(0, audio_clip(0))]).unwrap();
        let lower = tampered(&clips, "\"row\":0", "\"row\":3");
        assert_eq!(Clipboard::from_json(&lower), Ok(clips));
    }

    #[test]
    fn notes_keep_their_instruments_and_a_stretch_its_length() {
        let (keys, bass) = (TrackId::new(), TrackId::new());
        let note = |start: i64, key: u8| Note::new(TickTime(start), TickTime(100), key, 0.5);
        let parts = || {
            [
                CopiedNotes::new(keys, "Keys", vec![note(900, 64), note(700, 60)]),
                CopiedNotes::new(TrackId::new(), "Pad", vec![]),
                CopiedNotes::new(bass, "Bass", vec![note(500, 40)]),
            ]
        };
        let placed = |c: &Clipboard| -> Vec<(TrackId, Vec<i64>)> {
            let Content::Notes(set) = c.content() else {
                panic!("notes");
            };
            let starts = |i: &CopiedNotes| i.notes.iter().map(|n| n.start.0).collect();
            set.instruments
                .iter()
                .map(|i| (i.track, starts(i)))
                .collect()
        };
        // On their own, they count from the earliest of all instruments,
        // and an instrument without notes is left out.
        let c = Clipboard::notes(parts()).unwrap();
        assert_eq!(placed(&c), [(keys, vec![200, 400]), (bass, vec![0])]);
        assert_eq!(c.span(), TickTime(500));
        assert_eq!(c.len(), 3);
        // With a stretch, from its start, and the paste is as long as it.
        let c = Clipboard::note_stretch(TickTime(400), TickTime(2000), parts()).unwrap();
        assert_eq!(placed(&c), [(keys, vec![300, 500]), (bass, vec![100])]);
        assert_eq!(c.span(), TickTime(1600));
        assert_eq!(round_trip(&c), c);
        // A stretch holds the notes that start in it.
        assert_eq!(
            Clipboard::note_stretch(TickTime(600), TickTime(2000), parts()),
            None
        );
        assert_eq!(
            Clipboard::note_stretch(TickTime(400), TickTime(400), parts()),
            None
        );

        let invalid = |text: String| {
            assert!(
                matches!(Clipboard::from_json(&text), Err(ClipboardError::Invalid(_))),
                "{text}"
            );
        };
        invalid(tampered(&c, "\"stretch\":1600", "\"stretch\":0"));
        // Its last note starts 500 ticks in.
        invalid(tampered(&c, "\"stretch\":1600", "\"stretch\":500"));
        assert_eq!(
            Clipboard::note_stretch(TickTime(400), TickTime(900), parts()),
            None
        );
        // An instrument has its notes once.
        let id = |track: TrackId| serde_json::to_string(&track).unwrap();
        invalid(tampered(&c, &id(bass), &id(keys)));
        let long = format!("{}{}", c.to_json(None).unwrap(), " ".repeat(MAX_TEXT_BYTES));
        assert!(matches!(
            Clipboard::from_json(&long),
            Err(ClipboardError::Malformed(_))
        ));
        invalid(tampered(&c, "Keys", &"k".repeat(5000)));
    }
}
