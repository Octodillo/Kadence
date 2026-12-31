//! A MIDI part played through the real engine into the built-in synth, and
//! into an instrument that hears of its notes ahead.

use daw_core::event::{EventKind, NoteId};
use daw_core::node::{Node, PortLayout, ProcessContext};
use daw_core::time::{PPQ, SegmentTempoMap};
use daw_engine::{GraphDesc, RenderOptions, render};
use daw_midi::note::NoteData;
use daw_midi::player::midi_player;
use daw_midi::sequence::compile;

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|s| s * s).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

#[test]
fn notes_play_through_the_synth() {
    // 120 bpm at 48 kHz: one beat is 24,000 samples. One note on beat 3,
    // half a beat long.
    let tempo = SegmentTempoMap::new(120.0);
    let seq = compile(
        [(1, NoteData::new(2 * PPQ, PPQ / 2, 69, 1.0))],
        &tempo,
        48_000.0,
    );
    assert_eq!(seq.notes()[0].start.0, 48_000);

    let (player, mut handle) = midi_player(16);
    handle.set_sequence(seq).unwrap();
    let synth: Box<dyn Node> = daw_devices::create("daw.synth").expect("synth");
    let mut g = GraphDesc::new(0, 2);
    let p = g.add_device("player", Box::new(player));
    let s = g.add_device("synth", synth);
    let track = g.add_track("track", 2);
    g.connect_events(p, s);
    g.connect(s, track);
    let out = render(
        g,
        &RenderOptions {
            frames: 120_000,
            block_size: 128,
            ..RenderOptions::default()
        },
    )
    .unwrap();
    // Interleaved stereo.
    let before = &out[..2 * 47_000];
    let during = &out[2 * 49_000..2 * 59_000];
    let after = &out[2 * 110_000..];
    assert!(
        rms(before) < 1e-6,
        "silent before the note: {}",
        rms(before)
    );
    assert!(
        rms(during) > 1e-3,
        "sounding during the note: {}",
        rms(during)
    );
    assert!(
        rms(after) < rms(during) / 100.0,
        "released after: {}",
        rms(after)
    );
}

/// An instrument that asks to hear of notes `AHEAD` frames early. It puts
/// out 0.5 from the announcement of a note to its start (a singer taking
/// breath), 1 while the note sounds, and 0 otherwise.
struct Breather {
    /// The announced note and the frames until it was said to start.
    coming: Option<(NoteId, u32)>,
    sounding: Option<NoteId>,
    /// Whether every note-on came when its announcement said.
    on_time: bool,
}

const AHEAD: u32 = 4800;

impl Node for Breather {
    fn ports(&self) -> PortLayout {
        PortLayout {
            audio_out: 1,
            event_in: true,
            ..Default::default()
        }
    }

    fn prepare(&mut self, _sample_rate: f64, _max_frames: u32) {}

    fn look_ahead(&self) -> u32 {
        AHEAD
    }

    fn process(&mut self, ctx: &mut ProcessContext) {
        let mut events = ctx.events_in.iter().peekable();
        for frame in 0..ctx.frames {
            while let Some(e) = events.next_if(|e| e.frame <= frame) {
                match e.kind {
                    EventKind::NoteAhead {
                        note_id, starts_in, ..
                    } => self.coming = Some((note_id, starts_in)),
                    EventKind::NoteOn { note_id, .. } => {
                        self.on_time &= self.coming == Some((note_id, 0));
                        self.coming = None;
                        self.sounding = Some(note_id);
                    }
                    EventKind::NoteOff { note_id, .. } if self.sounding == Some(note_id) => {
                        self.sounding = None;
                    }
                    _ => {}
                }
            }
            let level = match (self.sounding, &mut self.coming) {
                (Some(_), _) => 1.0,
                (None, Some((_, left))) => {
                    *left = left.saturating_sub(1);
                    0.5
                }
                (None, None) => 0.0,
            };
            ctx.audio_out[0][frame as usize] = if self.on_time { level } else { -1.0 };
        }
    }
}

#[test]
fn an_instrument_that_asks_hears_of_a_note_before_it_starts() {
    let tempo = SegmentTempoMap::new(120.0);
    let seq = compile(
        [(1, NoteData::new(2 * PPQ, PPQ / 2, 69, 1.0))],
        &tempo,
        48_000.0,
    );
    let (player, mut handle) = midi_player(16);
    handle.set_sequence(seq).unwrap();
    let breather = Breather {
        coming: None,
        sounding: None,
        on_time: true,
    };
    let mut g = GraphDesc::new(0, 1);
    let p = g.add_device("player", Box::new(player));
    let b = g.add_device("breather", Box::new(breather));
    g.connect_events(p, b);
    g.connect(b, g.master());
    let out = render(
        g,
        &RenderOptions {
            frames: 70_000,
            block_size: 128,
            ..RenderOptions::default()
        },
    )
    .unwrap();
    let ahead = 48_000 - AHEAD as usize;
    let changes: Vec<(usize, f32)> = (1..out.len())
        .filter(|&i| out[i] != out[i - 1])
        .map(|i| (i, out[i]))
        .collect();
    assert_eq!(out[0], 0.0);
    assert_eq!(changes, [(ahead, 0.5), (48_000, 1.0), (60_000, 0.0)]);
}
