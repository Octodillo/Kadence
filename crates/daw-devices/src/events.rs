//! Event plumbing shared by the devices.

use daw_core::event::{EventKind, NoteId, ParamId, midi};
use daw_core::node::ProcessContext;

/// Note-related messages after normalizing contract events and raw MIDI.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) enum Note {
    On {
        key: u8,
        velocity: f32,
        id: NoteId,
    },
    /// `key: None` releases every key, or with an id of 0 or more, that note whatever its key.
    Off {
        key: Option<u8>,
        id: NoteId,
    },
    /// All Notes Off (CC 123): release every voice normally.
    AllOff,
    /// All Sound Off (CC 120): silence every voice within a few milliseconds,
    /// ignoring release times, and reset pitch bend.
    SoundOff,
    /// Pitch bend in `-1..=1`.
    Bend(f32),
}

/// A written note told of ahead of its start: what
/// [`EventKind::NoteAhead`] says, less the channel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Ahead {
    pub key: u8,
    pub velocity: f32,
    pub id: NoteId,
    /// Frames until its note on.
    pub starts_in: u32,
    /// Frames it lasts from there.
    pub length: u32,
    /// The lasting name of the note, which its lyric is filed under.
    pub uid: u64,
}

pub(crate) fn note(kind: &EventKind) -> Option<Note> {
    match *kind {
        EventKind::NoteOn {
            key,
            velocity,
            note_id,
            ..
        } if velocity > 0.0 => Some(Note::On {
            key: key.min(127),
            velocity: velocity.min(1.0),
            id: note_id,
        }),
        // Clamp like note-on above, so the off finds the voice it started.
        EventKind::NoteOn { key, note_id, .. } => Some(Note::Off {
            key: Some(key.min(127)),
            id: note_id,
        }),
        // A wildcard with no id is all notes off, which also ends one-shot voices, as CC 123 does.
        EventKind::NoteOff {
            key: None, note_id, ..
        } if note_id < 0 => Some(Note::AllOff),
        EventKind::NoteOff { key, note_id, .. } => Some(Note::Off {
            key: key.map(|k| k.min(127)),
            id: note_id,
        }),
        // Raw MIDI is read by the one codec: a note in it comes back as a
        // note event, and a malformed message as nothing.
        EventKind::Midi(raw) => match midi::decode_padded(raw)? {
            EventKind::Midi([status, d1, d2]) => match status & 0xF0 {
                0xB0 if d1 == 120 => Some(Note::SoundOff),
                0xB0 if d1 == 123 => Some(Note::AllOff),
                0xE0 => {
                    let v = ((i32::from(d2) << 7) | i32::from(d1)) - 8192;
                    Some(Note::Bend(v as f32 / 8192.0))
                }
                _ => None,
            },
            decoded => note(&decoded),
        },
        EventKind::ParamValue { .. } | EventKind::NoteAhead { .. } => None,
    }
}

/// Whether a note off for `key` and `id` releases the voice playing `voice_key` with `voice_id`.
///
/// Notes match by id when both sides have one, otherwise by key, so an id-less (raw MIDI) note
/// still ends on an off that has an id. A wildcard key matches every key, but with an id only the
/// voice with that id.
pub(crate) fn releases(key: Option<u8>, id: NoteId, voice_key: u8, voice_id: NoteId) -> bool {
    if id >= 0 && voice_id == id {
        return true;
    }
    match key {
        Some(key) => (id < 0 || voice_id < 0) && voice_key == key,
        None => id < 0,
    }
}

/// Whether a new note `id` on `key` plays on the voice that sounds `voice_key` with `voice_id`,
/// so that the voice continues smoothly, instead of on a voice of its own.
///
/// It does when the voice is on that key and nothing holds it any more (`released`), or when
/// the two notes could not be told apart at a note off anyway ([`releases`]): the same note
/// again, or a note without an id (raw MIDI), which is the key itself. A voice held by another
/// note is left alone: a live note and a clip note on one key each end at their own note off.
pub(crate) fn takes_over(
    key: u8,
    id: NoteId,
    voice_key: u8,
    voice_id: NoteId,
    released: bool,
) -> bool {
    voice_key == key && (released || releases(Some(key), id, voice_key, voice_id))
}

/// A device whose processing is split at incoming event frames, so every
/// event (parameter change or note) takes effect sample-accurately.
pub(crate) trait Segmented: crate::Device {
    fn param_event(&mut self, param: ParamId, value: f64) {
        self.set_param(param, value);
    }
    fn note_event(&mut self, _note: Note) {}
    /// A written note is told of before it starts. Only a device that
    /// asked for it ([`Node::look_ahead`](daw_core::node::Node::look_ahead))
    /// has a use for it.
    fn note_ahead(&mut self, _ahead: Ahead) {}
    /// Render frames `start..end` of the buffer.
    fn render(&mut self, ctx: &mut ProcessContext, start: usize, end: usize);
}

