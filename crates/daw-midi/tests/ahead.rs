//! Notes announced ahead of their start, for an instrument that asks:
//! `EventKind::NoteAhead`.

mod support;

use daw_core::event::{EventKind, NoteId};
use daw_midi::sequence::{SeqNote, Sequence};
use proptest::prelude::*;
use support::{Rig, note};

const WINDOW: u32 = 4800;

/// What became of announced notes: `(time, id, what)`.
#[derive(Copy, Clone, Debug, PartialEq)]
enum What {
    /// Announced, this many frames before its start.
    Ahead(u32),
    On,
    Off,
}

fn told(events: &[(i64, EventKind)]) -> Vec<(i64, NoteId, What)> {
    events
        .iter()
        .filter_map(|&(t, kind)| match kind {
            EventKind::NoteAhead {
                note_id, starts_in, ..
            } => Some((t, note_id, What::Ahead(starts_in))),
            EventKind::NoteOn { note_id, .. } => Some((t, note_id, What::On)),
            EventKind::NoteOff { note_id, .. } => Some((t, note_id, What::Off)),
            _ => None,
        })
        .collect()
}

fn listening(notes: Vec<SeqNote>) -> Rig {
    let mut rig = Rig::with(notes);
    rig.listen(WINDOW);
    rig
}

#[test]
fn nothing_is_announced_to_an_instrument_that_did_not_ask() {
    let mut rig = Rig::with(vec![note(10_000, 12_000, 60, 1)]);
    let events = rig.play(0, 13_000, &[256]);
    assert_eq!(
        told(&events),
        [(10_000, 0, What::On), (12_000, 0, What::Off)]
    );
}

#[test]
fn a_note_is_announced_a_window_ahead_with_all_there_is_to_know_and_starts_with_that_id() {
    for sizes in [&[64][..], &[1000], &[4096], &[7, 301]] {
        let mut rig = listening(vec![note(10_000, 12_500, 60, 77)]);
        let events = rig.play(0, 13_000, sizes);
        assert_eq!(
            events[0],
            (
                10_000 - i64::from(WINDOW),
                EventKind::NoteAhead {
                    channel: 0,
                    key: 60,
                    velocity: 0.8,
                    note_id: 0,
                    starts_in: WINDOW,
                    length: 2500,
                    uid: 77,
                }
            ),
            "in blocks of {sizes:?}"
        );
        assert_eq!(
            told(&events[1..]),
            [(10_000, 0, What::On), (12_500, 0, What::Off)],
            "in blocks of {sizes:?}"
        );
    }
}

#[test]
fn a_note_nearer_than_the_window_when_playback_starts_gets_the_notice_there_is() {
    // One 2000 frames after the start, one inside the first block.
    let mut rig = listening(vec![note(8010, 9000, 62, 2), note(10_000, 12_000, 60, 1)]);
    let events = rig.play(8000, 13_000, &[64]);
    assert_eq!(
        told(&events),
        [
            (8000, 1, What::Ahead(2000)),
            (8010, 0, What::Ahead(0)),
            (8010, 0, What::On),
            (9000, 0, What::Off),
            (10_000, 1, What::On),
            (12_000, 1, What::Off),
        ]
    );
}

#[test]
fn a_stop_or_a_jump_calls_off_what_was_announced() {
    for playing in [false, true] {
        let mut rig = listening(vec![note(10_000, 12_000, 60, 1)]);
        let mut events = rig.play(0, 6000, &[500]);
        // Stopped at 6000, or moved far past the note.
        events.extend(rig.block(if playing { 50_000 } else { 6000 }, 500, playing, &[]));
        let at = if playing { 50_000 } else { 6000 };
        assert_eq!(
            told(&events),
            [(5200, 0, What::Ahead(WINDOW)), (at, 0, What::Off)],
            "playing on: {playing}"
        );
    }
}

