//! Announcing written notes before they start: [`EventKind::NoteAhead`].
//!
//! [`Ahead`] keeps the notes that were announced and have not started, with
//! the note id each will start with. Every one of them ends in a note on or,
//! when it will not start after all, a note off with that id.

use std::ops::Range;

use daw_core::event::{EventKind, EventList, NoteId};
use daw_core::node::TransportLoop;

use super::{Owed, Shared, next_id, push};
use crate::sequence::{SeqNote, Sequence};

/// Most notes announced and not yet started. Past this a note is announced
/// when there is room again (so with less notice), or starts unannounced.
pub(super) const MAX_COMING: usize = 64;

/// The loop a note was announced across, as its start and end: the note
/// starts after playback has wrapped from the one to the other.
type Wrap = (i64, i64);

#[derive(Copy, Clone, Debug)]
struct Coming {
    note: SeqNote,
    note_id: NoteId,
    wrap: Option<Wrap>,
}

/// Where a note-off for a note that will not start goes.
pub(super) struct Out<'a> {
    pub events: &'a mut EventList,
    pub owed: &'a mut Owed,
    pub shared: &'a Shared,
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

    /// Forgets every announced note without a word: the instrument was reset.
    pub(super) fn clear(&mut self) {
        self.coming.clear();
    }

    /// Calls off every announced note that `keep` does not keep.
    fn call_off_unless(&mut self, out: &mut Out, mut keep: impl FnMut(&mut Coming) -> bool) {
        let mut i = 0;
        while i < self.coming.len() {
            if keep(&mut self.coming[i]) {
                i += 1;
                continue;
            }
            let Coming { note, note_id, .. } = self.coming.swap_remove(i);
            out.owed
                .note_off(out.events, out.shared, 0, (note.channel, note.key), note_id);
        }
    }

    /// Playback stopped: nothing announced will start.
    pub(super) fn stop(&mut self, out: &mut Out) {
        self.call_off_unless(out, |_| false);
    }

    /// The play position jumped `from` one place `to` another. Only the
    /// notes announced across that very loop wrap still start when they
    /// were said to.
    pub(super) fn jump(&mut self, out: &mut Out, from: i64, to: i64) {
        self.call_off_unless(out, |coming| coming.wrap.take() == Some((to, from)));
    }

    /// A new sequence plays: a note that is not in it as it was announced
    /// will not start, or not as announced.
    pub(super) fn follow(&mut self, out: &mut Out, seq: &Sequence) {
        self.call_off_unless(out, |coming| {
            seq.find(coming.note.start, coming.note.uid) == Some(&coming.note)
        });
    }

    /// At the start of a block: calls off what playback no longer leads
    /// to. That is a note behind a loop that was moved or switched off, a
    /// note past the end of a loop that was set since, and every note when
    /// nobody listens any more.
    pub(super) fn settle(&mut self, out: &mut Out, looping: Option<TransportLoop>) {
        let listened_to = self.window > 0;
        self.call_off_unless(out, |coming| {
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
            .find(|c| c.wrap.is_none() && c.note.uid == note.uid && c.note.start == note.start)
            .map(|c| c.note_id)
    }

    /// `note` started with the id it was announced with.
    pub(super) fn started(&mut self, note: &SeqNote) {
        self.coming
            .retain(|c| c.wrap.is_some() || c.note.uid != note.uid || c.note.start != note.start);
    }

    /// Announces the notes of `seq` that start within the window after the
    /// block of `frames` frames at `pos`, each at the frame where it is a
    /// whole window away (the first frame, when it is nearer already). A
    /// note that finds the output list full is announced in a later block.
    pub(super) fn announce(
        &mut self,
        out: &mut Out,
        seq: &Sequence,
        next_note_id: &mut NoteId,
        (pos, frames): (i64, u32),
        looping: Option<TransportLoop>,
    ) {
        if self.window == 0 {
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
                let announced = |c: &Coming| c.note.uid == note.uid && c.note.start == note.start;
                if self.coming.iter().any(announced) {
                    continue;
                }
                // From the start of the block to the note's start.
                let away = match wrap {
                    None => note.start.0 - pos,
                    Some((from, to)) => (to - pos) + (note.start.0 - from),
                };
                let frame = (away - window).clamp(0, i64::from(frames) - 1);
                let kind = EventKind::NoteAhead {
                    channel: note.channel,
                    key: note.key,
                    velocity: note.velocity,
                    note_id: *next_note_id,
                    starts_in: (away - frame) as u32,
                    length: (note.end.0 - note.start.0).min(i64::from(u32::MAX)) as u32,
                    uid: note.uid,
                };
                if !push(out.events, out.shared, frame as u32, kind) {
                    return;
                }
                self.coming.push(Coming {
                    note: *note,
                    note_id: *next_note_id,
                    wrap,
                });
                *next_note_id = next_id(*next_note_id);
            }
        }
    }
}
