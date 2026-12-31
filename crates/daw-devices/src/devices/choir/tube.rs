//! The throat and mouth as a tube: sound travels up and down a row of
//! short sections of different width and is partly thrown back wherever
//! the width changes (a Kelly-Lochbaum waveguide). The resonances of a
//! vowel are not set anywhere: they follow from the shape of the tube.

use std::f32::consts::{PI, TAU};

use super::vowels::Mouth;

/// The most sections a tube has: the longest throat at the highest rate a
/// tube runs at ([`TUBE_RATE`]).
pub(crate) const MAX_SECTIONS: usize = 56;

/// The speed of sound in the warm, damp air of a mouth, in cm/s. A section
/// is as long as sound travels in one step.
const SOUND_SPEED: f32 = 35_000.0;

/// The rates a tube may run at, in steps a second. Below the first the
/// sections are too long to form a vowel; above the second there are more
/// of them than [`MAX_SECTIONS`].
pub(crate) const TUBE_RATE: (f32, f32) = (40_000.0, 100_000.0);

/// How much of the sound comes back from the closed end at the voice box.
const VOICE_BOX_RETURN: f32 = 0.94;

/// How fast sound dies away along the walls: the width, in Hz, this alone
/// would give every resonance.
const WALL_LOSS_HZ: f32 = 20.0;

/// The fixed ends of every mouth: the narrow tube above the voice box and
/// the lips, in cm, and the width of the first in cm².
const VOICE_BOX_CM: f32 = 2.2;
const VOICE_BOX_AREA: f32 = 0.5;
const LIPS_CM: f32 = 1.0;

/// How far to each side the tongue narrows the tube, as a share of its
/// length.
const TONGUE_REACH: f32 = 0.22;

/// Places a section's width is measured at. One alone would make the shape
/// jump as the tongue moves past the section's edges.
const MEASURES: usize = 4;

/// The narrowest a section gets, in cm².
const NARROWEST: f32 = 0.02;

/// The sections a tube of `length_cm` has at `rate` steps a second.
pub(crate) fn sections(length_cm: f32, rate: f32) -> usize {
    ((length_cm * rate / SOUND_SPEED).round() as usize).clamp(4, MAX_SECTIONS)
}

/// The width of `mouth` at `x` of the way from the voice box (0) to the
/// lips (1), in cm².
fn area_at(mouth: &Mouth, x: f32) -> f32 {
    if x * mouth.length < VOICE_BOX_CM {
        return VOICE_BOX_AREA;
    }
    if (1.0 - x) * mouth.length < LIPS_CM {
        return mouth.lips;
    }
    let t = ((x - mouth.tongue) / TONGUE_REACH).clamp(-1.0, 1.0);
    // From the throat behind the tongue to the mouth in front of it, and
    // down to the gap the tongue leaves where it is highest.
    let open = mouth.throat + (mouth.front - mouth.throat) * (0.5 + 0.5 * (PI * t / 2.0).sin());
    let raised = 0.5 * (1.0 + (PI * t).cos());
    open - (open - mouth.gap) * raised
}

/// The two waves in the tube: the one going up to the lips and the one
/// coming back, per section.
#[derive(Clone, Copy)]
struct Waves {
    up: [f32; MAX_SECTIONS],
    down: [f32; MAX_SECTIONS],
}

