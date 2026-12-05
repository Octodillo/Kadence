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
//! are those of the originals: pasting gives every copy fresh ones (see
//! [`renew_ids`]), since the originals are usually still in the project.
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
use crate::id::{ClipId, NoteUid};
use crate::model::{
    AutomationPoint, AutomationTarget, Clip, ClipContent, Note, check_points, invalid,
};

/// The MIME type of [`Clipboard::to_json`] on the system clipboard.
pub const MIME_TYPE: &str = "application/x-kadence-clipboard+json";

/// The most clips, notes or points [`Clipboard::from_json`] takes: far more
/// than anyone selects, and few enough to check and paste at once.
pub const MAX_ITEMS: usize = 1 << 16;

/// What [`Envelope::format`] says, so other JSON is told apart at once.
const FORMAT: &str = "kadence-clipboard";
/// Raised when the JSON changes shape. Another version is refused: both
/// ends of a paste are usually the same build.
const VERSION: u32 = 1;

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

/// The things on a clipboard: never none of them, and counted from tick 0
/// and row 0.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "items", rename_all = "snake_case")]
pub enum Content {
    /// Clips of the arrangement, in track and then time order.
    Clips(Vec<CopiedClip>),
    /// Notes of one MIDI clip, sorted as a clip keeps them.
    Notes(Vec<Note>),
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