#[test]
fn an_edit_calls_off_a_note_that_changed_and_announces_it_anew() {
    let mut rig = listening(vec![
        note(10_000, 12_000, 60, 1),
        note(10_500, 12_000, 64, 2),
    ]);
    let mut events = rig.play(0, 6000, &[500]);
    // Note 1 moves to another key, note 2 stays as it is.
    let edited = vec![note(10_000, 12_000, 67, 1), note(10_500, 12_000, 64, 2)];
    rig.handle.set_sequence(Sequence::new(edited)).unwrap();
    events.extend(rig.play(6000, 13_000, &[500]));
    assert_eq!(
        told(&events),
        [
            (5200, 0, What::Ahead(WINDOW)),
            (5700, 1, What::Ahead(WINDOW)),
            (6000, 0, What::Off),
            (6000, 2, What::Ahead(4000)),
            (10_000, 2, What::On),
            (10_500, 1, What::On),
            (12_000, 2, What::Off),
            (12_000, 1, What::Off),
        ]
    );
    let key_of = |id| {
        events.iter().find_map(|&(_, kind)| match kind {
            EventKind::NoteOn { key, note_id, .. } if note_id == id => Some(key),
            _ => None,
        })
    };
    assert_eq!((key_of(2), key_of(1)), (Some(67), Some(64)));
}

#[test]
fn a_note_behind_the_loops_wrap_is_announced_across_it() {
    // In a loop of one second: a note right behind the wrap, one in the
    // middle and one past the loop's end, which never plays.
    let notes = vec![
        note(100, 1000, 60, 1),
        note(30_000, 31_000, 62, 2),
        note(48_500, 49_000, 64, 3),
    ];
    for size in [64, 500, 4096] {
        let mut rig = listening(notes.clone());
        rig.looping = Some((0, 48_000));
        let events = rig.play_loop(20_000, 2 * 48_000 / size as usize, size);
        let wrap_notice = 48_000 + 100 - i64::from(WINDOW);
        assert_eq!(
            told(&events)[..8],
            [
                (30_000 - i64::from(WINDOW), 0, What::Ahead(WINDOW)),
                (30_000, 0, What::On),
                (31_000, 0, What::Off),
                (wrap_notice, 1, What::Ahead(WINDOW)),
                (100, 1, What::On),
                (1000, 1, What::Off),
                (30_000 - i64::from(WINDOW), 2, What::Ahead(WINDOW)),
                (30_000, 2, What::On),
            ],
            "in blocks of {size}"
        );
    }
}

#[test]
fn in_a_loop_shorter_than_the_window_a_note_is_announced_once_each_time_round() {
    let mut rig = listening(vec![note(500, 900, 60, 1)]);
    rig.looping = Some((0, 2000));
    let events = rig.play_loop(0, 12, 500);
    assert_eq!(
        told(&events),
        [
            (0, 0, What::Ahead(500)),
            (500, 0, What::On),
            // As soon as it has started, for the next time round.
            (500, 1, What::Ahead(2000)),
            (900, 0, What::Off),
            (500, 1, What::On),
            (500, 2, What::Ahead(2000)),
            (900, 1, What::Off),
            (500, 2, What::On),
            (500, 3, What::Ahead(2000)),
            (900, 2, What::Off),
        ]
    );
}

#[test]
fn a_loop_switched_off_or_moved_before_the_wrap_calls_off_the_note_behind_it() {
    for moved in [None, Some((1000, 48_000))] {
        let mut rig = listening(vec![note(100, 1000, 60, 1)]);
        rig.looping = Some((0, 48_000));
        let mut events = rig.play_loop(40_000, 9, 500);
        rig.looping = moved;
        events.extend(rig.block(44_500, 500, true, &[]));
        assert_eq!(
            told(&events),
            [(43_300, 0, What::Ahead(WINDOW)), (44_500, 0, What::Off)],
            "loop now: {moved:?}"
        );
    }
}

