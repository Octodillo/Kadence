//! Note layers: the notes the roll shows, each home's on the song timeline.
//!
//! The roll's grid, ruler and pointer work in song ticks. Notes are stored
//! timed from their home's start, so a [`Layer`] pairs one home's notes
//! with where that home sits in the song (a track's own notes are timed
//! from the start of the song). Drawing and hit-testing go over
//! every layer, bottom first; edits become commands on each note's own home.
//!
//! Two views of a note are used, each for what it is true of. Where a note
//! is on screen (hit tests, the rubber band, velocity stems, the span a
//! duplicate jumps) is asked in song time, of [`Layer::in_song`] or a
//! [`Placed`] note. What an edit may do to it (the grid it snaps to, how
//! far left it can go) is asked of the note as stored, with the grid seen
//! from its home ([`Layer::snap`]), because a home's start is the limit.

use std::collections::HashSet;

use daw_core::time::TickTime;
use daw_midi::edit::Snap;
use daw_midi::grid::{Grid, Meter};
use daw_midi::{EditNote, NoteData};
use daw_model::{Note, NoteHome, NoteUid, Track, TrackId};

/// One home's notes, placed on the song timeline.
#[derive(Copy, Clone, Debug)]
pub(crate) struct Layer<'a> {
    pub home: NoteHome,
    /// The track that plays the notes.
    pub track: TrackId,
    /// The song position the home's notes are timed from.
    pub origin: TickTime,
    /// The stored notes, timed from `origin`.
    pub notes: &'a [Note],
}

impl<'a> Layer<'a> {
    /// The layer of an instrument track's own notes, which are timed from
    /// the start of the song; `None` for a track that holds no notes.
    pub fn of_track(track: &'a Track) -> Option<Self> {
        track.kind.takes_notes().then_some(Self {
            home: NoteHome::Track(track.id),
            track: track.id,
            origin: TickTime(0),
            notes: &track.notes,
        })
    }

    /// A stored note's data at its song position.
    pub fn in_song(&self, note: &Note) -> NoteData {
        in_song(self.origin, note)
    }

    /// Every note's data at its song position, in stored order.
    pub fn song_notes(&self) -> impl ExactSizeIterator<Item = NoteData> + DoubleEndedIterator + 'a {
        let origin = self.origin;
        self.notes.iter().map(move |n| in_song(origin, n))
    }

    /// A song position, counted as the home's notes are.
    pub fn home_time(&self, t: TickTime) -> TickTime {
        TickTime(t.0 - self.origin.0)
    }

    /// The grid as the home's notes see it.
    pub fn snap<'g>(&self, grid: &'g Grid, meter: &'g Meter) -> Snap<'g> {
        Snap::new(grid, meter, self.origin)
    }

    /// The stored notes that start before the song position `t`: a home
    /// keeps its notes sorted by start, so the rest come after it too.
    pub fn starting_before(&self, t: TickTime) -> &'a [Note] {
        let before = self.home_time(t);
        &self.notes[..self.notes.partition_point(|n| n.start < before)]
    }

    pub fn note(&self, id: NoteUid) -> Option<&'a Note> {
        self.notes.iter().find(|n| n.id == id)
    }

    /// The IDs of the notes that `pick` chooses, in stored order.
    pub fn ids(&self, pick: impl Fn(&Note) -> bool) -> Vec<NoteUid> {
        let picked = self.notes.iter().filter(|n| pick(n));
        picked.map(|n| n.id).collect()
    }
}

fn in_song(origin: TickTime, note: &Note) -> NoteData {
    let mut d = note.data();
    d.start.0 += origin.0;
    d
}

/// A copy of a stored note that knows where its home is.
///
/// As an [`EditNote`] it reads and writes song positions, so the roll's
/// geometry can work on notes of several homes at once, while `note` stays
/// timed as it is stored, ready for a command on `home`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Placed {
    pub home: NoteHome,
    pub origin: TickTime,
    pub note: Note,
}

impl Placed {
    /// The note as a clipboard takes it: timed in the song.
    pub fn into_song_note(mut self) -> Note {
        self.note.start.0 += self.origin.0;
        self.note
    }
}

impl EditNote for Placed {
    fn data(&self) -> NoteData {
        in_song(self.origin, &self.note)
    }

    fn set_data(&mut self, mut d: NoteData) {
        d.start.0 -= self.origin.0;
        self.note.set_data(d);
    }
}

