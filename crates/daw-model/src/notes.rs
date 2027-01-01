//! Where notes live, and what a track plays.
//!
//! A note is stored in exactly one place, its [`NoteHome`]. The note
//! commands address a home, so they do not care what kind of thing holds
//! the notes. What is heard is a different question, answered at song
//! positions by [`Project::heard_notes`] for playback, export and drawing.

use std::sync::Arc;

use daw_core::time::TickTime;

use crate::change::Change;
use crate::error::ModelError;
use crate::id::{InstanceId, NestedId, NoteUid, RegionId, TrackId};
use crate::model::{Note, Project, Track, invalid};

/// The place a note is stored in. Note times count from the home's start.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum NoteHome {
    /// An instrument track: its own notes, timed from the song's start.
    Track(TrackId),
    /// A linked region's notes for one of its instruments, timed from the
    /// region's start and heard in every instance of it.
    Region(RegionId, TrackId),
}

impl NoteHome {
    /// The instrument track that plays this home's notes.
    pub fn track(self) -> TrackId {
        match self {
            Self::Track(track) | Self::Region(_, track) => track,
        }
    }

    /// What a command reports after changing this home's notes.
    pub fn change(self) -> Change {
        Change::Notes(self.track())
    }
}

impl Project {
    /// The notes stored in `home`, sorted by start, then key, then id.
    pub fn notes(&self, home: NoteHome) -> Result<&[Note], ModelError> {
        match home {
            NoteHome::Track(id) => {
                let track = self.track(id).ok_or(ModelError::TrackNotFound(id))?;
                check_holds_notes(track)?;
                Ok(&track.notes)
            }
            NoteHome::Region(id, track) => {
                let region = self.region(id).ok_or(ModelError::RegionNotFound(id))?;
                let part = region.part(track).ok_or_else(not_in_region)?;
                Ok(&part.notes)
            }
        }
    }

    /// The notes stored in `home`, for a command to change. The caller
    /// leaves them sorted (see [`sort`]) and fit for the home (see
    /// [`check_fit`](Self::check_fit)).
    pub(crate) fn notes_mut(&mut self, home: NoteHome) -> Result<&mut Vec<Note>, ModelError> {
        match home {
            NoteHome::Track(id) => {
                let track = self.track_mut(id)?;
                check_holds_notes(track)?;
                Ok(Arc::make_mut(&mut track.notes))
            }
            NoteHome::Region(id, track) => {
                let region = self.regions.iter_mut().find(|r| r.id == id);
                let region = Arc::make_mut(region.ok_or(ModelError::RegionNotFound(id))?);
                let part = region.parts.iter_mut().find(|p| p.track == track);
                Ok(Arc::make_mut(&mut part.ok_or_else(not_in_region)?.notes))
            }
        }
    }

    /// Checks that `home` has room for `added` more notes. A region's note
    /// sounds in each of its boxes, so a few can be too many for the
    /// project ([`MAX_LINKED_ITEMS`](crate::MAX_LINKED_ITEMS)).
    pub(crate) fn check_room(&self, home: NoteHome, added: usize) -> Result<(), ModelError> {
        match home {
            NoteHome::Track(_) => Ok(()),
            NoteHome::Region(id, _) => self.linking().check_room(id, added),
        }
    }

    /// Checks that `notes` may be stored in `home`: each one is sound by
    /// itself, and a region's note starts inside the region.
    pub(crate) fn check_fit(&self, home: NoteHome, notes: &[Note]) -> Result<(), ModelError> {
        let length = match home {
            NoteHome::Track(_) => None,
            NoteHome::Region(id, _) => Some(
                self.region(id)
                    .ok_or(ModelError::RegionNotFound(id))?
                    .length,
            ),
        };
        check_notes(notes, length)
    }
}

fn check_holds_notes(track: &Track) -> Result<(), ModelError> {
    if track.kind.takes_notes() {
        Ok(())
    } else {
        Err(invalid("only an instrument track holds notes"))
    }
}

fn not_in_region() -> ModelError {
    invalid("the track is not one of the region's instruments")
}

/// The order notes are kept in: by start, then key, then id. A file with
/// another order is refused.
pub(crate) fn sort_key(n: &Note) -> (TickTime, u8, NoteUid) {
    (n.start, n.key, n.id)
}

/// Checks notes for a home that is `length` long: each one is sound by
/// itself, and then each starts inside its home. Only a region has a
/// length (a track has no end), which the refusal's words go by.
pub(crate) fn check_notes(notes: &[Note], length: Option<TickTime>) -> Result<(), ModelError> {
    notes.iter().try_for_each(Note::check)?;
    if length.is_some_and(|length| notes.iter().any(|n| n.start >= length)) {
        return Err(invalid("a linked note must start inside its region"));
    }
    Ok(())
}

/// Checks notes as a home keeps them: what [`check_notes`] asks of each,
/// in the order of [`sort_key`]. `whose` says where they are, for the
/// error: "on track …", "of region …".
pub(crate) fn check_stored(
    notes: &[Note],
    length: Option<TickTime>,
    whose: impl std::fmt::Display,
) -> Result<(), ModelError> {
    check_notes(notes, length)?;
    if !notes.is_sorted_by_key(sort_key) {
        return Err(invalid(format!("notes {whose} are not sorted")));
    }
    Ok(())
}

pub(crate) fn sort(notes: &mut [Note]) {
    notes.sort_by_key(sort_key);
}

