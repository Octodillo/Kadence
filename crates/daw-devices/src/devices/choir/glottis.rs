//! The voice box: the folds that let air through in pulses, once for every
//! cycle of the note, and the breath that slips past them.

use crate::dsp::{Biquad, BiquadCoefs, OnePole, next_random, one_pole_lowpass_coef, poly_blep};

/// The share of each cycle the folds are open, at no effort and at full
/// effort. Folds pressed together harder stay shut for longer.
const OPEN_SHARE: (f32, f32) = (0.72, 0.45);

/// How a voice box is driven, which follows from the effort of the singer.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Voicing {
    /// The share of a cycle the folds are open.
    open: f32,
    /// 0 to 1: how late in the open share the air comes, and so how
    /// suddenly it is cut off against how gently it swelled. It is what
    /// gives a voice its overtones: a soft voice is mostly its lowest one.
    sudden: f32,
}

impl Voicing {
    /// At `effort`, 0 to 1.
    pub fn at(effort: f32) -> Self {
        Self {
            open: OPEN_SHARE.0 + (OPEN_SHARE.1 - OPEN_SHARE.0) * effort,
            sudden: effort,
        }
    }
}

/// How much deeper than a gentle pulse the most sudden one cuts, less one:
/// the root of the ratio of their powers at the same depth.
const SUDDEN_DEPTH: f32 = 1.5;

/// How far one cycle may differ from the last in length and in strength,
/// as a share. No two pulses of real folds are alike, and pulses that are
/// sound like a row of clicks instead of a voice.
const UNEVEN_LENGTH: f32 = 0.008;
const UNEVEN_STRENGTH: f32 = 0.06;

/// How loud breath is next to the voice at the top of the Breath setting,
/// and how much of it is heard while the folds are shut.
const BREATH_GAIN: f32 = 0.5;
const BREATH_WHEN_SHUT: f32 = 0.15;

#[derive(Clone, Copy, Default)]
pub(crate) struct Glottis {
    /// Where the folds are in their cycle, 0 to 1. They open at 0.
    phase: f32,
    /// How much faster and stronger than asked this cycle is, as ratios.
    hurry: f32,
    strength: f32,
    noise: u32,
    last_noise: f32,
}

impl Glottis {
    /// Starts at `phase` of a cycle with breath that follows from `seed`.
    pub fn start(&mut self, phase: f32, seed: u32) {
        *self = Self {
            phase,
            hurry: 1.0,
            strength: 1.0,
            noise: seed | 1,
            last_noise: 0.0,
        };
    }

    /// The next sample of a note that moves `step` of a cycle a sample
    /// (under half), with `breath` (0 to 1) of air let past.
    ///
    /// The result is how fast the flow of air changes, not the flow: that
    /// is what a listener's ear gets once the sound has left the mouth, so
    /// taking it here saves doing so at every pair of lips. The flow
    /// swells and is cut off (xⁿ - xⁿ⁺¹ while open: Klatt's pulse with n = 2,
    /// mixed with n = 12 for a voice pressed harder), and the cut is
    /// what carries a voice: a jump in this signal, rounded so that it
    /// does not fold back from above the sample rate.
    #[inline]
    pub fn tick(&mut self, step: f32, voicing: Voicing, breath: f32) -> f32 {
        let t = self.phase;
        let step = step * self.hurry;
        let open = voicing.open;
        let (mut pulse, flow) = if t < open {
            let x = t / open;
            let gentle = x * (2.0 - 3.0 * x);
            let (x2, x4) = (x * x, (x * x) * (x * x));
            let sudden = x4 * x4 * x2 * x * (12.0 - 13.0 * x);
            (
                gentle + (sudden - gentle) * voicing.sudden,
                6.75 * x * x * (1.0 - x),
            )
        } else {
            (0.0, 0.0)
        };
        let since_shut = if t < open { t - open + 1.0 } else { t - open };
        pulse += 0.5 * poly_blep(since_shut, step);
        // As much power in a sudden pulse as in a gentle one: its cut is
        // then the deeper, which is where the overtones come from.
        pulse *= (1.0 + SUDDEN_DEPTH * voicing.sudden) * self.strength;

        // A difference of white noise: a hiss with no rumble under the
        // voice, loudest while the air flows.
        let white = self.white();
        let hiss = (white - self.last_noise) * (BREATH_WHEN_SHUT + flow);
        self.last_noise = white;

        self.phase = t + step;
        if self.phase >= 1.0 {
            self.phase -= 1.0;
            self.hurry = 1.0 + UNEVEN_LENGTH * self.white();
            self.strength = 1.0 + UNEVEN_STRENGTH * self.white();
        }
        pulse + hiss * breath * BREATH_GAIN
    }