#[test]
fn a_loop_set_before_an_announced_note_calls_it_off() {
    let mut rig = listening(vec![note(10_000, 12_000, 60, 1)]);
    let mut events = rig.play(0, 6000, &[500]);
    rig.looping = Some((0, 9000));
    events.extend(rig.play_loop(6000, 8, 500));
    assert_eq!(
        told(&events),
        [(5200, 0, What::Ahead(WINDOW)), (6000, 0, What::Off)]
    );
}

#[test]
fn an_instrument_that_stops_listening_gets_what_was_announced_called_off() {
    let mut rig = listening(vec![note(10_000, 12_000, 60, 1)]);
    let mut events = rig.play(0, 6000, &[500]);
    rig.listen(0);
    events.extend(rig.play(6000, 13_000, &[500]));
    assert_eq!(
        told(&events),
        [
            (5200, 0, What::Ahead(WINDOW)),
            (6000, 0, What::Off),
            (10_000, 1, What::On),
            (12_000, 1, What::Off),
        ]
    );
}

#[test]
fn a_full_output_list_delays_an_announcement_and_never_loses_its_note() {
    let notes: Vec<_> = (0..40)
        .map(|i| note(6000 + i * 10, 9000, 40 + i as u8, i as u64))
        .collect();
    let mut rig = listening(notes);
    rig.limit_output(3);
    let events = rig.play(0, 14_000, &[100]);
    let told = told(&events);
    for id in 0..40 {
        let of_note: Vec<_> = told.iter().filter(|(_, i, _)| *i == id).collect();
        assert!(
            matches!(
                of_note[..],
                [(_, _, What::Ahead(_)), (_, _, What::On), (_, _, What::Off)]
            ),
            "note {id}: {of_note:?}"
        );
    }
    assert!(rig.handle.take_event_overflows() > 0);
}

#[test]
fn a_note_brought_back_by_an_edit_does_not_start_as_its_next_time_round() {
    // In a short loop a second note cuts the first one off on its key.
    let (first, second) = (note(500, 1500, 60, 1), note(800, 900, 60, 2));
    let mut rig = listening(vec![first, second]);
    rig.looping = Some((0, 2000));
    let mut events = rig.play_loop(0, 10, 100);
    // Both are announced for the next time round by now. The second note
    // is deleted, so the first sounds again from here on.
    rig.handle.set_sequence(Sequence::new(vec![first])).unwrap();
    events.extend(rig.play_loop(1000, 16, 100));
    assert_eq!(
        told(&events)[..13],
        [
            (0, 0, What::Ahead(500)),
            (0, 1, What::Ahead(800)),
            (500, 0, What::On),
            (500, 2, What::Ahead(2000)),
            (800, 0, What::Off),
            (800, 1, What::On),
            (800, 3, What::Ahead(2000)),
            (900, 1, What::Off),
            // The edit: the second note is called off, the first is back
            // under a new id, and keeps its announcement.
            (1000, 3, What::Off),
            (1000, 4, What::Ahead(0)),
            (1000, 4, What::On),
            (1500, 4, What::Off),
            (500, 2, What::On),
        ]
    );
}

#[test]
fn notes_called_off_into_a_full_list_each_get_their_own_note_off_and_end_nothing_else() {
    // A long note sounds on a key, and two more on that key are announced.
    let long = note(0, 20_000, 60, 1);
    let mut rig = listening(vec![long, note(4000, 4100, 60, 2), note(4200, 4300, 60, 3)]);
    let mut events = rig.play(0, 1000, &[500]);
    // Both are deleted while the list has no room at all.
    rig.limit_output(0);
    rig.handle.set_sequence(Sequence::new(vec![long])).unwrap();
    events.extend(rig.block(1000, 500, true, &[]));
    rig.limit_output(1);
    events.extend(rig.play(1500, 3000, &[500]));
    assert_eq!(
        told(&events),
        [
            (0, 0, What::Ahead(0)),
            (0, 0, What::On),
            (0, 1, What::Ahead(4000)),
            (0, 2, What::Ahead(4200)),
            // One note-off fits in a block. Neither is a note-off without
            // an id, which would end the long note.
            (1500, 1, What::Off),
            (2000, 2, What::Off),
        ]
    );
}

