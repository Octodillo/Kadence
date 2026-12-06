//! The notes a plugin was sent and has not been told to end.
//!
//! VST3 has no note off for "every key" or "this note, whatever its key", and a plugin hears
//! MIDI all notes off only if it maps that controller to a parameter, which few do. So the
//! host remembers what it started and ends each note itself.
//!
//! Nothing here allocates after [`HeldNotes::new`].

use daw_core::event::NoteId;

/// Most notes remembered at once. Past this the oldest is forgotten, and only a note off
/// that names its key ends it.
pub(crate) const MAX_HELD: usize = 256;

/// One sounding note, as its note on named it.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Held {
    pub channel: u8,
    pub key: u8,
    pub note_id: NoteId,
    /// A wildcard note off asked for its end, which has not gone out yet.
    owed: bool,
}

/// See the module docs. Notes are kept oldest first.
pub(crate) struct HeldNotes {
    notes: Vec<Held>,
}

impl HeldNotes {
    pub fn new() -> Self {
        Self {
            notes: Vec::with_capacity(MAX_HELD),
        }
    }

    pub fn note_on(&mut self, channel: u8, key: u8, note_id: NoteId) {
        if self.notes.len() == MAX_HELD {
            self.notes.remove(0);
        }
        self.notes.push(Held {
            channel,
            key,
            note_id,
            owed: false,
        });
    }

    /// A note off on `key` went out. With a `note_id` that a held note on the key has, that
    /// note ended; otherwise the plugin goes by the key, and every note on it ended.
    pub fn note_off(&mut self, channel: u8, key: u8, note_id: NoteId) {
        let on_key = |n: &Held| n.channel == channel && n.key == key;
        let named = |n: &Held| on_key(n) && n.note_id == note_id;
        if note_id >= 0 && self.notes.iter().any(named) {
            self.notes.retain(|n| !named(n));
        } else {
            self.notes.retain(|n| !on_key(n));
        }
    }

    /// Asks for the end of every note on `channel`, or with a `note_id` of 0 or more, of the
    /// notes with that id. [`send_owed`](Self::send_owed) sends the note offs.
    pub fn release(&mut self, channel: u8, note_id: NoteId) {
        for n in &mut self.notes {
            if n.channel == channel && (note_id < 0 || n.note_id == note_id) {
                n.owed = true;
            }
        }
    }

    /// Asks for the end of every note; see [`release`](Self::release).
    pub fn release_all(&mut self) {
        for n in &mut self.notes {
            n.owed = true;
        }
    }

    /// The plugin ended the notes on `channel` itself.
    pub fn forget(&mut self, channel: u8) {
        self.notes.retain(|n| n.channel != channel);
    }

    /// Hands `send` each note whose end is owed, oldest first, until it answers `false` (no
    /// room). What was sent is forgotten; the rest stays owed for the next call.
    pub fn send_owed(&mut self, mut send: impl FnMut(Held) -> bool) {
        let mut full = false;
        self.notes.retain(|n| {
            if !n.owed || full {
                return true;
            }
            full = !send(*n);
            full
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What `send_owed` sends when there is room for `room` notes: channel, key and id.
    fn sent(held: &mut HeldNotes, mut room: usize) -> Vec<(u8, u8, NoteId)> {
        let mut out = Vec::new();
        held.send_owed(|n| {
            if room == 0 {
                return false;
            }
            room -= 1;
            out.push((n.channel, n.key, n.note_id));
            true
        });
        out
    }

    #[test]
    fn a_release_ends_the_notes_of_one_channel_once() {
        let mut held = HeldNotes::new();
        held.note_on(0, 60, 1);
        held.note_on(1, 61, 2);
        held.note_on(0, 62, 3);
        held.release(0, -1);
        assert_eq!(sent(&mut held, 8), [(0, 60, 1), (0, 62, 3)]);
        assert_eq!(sent(&mut held, 8), []);
        held.release(0, -1);
        assert_eq!(sent(&mut held, 8), []);
        held.release(1, -1);
        assert_eq!(sent(&mut held, 8), [(1, 61, 2)]);
    }

    #[test]
    fn a_release_by_id_leaves_the_other_notes() {
        let mut held = HeldNotes::new();
        held.note_on(0, 60, 1);
        held.note_on(0, 60, 2);
        held.release(0, 2);
        assert_eq!(sent(&mut held, 8), [(0, 60, 2)]);
        held.release(0, -1);
        assert_eq!(sent(&mut held, 8), [(0, 60, 1)]);
    }

    #[test]
    fn a_note_off_ends_the_note_it_names_or_the_whole_key() {
        let mut held = HeldNotes::new();
        held.note_on(0, 60, 1);
        held.note_on(0, 60, 2);
        held.note_on(0, 61, 3);
        held.note_off(0, 60, 1);
        held.release(0, -1);
        assert_eq!(sent(&mut held, 8), [(0, 60, 2), (0, 61, 3)]);

        // No id, or one no held note has: the plugin can only go by the key.
        for id in [-1, 9] {
            held.note_on(0, 60, 1);
            held.note_on(0, 60, 2);
            held.note_off(0, 60, id);
            held.release(0, -1);
            assert_eq!(sent(&mut held, 8), [], "id {id}");
        }
    }

    #[test]
    fn what_did_not_fit_stays_owed() {
        let mut held = HeldNotes::new();
        for key in 60..63 {
            held.note_on(0, key, -1);
        }
        held.release(0, -1);
        assert_eq!(sent(&mut held, 2), [(0, 60, -1), (0, 61, -1)]);
        assert_eq!(sent(&mut held, 2), [(0, 62, -1)]);
        assert_eq!(sent(&mut held, 2), []);
    }

    #[test]
    fn forgotten_notes_are_not_ended() {
        let mut held = HeldNotes::new();
        held.note_on(0, 60, 1);
        held.note_on(1, 60, 2);
        held.forget(0);
        held.release(0, -1);
        assert_eq!(sent(&mut held, 8), []);
        held.release_all();
        assert_eq!(sent(&mut held, 8), [(1, 60, 2)]);
    }

    #[test]
    fn a_full_table_forgets_the_oldest_note_without_growing() {
        let mut held = HeldNotes::new();
        let capacity = held.notes.capacity();
        for i in 0..=MAX_HELD {
            held.note_on(0, (i % 128) as u8, i as NoteId);
        }
        assert_eq!(held.notes.capacity(), capacity);
        held.release(0, -1);
        let ids: Vec<NoteId> = sent(&mut held, usize::MAX).iter().map(|n| n.2).collect();
        assert_eq!(ids, (1..=MAX_HELD as NoteId).collect::<Vec<_>>());
    }
}
