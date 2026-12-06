//! Polyphonic subtractive synth: two band-limited oscillators, a
//! state-variable filter, and amp and filter ADSR envelopes. When the voice
//! limit is reached the quietest releasing voice (else the oldest) is
//! stolen; it fades out over a few milliseconds instead of cutting off.

use daw_core::event::{NoteId, ParamId};
use daw_core::node::{Node, PortLayout, ProcessContext};

use crate::dsp::{Adsr, DEVICE_FLOOR_DB, Smoother, Svf, SvfMode, Waveform, device_gain, key_to_hz};
use crate::events::{Note, Segmented, output, process_segmented, releases};
use crate::param::{ParamSpec, ParamStore, ParamUnit};
use crate::voices::{self, VoicePool};
use crate::{DeviceCategory, DeviceInfo, impl_device};

pub static INFO: DeviceInfo = DeviceInfo {
    id: "daw.synth",
    name: "Subtractive Synth",
    category: DeviceCategory::Instrument,
    description: "Two oscillators, a resonant filter and two envelopes",
};

pub const OSC1_WAVE: ParamId = 0;
pub const OSC2_WAVE: ParamId = 1;
pub const OSC2_SEMITONES: ParamId = 2;
pub const OSC2_DETUNE: ParamId = 3;
pub const OSC_MIX: ParamId = 4;
pub const FILTER_TYPE: ParamId = 5;
pub const CUTOFF: ParamId = 6;
pub const RESONANCE: ParamId = 7;
pub const FILTER_ENV_AMOUNT: ParamId = 8;
pub const KEY_TRACKING: ParamId = 9;
pub const AMP_ATTACK: ParamId = 10;
pub const AMP_DECAY: ParamId = 11;
pub const AMP_SUSTAIN: ParamId = 12;
pub const AMP_RELEASE: ParamId = 13;
pub const FILTER_ATTACK: ParamId = 14;
pub const FILTER_DECAY: ParamId = 15;
pub const FILTER_SUSTAIN: ParamId = 16;
pub const FILTER_RELEASE: ParamId = 17;
pub const VELOCITY: ParamId = 18;
pub const GAIN: ParamId = 19;
pub const POLYPHONY: ParamId = 20;
pub const BEND_RANGE: ParamId = 21;

const FILTER_TYPES: &[&str] = &["Low-pass", "High-pass", "Band-pass"];

