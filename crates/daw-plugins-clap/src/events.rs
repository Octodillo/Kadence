//! Conversion between `daw_core` events and CLAP events.

use clack_host::events::event_types::{
    MidiEvent, NoteOffEvent, NoteOnEvent, ParamValueEvent, TransportEvent, TransportFlags,
};
use clack_host::events::io::{OutputEventBuffer, TryPushError};
use clack_host::events::spaces::CoreEventSpace;
use clack_host::events::{EventFlags, EventHeader, Match, Pckn, UnknownEvent};
use clack_host::prelude::*;
use clack_host::utils::{BeatTime, SecondsTime};
use daw_core::event::{Event, EventKind, EventList, NoteId, midi};
use daw_core::node::TransportState;

/// Pushes the CLAP form of `e`, at `frame`, into `out`. Notes become MIDI when the plugin's note
/// port does not speak the CLAP note dialect, and a note in raw MIDI is a note like any other.
/// Malformed MIDI is not passed on.
pub(crate) fn push_clap(out: &mut EventBuffer, e: &Event, frame: u32, notes_as_midi: bool) {
    let kind = match e.kind {
        EventKind::Midi(raw) => match midi::decode_padded(raw) {
            Some(kind) => kind,
            None => return,
        },
        kind => kind,
    };
    match kind {
        EventKind::NoteOn {
            channel,
            key,
            velocity,
            note_id,
        } if !notes_as_midi => out.push(&NoteOnEvent::new(
            frame,
            pckn(channel, key, note_id),
            f64::from(velocity),
        )),
        EventKind::NoteOff {
            channel,
            key,
            velocity,
            note_id,
        } if !notes_as_midi => out.push(&NoteOffEvent::new(
            frame,
            pckn(channel, key, note_id),
            f64::from(velocity),
        )),
        EventKind::NoteOn { .. } | EventKind::NoteOff { .. } | EventKind::Midi(_) => {
            if let Some((data, _)) = midi::encode(&kind) {
                out.push(&MidiEvent::new(frame, 0, data));
            }
        }
        EventKind::ParamValue { param, value } => {
            // `u32::MAX` is CLAP's invalid id, which `ClapId::new` panics on; a hand-edited
            // project could name it, so it is dropped here instead.
            if let Some(id) = ClapId::from_raw(param) {
                out.push(&ParamValueEvent::new(frame, id, Pckn::match_all(), value));
            }
        }
        // CLAP has no event for a note that is still to come.
        EventKind::NoteAhead { .. } => {}
    }
}

/// Receives a plugin's output events and converts them into a fixed-capacity [`EventList`].
/// Events the list cannot hold, and kinds `daw_core` has no form for, are dropped.
pub(crate) struct Sink<'a> {
    pub(crate) out: &'a mut EventList,
    /// Where in the host's block the chunk being processed starts, and its length.
    pub(crate) frame_offset: u32,
    pub(crate) frames: u32,
}

impl OutputEventBuffer for Sink<'_> {
    fn try_push(&mut self, event: &UnknownEvent) -> Result<(), TryPushError> {
        // The time is the plugin's word: one outside the chunk (an uninitialised header, a
        // "now" of `u32::MAX`) is moved to its last frame instead of overflowing or leaving
        // the block.
        let time = event.header().time().min(self.frames.saturating_sub(1));
        push_daw(self.out, event, self.frame_offset.saturating_add(time))
            .map_err(|()| TryPushError::new())
    }
}