    /// Notes of one clip. `None` without any.
    pub fn notes(notes: impl IntoIterator<Item = Note>) -> Option<Self> {
        let mut notes: Vec<Note> = notes.into_iter().collect();
        let first = notes.iter().map(|n| n.start.0).min()?;
        for n in &mut notes {
            n.start.0 -= first;
        }
        notes.sort_by_key(crate::MidiClip::sort_key);
        Some(Self(Content::Notes(notes)))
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
            Content::Notes(n) => n.iter().map(|n| n.start.0 + n.length.0).max(),
            Content::Points(p) => p.points.iter().map(|p| p.point.tick.0).max(),
        };
        TickTime(end.unwrap_or(0))
    }

    /// How many clips, notes or points it holds: at least one.
    #[allow(clippy::len_without_is_empty)]
    pub fn len(&self) -> usize {
        match &self.0 {
            Content::Clips(c) => c.len(),
            Content::Notes(n) => n.len(),
            Content::Points(p) => p.points.len(),
        }
    }

    /// The audio files its clips play, as they are named in it.
    pub fn sources(&self) -> impl Iterator<Item = &Path> {
        let clips = match &self.0 {
            Content::Clips(c) => c.as_slice(),
            _ => &[],
        };
        clips.iter().filter_map(|c| match &c.clip.content {
            ClipContent::Audio(a) => Some(a.source.as_path()),
            ClipContent::Midi(_) => None,
        })
    }

    /// The clipboard with each of its audio clips' files named as `name`
    /// makes of its present name.
    pub fn map_sources(mut self, mut name: impl FnMut(&Path) -> PathBuf) -> Self {
        if let Content::Clips(clips) = &mut self.0 {
            for c in clips {
                if let ClipContent::Audio(a) = &mut c.clip.content {
                    a.source = name(&a.source);
                }
            }
        }
        self
    }

    /// The clipboard as text for the system clipboard (see [`MIME_TYPE`]).
    /// `root` is the folder the project's relative audio paths start from
    /// (its bundle), so the text names each file by its whole path and
    /// means the same in another project. Without one, paths are written
    /// as they are.
    pub fn to_json(&self, root: Option<&Path>) -> String {
        let whole = match root {
            Some(root) => self.clone().map_sources(|source| root.join(source)),
            None => self.clone(),
        };
        let envelope = Envelope {
            format: FORMAT.to_owned(),
            version: VERSION,
            content: &whole.0,
        };
        serde_json::to_string(&envelope).expect("clipboard content always serializes")
    }

    /// Reads [`to_json`](Self::to_json) text. Anything may be on the system
    /// clipboard under our type, so everything is checked as a project
    /// file's content would be, and more than [`MAX_ITEMS`] items are
    /// refused. As in a project file, an audio clip may name any file on
    /// this machine: it is only ever read as audio.
    pub fn from_json(text: &str) -> Result<Self, ClipboardError> {
        let malformed = |e: serde_json::Error| ClipboardError::Malformed(e.to_string());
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
            Content::Notes(notes) => {
                for n in &notes {
                    n.check()?;
                }
                Self::notes(notes)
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

/// Gives `clip`, and the notes of a MIDI clip, IDs nothing else has: a copy
/// can then go into the project that still holds the original.
pub fn renew_ids(clip: &mut Clip) {
    clip.id = ClipId::new();
    if let ClipContent::Midi(m) = &mut clip.content {
        for n in &mut m.notes {
            n.id = NoteUid::new();
        }
    }
}

#[cfg(test)]
mod tests {
    use daw_core::time::PPQ;

    use super::*;
    use crate::model::{AudioClip, MidiClip};

    fn midi_clip(start: i64, notes: Vec<Note>) -> Clip {
        Clip::new(
            "m",
            TickTime(start),
            TickTime(4 * PPQ),
            ClipContent::Midi(MidiClip { notes }),
        )
    }

    fn audio_clip(start: i64) -> Clip {
        Clip::new(
            "a",
            TickTime(start),
            TickTime(2 * PPQ),
            ClipContent::Audio(AudioClip::new(
                "audio/take.wav",
                daw_core::time::SampleTime(0),
            )),
        )
    }

    fn round_trip(c: &Clipboard) -> Clipboard {
        Clipboard::from_json(&c.to_json(None)).expect("reads its own JSON")
    }

    #[test]
    fn clips_count_from_the_earliest_start_and_the_top_row() {
        let c =
            Clipboard::clips([(4, audio_clip(9 * PPQ)), (2, midi_clip(8 * PPQ, vec![]))]).unwrap();
        let Content::Clips(items) = c.content() else {
            panic!("clips");
        };
        let placed: Vec<(usize, i64)> = items.iter().map(|c| (c.row, c.clip.start.0)).collect();
        assert_eq!(placed, [(0, 0), (2, PPQ)]);
        // From the MIDI clip's start to the audio clip's end.
        assert_eq!(c.span(), TickTime(4 * PPQ));
        assert_eq!(
            c.sources().collect::<Vec<_>>(),
            [Path::new("audio/take.wav")]
        );
    }

    #[test]
    fn notes_and_points_count_from_the_first() {
        let n = Clipboard::notes([
            Note::new(TickTime(700), TickTime(100), 64, 0.5),
            Note::new(TickTime(500), TickTime(50), 60, 0.8),
        ])
        .unwrap();
        let Content::Notes(notes) = n.content() else {
            panic!("notes");
        };
        let placed: Vec<(i64, u8)> = notes.iter().map(|n| (n.start.0, n.key)).collect();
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
        assert_eq!(Clipboard::points(AutomationTarget::Volume, []), None);
    }

    #[test]
    fn json_round_trips_every_kind() {
        let note = Note::new(TickTime(10), TickTime(100), 64, 0.5);
        let mut bent = AutomationPoint::new(TickTime(5), -6.0);
        bent.curve = 0.3;
        bent.step = true;
        for c in [
            Clipboard::clips([(0, audio_clip(0)), (1, midi_clip(PPQ, vec![note.clone()]))])
                .unwrap(),
            Clipboard::notes([note]).unwrap(),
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
        let newer = r#"{"format":"kadence-clipboard","version":2,"kind":"sounds","items":7}"#;
        assert_eq!(Clipboard::from_json(newer), Err(ClipboardError::Version(2)));
    }

    /// The JSON of `c` with its first `from` replaced by `to`.
    fn tampered(c: &Clipboard, from: &str, to: &str) -> String {
        let json = c.to_json(None);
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
        let notes = Clipboard::notes([Note::new(TickTime(0), TickTime(100), 64, 0.5)]).unwrap();
        invalid(tampered(&notes, "\"key\":64", "\"key\":200"));
        invalid(tampered(&notes, "\"length\":100", "\"length\":0"));
        invalid(tampered(&notes, "\"velocity\":0.5", "\"velocity\":7.0"));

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

        for empty in ["clips", "notes"] {
            invalid(format!(
                r#"{{"format":"kadence-clipboard","version":1,"kind":"{empty}","items":[]}}"#
            ));
        }
        invalid(
            r#"{"format":"kadence-clipboard","version":1,"kind":"points","items":{"target":{"type":"pan"},"points":[]}}"#
                .to_owned(),
        );
    }

    #[test]
    fn more_items_than_anyone_selects_are_refused() {
        let note = |i: usize| Note::new(TickTime(i as i64), TickTime(1), 60, 0.5);
        let most = Clipboard::notes((0..MAX_ITEMS).map(note)).unwrap();
        assert_eq!(round_trip(&most).len(), MAX_ITEMS);
        let more = Clipboard::notes((0..=MAX_ITEMS).map(note)).unwrap();
        assert!(matches!(
            Clipboard::from_json(&more.to_json(None)),
            Err(ClipboardError::Invalid(_))
        ));
    }

    #[test]
    fn json_names_audio_files_by_their_whole_path() {
        let outside = Clip::new(
            "o",
            TickTime(0),
            TickTime(PPQ),
            ClipContent::Audio(AudioClip::new(
                "/samples/kick.wav",
                daw_core::time::SampleTime(0),
            )),
        );
        let c = Clipboard::clips([(0, audio_clip(0)), (1, outside), (2, midi_clip(0, vec![]))])
            .unwrap();
        let root = Path::new("/music/song.kadence");
        let read = Clipboard::from_json(&c.to_json(Some(root))).unwrap();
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
        let notes = Clipboard::notes([Note::new(TickTime(0), TickTime(100), 64, 0.5)]).unwrap();
        let moved = tampered(&notes, "\"start\":0", "\"start\":480");
        assert_eq!(Clipboard::from_json(&moved), Ok(notes));

        let clips = Clipboard::clips([(0, audio_clip(0))]).unwrap();
        let lower = tampered(&clips, "\"row\":0", "\"row\":3");
        assert_eq!(Clipboard::from_json(&lower), Ok(clips));
    }

    #[test]
    fn renewed_ids_are_all_new() {
        let original = midi_clip(0, vec![Note::new(TickTime(0), TickTime(100), 64, 0.5)]);
        let mut copy = original.clone();
        renew_ids(&mut copy);
        assert_ne!(copy.id, original.id);
        let (ClipContent::Midi(a), ClipContent::Midi(b)) = (&copy.content, &original.content)
        else {
            panic!("midi");
        };
        assert_ne!(a.notes[0].id, b.notes[0].id);
        // Nothing but the IDs changed.
        let mut same = copy.clone();
        same.id = original.id;
        if let ClipContent::Midi(m) = &mut same.content {
            m.notes[0].id = b.notes[0].id;
        }
        assert_eq!(same, original);
    }
}