pub(crate) static PARAMS: &[ParamSpec] = &[
    ParamSpec::choice(OSC1_WAVE, "osc1_wave", "Osc 1 Wave", Waveform::LABELS, 0),
    ParamSpec::choice(OSC2_WAVE, "osc2_wave", "Osc 2 Wave", Waveform::LABELS, 0),
    ParamSpec::new(
        OSC2_SEMITONES,
        "osc2_semitones",
        "Osc 2 Pitch",
        -24.0,
        24.0,
        0.0,
        ParamUnit::Semitones,
    )
    .integer(),
    ParamSpec::new(
        OSC2_DETUNE,
        "osc2_detune",
        "Osc 2 Detune",
        -100.0,
        100.0,
        7.0,
        ParamUnit::Cents,
    ),
    ParamSpec::new(
        OSC_MIX,
        "osc_mix",
        "Osc Mix",
        0.0,
        1.0,
        0.5,
        ParamUnit::Percent,
    ),
    ParamSpec::choice(FILTER_TYPE, "filter_type", "Filter Type", FILTER_TYPES, 0),
    ParamSpec::new(
        CUTOFF,
        "cutoff",
        "Cutoff",
        20.0,
        20000.0,
        2000.0,
        ParamUnit::Hertz,
    )
    .log(),
    ParamSpec::new(
        RESONANCE,
        "resonance",
        "Resonance",
        0.0,
        1.0,
        0.2,
        ParamUnit::Percent,
    ),
    ParamSpec::new(
        FILTER_ENV_AMOUNT,
        "filter_env_amount",
        "Filter Env Amount",
        -8.0,
        8.0,
        2.0,
        ParamUnit::Octaves,
    ),
    ParamSpec::new(
        KEY_TRACKING,
        "key_tracking",
        "Key Tracking",
        0.0,
        1.0,
        0.5,
        ParamUnit::Percent,
    ),
    ParamSpec::new(
        AMP_ATTACK,
        "amp_attack",
        "Amp Attack",
        0.0,
        10000.0,
        5.0,
        ParamUnit::Milliseconds,
    ),
    ParamSpec::new(
        AMP_DECAY,
        "amp_decay",
        "Amp Decay",
        1.0,
        10000.0,
        300.0,
        ParamUnit::Milliseconds,
    )
    .log(),
    ParamSpec::new(
        AMP_SUSTAIN,
        "amp_sustain",
        "Amp Sustain",
        0.0,
        1.0,
        0.8,
        ParamUnit::Percent,
    ),
    ParamSpec::new(
        AMP_RELEASE,
        "amp_release",
        "Amp Release",
        1.0,
        20000.0,
        300.0,
        ParamUnit::Milliseconds,
    )
    .log(),
    ParamSpec::new(
        FILTER_ATTACK,
        "filter_attack",
        "Filter Attack",
        0.0,
        10000.0,
        1.0,
        ParamUnit::Milliseconds,
    ),
    ParamSpec::new(
        FILTER_DECAY,
        "filter_decay",
        "Filter Decay",
        1.0,
        10000.0,
        400.0,
        ParamUnit::Milliseconds,
    )
    .log(),
    ParamSpec::new(
        FILTER_SUSTAIN,
        "filter_sustain",
        "Filter Sustain",
        0.0,
        1.0,
        0.3,
        ParamUnit::Percent,
    ),
    ParamSpec::new(
        FILTER_RELEASE,
        "filter_release",
        "Filter Release",
        1.0,
        20000.0,
        400.0,
        ParamUnit::Milliseconds,
    )
    .log(),
    ParamSpec::new(
        VELOCITY,
        "velocity",
        "Velocity Sensitivity",
        0.0,
        1.0,
        0.7,
        ParamUnit::Percent,
    ),
    ParamSpec::new(
        GAIN,
        "gain",
        "Gain",
        DEVICE_FLOOR_DB,
        12.0,
        -6.0,
        ParamUnit::Decibels,
    ),
    ParamSpec::new(
        POLYPHONY,
        "polyphony",
        "Voices",
        1.0,
        MAX_POLYPHONY as f64,
        16.0,
        ParamUnit::None,
    )
    .integer(),
    ParamSpec::new(
        BEND_RANGE,
        "bend_range",
        "Pitch Bend Range",
        0.0,
        24.0,
        2.0,
        ParamUnit::Semitones,
    )
    .integer(),
];

/// Highest value of the polyphony parameter.
pub const MAX_POLYPHONY: usize = 32;
const POOL: usize = MAX_POLYPHONY + voices::SPARE_VOICES;
/// Headroom so a handful of full-scale voices don't clip.
const VOICE_GAIN: f32 = 0.25;

#[derive(Clone, Copy, Default)]
struct Voice {
    key: u8,
    id: NoteId,
    velocity_gain: f32,
    phase1: f32,
    phase2: f32,
    amp_env: Adsr,
    filter_env: Adsr,
    filter: Svf,
}

impl Voice {
    /// Whether a new note `id` on `key` plays on this voice, so that its envelopes continue
    /// smoothly, instead of on a voice of its own.
    ///
    /// It does when the voice is on that key and nothing holds it any more, or when the two
    /// notes could not be told apart at a note off anyway ([`releases`]): the same note again, or
    /// a note without an id (raw MIDI), which is the key itself. A voice held by another note
    /// is left alone: a live note and a clip note on one key each end at their own note off.
    fn takes_over(&self, key: u8, id: NoteId) -> bool {
        self.key == key
            && (self.amp_env.is_releasing() || releases(Some(key), id, self.key, self.id))
    }
}

impl voices::Stealable for Voice {
    fn is_releasing(&self) -> bool {
        self.amp_env.is_releasing()
    }

    fn level(&self) -> f32 {
        self.amp_env.level()
    }
}

pub struct Synth {
    params: ParamStore,
    voices: VoicePool<Voice, POOL>,
    sample_rate: f64,
    bend: f32,
    gain: Smoother,
}

impl Default for Synth {
    fn default() -> Self {
        Self::new()
    }
}

impl Synth {
    pub fn new() -> Self {
        let mut s = Self {
            params: ParamStore::new(PARAMS),
            voices: VoicePool::new(48000.0),
            sample_rate: 48000.0,
            bend: 0.0,
            gain: Smoother::new(0.0),
        };
        s.prepare(48000.0, 0);
        s
    }