/// Pushes the `daw_core` form of a CLAP event the plugin sent into `out`, at `frame` of the
/// host's block. Fails when `out` is full. Kinds `daw_core` has no form for are skipped.
pub(crate) fn push_daw(out: &mut EventList, e: &UnknownEvent, frame: u32) -> Result<(), ()> {
    let mut push = |kind| out.push(Event { frame, kind }).map_err(|_| ());
    match e.as_core_event() {
        Some(CoreEventSpace::NoteOn(n)) => {
            let raw = n.as_raw();
            // A note on for "any key" or "any channel" names no note to start.
            let (Ok(channel), Ok(key)) = (u8::try_from(raw.channel), u8::try_from(raw.key)) else {
                return Ok(());
            };
            push(EventKind::NoteOn {
                channel,
                key,
                #[allow(clippy::cast_possible_truncation)]
                velocity: raw.velocity as f32,
                note_id: raw.note_id,
            })
        }
        Some(CoreEventSpace::NoteOff(n)) => {
            let raw = n.as_raw();
            note_off(raw.channel, raw.key, raw.velocity, raw.note_id, &mut push)
        }
        // Nothing downstream can cut a note short more abruptly than a note off.
        Some(CoreEventSpace::NoteChoke(n)) => {
            let raw = n.as_raw();
            note_off(raw.channel, raw.key, 0.0, raw.note_id, &mut push)
        }
        // The plugin's bytes are its word: notes in them become notes, and bytes that are not
        // a MIDI message go no further.
        Some(CoreEventSpace::Midi(m)) => match midi::decode_padded(m.data()) {
            Some(kind) => push(kind),
            None => Ok(()),
        },
        Some(CoreEventSpace::ParamValue(p)) => match p.param_id() {
            Some(param) => push(EventKind::ParamValue {
                param: param.get(),
                value: p.value(),
            }),
            None => Ok(()),
        },
        _ => Ok(()),
    }
}

/// A note off, where -1 for the channel or key means every channel or key. "Any key" maps to
/// `key: None`; `daw_core` note offs always name a channel, so "any channel" becomes one event per
/// channel.
fn note_off(
    channel: i16,
    key: i16,
    velocity: f64,
    note_id: NoteId,
    push: &mut impl FnMut(EventKind) -> Result<(), ()>,
) -> Result<(), ()> {
    let channels = match u8::try_from(channel) {
        Ok(c) => c..c.saturating_add(1),
        Err(_) => 0..16,
    };
    for channel in channels {
        push(EventKind::NoteOff {
            channel,
            key: u8::try_from(key).ok(),
            #[allow(clippy::cast_possible_truncation)]
            velocity: velocity as f32,
            note_id,
        })?;
    }
    Ok(())
}

/// CLAP transport for a block starting `offset` frames after the context's position.
pub(crate) fn transport(t: &TransportState, offset: u32) -> TransportEvent {
    let t = t.advanced(offset);
    let m = &t.music;
    let mut flags = TransportFlags::HAS_SECONDS_TIMELINE;
    if t.playing {
        flags |= TransportFlags::IS_PLAYING;
    }
    let seconds = if t.sample_rate > 0.0 {
        #[allow(clippy::cast_precision_loss)]
        let samples = t.position.0 as f64;
        samples / t.sample_rate
    } else {
        0.0
    };
    if t.bpm > 0.0 {
        flags |= TransportFlags::HAS_TEMPO
            | TransportFlags::HAS_BEATS_TIMELINE
            | TransportFlags::HAS_TIME_SIGNATURE;
    }
    let (mut loop_beats, mut loop_seconds) = ((0.0, 0.0), (0.0, 0.0));
    if let Some(l) = &t.looping {
        flags |= TransportFlags::IS_LOOP_ACTIVE;
        if t.sample_rate > 0.0 {
            #[allow(clippy::cast_precision_loss)]
            let secs = |s: i64| s as f64 / t.sample_rate;
            loop_seconds = (secs(l.start.0), secs(l.end.0));
        }
        if t.bpm > 0.0 {
            loop_beats = (l.start_beats, l.end_beats);
        }
    }
    TransportEvent {
        header: EventHeader::new_core(0, EventFlags::empty()),
        flags,
        song_pos_beats: BeatTime::from_float(m.beats),
        song_pos_seconds: SecondsTime::from_float(seconds),
        tempo: t.bpm,
        tempo_inc: 0.0,
        loop_start_beats: BeatTime::from_float(loop_beats.0),
        loop_end_beats: BeatTime::from_float(loop_beats.1),
        loop_start_seconds: SecondsTime::from_float(loop_seconds.0),
        loop_end_seconds: SecondsTime::from_float(loop_seconds.1),
        bar_start: BeatTime::from_float(m.bar_start),
        #[allow(clippy::cast_possible_truncation)]
        bar_number: m.bar.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
        time_signature_numerator: u16::from(m.numerator),
        time_signature_denominator: u16::from(m.denominator),
    }
}

