//! Notes compiled to sample time for the player.
//!
//! Compiling happens off the audio thread whenever notes, clips or the tempo
//! change. The [`MidiPlayer`](crate::player::MidiPlayer) then only compares
//! sample positions.

use daw_core::time::{SampleTime, TempoMap};

use crate::edit::clamp_unit;
use crate::note::NoteData;

/// One note on the timeline, in samples.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct SeqNote {
    pub start: SampleTime,
    /// Exclusive; always after `start`.
    pub end: SampleTime,
    pub key: u8,
    pub channel: u8,
    pub velocity: f32,
    /// Identifies the note across recompiles, so the player can tell an
    /// edited note from a new one while it sounds. Any value that is stable
    /// per model note works; see [`uid_from_u128`].
    pub uid: u64,
}

/// Folds a 128-bit note ID (the model's UUID) into a [`SeqNote::uid`].
pub fn uid_from_u128(id: u128) -> u64 {
    (id as u64) ^ ((id >> 64) as u64)
}

/// The notes one player plays, sorted by start.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sequence {
    notes: Vec<SeqNote>,
    // Longest note, so chasing only has to look this far back.
    max_len: i64,
}

impl Sequence {
    pub fn empty() -> Self {
        Self::default()
    }

    /// Sorts `notes` by start (then key, then uid) and drops notes that
    /// cannot sound: no length, an out-of-range key or channel, or a
    /// velocity that is not above 0 (a zero-velocity note-on means
    /// note-off to most instruments).
    pub fn new(mut notes: Vec<SeqNote>) -> Self {
        notes.retain(|n| {
            n.end > n.start
                && n.key <= 127
                && n.channel <= 15
                && n.velocity > 0.0
                && n.velocity <= 1.0
        });
        notes.sort_by_key(|n| (n.start, n.key, n.uid));
        let max_len = notes.iter().map(|n| n.end.0 - n.start.0).max().unwrap_or(0);
        Self { notes, max_len }
    }

    pub fn notes(&self) -> &[SeqNote] {
        &self.notes
    }

    pub fn len(&self) -> usize {
        self.notes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.notes.is_empty()
    }

    /// Length of the longest note, in samples.
    pub fn max_len(&self) -> i64 {
        self.max_len
    }

    /// Index of the first note starting at or after `pos`.
    pub fn first_at_or_after(&self, pos: i64) -> usize {
        self.notes.partition_point(|n| n.start.0 < pos)
    }

    /// Index range that holds every note sounding at `pos` (started before
    /// it, still playing). Notes in the range may have ended already; check
    /// `end > pos`.
    pub fn sounding_range(&self, pos: i64) -> std::ops::Range<usize> {
        let from = self.first_at_or_after(pos.saturating_sub(self.max_len));
        from..self.first_at_or_after(pos)
    }

    /// The note with this start and uid, if it is still there.
    pub fn find(&self, start: SampleTime, uid: u64) -> Option<&SeqNote> {
        let from = self.first_at_or_after(start.0);
        self.notes[from..]
            .iter()
            .take_while(|n| n.start == start)
            .find(|n| n.uid == uid)
    }
}

/// Compiles notes into one sequence, converting ticks to samples through
/// `tempo`. `notes` are `(uid, note)` pairs at song positions, as they are
/// heard: the caller has already left out or cut short what a clip's end
/// silences (for the project model, `Track::heard_notes` does). A note
/// with no length left in samples is dropped by [`Sequence::new`].
pub fn compile(
    notes: impl IntoIterator<Item = (u64, NoteData)>,
    tempo: &dyn TempoMap,
    sample_rate: f64,
) -> Sequence {
    let notes = notes.into_iter().map(|(uid, n)| SeqNote {
        start: tempo.ticks_to_samples(n.start, sample_rate),
        end: tempo.ticks_to_samples(n.end(), sample_rate),
        key: n.key,
        channel: n.channel,
        velocity: clamp_unit(n.velocity) as f32,
        uid,
    });
    Sequence::new(notes.collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use daw_core::time::{PPQ, SegmentTempoMap};

    #[test]
    fn compile_converts_song_ticks_to_samples() {
        // 120 bpm at 48 kHz: one beat is 24,000 samples.
        let tempo = SegmentTempoMap::new(120.0);
        let notes = [
            (1, NoteData::new(PPQ, PPQ, 60, 0.5)),
            (2, NoteData::new(2 * PPQ, PPQ, 62, 0.5)),
            (4, NoteData::new(0, PPQ / 2, 48, 1.0)),
            // No length: nothing to play.
            (5, NoteData::new(PPQ, 0, 50, 1.0)),
        ];
        let seq = compile(notes, &tempo, 48_000.0);
        let got: Vec<(i64, i64, u64)> = seq
            .notes()
            .iter()
            .map(|n| (n.start.0, n.end.0, n.uid))
            .collect();
        assert_eq!(
            got,
            [(0, 12_000, 4), (24_000, 48_000, 1), (48_000, 72_000, 2)]
        );
    }

    #[test]
    fn lookups() {
        let n = |s, e, uid| SeqNote {
            start: SampleTime(s),
            end: SampleTime(e),
            key: 60,
            channel: 0,
            velocity: 1.0,
            uid,
        };
        let seq = Sequence::new(vec![
            n(100, 1000, 1),
            n(0, 50, 2),
            n(500, 600, 3),
            n(5, 5, 9),
        ]);
        assert_eq!(seq.len(), 3);
        assert_eq!(seq.first_at_or_after(100), 1);
        // Every note that started before the position, ended or not.
        assert_eq!(seq.sounding_range(550), 0..3);
        assert_eq!(seq.sounding_range(500), 0..2);
        assert_eq!(seq.find(SampleTime(500), 3).map(|n| n.end.0), Some(600));
        assert!(seq.find(SampleTime(500), 1).is_none());
        assert_eq!(uid_from_u128(1 | (3 << 64)), 2);
    }

    #[test]
    fn silent_notes_are_not_played() {
        let tempo = SegmentTempoMap::new(120.0);
        let seq = compile(
            [
                (1, NoteData::new(0, 10, 60, 0.0)),
                (2, NoteData::new(0, 10, 61, f64::NAN)),
                (3, NoteData::new(0, 10, 62, 0.5)),
            ],
            &tempo,
            48_000.0,
        );
        assert_eq!(seq.len(), 1);
        assert_eq!(seq.notes()[0].uid, 3);
    }
}