    /// White noise in -1 to 1.
    #[inline]
    fn white(&mut self) -> f32 {
        (next_random(&mut self.noise) >> 8) as f32 / (1u32 << 23) as f32 - 1.0
    }
}

/// The band a hiss is made in, in Hz: air that breaks up at a narrow
/// place has no rumble in it, and little above what a mouth lets out.
const HISS_BAND: (f64, f64) = (1000.0, 6000.0);

/// The air that hisses through a narrow place of the mouth or rushes
/// through the open voice box: noise, shaped to [`HISS_BAND`].
#[derive(Clone, Copy, Default)]
pub(crate) struct Air {
    noise: u32,
    /// What of the noise lies below the band and how much each sample
    /// adds to it, and the same for the band itself.
    below: OnePole,
    within: OnePole,
    coefs: (f32, f32),
}

impl Air {
    /// Starts noise that follows from `seed`, at `rate` samples a second.
    pub fn start(&mut self, seed: u32, rate: f32) {
        let (from, to) = HISS_BAND;
        let rate = f64::from(rate);
        *self = Self {
            noise: seed | 1,
            coefs: (
                one_pole_lowpass_coef(from, rate),
                one_pole_lowpass_coef(to, rate),
            ),
            ..Self::default()
        };
    }

    #[inline]
    pub fn tick(&mut self) -> f32 {
        let white = (next_random(&mut self.noise) >> 8) as f32 / (1u32 << 23) as f32 - 1.0;
        let above = white - self.below.process(white, self.coefs.0);
        self.within.process(above, self.coefs.1)
    }
}

/// Where the narrow tube right above the folds rings: this over the length
/// of the mouth in cm, in Hz, which is 3400 Hz in a mouth of 17.2 cm. And
/// how sharply. It is what a trained voice carries by: the overtones near
/// it stand out on every vowel, and those above it fall away twice as fast
/// as they would. Both were set against recordings of singers holding the
/// five vowels, by the power in bands of their overtones up to 12 kHz.
const RING_HZ_CM: f64 = 58_480.0;
const RING_SHARPNESS: f64 = 1.6;

/// The ring of the tube above the folds, which every pulse passes on its
/// way into the mouth. The mouth's tube has that stretch too
/// (`VOICE_BOX_CM` in [`super::tube`]), but as the same few sections for
/// every voice, which shape the vowels and are too coarse to ring this
/// sharply at a pitch that goes by the voice: that is added here.
#[derive(Clone, Copy, Default)]
pub(crate) struct Ring {
    /// Where it rings, in Hz.
    hz: f64,
    coefs: BiquadCoefs,
    state: Biquad,
}

impl Ring {
    /// Tunes it for a voice whose mouth is `length_cm` long, at `rate`: a
    /// smaller voice rings higher.
    pub fn tune(&mut self, length_cm: f32, rate: f32) {
        self.hz = RING_HZ_CM / f64::from(length_cm);
        self.coefs = BiquadCoefs::low_pass(f64::from(rate), self.hz, RING_SHARPNESS);
    }

    #[cfg(test)]
    pub fn hz(&self) -> f64 {
        self.hz
    }

    #[inline]
    pub fn tick(&mut self, pulse: f32) -> f32 {
        self.state.process(&self.coefs, pulse)
    }

    pub fn reset(&mut self) {
        self.state.reset();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cycles(step: f32, voicing: Voicing, breath: f32, samples: usize) -> Vec<f32> {
        let mut glottis = Glottis::default();
        glottis.start(0.0, 7);
        (0..samples)
            .map(|_| glottis.tick(step, voicing, breath))
            .collect()
    }

    #[test]
    fn the_pulse_carries_no_steady_push() {
        // About a hundred cycles.
        for effort in [0.0, 0.5, 1.0] {
            let x = cycles(0.01, Voicing::at(effort), 0.0, 10_000);
            let mean = x.iter().sum::<f32>() / x.len() as f32;
            assert!(mean.abs() < 5e-3, "{mean} at {effort}");
        }
    }

    #[test]
    fn the_folds_shut_once_a_cycle_and_then_rest() {
        for effort in [0.0, 1.0] {
            let voicing = Voicing::at(effort);
            let shut = (voicing.open * 100.0) as usize;
            let x = cycles(0.01, voicing, 0.0, 100);
            let lowest = x.iter().cloned().fold(f32::MAX, f32::min);
            // A sudden pulse is deeper, and rounded off more by the
            // sample rate.
            let depth = 1.0 + SUDDEN_DEPTH * effort;
            assert!((-1.05..=-0.5).contains(&(lowest / depth)), "{lowest}");
            assert!(x[shut + 3..].iter().all(|v| v.abs() < 1e-6), "shut: silent");
            assert!(x[1..shut - 3].windows(2).any(|w| w[1] > w[0]), "opens");
        }
    }

    #[test]
    fn more_effort_is_brighter() {
        // The strength of the 20th overtone next to the first.
        let brightness = |effort: f32| {
            let x = cycles(0.01, Voicing::at(effort), 0.0, 10_000);
            let at = |overtone: f32| {
                let (mut re, mut im) = (0.0f32, 0.0f32);
                for (i, v) in x.iter().enumerate() {
                    let w = std::f32::consts::TAU * 0.01 * overtone * i as f32;
                    re += v * w.cos();
                    im += v * w.sin();
                }
                re.hypot(im)
            };
            at(20.0) / at(1.0)
        };
        let levels = [0.0, 0.5, 1.0].map(brightness);
        assert!(
            levels[1] > 1.5 * levels[0] && levels[2] > 1.5 * levels[1],
            "{levels:?}"
        );
    }

    #[test]
    fn breath_is_heard_only_when_asked_for_and_follows_the_seed() {
        let voicing = Voicing::at(0.5);
        let dry = cycles(0.01, voicing, 0.0, 200);
        let airy = cycles(0.01, voicing, 1.0, 200);
        assert_ne!(dry, airy);
        assert_eq!(airy, cycles(0.01, voicing, 1.0, 200));
        assert!(airy.iter().all(|v| v.abs() < 4.0));
    }
}

#[cfg(test)]
mod uneven_tests {
    use super::*;