#[test]
fn a_note_changed_while_the_list_is_full_is_announced_anew_before_its_call_off_went_out() {
    let mut rig = listening(vec![note(4000, 4100, 60, 1)]);
    let mut events = rig.play(0, 1000, &[500]);
    // The note moves to another key, and nothing fits in this block.
    rig.limit_output(0);
    let moved = vec![note(4000, 4100, 67, 1)];
    rig.handle.set_sequence(Sequence::new(moved)).unwrap();
    events.extend(rig.block(1000, 500, true, &[]));
    rig.limit_output(8);
    events.extend(rig.play(1500, 5000, &[500]));
    assert_eq!(
        told(&events),
        [
            (0, 0, What::Ahead(4000)),
            (1500, 0, What::Off),
            (1500, 1, What::Ahead(2500)),
            (4000, 1, What::On),
            (4100, 1, What::Off),
        ]
    );
}

#[test]
fn a_note_whose_start_found_the_list_full_and_an_edit_then_skipped_is_called_off() {
    // Two notes at once, into a list with room for one event: the second
    // waits for the next block. Before it, an edit adds a note far away
    // and, with chase off, playback goes on from where it is.
    let (one, two) = (note(1000, 1050, 60, 1), note(1000, 1050, 62, 2));
    let mut rig = Rig::with(vec![one, two]);
    rig.listen(500);
    rig.handle.set_chase(false);
    rig.limit_output(1);
    let mut events = rig.play(0, 1100, &[100]);
    let far = note(40_000, 41_000, 64, 3);
    rig.handle
        .set_sequence(Sequence::new(vec![one, two, far]))
        .unwrap();
    events.extend(rig.play(1100, 2000, &[100]));
    assert_eq!(
        told(&events),
        [
            (500, 0, What::Ahead(500)),
            (600, 1, What::Ahead(400)),
            (1000, 0, What::On),
            // The first note's end, which was owed, and then the call-off.
            (1100, 0, What::Off),
            (1200, 1, What::Off),
        ]
    );
}

#[test]
fn more_notes_than_can_be_kept_announced_still_all_start() {
    // A hundred notes inside one window.
    let notes: Vec<_> = (0..100)
        .map(|i| note(6000 + i * 10, 9000, 20 + i as u8, i as u64))
        .collect();
    let mut rig = listening(notes);
    let events = rig.play(0, 10_000, &[100]);
    let told = told(&events);
    let count = |what: fn(&What) -> bool| told.iter().filter(|(_, _, w)| what(w)).count();
    assert_eq!(count(|w| *w == What::On), 100);
    assert_eq!(count(|w| *w == What::Off), 100);
    // Those that had to wait for room were announced with less notice.
    assert_eq!(count(|w| matches!(w, What::Ahead(_))), 100);
    assert!(told.contains(&(6000 - i64::from(WINDOW), 0, What::Ahead(WINDOW))));
    assert!(count(|w| matches!(w, What::Ahead(n) if *n < WINDOW)) > 0);
}

#[test]
fn a_reset_forgets_what_was_announced() {
    use daw_core::node::Node;
    let mut rig = listening(vec![note(10_000, 12_000, 60, 1)]);
    let mut events = rig.play(0, 6000, &[500]);
    // The instrument is reset with the player: neither holds the note.
    rig.player.reset();
    events.extend(rig.play(6000, 13_000, &[500]));
    assert_eq!(
        told(&events),
        [
            (5200, 0, What::Ahead(WINDOW)),
            (6000, 1, What::Ahead(4000)),
            (10_000, 1, What::On),
            (12_000, 1, What::Off),
        ]
    );
}

