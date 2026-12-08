//! Where notes live, and what a track plays.
//!
//! A note is stored in exactly one place, its [`NoteHome`]. The note
//! commands address a home, so they do not care what kind of thing holds
//! the notes. What is heard is a different question, answered at song
//! positions by [`Track::heard_notes`] for playback and export, and by its
//! per-clip part [`Clip::heard_notes`] for the arrange view's note pictures
//! (which show muted clips too).

use daw_core::time::TickTime;

use crate::change::Change;
use crate::error::ModelError;
use crate::id::{ClipId, NoteUid};
use crate::model::{Clip, ClipContent, Note, Project, Track, invalid};

/// The place a note is stored in. Note times count from the home's start.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum NoteHome {
    /// A MIDI clip.
    Clip(ClipId),
}

impl NoteHome {
    /// What a command reports after changing this home's notes.
    pub fn change(self) -> Change {
        match self {
            Self::Clip(clip) => Change::Clip(clip),
        }
    }
}

impl Project {
    /// The notes stored in `home`, sorted by [`sort_key`].
    pub fn notes(&self, home: NoteHome) -> Result<&[Note], ModelError> {
        match home {
            NoteHome::Clip(id) => {
                let clip = self.clip(id).ok_or(ModelError::ClipNotFound(id))?;
                match &clip.content {
                    ClipContent::Midi(m) => Ok(&m.notes),
                    ClipContent::Audio(_) => Err(not_midi()),
                }
            }
        }
    }

    /// The notes stored in `home`, for a command to change. The caller
    /// leaves them sorted (see [`sort`]).
    pub(crate) fn notes_mut(&mut self, home: NoteHome) -> Result<&mut Vec<Note>, ModelError> {
        match home {
            NoteHome::Clip(id) => match &mut self.clip_mut(id)?.content {
                ClipContent::Midi(m) => Ok(&mut m.notes),
                ClipContent::Audio(_) => Err(not_midi()),
            },
        }
    }
}

fn not_midi() -> ModelError {
    invalid("not a MIDI clip")
}

/// The order notes are kept in: by start, then key.
pub(crate) fn sort_key(n: &Note) -> (TickTime, u8, NoteUid) {
    (n.start, n.key, n.id)
}

pub(crate) fn sort(notes: &mut [Note]) {
    notes.sort_by_key(sort_key);
}

/// One sounding of a note in the song.
#[derive(Clone, Debug, PartialEq)]
pub struct HeardNote {
    /// Where the note is stored, for turning a heard note back into an
    /// edit of its home.
    pub home: NoteHome,
    /// The note at its song position, with the length that is heard.
    ///
    /// `note.id` identifies this sounding: it is unique among the heard
    /// notes of a project and the same on every run, and the player keys
    /// voices and note-offs on it. A note in a clip sounds once, so it is
    /// the stored note's ID. A home whose notes sound more than once must
    /// derive one ID per sounding here, not repeat the stored one.
    pub note: Note,
}

impl Clip {
    /// The clip's notes as they sound when the clip is not muted: at song
    /// positions, without the notes that start at or after the clip's end,
    /// and with notes that run past the end cut off there. An audio clip
    /// has none.
    pub fn heard_notes(&self) -> impl Iterator<Item = HeardNote> + '_ {
        let notes = match &self.content {
            ClipContent::Midi(m) => &m.notes[..],
            ClipContent::Audio(_) => &[],
        };
        let home = NoteHome::Clip(self.id);
        let (start, length) = (self.start.0, self.length.0);
        notes
            .iter()
            .filter(move |n| n.length.0 > 0 && (0..length).contains(&n.start.0))
            .map(move |n| HeardNote {
                home,
                note: Note {
                    start: TickTime(start + n.start.0),
                    length: TickTime(n.length.0.min(length - n.start.0)),
                    ..n.clone()
                },
            })
    }
}