/// Copies of the notes of `layers` that `pick` chooses, bottom layer
/// first, each layer's in stored order.
pub(crate) fn placed(layers: &[Layer], pick: impl Fn(&Note) -> bool) -> Vec<Placed> {
    let notes = layers.iter().flat_map(|l| {
        l.notes.iter().filter(|n| pick(n)).map(|n| Placed {
            home: l.home,
            origin: l.origin,
            note: n.clone(),
        })
    });
    notes.collect()
}

/// The IDs of every note in `layers`, for looking many of them up.
pub(crate) fn note_ids(layers: &[Layer]) -> HashSet<NoteUid> {
    let notes = layers.iter().flat_map(|l| l.notes);
    notes.map(|n| n.id).collect()
}

/// Note `id` and the layer that holds it.
pub(crate) fn find<'a, 'l>(
    layers: &'l [Layer<'a>],
    id: NoteUid,
) -> Option<(&'l Layer<'a>, &'a Note)> {
    layers.iter().find_map(|l| Some((l, l.note(id)?)))
}

/// The stored notes of `notes` that live in `home`, in the order given.
pub(crate) fn stored_in(notes: &[Placed], home: NoteHome) -> Vec<Note> {
    let there = notes.iter().filter(|p| p.home == home);
    there.map(|p| p.note.clone()).collect()
}

/// The homes of `notes`, each once, in the order they first appear.
pub(crate) fn homes(notes: &[Placed]) -> Vec<NoteHome> {
    let mut homes = Vec::new();
    for p in notes {
        if !homes.contains(&p.home) {
            homes.push(p.home);
        }
    }
    homes
}

#[cfg(test)]
mod tests {
    use daw_core::time::PPQ;
    use daw_model::TrackKind;

    use super::*;

    fn track(notes: Vec<Note>) -> Track {
        let mut track = Track::new(TrackKind::Instrument, "keys");
        track.notes = notes.into();
        track
    }

    fn note(start: i64, key: u8) -> Note {
        Note::new(TickTime(start), TickTime(100), key, 0.5)
    }

    #[test]
    fn a_track_layer_holds_its_notes_at_their_song_positions() {
        let t = track(vec![note(PPQ, 60), note(PPQ + 50, 62)]);
        let layer = Layer::of_track(&t).unwrap();
        let starts: Vec<i64> = layer.song_notes().map(|d| d.start.0).collect();
        assert_eq!(starts, [PPQ, PPQ + 50]);
        assert_eq!(layer.home_time(TickTime(PPQ + 50)), TickTime(PPQ + 50));
        assert_eq!(layer.ids(|n| n.key == 62), [t.notes[1].id]);
        assert_eq!(layer.starting_before(TickTime(PPQ + 50)).len(), 1);
        assert_eq!(layer.starting_before(TickTime(PPQ + 51)).len(), 2);
        assert!(Layer::of_track(&Track::new(TrackKind::Audio, "vocals")).is_none());
    }

    /// A layer whose home starts later in the song, as a region's will.
    fn layer_at(origin: i64, t: &Track) -> Layer<'_> {
        Layer {
            origin: TickTime(origin),
            ..Layer::of_track(t).unwrap()
        }
    }

    #[test]
    fn a_placed_note_is_edited_in_song_time_and_kept_as_stored() {
        let (a, b) = (track(vec![note(10, 60)]), track(vec![note(20, 72)]));
        let layers = [layer_at(PPQ, &a), layer_at(8 * PPQ, &b)];
        let mut notes = placed(&layers, |_| true);
        assert_eq!(notes[1].data().start, TickTime(8 * PPQ + 20));

        // Moved a beat later in the song: a beat later in its home.
        let mut d = notes[1].data();
        d.start.0 += PPQ;
        notes[1].set_data(d);
        assert_eq!(notes[1].note.start, TickTime(PPQ + 20));
        assert_eq!(notes[1].clone().into_song_note().start.0, 9 * PPQ + 20);

        assert_eq!(homes(&notes), [layers[0].home, layers[1].home]);
        assert_eq!(stored_in(&notes, layers[0].home), [a.notes[0].clone()]);
        let id = b.notes[0].id;
        assert_eq!(
            find(&layers, id).map(|(l, n)| (l.home, n.key)),
            Some((layers[1].home, 72))
        );
        assert_eq!(note_ids(&layers).len(), 2);
    }
}