#[test]
fn a_loop_that_does_not_start_at_zero_announces_from_its_own_start() {
    let mut rig = listening(vec![note(100, 200, 59, 9), note(10_300, 11_000, 60, 1)]);
    rig.looping = Some((10_000, 20_000));
    let events = rig.play_loop(12_000, 40, 500);
    assert_eq!(
        told(&events)[..4],
        [
            (20_000 + 300 - i64::from(WINDOW), 0, What::Ahead(WINDOW)),
            (10_300, 0, What::On),
            (11_000, 0, What::Off),
            (20_000 + 300 - i64::from(WINDOW), 1, What::Ahead(WINDOW)),
        ]
    );
}

#[test]
fn a_full_list_in_a_short_loop_never_makes_an_announced_note_start_early() {
    // Six notes at once, in a short loop, into a list with room for two
    // events: they start late, and are announced late.
    let notes: Vec<_> = (0..6)
        .map(|i| note(500, 900, 60 + i, u64::from(i)))
        .collect();
    let mut rig = listening(notes);
    rig.looping = Some((0, 2000));
    rig.limit_output(2);
    // Frames played when each open announcement was made, and its notice.
    let mut open: Vec<(NoteId, i64, u32)> = Vec::new();
    let (mut pos, mut played, mut started) = (0, 0i64, 0);
    for _ in 0..80 {
        for (t, kind) in rig.block(pos, 250, true, &[]) {
            let now = played + (t - pos);
            match kind {
                EventKind::NoteAhead {
                    note_id, starts_in, ..
                } => open.push((note_id, now, starts_in)),
                EventKind::NoteOn { note_id, .. } => {
                    if let Some(at) = open.iter().position(|&(id, ..)| id == note_id) {
                        let (_, since, starts_in) = open.swap_remove(at);
                        assert!(
                            now - since >= i64::from(starts_in),
                            "note {note_id} is early"
                        );
                        started += 1;
                    }
                }
                _ => {}
            }
        }
        played += 250;
        pos = (pos + 250) % 2000;
    }
    assert!(started > 20, "{started} announced notes started");
    assert!(rig.handle.take_event_overflows() > 0);
}

fn notes() -> impl Strategy<Value = Vec<SeqNote>> {
    prop::collection::vec((0i64..9000, 1i64..1500, 56u8..68), 0..60).prop_map(|v| {
        v.into_iter()
            .enumerate()
            .map(|(i, (s, len, key))| note(s, s + len, key, i as u64))
            .collect()
    })
}

/// A block: its length, and what happens before it (most often nothing).
fn blocks() -> impl Strategy<Value = Vec<(u32, u8)>> {
    prop::collection::vec((1u32..700, 0u8..60), 1..120)
}

const LOOPS: [Option<(i64, i64)>; 4] = [
    None,
    Some((2000, 7000)),
    Some((1000, 1500)),
    Some((0, 4000)),
];