    /// Voices currently sounding, not counting stolen ones fading out.
    pub fn active_voices(&self) -> usize {
        self.voices.playing()
    }

    fn polyphony(&self) -> usize {
        self.params.get_index(POLYPHONY).clamp(1, MAX_POLYPHONY)
    }

    fn apply_param(&mut self, id: ParamId) {
        match id {
            AMP_ATTACK..=FILTER_RELEASE => {
                for v in self.voices.iter_all_mut() {
                    set_envelopes(&self.params, self.sample_rate, v);
                }
            }
            GAIN => self
                .gain
                .set_target(device_gain(self.params.get(GAIN)) as f32),
            _ => {}
        }
    }

    fn note_on(&mut self, key: u8, velocity: f32, id: NoteId) {
        let sens = self.params.get_f32(VELOCITY);
        let limit = self.polyphony();
        let (v, retriggered) = self.voices.start_or_reuse(limit, |v| v.takes_over(key, id));
        if !retriggered {
            v.phase2 = 0.25;
        }
        v.key = key;
        v.id = id;
        v.velocity_gain = 1.0 - sens + sens * velocity;
        set_envelopes(&self.params, self.sample_rate, v);
        v.amp_env.gate_on();
        v.filter_env.gate_on();
    }

    fn note_off(&mut self, key: Option<u8>, id: NoteId) {
        for v in self.voices.iter_playing_mut() {
            if releases(key, id, v.key, v.id) {
                v.amp_env.gate_off();
                v.filter_env.gate_off();
            }
        }
    }
}

fn set_envelopes(p: &ParamStore, sr: f64, v: &mut Voice) {
    v.amp_env.set(
        p.get(AMP_ATTACK),
        p.get(AMP_DECAY),
        p.get(AMP_SUSTAIN),
        p.get(AMP_RELEASE),
        sr,
    );
    v.filter_env.set(
        p.get(FILTER_ATTACK),
        p.get(FILTER_DECAY),
        p.get(FILTER_SUSTAIN),
        p.get(FILTER_RELEASE),
        sr,
    );
}

impl_device!(Synth, INFO, PARAMS, {
    fn snap_smoothing(&mut self) {
        self.gain.reset(self.gain.target());
    }
});

impl Segmented for Synth {
    fn note_event(&mut self, note: Note) {
        match note {
            Note::On { key, velocity, id } => self.note_on(key, velocity, id),
            Note::Off { key, id } => self.note_off(key, id),
            Note::AllOff => {
                for v in self.voices.iter_all_mut() {
                    v.amp_env.gate_off();
                    v.filter_env.gate_off();
                }
            }
            Note::SoundOff => {
                self.voices.sound_off();
                self.bend = 0.0;
            }
            Note::Bend(b) => self.bend = b,
        }
    }

    fn render(&mut self, ctx: &mut ProcessContext, start: usize, end: usize) {
        let p = &self.params;
        let sr = self.sample_rate as f32;
        let wave1 = Waveform::from_index(p.get_index(OSC1_WAVE));
        let wave2 = Waveform::from_index(p.get_index(OSC2_WAVE));
        let osc2_ratio =
            ((p.get(OSC2_SEMITONES) + p.get(OSC2_DETUNE) / 100.0) / 12.0).exp2() as f32;
        let mix = p.get_f32(OSC_MIX);
        let mode = match p.get_index(FILTER_TYPE) {
            0 => SvfMode::LowPass,
            1 => SvfMode::HighPass,
            _ => SvfMode::BandPass,
        };
        let cutoff = p.get_f32(CUTOFF);
        let resonance = p.get_f32(RESONANCE);
        let env_amount = p.get_f32(FILTER_ENV_AMOUNT);
        let tracking = p.get_f32(KEY_TRACKING);
        let bend = self.bend * p.get_f32(BEND_RANGE);

        for i in start..end {
            let mut sum = 0.0;
            self.voices.render(|v, fade| {
                let pitch = v.key as f32 + bend;
                let dt1 = (key_to_hz(pitch) / sr).min(0.5);
                let dt2 = (dt1 * osc2_ratio).min(0.5);
                let osc =
                    wave1.sample(v.phase1, dt1) * (1.0 - mix) + wave2.sample(v.phase2, dt2) * mix;
                v.phase1 = (v.phase1 + dt1).fract();
                v.phase2 = (v.phase2 + dt2).fract();

                let fenv = v.filter_env.tick();
                let octaves = env_amount * fenv + tracking * (v.key as f32 - 60.0) / 12.0;
                let fc = cutoff * octaves.exp2();
                let y = v.filter.process(osc, fc, resonance, sr, mode);

                let amp = v.amp_env.tick() * v.velocity_gain * fade;
                if !v.amp_env.is_active() {
                    return false;
                }
                sum += y * amp;
                true
            });
            let out = sum * VOICE_GAIN * self.gain.tick();
            output(ctx, i, out, out);
        }
    }
}