impl Track {
    /// Every note the track plays, at song positions: the
    /// [heard notes](Clip::heard_notes) of its clips that are not muted,
    /// clip by clip. Track mute and solo are not looked at; they silence
    /// the track's sound, not its notes.
    pub fn heard_notes(&self) -> impl Iterator<Item = HeardNote> + '_ {
        self.clips
            .iter()
            .filter(|c| !c.muted)
            .flat_map(|c| c.heard_notes())
    }
}

#[cfg(test)]
mod tests {
    use daw_core::time::PPQ;

    use super::*;
    use crate::model::{AudioClip, MidiClip, TrackKind};

    fn note(start: i64, length: i64, key: u8) -> Note {
        Note::new(TickTime(start), TickTime(length), key, 0.5)
    }

    fn clip(start: i64, length: i64, notes: Vec<Note>) -> Clip {
        Clip::new(
            "part",
            TickTime(start),
            TickTime(length),
            ClipContent::Midi(MidiClip { notes }),
        )
    }

    fn spans(notes: impl Iterator<Item = HeardNote>) -> Vec<(i64, i64, u8)> {
        notes
            .map(|h| (h.note.start.0, h.note.length.0, h.note.key))
            .collect()
    }

    #[test]
    fn heard_notes_are_at_song_positions_and_end_with_the_clip() {
        let c = clip(
            PPQ,
            2 * PPQ,
            vec![
                note(0, PPQ, 60),
                // Runs past the end: cut off there.
                note(PPQ, 4 * PPQ, 62),
                // Starts at the end: never heard.
                note(2 * PPQ, PPQ, 64),
            ],
        );
        assert_eq!(spans(c.heard_notes()), [(PPQ, PPQ, 60), (2 * PPQ, PPQ, 62)]);
        let heard: Vec<HeardNote> = c.heard_notes().collect();
        let ClipContent::Midi(m) = &c.content else {
            unreachable!()
        };
        assert_eq!(heard[0].home, NoteHome::Clip(c.id));
        assert_eq!(heard[1].note.id, m.notes[1].id);
        assert_eq!(heard[1].note.velocity, 0.5);
    }

    #[test]
    fn notes_that_cannot_sound_are_not_heard() {
        // Commands refuse such notes; a heard note is safe to play anyway.
        let c = clip(
            PPQ,
            PPQ,
            vec![note(-10, 20, 60), note(0, 0, 62), note(0, -5, 64)],
        );
        assert_eq!(spans(c.heard_notes()), []);
    }

    #[test]
    fn a_track_plays_its_unmuted_clips() {
        let mut track = Track::new(TrackKind::Instrument, "keys");
        let mut silent = clip(4 * PPQ, PPQ, vec![note(0, 10, 72)]);
        silent.muted = true;
        track.clips = [
            clip(0, PPQ, vec![note(0, PPQ / 2, 48)]),
            clip(PPQ, PPQ, vec![note(10, 20, 50)]),
            silent,
        ]
        .map(std::sync::Arc::new)
        .into();
        assert_eq!(
            spans(track.heard_notes()),
            [(0, PPQ / 2, 48), (PPQ + 10, 20, 50)]
        );
        // The muted clip still has a picture of its own.
        assert_eq!(spans(track.clips[2].heard_notes()), [(4 * PPQ, 10, 72)]);
    }

    #[test]
    fn audio_has_no_notes() {
        let mut project = Project::new("p");
        let mut track = Track::new(TrackKind::Audio, "voice");
        let audio = Clip::new(
            "take",
            TickTime(0),
            TickTime(PPQ),
            ClipContent::Audio(AudioClip::new("a.wav", daw_core::time::SampleTime(0))),
        );
        let id = audio.id;
        track.clips.push(std::sync::Arc::new(audio));
        assert_eq!(track.heard_notes().count(), 0);
        project.tracks.push(std::sync::Arc::new(track));
        assert!(project.notes(NoteHome::Clip(id)).is_err());
        assert!(project.notes_mut(NoteHome::Clip(id)).is_err());
        let gone = ClipId::new();
        assert_eq!(
            project.notes(NoteHome::Clip(gone)),
            Err(ModelError::ClipNotFound(gone))
        );
    }
}