proptest! {
    /// Whatever happens, every note that starts was announced, and every
    /// announced note gets its note-on, on its key and when it was said
    /// to, or a note-off with its id, and never both.
    /// With too small an output list a note may be late, but not early.
    #[test]
    fn every_announced_note_starts_when_it_was_said_to_or_is_called_off(
        sequences in prop::collection::vec(notes(), 1..4),
        blocks in blocks(),
        window in 1u32..3000,
        room in prop_oneof![Just(1024usize), 1usize..6],
    ) {
        let mut rig = Rig::with(sequences[0].clone());
        rig.limit_output(room);
        rig.listen(window);
        let roomy = room == 1024;
        let listens = std::cell::Cell::new(true);
        let (mut pos, mut played, mut edits) = (0i64, 0i64, 0);
        // Announced and open: id, key, frames played by its announced start.
        let mut open: Vec<(NoteId, u8, i64)> = Vec::new();
        // Every id announced so far, and those called off.
        let (mut announced, mut called_off) = (Vec::new(), Vec::new());
        let mut run = |rig: &mut Rig, pos: i64, size: i64, playing: bool, played: i64| {
            let events = rig.block(pos, size as u32, playing, &[]);
            for (at, &(t, kind)) in events.iter().enumerate() {
                let now = played + (t - pos);
                match kind {
                    EventKind::NoteAhead { note_id, key, starts_in, .. } => {
                        prop_assert!((0..=window).contains(&starts_in));
                        prop_assert!(listens.get(), "{} announced to nobody", note_id);
                        if starts_in == 0 {
                            // Its note on is the very next event.
                            let next = events.get(at + 1).copied();
                            let on = matches!(
                                next,
                                Some((when, EventKind::NoteOn { note_id: id, .. }))
                                    if when == t && id == note_id
                            );
                            prop_assert!(on, "after {} at its start: {:?}", note_id, next);
                        }
                        prop_assert!(!announced.contains(&note_id), "id {} twice", note_id);
                        announced.push(note_id);
                        open.push((note_id, key, now + i64::from(starts_in)));
                    }
                    EventKind::NoteOn { note_id, key, .. } => {
                        prop_assert!(!called_off.contains(&note_id), "{} was called off", note_id);
                        if let Some(at) = open.iter().position(|&(id, ..)| id == note_id) {
                            let (_, announced_key, due) = open.swap_remove(at);
                            prop_assert_eq!(key, announced_key);
                            prop_assert!(now >= due, "note {} is early", note_id);
                            prop_assert!(now == due || !roomy, "note {} is late", note_id);
                        } else {
                            // A list of one event cannot hold both.
                            let told = !listens.get() || room < 2;
                            prop_assert!(told, "note {} was not announced", note_id);
                        }
                    }
                    EventKind::NoteOff { note_id, .. } => {
                        if let Some(at) = open.iter().position(|&(id, ..)| id == note_id) {
                            open.swap_remove(at);
                            called_off.push(note_id);
                        }
                    }
                    _ => {}
                }
            }
            if roomy {
                for &(id, _, due) in &open {
                    prop_assert!(due >= played + size, "note {} never started", id);
                }
            }
            Ok(())
        };
        for (size, what) in blocks {
            let mut playing = true;
            match what {
                0 => pos = (pos * 7 + 13) % 9000,
                1 => playing = false,
                2 | 3 => {
                    edits += 1;
                    let seq = sequences[edits % sequences.len()].clone();
                    rig.handle.set_sequence(Sequence::new(seq)).unwrap();
                }
                4..8 => rig.looping = LOOPS[usize::from(what) - 4],
                8 => {
                    rig.listen(0);
                    listens.set(false);
                }
                9 => {
                    rig.listen(window);
                    listens.set(true);
                }
                10 => rig.handle.set_chase(false),
                11 => rig.handle.set_chase(true),
                _ => {}
            }
            let size = match rig.looping {
                Some((_, end)) if pos < end => i64::from(size).min(end - pos),
                _ => i64::from(size),
            };
            run(&mut rig, pos, size, playing, played)?;
            played += size;
            if playing {
                pos += size;
                if let Some((start, end)) = rig.looping && pos == end {
                    pos = start;
                }
            }
        }
        // Stopped: what is owed goes out in the next blocks.
        for _ in 0..80 {
            run(&mut rig, pos, 64, false, played)?;
            played += 64;
        }
        prop_assert!(open.is_empty(), "left open after the stop: {:?}", open);
    }
}

/// The announcements among `events`: `(time, id, starts_in, length, uid)`.
fn announced(events: &[(i64, EventKind)]) -> Vec<(i64, NoteId, u32, u32, u64)> {
    let ahead = events.iter().filter_map(|&(t, kind)| match kind {
        EventKind::NoteAhead {
            note_id,
            starts_in,
            length,
            uid,
            ..
        } => Some((t, note_id, starts_in, length, uid)),
        _ => None,
    });
    ahead.collect()
}

