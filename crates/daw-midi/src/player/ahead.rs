//! Announcing written notes before they start: [`EventKind::NoteAhead`].
//!
//! [`Ahead`] keeps the notes that were announced and have not started, with
//! the note id each will start with. Every one of them ends in a note on or,
//! when it will not start after all, a note off with that id. That note off
//! waits here until the output list has room for it, and not among the
//! note-offs the player owes by key: those end whatever sounds on the key.

use std::ops::Range;
use std::sync::atomic::Ordering::Relaxed;

use daw_core::event::{EventKind, EventList, NoteId};
use daw_core::node::TransportLoop;

use super::{Shared, key_off, next_id, push};
use crate::sequence::{SeqNote, Sequence};

/// Most notes announced and not yet started. Past this a note is announced
/// when there is room again (so with less notice), at its start at the
/// latest.
pub(super) const MAX_COMING: usize = 64;

/// The loop a note was announced across, as its start and end: the note
/// starts after playback has wrapped from the one to the other.
type Wrap = (i64, i64);

#[derive(Copy, Clone, Debug)]
struct Coming {
    note: SeqNote,
    note_id: NoteId,
    wrap: Option<Wrap>,
    /// It will not start, and its note-off has not gone out yet.
    called_off: bool,
}

impl Coming {
    /// Whether this is `note`, announced and still to start.
    fn is(&self, note: &SeqNote) -> bool {
        !self.called_off && self.note.uid == note.uid && self.note.start == note.start
    }
}

/// The stretches of the timeline that play in the `window` frames after
/// `end`: the one straight on and, when a loop wraps inside the window, the
/// one from the loop's start.
fn reach(
    end: i64,
    window: i64,
    looping: Option<TransportLoop>,
) -> (Range<i64>, Option<(Range<i64>, Wrap)>) {
    let Some(looping) = looping else {
        return (end..end + window, None);
    };
    let (from, to) = (looping.start.0, looping.end.0);
    let past = end + window - to;
    let wrapped = (past > 0).then(|| (from..(from + past).min(to), (from, to)));
    (end..(end + window).min(to), wrapped)
}

/// The announcement of `note`, `starts_in` frames before its note on, from
/// which it lasts `length` frames.
fn ahead_event(note: &SeqNote, note_id: NoteId, starts_in: u32, length: i64) -> EventKind {
    EventKind::NoteAhead {
        channel: note.channel,
        key: note.key,
        velocity: note.velocity,
        note_id,
        starts_in,
        length: length.clamp(0, i64::from(u32::MAX)) as u32,
        uid: note.uid,
    }
}

#[derive(Debug)]
pub(super) struct Ahead {
    /// How far ahead notes are announced, in frames; 0 for not at all.
    window: u32,
    coming: Vec<Coming>,
}

impl Ahead {
    pub(super) fn new() -> Self {
        Self {
            window: 0,
            coming: Vec::with_capacity(MAX_COMING),
        }
    }

    pub(super) fn set_window(&mut self, frames: u32) {
        self.window = frames;
    }

    /// Whether the note on of `note`, which was not announced, may go out
    /// at `frame`. When somebody listens it is announced there first: the
    /// listener hears of every written note before its note on, if only
    /// to learn its `uid`. The note still lasts `left` frames.
    ///
    /// `false` when `out` has no room for the announcement and the note
    /// on that must follow it: the note starts later, and the list counts
    /// it. A list that could never hold both gets the note on alone.
    pub(super) fn announce_at_start(
        &self,
        out: &mut EventList,
        shared: &Shared,
        note: &SeqNote,
        note_id: NoteId,
        frame: u32,
        left: i64,
    ) -> bool {
        if self.window == 0 || out.capacity() < 2 {
            return true;
        }
        if out.capacity() - out.len() < 2 {
            out.refuse();
            shared.event_overflows.fetch_add(1, Relaxed);
            return false;
        }
        push(out, shared, frame, ahead_event(note, note_id, 0, left))
    }

    /// Forgets every announced note without a word: the instrument was reset.
    pub(super) fn clear(&mut self) {
        self.coming.clear();
    }

    /// Calls off every announced note that `keep` does not keep, and sends
    /// the note-offs that are due as far as `out` has room.
    fn call_off_unless(
        &mut self,
        out: &mut EventList,
        shared: &Shared,
        mut keep: impl FnMut(&Coming) -> bool,
    ) {
        for coming in &mut self.coming {
            coming.called_off |= !keep(coming);
        }
        self.settle(out, shared);
    }