impl Node for Synth {
    fn ports(&self) -> PortLayout {
        PortLayout {
            audio_in: 0,
            audio_out: 2,
            event_in: true,
            event_out: false,
        }
    }

    fn prepare(&mut self, sample_rate: f64, _max_frames: u32) {
        self.sample_rate = sample_rate;
        self.voices.set_sample_rate(sample_rate);
        self.gain.set_time(10.0, sample_rate);
        self.gain.reset(device_gain(self.params.get(GAIN)) as f32);
        self.reset();
    }

    fn process(&mut self, ctx: &mut ProcessContext) {
        process_segmented(self, ctx);
    }

    fn reset(&mut self) {
        self.voices.clear();
        self.bend = 0.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Device;

    #[test]
    fn steals_oldest_held_voice_and_releasing_voices_first() {
        let mut s = Synth::new();
        s.set_param(POLYPHONY, 4.0);
        for k in 60..64 {
            s.note_on(k, 1.0, -1);
        }
        assert_eq!(s.active_voices(), 4);
        // Release key 62; it should be stolen before older held keys.
        s.note_off(Some(62), -1);
        s.note_on(70, 1.0, -1);
        let held: Vec<u8> = s.voices.iter_playing().map(|v| v.key).collect();
        assert_eq!(held.len(), 4);
        assert!(!held.contains(&62));
        // No releasing voices left: the oldest (60) goes next.
        s.note_on(71, 1.0, -1);
        let held: Vec<u8> = s.voices.iter_playing().map(|v| v.key).collect();
        assert!(!held.contains(&60));
        assert!(held.contains(&71));
    }

    #[test]
    fn many_notes_never_exceed_the_pool() {
        let mut s = Synth::new();
        s.set_param(POLYPHONY, MAX_POLYPHONY as f64);
        for k in 0..128u8 {
            s.note_on(k, 0.8, k as NoteId);
        }
        assert_eq!(s.active_voices(), MAX_POLYPHONY);
    }

    fn held(s: &Synth) -> Vec<NoteId> {
        let mut ids: Vec<NoteId> = s
            .voices
            .iter_playing()
            .filter(|v| !v.amp_env.is_releasing())
            .map(|v| v.id)
            .collect();
        ids.sort_unstable();
        ids
    }

    #[test]
    fn two_notes_on_one_key_each_end_at_their_own_note_off() {
        // A clip note is sounding when the same key is played live, and the other way round.
        for (first, second) in [(1, 2), (2, 1)] {
            let mut s = Synth::new();
            s.note_on(60, 1.0, first);
            s.note_on(60, 1.0, second);
            assert_eq!(held(&s), [1, 2]);
            s.note_off(Some(60), second);
            assert_eq!(held(&s), [first], "the first note is still held");
            s.note_off(Some(60), first);
            assert!(held(&s).is_empty());
        }
    }

    #[test]
    fn a_note_that_ends_with_the_held_one_shares_its_voice() {
        // The same note again, and a note without an id before or after one with an id: one
        // note off ends both, so they are one voice.
        for (first, second) in [(1, 1), (1, -1), (-1, 1), (-1, -1)] {
            let mut s = Synth::new();
            s.note_on(60, 1.0, first);
            s.note_on(60, 1.0, second);
            assert_eq!(s.active_voices(), 1, "{first} then {second}");
        }
    }

    #[test]
    fn a_key_struck_again_after_its_note_ended_continues_on_its_voice() {
        let mut s = Synth::new();
        s.note_on(60, 1.0, 1);
        s.note_off(Some(60), 1);
        s.note_on(60, 1.0, 2);
        assert_eq!(s.active_voices(), 1);
        assert_eq!(held(&s), [2]);
    }
}