impl Default for Waves {
    fn default() -> Self {
        Self {
            up: [0.0; MAX_SECTIONS],
            down: [0.0; MAX_SECTIONS],
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Tube {
    sections: usize,
    /// How much is thrown back between a section and the one before it:
    /// their difference in width over their sum. The first is unused.
    turn: [f32; MAX_SECTIONS],
    /// Now and next, swapped by `now` every step.
    waves: [Waves; 2],
    now: bool,
    wall: f32,
    /// The open end: low sound is thrown back into the mouth, high sound
    /// leaves it, the more so the wider the lips.
    lip_return: f32,
    lip_coef: f32,
    lip_state: f32,
}

impl Default for Tube {
    fn default() -> Self {
        Self {
            sections: 4,
            turn: [0.0; MAX_SECTIONS],
            waves: [Waves::default(); 2],
            now: false,
            wall: 1.0,
            lip_return: 0.9,
            lip_coef: 1.0,
            lip_state: 0.0,
        }
    }
}

impl Tube {
    /// Gives the tube the shape of `mouth`, at `rate` steps a second. The
    /// sound in it carries on, also when the tube gets longer or shorter.
    pub fn shape(&mut self, mouth: &Mouth, rate: f32) {
        let n = sections(mouth.length, rate);
        if n > self.sections {
            // The sound in the tube carries on; what joins it is empty,
            // whatever was left there when the tube was last this long.
            for waves in &mut self.waves {
                waves.up[self.sections..n].fill(0.0);
                waves.down[self.sections..n].fill(0.0);
            }
        }
        self.sections = n;
        let mut before = 0.0;
        for (i, turn) in self.turn[..n].iter_mut().enumerate() {
            let measured = (0..MEASURES).map(|m| {
                let x = (i * MEASURES + m) as f32 + 0.5;
                area_at(mouth, x / (n * MEASURES) as f32)
            });
            let area = (measured.sum::<f32>() / MEASURES as f32).max(NARROWEST);
            *turn = if i == 0 {
                0.0
            } else {
                (before - area) / (before + area)
            };
            before = area;
        }
        self.wall = (-PI * WALL_LOSS_HZ / rate).exp();
        self.lip_return = 0.98 - 0.18 * (mouth.lips / 5.0).min(1.0);
        // Sound whose wave is shorter than the opening leaves the mouth.
        let leaves_hz = (1.5 * SOUND_SPEED / (TAU * (mouth.lips / PI).sqrt())).min(0.45 * rate);
        self.lip_coef = 1.0 - (-TAU * leaves_hz / rate).exp();
    }

    /// Lets `input` in at the voice box and moves the sound one section
    /// on. Returns what flows out between the lips.
    #[inline]
    pub fn step(&mut self, input: f32) -> f32 {
        let n = self.sections;
        let [a, b] = &mut self.waves;
        let (now, next) = if self.now { (&*b, a) } else { (&*a, b) };
        let wall = self.wall;
        let (up, down) = (&now.up[..n], &now.down[..n]);
        let turn = &self.turn[..n];
        let (next_up, next_down) = (&mut next.up[..n], &mut next.down[..n]);
        // Every place two sections meet, at once: none depends on another
        // within a step.
        let met = up[..n - 1].iter().zip(&down[1..]).zip(&turn[1..]);
        let moved = next_up[1..].iter_mut().zip(&mut next_down[..n - 1]);
        for (((&rising, &falling), &turn), (on, back)) in met.zip(moved) {
            let turned = turn * (rising + falling);
            *on = wall * (rising - turned);
            *back = wall * (falling + turned);
        }
        next_up[0] = wall * (VOICE_BOX_RETURN * down[0] + input);
        let back = self.lip_return * self.lip_state;
        next_down[n - 1] = -wall * back;
        let at_lips = up[n - 1];
        self.lip_state += self.lip_coef * (at_lips - self.lip_state);
        self.now = !self.now;
        at_lips + back
    }

    /// Clears a tube whose sound is not a number any more, which would
    /// never recover by itself.
    pub fn settle(&mut self) {
        let n = self.sections;
        let now = &self.waves[usize::from(self.now)];
        let finite = now.up[..n]
            .iter()
            .chain(&now.down[..n])
            .all(|v| v.is_finite());
        if !(finite && self.lip_state.is_finite()) {
            self.silence();
        }
    }

    pub fn silence(&mut self) {
        self.waves = [Waves::default(); 2];
        self.lip_state = 0.0;
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// The frequencies between `from` and `to` at which a tube of this
    /// shape rings most, lowest first: its resonances.
    pub(crate) fn resonances(mouth: &Mouth, rate: f32, from: f32, to: f32) -> Vec<f32> {
        let mut tube = Tube::default();
        tube.shape(mouth, rate);
        let ring: Vec<f32> = (0..(rate * 0.3) as usize)
            .map(|i| tube.step(if i == 0 { 1.0 } else { 0.0 }))
            .collect();
        let strength = |hz: f32| {
            let w = TAU * hz / rate;
            let (mut re, mut im) = (0.0f64, 0.0f64);
            for (i, &x) in ring.iter().enumerate() {
                re += f64::from(x) * f64::from((w * i as f32).cos());
                im += f64::from(x) * f64::from((w * i as f32).sin());
            }
            re * re + im * im
        };
        let step = 5.0;
        let spectrum: Vec<f64> = (0..((to - from) / step) as usize)
            .map(|i| strength(from + i as f32 * step))
            .collect();
        // A peak is the strongest for 50 Hz to either side: the ripples
        // beside a sharp one do not count.
        let around = 10;
        (0..spectrum.len())
            .filter(|&i| {
                let near =
                    &spectrum[i.saturating_sub(around)..(i + around + 1).min(spectrum.len())];
                i >= around && i + around < spectrum.len() && near.iter().all(|&s| s <= spectrum[i])
            })
            .map(|i| from + i as f32 * step)
            .collect()
    }

    fn pipe(length: f32) -> Mouth {
        Mouth {
            tongue: 0.5,
            gap: VOICE_BOX_AREA,
            throat: VOICE_BOX_AREA,
            front: VOICE_BOX_AREA,
            lips: VOICE_BOX_AREA,
            length,
        }
    }

    #[test]
    fn a_plain_pipe_rings_at_odd_quarter_waves() {
        // Closed at one end, open at the other: 1, 3, 5 times the speed of
        // sound over four lengths. The open end acts a little beyond the
        // lips, which lowers them slightly.
        let found = resonances(&pipe(17.5), 48000.0, 100.0, 3000.0);
        let quarter = SOUND_SPEED / (4.0 * 17.5);
        assert_eq!(found.len(), 3, "{found:?}");
        for (hz, odd) in found.iter().zip([1.0, 3.0, 5.0]) {
            let ratio = hz / (quarter * odd);
            assert!((0.93..=1.01).contains(&ratio), "{hz} for {}", quarter * odd);
        }
    }

    #[test]
    fn a_silent_tube_stays_silent_and_a_rung_one_dies_away() {
        let mut tube = Tube::default();
        tube.shape(&pipe(17.5), 48000.0);
        assert!((0..100).all(|_| tube.step(0.0) == 0.0));
        tube.step(1.0);
        let early: f32 = (0..480).map(|_| tube.step(0.0).abs()).sum();
        for _ in 0..48000 {
            tube.step(0.0);
        }
        let late: f32 = (0..480).map(|_| tube.step(0.0).abs()).sum();
        assert!(early > 0.1, "{early}");
        assert!(late < early * 1e-6, "{late} after {early}");
    }

    #[test]
    fn the_number_of_sections_follows_length_and_rate_within_bounds() {
        assert_eq!(sections(17.5, 48000.0), 24);
        assert_eq!(sections(17.5, 96000.0), 48);
        assert_eq!(sections(0.1, 48000.0), 4);
        assert_eq!(sections(30.0, TUBE_RATE.1), MAX_SECTIONS);
        assert!(sections(18.2 * 1.05, TUBE_RATE.1) <= MAX_SECTIONS);
    }

    #[test]
    fn a_sound_that_is_not_a_number_is_cleared() {
        let mut tube = Tube::default();
        tube.shape(&pipe(17.5), 48000.0);
        tube.step(f32::NAN);
        tube.step(0.0);
        tube.settle();
        assert_eq!(tube.step(0.0), 0.0);
    }
}