#[test]
fn a_note_under_the_play_position_is_announced_as_it_starts_with_what_is_left_of_it() {
    // Playback starts on the first note's start and inside the second.
    let notes = vec![note(5000, 9000, 60, 7), note(1000, 8000, 64, 8)];
    let mut rig = listening(notes.clone());
    let events = rig.play(5000, 6000, &[256]);
    assert_eq!(
        announced(&events),
        [(5000, 0, 0, 3000, 8), (5000, 1, 0, 4000, 7)]
    );
    let ons: Vec<_> = told(&events)
        .into_iter()
        .filter(|t| t.2 == What::On)
        .collect();
    assert_eq!(ons, [(5000, 0, What::On), (5000, 1, What::On)]);
    // Each announcement is the event before its note on.
    let order: Vec<_> = told(&events)
        .into_iter()
        .map(|(_, id, what)| (id, what))
        .collect();
    assert_eq!(
        order,
        [
            (0, What::Ahead(0)),
            (0, What::On),
            (1, What::Ahead(0)),
            (1, What::On)
        ]
    );

    // Nobody listens: nothing is announced.
    let mut rig = Rig::with(notes);
    assert_eq!(announced(&rig.play(5000, 6000, &[256])), []);
}

#[test]
fn a_note_announced_as_it_starts_waits_for_room_for_both_events() {
    // Two notes start where playback does; the list holds three events.
    let mut rig = listening(vec![note(1000, 3000, 60, 7), note(1000, 3000, 64, 8)]);
    rig.limit_output(3);
    let mut events = rig.play(1000, 1100, &[100]);
    assert_eq!(
        told(&events),
        [(1000, 0, What::Ahead(0)), (1000, 0, What::On)],
        "an announcement alone would promise a note on"
    );
    // The list counts the start it had no room for, as the engine reads it.
    assert!(rig.take_out_overflow() > 0);
    assert!(rig.handle.take_event_overflows() > 0);
    events.extend(rig.play(1100, 1200, &[100]));
    assert_eq!(
        told(&events)[2..],
        [(1100, 1, What::Ahead(0)), (1100, 1, What::On)]
    );
    assert_eq!(announced(&events)[1], (1100, 1, 0, 1900, 8));
}

#[test]
fn a_list_of_one_event_gets_the_notes_without_announcements_at_their_start() {
    // It could never hold an announcement and its note on together.
    let notes = (0..5).map(|i| note(1000 + 500 * i, 1100 + 500 * i, 60, i as u64));
    let mut rig = listening(notes.collect());
    rig.limit_output(1);
    let events = rig.play(1000, 3200, &[100]);
    let ons = told(&events).into_iter().filter(|t| t.2 == What::On);
    let ons: Vec<i64> = ons.map(|(t, ..)| t).collect();
    assert_eq!(ons, [1000, 1500, 2000, 2500, 3000]);
}

#[test]
fn notes_past_those_kept_announced_are_announced_as_they_start() {
    // A chord of 100 notes: 64 are announced a window ahead.
    let chord = (0..100).map(|i| note(10_000, 13_000, i as u8, 500 + i as u64));
    let mut rig = listening(chord.collect());
    let events = rig.play(0, 11_000, &[256]);
    let ahead = announced(&events);
    assert_eq!(ahead.len(), 100);
    let early: Vec<_> = ahead.iter().filter(|a| a.2 > 0).collect();
    let at_start: Vec<_> = ahead.iter().filter(|a| a.2 == 0).collect();
    assert_eq!((early.len(), at_start.len()), (64, 36));
    assert!(at_start.iter().all(|a| (a.0, a.3) == (10_000, 3000)));
    // Each of the 100 starts once, under the id it was announced with.
    let mut ons: Vec<NoteId> = told(&events)
        .into_iter()
        .filter(|t| t.2 == What::On)
        .map(|(_, id, _)| id)
        .collect();
    let mut ids: Vec<NoteId> = ahead.iter().map(|a| a.1).collect();
    ons.sort_unstable();
    ids.sort_unstable();
    assert_eq!(ons, ids);
    ids.dedup();
    assert_eq!(ids.len(), 100);
}