    /// Sends the note-offs of called-off notes, those that earlier blocks
    /// had no room for too.
    pub(super) fn settle(&mut self, out: &mut EventList, shared: &Shared) {
        self.coming.retain(|coming| {
            let Coming { note, note_id, .. } = *coming;
            let off = key_off(note.channel, note.key, note_id);
            !(coming.called_off && push(out, shared, 0, off))
        });
    }

    /// Playback stopped: nothing announced will start.
    pub(super) fn stop(&mut self, out: &mut EventList, shared: &Shared) {
        self.call_off_unless(out, shared, |_| false);
    }

    /// The play position jumped `from` one place `to` another. Only the
    /// notes announced across that very loop wrap still start when they
    /// were said to.
    pub(super) fn jump(&mut self, out: &mut EventList, shared: &Shared, from: i64, to: i64) {
        self.call_off_unless(out, shared, |coming| coming.wrap == Some((to, from)));
        // The wrap is behind those: they start straight on.
        for coming in &mut self.coming {
            coming.wrap = None;
        }
    }

    /// A new sequence plays: a note that is not in it as it was announced
    /// will not start, or not as announced.
    pub(super) fn follow(&mut self, out: &mut EventList, shared: &Shared, seq: &Sequence) {
        self.call_off_unless(out, shared, |coming| {
            seq.find(coming.note.start, coming.note.uid) == Some(&coming.note)
        });
    }

    /// The player moved on to `pos` in a new sequence without starting the
    /// notes before it: one of them that was due (its note-on found the
    /// output list full) will not start now.
    pub(super) fn skip_to(&mut self, out: &mut EventList, shared: &Shared, pos: i64) {
        self.call_off_unless(out, shared, |coming| {
            coming.wrap.is_some() || coming.note.start.0 >= pos
        });
    }

    /// At the start of a block: calls off what playback no longer leads
    /// to. That is a note behind a loop that was moved or switched off, a
    /// note past the end of a loop that was set since, and every note when
    /// nobody listens any more.
    pub(super) fn follow_loop(
        &mut self,
        out: &mut EventList,
        shared: &Shared,
        looping: Option<TransportLoop>,
    ) {
        let listened_to = self.window > 0;
        self.call_off_unless(out, shared, |coming| {
            listened_to
                && match (coming.wrap, looping) {
                    (None, None) => true,
                    (None, Some(looping)) => coming.note.start < looping.end,
                    (Some(wrap), Some(looping)) => wrap == (looping.start.0, looping.end.0),
                    (Some(_), None) => false,
                }
        });
    }

    /// The note id `note` was announced with, when it starts now.
    pub(super) fn id_of(&self, note: &SeqNote) -> Option<NoteId> {
        self.coming
            .iter()
            .find(|c| c.wrap.is_none() && c.is(note))
            .map(|c| c.note_id)
    }

    /// `note` started with the id it was announced with.
    pub(super) fn started(&mut self, note: &SeqNote) {
        self.coming.retain(|c| c.wrap.is_some() || !c.is(note));
    }

    /// Announces the notes of `seq` that start within the window after the
    /// block of `frames` frames at `pos`, each at the frame where it is a
    /// whole window away (the first frame, when it is nearer already). A
    /// note that finds the output list full is announced in a later block.
    pub(super) fn announce(
        &mut self,
        out: &mut EventList,
        shared: &Shared,
        seq: &Sequence,
        next_note_id: &mut NoteId,
        (pos, frames): (i64, u32),
        looping: Option<TransportLoop>,
    ) {
        if self.window == 0 || frames == 0 {
            return;
        }
        let window = i64::from(self.window);
        let end = pos + i64::from(frames);
        let (straight, wrapped) = reach(end, window, looping);
        let stretches = [Some((straight, None)), wrapped.map(|(r, w)| (r, Some(w)))];
        for (stretch, wrap) in stretches.into_iter().flatten() {
            let first = seq.first_at_or_after(stretch.start);
            for note in &seq.notes()[first..] {
                if note.start.0 >= stretch.end || self.coming.len() == MAX_COMING {
                    break;
                }
                if self.coming.iter().any(|c| c.is(note)) {
                    continue;
                }
                // From the start of the block to the note's start.
                let away = match wrap {
                    None => note.start.0 - pos,
                    Some((from, to)) => (to - pos) + (note.start.0 - from),
                };
                let frame = (away - window).clamp(0, i64::from(frames) - 1);
                let starts_in = (away - frame) as u32;
                let kind = ahead_event(note, *next_note_id, starts_in, note.end.0 - note.start.0);
                if !push(out, shared, frame as u32, kind) {
                    return;
                }
                self.coming.push(Coming {
                    note: *note,
                    note_id: *next_note_id,
                    wrap,
                    called_off: false,
                });
                *next_note_id = next_id(*next_note_id);
            }
        }
    }
}
