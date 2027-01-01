//! The audio clips behind the notes: where the song's audio is, seen
//! from the note editor. They are scenery here: nothing edits them.

use daw_arrange::Rect;
use daw_model::{Clip, ClipId, Project, TrackId};

use crate::PianoRoll;

/// How many keys tall a clip's box is.
pub const CLIP_KEYS: u8 = 6;
/// The key at the top of the clips of the first track that has any.
const FIRST_TOP_KEY: u8 = 66;
/// How many keys lower the clips of each further track start, so that
/// two tracks' clips at one time do not cover each other.
const TRACK_STEP_KEYS: u8 = 7;
/// How many tracks' clips have a height of their own; the tracks after
/// them start over at the top.
const PLACES: usize = ((FIRST_TOP_KEY - CLIP_KEYS) / TRACK_STEP_KEYS + 1) as usize;

/// An audio clip as the note editor shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct ClipBox {
    pub clip: ClipId,
    pub track: TrackId,
    /// In the editor's coordinates; it may reach outside the notes' area.
    pub rect: Rect,
    /// The clip is muted: it shows without its track's colour.
    pub muted: bool,
    /// Its name and its file's, see [`label`].
    pub label: String,
}

/// The key at the top of the clips of the track in `place` among the
/// tracks that have clips. The height says nothing about pitch.
fn top_key(place: usize) -> u8 {
    // Less than `PLACES`, which fits a key.
    FIRST_TOP_KEY - (place % PLACES) as u8 * TRACK_STEP_KEYS
}

/// What a clip's box says: its name and the file it plays, or one of
/// them where the other is missing or the clip is named after the file.
fn label(clip: &Clip) -> String {
    fn part(p: Option<&std::ffi::OsStr>) -> std::borrow::Cow<'_, str> {
        p.unwrap_or_default().to_string_lossy()
    }
    let (file, stem) = (part(clip.source.file_name()), part(clip.source.file_stem()));
    let name = clip.name.trim();
    let same = |a: &str| a.to_lowercase() == name.to_lowercase();
    if name.is_empty() || same(&file) || same(&stem) {
        file.into_owned()
    } else if file.is_empty() {
        name.to_owned()
    } else {
        format!("{name} · {file}")
    }
}

impl PianoRoll {
    /// The audio clips in view, each at its time, in the order of their
    /// tracks. A track's clips are all at one height; only tracks that
    /// have clips take a height.
    pub fn clip_boxes(&self, project: &Project) -> Vec<ClipBox> {
        let n = self.notes_rect();
        let v = self.grid_view();
        let height = f64::from(CLIP_KEYS) * self.key_height;
        let last = self.view.x_to_tick(n.w);
        let with_clips = project.tracks.iter().filter(|t| !t.clips.is_empty());
        let mut boxes = Vec::new();
        for (place, track) in with_clips.enumerate() {
            let y = n.y + v.key_to_y(top_key(place));
            if y > n.bottom() || y + height < n.y {
                continue;
            }
            // A track's clips are in the order of their starts.
            for clip in track.clips.iter().take_while(|c| c.start <= last) {
                let (x, w) = self.view.x_span(clip.start, clip.length);
                let rect = Rect::new(n.x + x, y, w, height);
                if rect.right() >= n.x {
                    boxes.push(ClipBox {
                        clip: clip.id,
                        track: track.id,
                        rect,
                        muted: clip.muted,
                        label: label(clip),
                    });
                }
            }
        }
        boxes
    }
}

#[cfg(test)]
mod tests {
    use daw_core::time::{SampleTime, TickTime};

    use super::*;

    #[test]
    fn tracks_start_at_different_heights_inside_the_keys_and_start_over() {
        let tops: Vec<u8> = (0..PLACES + 2).map(top_key).collect();
        assert_eq!(tops[0], FIRST_TOP_KEY);
        assert_eq!(tops[1], FIRST_TOP_KEY - TRACK_STEP_KEYS);
        assert!(tops.iter().all(|&t| t >= CLIP_KEYS), "{tops:?}");
        assert_ne!(tops[1], tops[0]);
        assert_eq!((tops[PLACES], tops[PLACES + 1]), (tops[0], tops[1]));
    }

    #[test]
    fn a_label_names_the_clip_and_its_file_once() {
        let says = |name: &str, file: &str| {
            label(&Clip::new(
                name,
                TickTime(0),
                TickTime(1),
                file,
                SampleTime(0),
            ))
        };
        assert_eq!(says("Chorus", "audio/take 1.wav"), "Chorus · take 1.wav");
        assert_eq!(says("kick", "audio/kick.wav"), "kick.wav");
        assert_eq!(says("Kick.wav", "audio/kick.wav"), "kick.wav");
        assert_eq!(says("", "audio/kick.wav"), "kick.wav");
        assert_eq!(says("x", ".."), "x");
        assert_eq!(says("", ".."), "");
    }
}