pub(crate) fn process_segmented<T: Segmented>(dev: &mut T, ctx: &mut ProcessContext) {
    let n = frames(ctx);
    let events = ctx.events_in;
    let mut pos = 0;
    for ev in events.iter() {
        let at = (ev.frame as usize).min(n);
        if at > pos {
            dev.render(ctx, pos, at);
            pos = at;
        }
        match ev.kind {
            EventKind::ParamValue { param, value } => dev.param_event(param, value),
            EventKind::NoteAhead {
                key,
                velocity,
                note_id,
                starts_in,
                length,
                uid,
                ..
            } => dev.note_ahead(Ahead {
                key: key.min(127),
                velocity: velocity.clamp(0.0, 1.0),
                id: note_id,
                starts_in,
                length,
                uid,
            }),
            ref kind => {
                if let Some(note) = note(kind) {
                    dev.note_event(note);
                }
            }
        }
    }
    if pos < n {
        dev.render(ctx, pos, n);
    }
}

/// Frames to process: `ctx.frames`, but never more than the buffers hold.
pub(crate) fn frames(ctx: &ProcessContext) -> usize {
    let mut n = ctx.frames as usize;
    for b in ctx.audio_in.iter() {
        n = n.min(b.len());
    }
    for b in ctx.audio_out.iter() {
        n = n.min(b.len());
    }
    n
}

/// Input sample for a channel; mono input feeds both sides, no input is silence.
#[inline]
pub(crate) fn input(ctx: &ProcessContext, channel: usize, frame: usize) -> f32 {
    match ctx.audio_in.get(channel).or_else(|| ctx.audio_in.first()) {
        Some(b) => b[frame],
        None => 0.0,
    }
}

/// Write a stereo frame to however many outputs the host gave us.
#[inline]
pub(crate) fn output(ctx: &mut ProcessContext, frame: usize, l: f32, r: f32) {
    match ctx.audio_out {
        [] => {}
        [mono] => mono[frame] = 0.5 * (l + r),
        [left, right, rest @ ..] => {
            left[frame] = l;
            right[frame] = r;
            for b in rest {
                b[frame] = 0.0;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn midi_normalization() {
        assert_eq!(
            note(&EventKind::Midi([0x91, 60, 127])),
            Some(Note::On {
                key: 60,
                velocity: 1.0,
                id: -1
            })
        );
        assert_eq!(
            note(&EventKind::Midi([0x90, 60, 0])),
            Some(Note::Off {
                key: Some(60),
                id: -1
            })
        );
        assert_eq!(
            note(&EventKind::Midi([0x80, 61, 10])),
            Some(Note::Off {
                key: Some(61),
                id: -1
            })
        );
        assert_eq!(note(&EventKind::Midi([0xB0, 123, 0])), Some(Note::AllOff));
        assert_eq!(note(&EventKind::Midi([0xB0, 120, 0])), Some(Note::SoundOff));
        assert_eq!(
            note(&EventKind::Midi([0xE0, 0, 0x40])),
            Some(Note::Bend(0.0))
        );
        assert_eq!(note(&EventKind::Midi([0xE0, 0, 0])), Some(Note::Bend(-1.0)));
        let off = EventKind::NoteOn {
            channel: 0,
            key: 5,
            velocity: 0.0,
            note_id: 3,
        };
        assert_eq!(
            note(&off),
            Some(Note::Off {
                key: Some(5),
                id: 3
            })
        );
    }

    #[test]
    fn wildcard_note_off_without_id_is_all_notes_off() {
        let off = |note_id| EventKind::NoteOff {
            channel: 0,
            key: None,
            velocity: 0.0,
            note_id,
        };
        assert_eq!(note(&off(-1)), Some(Note::AllOff));
        assert_eq!(note(&off(4)), Some(Note::Off { key: None, id: 4 }));
    }

    #[test]
    fn wildcard_note_offs_release_by_id_or_everything() {
        // Every key.
        assert!(releases(None, -1, 60, -1));
        assert!(releases(None, -1, 61, 4));
        // Note 4 whatever its key, and nothing else.
        assert!(releases(None, 4, 61, 4));
        assert!(!releases(None, 4, 61, 5));
        assert!(!releases(None, 4, 61, -1));
        // Specific keys keep matching as before.
        assert!(releases(Some(60), -1, 60, 3));
        assert!(releases(Some(60), 3, 60, -1));
        assert!(!releases(Some(60), 3, 60, 2));
        assert!(!releases(Some(60), -1, 61, -1));
    }

    #[test]
    fn out_of_range_keys_clamp_for_on_and_off() {
        let on = EventKind::NoteOn {
            channel: 0,
            key: 130,
            velocity: 1.0,
            note_id: -1,
        };
        let off = EventKind::NoteOff {
            channel: 0,
            key: Some(130),
            velocity: 0.0,
            note_id: -1,
        };
        assert!(matches!(note(&on), Some(Note::On { key: 127, .. })));
        assert_eq!(
            note(&off),
            Some(Note::Off {
                key: Some(127),
                id: -1
            })
        );
    }

    #[test]
    fn malformed_midi_note_data_is_dropped() {
        assert_eq!(note(&EventKind::Midi([0x90, 60, 0x80])), None);
        assert_eq!(note(&EventKind::Midi([0x90, 0xBC, 100])), None);
        assert_eq!(note(&EventKind::Midi([0x80, 60, 0xFF])), None);
        // The same rule for every message, not only notes.
        assert_eq!(note(&EventKind::Midi([0xE0, 0, 0xC0])), None);
        assert_eq!(note(&EventKind::Midi([0xB0, 123, 0x80])), None);
        assert_eq!(note(&EventKind::Midi([0x40, 123, 0])), None);
    }
}
