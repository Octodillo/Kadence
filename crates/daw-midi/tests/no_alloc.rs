//! `MidiPlayer::process` must not allocate or free, including when it picks
//! up a new sequence, chases notes, retriggers, passes live notes on,
//! captures input and announces notes ahead. Neither must
//! `ReleaseNotes::process`.

mod support;

use daw_core::event::{Event, EventKind};
use daw_midi::sequence::Sequence;
use daw_test_support::no_alloc::allocations_in;
use support::{Rig, note};

daw_test_support::install_checker!();

#[test]
fn process_never_allocates() {
    let seq = |shift: i64| {
        Sequence::new(
            (0..400)
                .map(|i| {
                    note(
                        i * 37 + shift,
                        i * 37 + shift + 500,
                        40 + (i % 40) as u8,
                        i as u64,
                    )
                })
                .collect(),
        )
    };
    // A roomy output list, and one that overflows and owes note-offs.
    for (capacity, overflows) in [(1024, false), (8, true)] {
        let (violations, overflowed) = violations_playing(capacity, &seq);
        assert_eq!(violations, 0, "with room for {capacity} events");
        assert_eq!(overflowed > 0, overflows, "with room for {capacity} events");
    }
}

/// Allocations seen, and events that did not fit, while playing into an
/// output list with room for `capacity` events.
fn violations_playing(capacity: usize, seq: &impl Fn(i64) -> Sequence) -> (u32, u64) {
    let mut rig = Rig::new();
    rig.limit_output(capacity);
    // Notes are announced ahead, and called off by the edits and jumps.
    rig.listen(1500);
    rig.handle.set_sequence(seq(0)).unwrap();
    rig.handle.set_armed(true);
    let live = |frame, kind| Event { frame, kind };
    let on = |key| EventKind::NoteOn {
        channel: 0,
        key,
        velocity: 1.0,
        note_id: -1,
    };
    // A key that is struck again while down, and one that goes up.
    let input = [
        live(1, on(60)),
        live(2, on(61)),
        live(
            3,
            EventKind::NoteOff {
                channel: 0,
                key: Some(61),
                velocity: 0.0,
                note_id: -1,
            },
        ),
    ];
    let mut total = 0;
    let mut pos = 0;
    for round in 0..200 {
        if round % 10 == 0 {
            // Built here, outside the checked region, like the UI thread would.
            let _ = rig.handle.set_sequence(seq(round));
            rig.handle.collect_garbage();
            rig.handle.drain_captured().for_each(drop);
        }
        if round % 3 == 0 {
            let key = (round % 2 == 0).then_some(daw_midi::player::Preview {
                key: 50 + (round % 20) as u8,
                channel: 0,
                velocity: 0.5,
            });
            rig.handle.preview(key);
        }
        // Jump every so often to exercise chase.
        if round % 7 == 0 {
            pos = (round * 1234) % 15_000;
        }
        // The live notes are ended for the track's input moving.
        if round % 11 == 0 {
            rig.handle.end_live();
        }
        let playing = round % 23 != 0;
        total += allocations_in(|| rig.block_into(pos, 128, playing, &input));
        pos += 128;
    }
    (total, rig.handle.take_event_overflows())
}

#[test]
fn releasing_notes_never_allocates() {
    use daw_core::event::EventList;
    use daw_core::node::{Node, ProcessContext, TransportState};

    let (mut node, handle) = daw_midi::release::release_notes();
    let events_in = EventList::with_capacity(0);
    // Too small for every channel at once, so some blocks find it full.
    let mut events_out = EventList::with_capacity(6);
    let transport = TransportState::default();
    let mut allocations = 0;
    for _ in 0..8 {
        events_out.clear();
        let mut audio_out: [&mut [f32]; 0] = [];
        let mut ctx = ProcessContext {
            frames: 64,
            transport: &transport,
            audio_in: &[],
            audio_out: &mut audio_out,
            events_in: &events_in,
            events_out: &mut events_out,
        };
        allocations += allocations_in(|| node.process(&mut ctx));
    }
    assert!(handle.is_done());
    assert_eq!(allocations, 0);
}