/// Whether a stored note is played at all. Commands refuse a note without
/// a length or before its home's start; a heard note is safe to play
/// anyway.
pub(crate) fn sounds(n: &Note) -> bool {
    !n.muted && n.length.0 > 0 && n.start.0 >= 0
}

/// One sounding of a note in the song.
#[derive(Clone, Debug, PartialEq)]
pub struct HeardNote {
    /// Where the note is stored, for turning a heard note back into an
    /// edit of its home.
    pub home: NoteHome,
    /// The ID of the note as it is stored in its home.
    pub stored: NoteUid,
    /// Which instance of a linked region this sounding is part of. `None`
    /// for a track's own note.
    pub linked: Option<Linked>,
    /// The note at its song position.
    ///
    /// `note.id` identifies this sounding: it is unique among the heard
    /// notes of a project and the same on every run, and the player keys
    /// voices and note-offs on it. A track's own note sounds once, so it
    /// is the stored note's ID. A linked note sounds once per instance,
    /// each with its own [`sounding_id`](crate::regions::sounding_id).
    pub note: Note,
}

/// Where a linked note's sounding comes from.
#[derive(Clone, Debug, PartialEq)]
pub struct Linked {
    /// The top-level instance. Its mute, exceptions and removed notes are
    /// what this place alone has.
    pub instance: InstanceId,
    /// The nested instances between it and the note's region, outermost
    /// first: empty for a note of the instance's own region.
    pub path: Arc<[NestedId]>,
    /// The song position of the home's start in this sounding: add it to
    /// a stored note's start for its place in the song.
    pub origin: TickTime,
}

impl Track {
    /// The tick after the last clip or note on the track, muted ones
    /// too: 0 for an empty track. Automation does not count, as a point
    /// far along the timeline is no part of the song to export.
    pub fn content_end(&self) -> TickTime {
        let clips = self.clips.iter().map(|c| c.start.0 + c.length.0);
        let notes = self.notes.iter().map(|n| n.start.0 + n.length.0);
        TickTime(clips.chain(notes).max().unwrap_or(0).max(0))
    }
}

impl Project {
    /// Every note `track` plays, at song positions, sorted by start, then
    /// key, then id: its own notes and the linked notes of every region instance,
    /// without muted notes, muted instances and what an instance leaves
    /// out. Track mute and solo are not looked at; they silence the
    /// track's sound, not its notes. Empty for a track that is not there.
    ///
    /// This is the one answer to "what does the track play": playback,
    /// export and drawing all ask it. To make something from it only
    /// when it changed, keep the track's
    /// [`note_source`](Self::note_source).
    pub fn heard_notes(&self, track: TrackId) -> Vec<HeardNote> {
        let Some(found) = self.track(track) else {
            return Vec::new();
        };
        let home = NoteHome::Track(track);
        let own = found.notes.iter().filter(|n| sounds(n));
        let mut heard: Vec<HeardNote> = own
            .map(|n| HeardNote {
                home,
                stored: n.id,
                linked: None,
                note: n.clone(),
            })
            .collect();
        heard.extend(self.linking().heard(track));
        heard.sort_by_key(|h| sort_key(&h.note));
        heard
    }

    /// Where the song's content ends: the latest
    /// [end](Track::content_end) of any track, region box or linked note.
    pub fn content_end(&self) -> TickTime {
        let ends = self.all_tracks().map(|t| t.content_end());
        ends.chain([self.linking().end()])
            .max()
            .unwrap_or(TickTime(0))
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

    fn spans(notes: &[HeardNote]) -> Vec<(i64, i64, u8)> {
        let span = |h: &HeardNote| (h.note.start.0, h.note.length.0, h.note.key);
        notes.iter().map(span).collect()
    }

    fn project_with(track: Track) -> (Project, TrackId) {
        let mut project = Project::new("p");
        let id = track.id;
        project.tracks.push(Arc::new(track));
        (project, id)
    }

    #[test]
    fn a_track_plays_its_notes_that_are_not_muted() {
        let mut track = Track::new(TrackKind::Instrument, "keys");
        let mut silent = note(4 * PPQ, PPQ, 72);
        silent.muted = true;
        track.notes = vec![note(0, PPQ / 2, 48), note(PPQ + 10, 20, 50), silent].into();
        let (project, id) = project_with(track);
        let heard = project.heard_notes(id);
        assert_eq!(spans(&heard), [(0, PPQ / 2, 48), (PPQ + 10, 20, 50)]);
        assert_eq!(heard[0].home, NoteHome::Track(id));
        assert_eq!(heard[1].note, project.tracks[0].notes[1]);
        assert_eq!(heard[1].stored, heard[1].note.id);
        assert_eq!(heard[1].linked, None);
    }

    #[test]
    fn notes_that_cannot_sound_are_not_heard() {
        // Commands refuse such notes; a heard note is safe to play anyway.
        let mut track = Track::new(TrackKind::Instrument, "keys");
        track.notes = vec![note(-10, 20, 60), note(0, 0, 62), note(0, -5, 64)].into();
        let (project, id) = project_with(track);
        assert_eq!(spans(&project.heard_notes(id)), []);
        assert_eq!(project.heard_notes(TrackId::new()), []);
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
    fn the_song_ends_with_its_last_clip_or_note() {
        let mut project = Project::new("p");
        assert_eq!(project.content_end(), TickTime(0));
        let mut keys = Track::new(TrackKind::Instrument, "keys");
        keys.notes = vec![note(0, 8 * PPQ, 48), note(4 * PPQ, PPQ, 50)].into();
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
        assert_eq!(project.content_end(), TickTime(8 * PPQ), "not with a point");
    }
}
