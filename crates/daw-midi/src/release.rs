//! [`ReleaseNotes`]: a real-time [`Node`] that ends every note of the
//! instrument it feeds, once.
//!
//! When an instrument track's notes move to another device, the device
//! that had them never hears the end of what it holds. The graph that
//! moves them gives it this node in place of the player. A graph may be
//! replaced before it ever ran, so [`ReleaseHandle::is_done`] says whether
//! the node got to it: until then the next graph needs one too.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use daw_core::event::{Event, EventKind, EventList};
use daw_core::node::{Node, PortLayout, ProcessContext};

const CHANNELS: u8 = 16;

/// Sends a wildcard note-off and a sustain-pedal lift on every channel,
/// at the start of its first block. A channel whose two events the output
/// list has no room for is done in the next block.
#[derive(Debug)]
pub struct ReleaseNotes {
    /// The first channel still to release; `CHANNELS` when done.
    next: u8,
    done: Arc<AtomicBool>,
}

/// The main thread's end of a [`ReleaseNotes`].
#[derive(Debug)]
pub struct ReleaseHandle {
    done: Arc<AtomicBool>,
}

impl ReleaseHandle {
    /// Whether the node has sent everything.
    pub fn is_done(&self) -> bool {
        self.done.load(Relaxed)
    }
}

/// A [`ReleaseNotes`] node and its handle.
pub fn release_notes() -> (ReleaseNotes, ReleaseHandle) {
    let done = Arc::new(AtomicBool::new(false));
    let node = ReleaseNotes {
        next: 0,
        done: done.clone(),
    };
    (node, ReleaseHandle { done })
}

impl ReleaseNotes {
    /// Releases `channel`, or nothing of it when `out` lacks the room.
    fn release(out: &mut EventList, channel: u8) -> bool {
        if out.capacity() - out.len() < 2 {
            return false;
        }
        let kinds = [
            EventKind::NoteOff {
                channel,
                key: None,
                velocity: 0.0,
                note_id: -1,
            },
            EventKind::Midi([0xB0 | channel, 64, 0]),
        ];
        kinds
            .into_iter()
            .all(|kind| out.push(Event { frame: 0, kind }).is_ok())
    }
}

impl Node for ReleaseNotes {
    fn ports(&self) -> PortLayout {
        PortLayout {
            audio_in: 0,
            audio_out: 0,
            event_in: false,
            event_out: true,
        }
    }

    fn prepare(&mut self, _sample_rate: f64, _max_frames: u32) {}

    fn process(&mut self, ctx: &mut ProcessContext) {
        if self.next == CHANNELS {
            return;
        }
        while self.next < CHANNELS && Self::release(ctx.events_out, self.next) {
            self.next += 1;
        }
        if self.next == CHANNELS {
            self.done.store(true, Relaxed);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use daw_core::node::TransportState;

    fn run(node: &mut ReleaseNotes, out: &mut EventList) {
        out.clear();
        let mut audio_out: [&mut [f32]; 0] = [];
        node.process(&mut ProcessContext {
            frames: 64,
            transport: &TransportState::default(),
            audio_in: &[],
            audio_out: &mut audio_out,
            events_in: &EventList::with_capacity(0),
            events_out: out,
        });
    }

    #[test]
    fn releases_every_channel_once() {
        let (mut node, handle) = release_notes();
        let mut out = EventList::with_capacity(64);
        assert!(!handle.is_done());
        run(&mut node, &mut out);
        assert!(handle.is_done());
        let offs = out.iter().filter_map(|e| match e.kind {
            EventKind::NoteOff {
                channel,
                key: None,
                note_id: -1,
                ..
            } => Some(channel),
            _ => None,
        });
        assert_eq!(offs.collect::<Vec<_>>(), (0..16).collect::<Vec<_>>());
        let pedals = out.iter().filter_map(|e| match e.kind {
            EventKind::Midi([status, 64, 0]) => Some(status & 0x0F),
            _ => None,
        });
        assert_eq!(pedals.collect::<Vec<_>>(), (0..16).collect::<Vec<_>>());
        run(&mut node, &mut out);
        assert!(out.is_empty());
    }

    #[test]
    fn a_full_list_delays_the_rest_to_later_blocks() {
        let (mut node, handle) = release_notes();
        let mut out = EventList::with_capacity(5);
        let mut events = 0;
        for _ in 0..8 {
            assert!(!handle.is_done());
            run(&mut node, &mut out);
            // Never half a channel.
            assert_eq!(out.len(), 4);
            events += out.len();
        }
        assert_eq!(events, 32);
        assert!(handle.is_done());
        run(&mut node, &mut out);
        assert!(out.is_empty());
        assert_eq!(out.take_overflow(), 0);
    }
}