/// A CLAP note address. `key: None` and a negative `note_id` match every key or note.
fn pckn(channel: u8, key: impl Into<Option<u8>>, note_id: NoteId) -> Pckn {
    let id = if note_id < 0 {
        Match::All
    } else {
        Match::Specific(note_id.unsigned_abs())
    };
    let key = match key.into() {
        Some(key) => Match::Specific(u16::from(key)),
        None => Match::All,
    };
    Pckn::new(0u16, u16::from(channel), key, id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use clack_host::events::event_types::NoteChokeEvent;

    #[test]
    fn transport_has_bars_beats_and_time_signature() {
        use daw_core::time::{Meter, PPQ, SampleTime, SegmentTempoMap, TickTime, Timeline};
        // 120 bpm, then 160 from beat 4, in 3/4.
        let mut tempo = SegmentTempoMap::new(120.0);
        tempo.set_tempo(TickTime(4 * PPQ), 160.0, false);
        let tl = Timeline::new(tempo, Meter::constant(3, 4));
        let t = TransportState::at(&tl, true, SampleTime(96_000), 48_000.0);
        // 18000 frames later is one beat at 160: quarter 5, bar 1 (from 3).
        let e = transport(&t, 18_000);
        assert!((e.song_pos_beats.to_float() - 5.0).abs() < 1e-6);
        assert!((e.song_pos_seconds.to_float() - 2.375).abs() < 1e-6);
        assert_eq!(e.tempo, 160.0);
        assert_eq!(e.bar_number, 1);
        assert!((e.bar_start.to_float() - 3.0).abs() < 1e-6);
        assert_eq!(
            (e.time_signature_numerator, e.time_signature_denominator),
            (3, 4)
        );
        assert!(e.flags.contains(
            TransportFlags::IS_PLAYING
                | TransportFlags::HAS_TEMPO
                | TransportFlags::HAS_BEATS_TIMELINE
                | TransportFlags::HAS_TIME_SIGNATURE
        ));
    }

    #[test]
    fn transport_has_the_loop() {
        use daw_core::node::TransportLoop;
        use daw_core::time::{SampleTime, Timeline};
        let tl = Timeline::default();
        let mut t = TransportState::at(&tl, true, SampleTime(100_000), 48_000.0);
        let e = transport(&t, 0);
        assert!(!e.flags.contains(TransportFlags::IS_LOOP_ACTIVE));
        t.looping = Some(TransportLoop::at(
            &tl,
            SampleTime(96_000),
            SampleTime(192_000),
            48_000.0,
        ));
        let e = transport(&t, 0);
        assert!(e.flags.contains(TransportFlags::IS_LOOP_ACTIVE));
        assert!((e.loop_start_beats.to_float() - 4.0).abs() < 1e-6);
        assert!((e.loop_end_beats.to_float() - 8.0).abs() < 1e-6);
        assert!((e.loop_start_seconds.to_float() - 2.0).abs() < 1e-6);
        assert!((e.loop_end_seconds.to_float() - 4.0).abs() < 1e-6);
    }

    #[test]
    fn quiet_notes_sent_as_midi_stay_note_ons() {
        let mut buf = EventBuffer::with_capacity(1);
        let on = Event {
            frame: 0,
            kind: EventKind::NoteOn {
                channel: 2,
                key: 60,
                velocity: 0.001,
                note_id: -1,
            },
        };
        push_clap(&mut buf, &on, 0, true);
        let Some(CoreEventSpace::Midi(m)) = buf.get(0).and_then(|e| e.as_core_event()) else {
            panic!("expected a MIDI event");
        };
        assert_eq!(m.data(), [0x92, 60, 1]);
    }

    #[test]
    fn an_output_event_timed_outside_its_chunk_lands_on_the_chunks_last_frame() {
        let mut buf = EventBuffer::with_capacity(2);
        buf.push(&MidiEvent::new(u32::MAX, 0, [0x90, 60, 100]));
        buf.push(&MidiEvent::new(5, 0, [0x80, 60, 0]));
        let mut out = EventList::with_capacity(4);
        let mut sink = Sink {
            out: &mut out,
            frame_offset: 96,
            frames: 32,
        };
        for e in &buf {
            sink.try_push(e).unwrap();
        }
        let mut frames: Vec<u32> = out.iter().map(|e| e.frame).collect();
        frames.sort_unstable();
        assert_eq!(frames, [101, 127]);
    }

    fn converted(e: &UnknownEvent) -> Vec<EventKind> {
        let mut out = EventList::with_capacity(32);
        push_daw(&mut out, e, 0).unwrap();
        out.iter().map(|e| e.kind).collect()
    }

    fn note_off(channel: i16, key: i16, note_id: i32) -> EventKind {
        let mut buf = EventBuffer::with_capacity(1);
        buf.push(&NoteOffEvent::new(
            0,
            Pckn::from_raw(0, channel, key, note_id),
            0.5,
        ));
        let kinds = converted(buf.get(0).unwrap());
        assert_eq!(kinds.len(), 1, "{kinds:?}");
        kinds[0]
    }

    #[test]
    fn wildcard_note_offs_release_every_matching_note() {
        // Any key on one channel: a wildcard note off on that channel.
        let mut buf = EventBuffer::with_capacity(4);
        buf.push(&NoteOffEvent::new(0, Pckn::from_raw(0, 3, -1, -1), 0.0));
        assert_eq!(
            converted(buf.get(0).unwrap()),
            [EventKind::NoteOff {
                channel: 3,
                key: None,
                velocity: 0.0,
                note_id: -1
            }]
        );

        // One key on any channel: a note off on every channel.
        buf.clear();
        buf.push(&NoteOffEvent::new(0, Pckn::from_raw(0, -1, 60, 7), 0.0));
        let kinds = converted(buf.get(0).unwrap());
        assert_eq!(kinds.len(), 16);
        for (ch, kind) in (0u8..).zip(&kinds) {
            assert!(
                matches!(kind, EventKind::NoteOff { channel, key: Some(60), note_id: 7, .. } if *channel == ch),
                "{kind:?}"
            );
        }

        // Everything: a wildcard note off on every channel.
        buf.clear();
        buf.push(&NoteChokeEvent::new(0, Pckn::match_all()));
        let kinds = converted(buf.get(0).unwrap());
        assert_eq!(kinds.len(), 16);
        for (ch, kind) in (0u8..).zip(&kinds) {
            assert_eq!(
                *kind,
                EventKind::NoteOff {
                    channel: ch,
                    key: None,
                    velocity: 0.0,
                    note_id: -1
                }
            );
        }
    }

    /// Sends `kind` to a plugin and returns the CLAP event it gets.
    fn sent(kind: EventKind, notes_as_midi: bool) -> EventBuffer {
        let mut buf = EventBuffer::with_capacity(1);
        push_clap(&mut buf, &Event { frame: 0, kind }, 0, notes_as_midi);
        buf
    }

    #[test]
    fn wildcard_note_offs_reach_clap_plugins_as_wildcards() {
        // "Release note 7, whatever its key", from one plugin's output to the next plugin.
        let mut out = EventBuffer::with_capacity(1);
        out.push(&NoteOffEvent::new(0, Pckn::from_raw(0, 2, -1, 7), 0.25));
        let kinds = converted(out.get(0).unwrap());
        assert_eq!(kinds.len(), 1, "{kinds:?}");

        let buf = sent(kinds[0], false);
        let Some(CoreEventSpace::NoteOff(n)) = buf.get(0).and_then(|e| e.as_core_event()) else {
            panic!("expected a CLAP note off");
        };
        let raw = n.as_raw();
        assert_eq!((raw.channel, raw.key, raw.note_id), (2, -1, 7));
        assert_eq!(raw.velocity, 0.25);
    }

    #[test]
    fn wildcard_note_offs_become_all_notes_off_for_midi_ports() {
        let off = EventKind::NoteOff {
            channel: 5,
            key: None,
            velocity: 1.0,
            note_id: 7,
        };
        let buf = sent(off, true);
        let Some(CoreEventSpace::Midi(m)) = buf.get(0).and_then(|e| e.as_core_event()) else {
            panic!("expected a MIDI event");
        };
        assert_eq!(m.data(), [0xb5, 123, 0]);
    }

    #[test]
    fn specific_note_offs_and_chokes_stay_single() {
        assert!(matches!(
            note_off(2, 64, 9),
            EventKind::NoteOff {
                channel: 2,
                key: Some(64),
                note_id: 9,
                ..
            }
        ));
        let mut buf = EventBuffer::with_capacity(1);
        buf.push(&NoteChokeEvent::new(0, Pckn::from_raw(0, 1, 50, -1)));
        let kinds = converted(buf.get(0).unwrap());
        assert!(
            matches!(
                kinds[..],
                [EventKind::NoteOff {
                    channel: 1,
                    key: Some(50),
                    note_id: -1,
                    ..
                }]
            ),
            "{kinds:?}"
        );
    }

    #[test]
    fn a_plugins_midi_is_decoded_and_malformed_bytes_go_no_further() {
        let from_plugin = |data| {
            let mut buf = EventBuffer::with_capacity(1);
            buf.push(&MidiEvent::new(0, 0, data));
            converted(buf.get(0).unwrap())
        };
        assert_eq!(
            from_plugin([0x92, 60, 127]),
            [EventKind::NoteOn {
                channel: 2,
                key: 60,
                velocity: 1.0,
                note_id: -1
            }]
        );
        assert_eq!(
            from_plugin([0xb0, 7, 100]),
            [EventKind::Midi([0xb0, 7, 100])]
        );
        assert_eq!(from_plugin([0x90, 60, 0x80]), []);
        assert_eq!(from_plugin([0x12, 0, 0]), []);
    }

    #[test]
    fn malformed_midi_is_not_sent_to_a_plugin() {
        let mut buf = EventBuffer::with_capacity(2);
        for raw in [[0x90, 60, 0x80], [0xb0, 7, 100]] {
            let e = Event {
                frame: 0,
                kind: EventKind::Midi(raw),
            };
            push_clap(&mut buf, &e, 0, false);
        }
        assert_eq!(buf.len(), 1);
        let Some(CoreEventSpace::Midi(m)) = buf.get(0).and_then(|e| e.as_core_event()) else {
            panic!("expected a MIDI event");
        };
        assert_eq!(m.data(), [0xb0, 7, 100]);
    }

    #[test]
    fn a_note_in_raw_midi_is_sent_in_the_dialect_the_port_speaks() {
        let note = Event {
            frame: 0,
            kind: EventKind::Midi([0x93, 60, 100]),
        };
        let mut buf = EventBuffer::with_capacity(2);
        push_clap(&mut buf, &note, 0, false);
        push_clap(&mut buf, &note, 0, true);
        let Some(CoreEventSpace::NoteOn(n)) = buf.get(0).and_then(|e| e.as_core_event()) else {
            panic!("expected a CLAP note on");
        };
        assert_eq!((n.as_raw().channel, n.as_raw().key), (3, 60));
        let Some(CoreEventSpace::Midi(m)) = buf.get(1).and_then(|e| e.as_core_event()) else {
            panic!("expected a MIDI event");
        };
        assert_eq!(m.data(), [0x93, 60, 100]);
    }

    #[test]
    fn wildcard_note_ons_are_dropped() {
        let mut buf = EventBuffer::with_capacity(1);
        buf.push(&NoteOnEvent::new(0, Pckn::from_raw(0, 0, -1, -1), 1.0));
        assert!(converted(buf.get(0).unwrap()).is_empty());
    }

    #[test]
    fn invalid_param_ids_are_dropped() {
        let bad = EventKind::ParamValue {
            param: u32::MAX,
            value: 1.0,
        };
        assert!(sent(bad, false).is_empty());
        let good = EventKind::ParamValue {
            param: 3,
            value: 1.0,
        };
        assert_eq!(sent(good, false).len(), 1);
    }
}