    /// The samples at which the folds shut, over `samples` of a note of
    /// 100 samples a cycle.
    fn shuts(samples: usize) -> Vec<usize> {
        let mut glottis = Glottis::default();
        glottis.start(0.0, 7);
        let voicing = Voicing::at(0.0);
        let x: Vec<f32> = (0..samples)
            .map(|_| glottis.tick(0.01, voicing, 0.0))
            .collect();
        (1..x.len())
            .filter(|&i| x[i - 1] < -0.5 && x[i] > -0.5)
            .collect()
    }

    #[test]
    fn no_two_cycles_are_quite_alike_but_the_pitch_holds() {
        let shuts = shuts(100_000);
        let lengths: Vec<usize> = shuts.windows(2).map(|w| w[1] - w[0]).collect();
        assert!(lengths.iter().any(|&l| l != 100), "uneven");
        assert!(
            lengths.iter().all(|&l| (98..=102).contains(&l)),
            "{lengths:?}"
        );
        let cycles = lengths.len() as f32;
        let mean = (shuts[shuts.len() - 1] - shuts[0]) as f32 / cycles;
        assert!((mean - 100.0).abs() < 0.1, "{mean}");
    }
}

#[cfg(test)]
mod ring_tests {
    use super::*;

    /// How much of a steady tone of `hz` a ring tuned for a mouth of
    /// `length_cm` lets through, at `rate`.
    fn rung(length_cm: f32, hz: f32, rate: f32) -> f32 {
        let mut ring = Ring::default();
        ring.tune(length_cm, rate);
        let tone = |i: usize| (std::f32::consts::TAU * hz * i as f32 / rate).sin();
        let out: Vec<f32> = (0..9600).map(|i| ring.tick(tone(i))).collect();
        out[4800..].iter().fold(0.0, |peak, v| v.abs().max(peak))
    }

    #[test]
    fn the_ring_lifts_what_is_near_it_and_dulls_what_is_above_at_every_rate() {
        for rate in [44100.0, 48000.0, 96000.0] {
            let rung = |hz: f32| rung(17.2, hz, rate);
            let (low, at, octave_up, two_up) =
                (rung(300.0), rung(3400.0), rung(6800.0), rung(13600.0));
            let told = format!("at {rate}: {low}, {at}, {octave_up}, {two_up}");
            assert!((0.98..1.03).contains(&low), "low sound passes: {told}");
            assert!((1.5..1.7).contains(&at), "lifted by its sharpness: {told}");
            // Twice as fast as a voice without it: to a quarter for every
            // doubling, where the pulse alone falls to a half. Near half
            // the rate it falls faster still.
            assert!((0.25..0.4).contains(&octave_up), "{told}");
            assert!(two_up < 0.3 * octave_up, "{told}");
        }
    }

    #[test]
    fn a_smaller_voice_rings_higher() {
        // A mouth four fifths as long rings at five fourths the pitch.
        let (small, hz) = (17.2 * 0.8, 3400.0 * 1.25);
        let lifted = rung(small, hz, 48000.0);
        assert!((1.5..1.7).contains(&lifted), "{lifted}");
        assert!(rung(17.2, hz, 48000.0) < 1.1);
    }

    #[test]
    fn a_ring_that_is_reset_is_silent() {
        let mut ring = Ring::default();
        ring.tune(17.0, 48000.0);
        ring.tick(1.0);
        assert!(ring.tick(0.0) != 0.0);
        ring.reset();
        assert_eq!(ring.tick(0.0), 0.0);
    }
}
