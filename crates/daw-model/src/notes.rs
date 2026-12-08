//! Where notes live, and what a track plays.
//!
//! A note is stored in exactly one place, its [`NoteHome`]. The note
//! commands address a home, so they do not care what kind of thing holds
//! the notes. What is heard is a different question, answered at song
//! positions by [`Track::heard_notes`] for playback, export and drawing.

use daw_core::time::TickTime;

use crate::change::Change;
use crate::error::ModelError;
use crate::id::{NoteUid, TrackId};
use crate::model::{Note, Project, Track, invalid};

/// The place a note is stored in. Note times count from the home's start.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum NoteHome {
    /// An instrument track: its own notes, timed from the song's start.
    Track(TrackId),
}

impl NoteHome {
    /// What a command reports after changing this home's notes.
    pub fn change(self) -> Change {
        match self {
            Self::Track(track) => Change::Notes(track),
        }
    }
}

impl Project {
    /// The notes stored in `home`, sorted by [`sort_key`].
    pub fn notes(&self, home: NoteHome) -> Result<&[Note], ModelError> {
        match home {
            NoteHome::Track(id) => {
                let track = self.track(id).ok_or(ModelError::TrackNotFound(id))?;
                check_holds_notes(track)?;
                Ok(&track.notes)
            }
        }
    }

    /// The notes stored in `home`, for a command to change. The caller
    /// leaves them sorted (see [`sort`]).
    pub(crate) fn notes_mut(&mut self, home: NoteHome) -> Result<&mut Vec<Note>, ModelError> {
        match home {
            NoteHome::Track(id) => {
                let track = self.track_mut(id)?;
                check_holds_notes(track)?;
                Ok(&mut track.notes)
            }
        }
    }
}

fn check_holds_notes(track: &Track) -> Result<(), ModelError> {
    if track.kind.takes_notes() {
        Ok(())
    } else {
        Err(invalid("only an instrument track holds notes"))
    }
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
    /// voices and note-offs on it. A track's own note sounds once, so it
    /// is the stored note's ID. A home whose notes sound more than once
    /// must derive one ID per sounding here, not repeat the stored one.
    pub note: Note,
}

impl Track {
    /// Every note the track plays, at song positions, in the order they
    /// are stored: its notes that are not muted. Track mute and solo are
    /// not looked at; they silence the track's sound, not its notes.
    pub fn heard_notes(&self) -> impl Iterator<Item = HeardNote> + '_ {
        let home = NoteHome::Track(self.id);
        self.notes
            .iter()
            .filter(|n| !n.muted && n.length.0 > 0 && n.start.0 >= 0)
            .map(move |n| HeardNote {
                home,
                note: n.clone(),
            })
    }

    /// The tick after the last thing on the track's timeline: the end of
    /// its last clip, note or automation point. 0 for an empty track.
    pub fn content_end(&self) -> TickTime {
        let clips = self.clips.iter().map(|c| c.start.0 + c.length.0);
        let notes = self.notes.iter().map(|n| n.start.0 + n.length.0);
        let points = self.automation.iter().flat_map(|l| l.points.last());
        let points = points.map(|p| p.tick.0);
        TickTime(clips.chain(notes).chain(points).max().unwrap_or(0).max(0))
    }
}

impl Project {
    /// Where the song's content ends: the latest
    /// [end](Track::content_end) of any track.
    pub fn content_end(&self) -> TickTime {
        let ends = self.all_tracks().map(|t| t.content_end());
        ends.max().unwrap_or(TickTime(0))
    }
}

#[cfg(test)]
mod tests {
    use daw_core::time::{PPQ, SampleTime};

    use super::*;
    use crate::model::{AutomationLane, AutomationPoint, AutomationTarget, Clip, TrackKind};

    fn note(start: i64, length: i64, key: u8) -> Note {
        Note::new(TickTime(start), TickTime(length), key, 0.5)
    }

    fn spans(notes: impl Iterator<Item = HeardNote>) -> Vec<(i64, i64, u8)> {
        notes
            .map(|h| (h.note.start.0, h.note.length.0, h.note.key))
            .collect()
    }

    #[test]
    fn a_track_plays_its_notes_that_are_not_muted() {
        let mut track = Track::new(TrackKind::Instrument, "keys");
        let mut silent = note(4 * PPQ, PPQ, 72);
        silent.muted = true;
        track.notes = vec![note(0, PPQ / 2, 48), note(PPQ + 10, 20, 50), silent];
        assert_eq!(
            spans(track.heard_notes()),
            [(0, PPQ / 2, 48), (PPQ + 10, 20, 50)]
        );
        let heard: Vec<HeardNote> = track.heard_notes().collect();
        assert_eq!(heard[0].home, NoteHome::Track(track.id));
        assert_eq!(heard[1].note, track.notes[1]);
    }

    #[test]
    fn notes_that_cannot_sound_are_not_heard() {
        // Commands refuse such notes; a heard note is safe to play anyway.
        let mut track = Track::new(TrackKind::Instrument, "keys");
        track.notes = vec![note(-10, 20, 60), note(0, 0, 62), note(0, -5, 64)];
        assert_eq!(spans(track.heard_notes()), []);
    }

    #[test]
    fn only_an_instrument_track_holds_notes() {
        let mut project = Project::new("p");
        let audio = Track::new(TrackKind::Audio, "voice");
        let keys = Track::new(TrackKind::Instrument, "keys");
        let (audio_id, keys_id) = (audio.id, keys.id);
        project.tracks.push(std::sync::Arc::new(audio));
        project.tracks.push(std::sync::Arc::new(keys));
        assert_eq!(project.notes(NoteHome::Track(keys_id)), Ok(&[][..]));
        assert!(project.notes_mut(NoteHome::Track(keys_id)).is_ok());
        assert!(project.notes(NoteHome::Track(audio_id)).is_err());
        assert!(project.notes_mut(NoteHome::Track(audio_id)).is_err());
        let gone = TrackId::new();
        assert_eq!(
            project.notes(NoteHome::Track(gone)),
            Err(ModelError::TrackNotFound(gone))
        );
    }

    #[test]
    fn the_song_ends_with_its_last_clip_note_or_point() {
        let mut project = Project::new("p");
        assert_eq!(project.content_end(), TickTime(0));
        let mut keys = Track::new(TrackKind::Instrument, "keys");
        keys.notes = vec![note(0, 8 * PPQ, 48), note(4 * PPQ, PPQ, 50)];
        let mut voice = Track::new(TrackKind::Audio, "voice");
        let take = Clip::new(
            "take",
            TickTime(PPQ),
            TickTime(2 * PPQ),
            "a.wav",
            SampleTime(0),
        );
        voice.clips.push(std::sync::Arc::new(take));
        assert_eq!(keys.content_end(), TickTime(8 * PPQ));
        assert_eq!(voice.content_end(), TickTime(3 * PPQ));
        let mut lane = AutomationLane::new(AutomationTarget::Volume);
        lane.points = vec![AutomationPoint::new(TickTime(12 * PPQ), 0.0)];
        voice.automation.push(lane);
        project.tracks.push(std::sync::Arc::new(keys));
        project.tracks.push(std::sync::Arc::new(voice));
        assert_eq!(project.content_end(), TickTime(12 * PPQ));
    }
}
