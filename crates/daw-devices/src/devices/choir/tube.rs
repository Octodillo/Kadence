//! The throat and mouth as a tube: sound travels up and down a row of
//! short sections of different width and is partly thrown back wherever
//! the width changes (a Kelly-Lochbaum waveguide). The resonances of a
//! vowel are not set anywhere: they follow from the shape of the tube.

use std::f32::consts::{PI, TAU};

use super::vowels::Mouth;
#[cfg(test)]
use super::vowels::TOUCH_AT_REST;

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

/// How far to each side of where it touches the roof of the mouth the
/// tongue narrows the tube, as a share of its length: fully to the first,
/// and less and less out to the second. The first is over half a section
/// at any rate and length, so a tongue that shuts the tube always shuts a
/// whole section, wherever it is.
const TOUCH_REACH: (f32, f32) = (0.035, 0.065);

/// Where the way to the nose leaves the throat, from the voice box (0) to
/// the lips (1).
const NOSE_AT: f32 = 0.5;
/// The nose, from the throat to the nostrils, in cm, and the most sections
/// that makes at the highest rate.
const NOSE_CM: f32 = 11.0;
const MAX_NOSE: usize = 32;
/// The width of the way into the nose when it is wide open, of the nose
/// at its widest and of the nostrils, in cm².
const NOSE_DOOR: f32 = 1.2;
const NOSE_WIDEST: f32 = 3.5;
const NOSTRILS: f32 = 0.7;
/// Sound dies away faster in the soft, folded walls of the nose than in
/// the mouth: the width, in Hz, this gives its resonances.
const NOSE_LOSS_HZ: f32 = 120.0;
/// How much of the sound comes back from the nostrils.
const NOSTRIL_RETURN: f32 = 0.9;

/// How far back from the lips a hiss can form, from the voice box (0) to
/// the lips (1): at the narrowest place in front of this.
const HISS_FROM: f32 = 0.45;

/// Places a section's width is measured at. One alone would make the shape
/// jump as the tongue moves past the section's edges.
const MEASURES: usize = 4;

/// The narrowest a section gets, in cm².
const NARROWEST: f32 = 0.001;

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

/// How much of the width at `x` is left by a tongue that goes up to the
/// roof of the mouth, 0 to 1.
fn touch_leaves(mouth: &Mouth, x: f32) -> f32 {
    let (all, some) = TOUCH_REACH;
    let reached = ((some - (x - mouth.touch).abs()) / (some - all)).clamp(0.0, 1.0);
    1.0 - mouth.shut * reached
}

/// The width of the nose at `x` of the way from its door (0) to the
/// nostrils (1), in cm², behind a door of width `door`.
fn nose_area_at(x: f32, door: f32) -> f32 {
    let wide = NOSE_WIDEST * (PI * x).sin().sqrt();
    let ends = door + (NOSTRILS - door) * x;
    wide.max(ends)
}

/// The side branch of the tube that m, n and ŋ sound through. It costs
/// nothing while its door is shut.
#[derive(Clone, Copy)]
struct Nose {
    /// The width of the door, in cm²: 0 when shut.
    door: f32,
    /// The rate the turns were worked out for.
    rate: f32,
    sections: usize,
    turn: [f32; MAX_NOSE],
    up: [[f32; MAX_NOSE]; 2],
    down: [[f32; MAX_NOSE]; 2],
    wall: f32,
    /// The section of the mouth the door opens in front of, and the
    /// widths of the mouth behind and in front of the door.
    at: usize,
    behind: f32,
    ahead: f32,
    nostril_coef: f32,
    nostril_state: f32,
}

impl Default for Nose {
    fn default() -> Self {
        Self {
            door: 0.0,
            rate: 0.0,
            sections: 4,
            turn: [0.0; MAX_NOSE],
            up: [[0.0; MAX_NOSE]; 2],
            down: [[0.0; MAX_NOSE]; 2],
            wall: 1.0,
            at: 1,
            behind: 1.0,
            ahead: 1.0,
            nostril_coef: 1.0,
            nostril_state: 0.0,
        }
    }
}

impl Nose {
    /// Moves the sound in the nose one section on, and lets it meet the
    /// sound of the mouth at the door: `met` are the waves that arrive
    /// there from the throat and from the mouth, `leave` the ones that
    /// go back to them, which this replaces. `now` says which of the two
    /// sets of waves is the current one. Returns what flows out of the
    /// nostrils.
    #[inline]
    fn step(
        &mut self,
        now: usize,
        (rising, falling): (f32, f32),
        (back, on): (&mut f32, &mut f32),
        mouth_wall: f32,
    ) -> f32 {
        let n = self.sections;
        let next = 1 - now;
        let wall = self.wall;
        for i in 1..n {
            let (rising, falling) = (self.up[now][i - 1], self.down[now][i]);
            let turned = self.turn[i] * (rising + falling);
            self.up[next][i] = wall * (rising - turned);
            self.down[next][i - 1] = wall * (falling + turned);
        }
        // Three ways meet at the door. The pressure there is one, and
        // what flows in flows out: each way gets its width's share of
        // the pressure, less what it brought.
        let from_nose = self.down[now][0];
        let pressure =
            2.0 * (rising + falling + from_nose) / (self.behind + self.ahead + self.door);
        *back = mouth_wall * (self.behind * pressure - rising);
        *on = mouth_wall * (self.ahead * pressure - falling);
        self.up[next][0] = wall * (self.door * pressure - from_nose);
        let returned = NOSTRIL_RETURN * self.nostril_state;
        self.down[next][n - 1] = -wall * returned;
        let at_nostrils = self.up[now][n - 1];
        self.nostril_state += self.nostril_coef * (at_nostrils - self.nostril_state);
        at_nostrils + returned
    }

    fn silence(&mut self) {
        self.up = [[0.0; MAX_NOSE]; 2];
        self.down = [[0.0; MAX_NOSE]; 2];
        self.nostril_state = 0.0;
    }

    /// Opens the door `open` far (0 to 1) at `rate` steps a second.
    fn shape(&mut self, open: f32, rate: f32) {
        let door = NOSE_DOOR * open.clamp(0.0, 1.0);
        if door == self.door && rate == self.rate {
            return;
        }
        if door <= 0.0 {
            // What is left in a nose that is shut is never heard.
            self.silence();
        }
        self.door = door.max(0.0);
        self.rate = rate;
        let n = ((NOSE_CM * rate / SOUND_SPEED).round() as usize).clamp(4, MAX_NOSE);
        self.sections = n;
        let mut before = 0.0;
        for (i, turn) in self.turn[..n].iter_mut().enumerate() {
            let area = nose_area_at((i as f32 + 0.5) / n as f32, door).max(NARROWEST);
            *turn = if i == 0 {
                0.0
            } else {
                (before - area) / (before + area)
            };
            before = area;
        }
        self.wall = (-PI * NOSE_LOSS_HZ / rate).exp();
        let leaves_hz = (1.5 * SOUND_SPEED / (TAU * (NOSTRILS / PI).sqrt())).min(0.45 * rate);
        self.nostril_coef = 1.0 - (-TAU * leaves_hz / rate).exp();
    }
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
    /// The section a hiss is let in at: just in front of the narrowest
    /// place of the mouth, where the air that is forced through it breaks
    /// up.
    hiss_at: usize,
    nose: Nose,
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
            hiss_at: 3,
            nose: Nose::default(),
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
        let door = ((NOSE_AT * n as f32) as usize).clamp(1, n - 1);
        let hiss_from = (HISS_FROM * n as f32) as usize;
        let mut before = 0.0;
        let mut areas = [0.0; MAX_SECTIONS];
        for (i, turn) in self.turn[..n].iter_mut().enumerate() {
            let measured = (0..MEASURES).map(|m| {
                let x = (i * MEASURES + m) as f32 + 0.5;
                area_at(mouth, x / (n * MEASURES) as f32)
            });
            let left = touch_leaves(mouth, (i as f32 + 0.5) / n as f32);
            let area = (measured.sum::<f32>() / MEASURES as f32 * left).max(NARROWEST);
            *turn = if i == 0 {
                0.0
            } else {
                (before - area) / (before + area)
            };
            if i == door {
                (self.nose.behind, self.nose.ahead) = (before, area);
            }
            areas[i] = area;
            before = area;
        }
        // In front of the whole narrow place, which may be several
        // sections long.
        let front = &areas[hiss_from..n];
        let narrowest = front.iter().copied().fold(f32::INFINITY, f32::min);
        let last_narrow = front.iter().rposition(|&area| area <= 2.0 * narrowest);
        self.hiss_at = (hiss_from + last_narrow.unwrap_or(0) + 1).min(n - 1);
        self.nose.at = door;
        self.nose.shape(mouth.nose, rate);
        self.wall = (-PI * WALL_LOSS_HZ / rate).exp();
        self.lip_return = 0.98 - 0.18 * (mouth.lips / 5.0).min(1.0);
        // Sound whose wave is shorter than the opening leaves the mouth.
        let leaves_hz = (1.5 * SOUND_SPEED / (TAU * (mouth.lips / PI).sqrt())).min(0.45 * rate);
        self.lip_coef = 1.0 - (-TAU * leaves_hz / rate).exp();
    }

    /// Lets `input` in at the voice box and `hiss` in at the narrowest
    /// place of the mouth, and moves the sound one section on. Returns
    /// what flows out between the lips and from the nose.
    #[inline]
    pub fn step(&mut self, input: f32, hiss: f32) -> f32 {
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
        next_up[self.hiss_at] += hiss;
        let back = self.lip_return * self.lip_state;
        next_down[n - 1] = -wall * back;
        let at_lips = up[n - 1];
        self.lip_state += self.lip_coef * (at_lips - self.lip_state);
        let from_nose = if self.nose.door > 0.0 {
            let at = self.nose.at;
            self.nose.step(
                usize::from(self.now),
                (up[at - 1], down[at]),
                (&mut next_down[at - 1], &mut next_up[at]),
                wall,
            )
        } else {
            0.0
        };
        self.now = !self.now;
        at_lips + back + from_nose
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
        let nose = &self.nose;
        let nose_finite = nose.door <= 0.0
            || nose.up[usize::from(self.now)][..nose.sections]
                .iter()
                .chain(&nose.down[usize::from(self.now)][..nose.sections])
                .all(|v| v.is_finite());
        if !(finite && nose_finite && self.lip_state.is_finite()) {
            self.silence();
        }
    }

    pub fn silence(&mut self) {
        self.waves = [Waves::default(); 2];
        self.lip_state = 0.0;
        self.nose.silence();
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
            .map(|i| tube.step(if i == 0 { 1.0 } else { 0.0 }, 0.0))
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
            touch: TOUCH_AT_REST,
            shut: 0.0,
            nose: 0.0,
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
        assert!((0..100).all(|_| tube.step(0.0, 0.0) == 0.0));
        tube.step(1.0, 0.0);
        let early: f32 = (0..480).map(|_| tube.step(0.0, 0.0).abs()).sum();
        for _ in 0..48000 {
            tube.step(0.0, 0.0);
        }
        let late: f32 = (0..480).map(|_| tube.step(0.0, 0.0).abs()).sum();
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
        tube.step(f32::NAN, 0.0);
        tube.step(0.0, 0.0);
        tube.settle();
        assert_eq!(tube.step(0.0, 0.0), 0.0);
    }

    /// How much sound leaves a tube of this shape in the 50 ms after a
    /// click at the voice box.
    fn let_out(mouth: &Mouth) -> f32 {
        let mut tube = Tube::default();
        tube.shape(mouth, 48000.0);
        (0..2400)
            .map(|i| tube.step(if i == 0 { 1.0 } else { 0.0 }, 0.0).powi(2))
            .sum()
    }

    fn shut_at_the_lips() -> Mouth {
        Mouth {
            lips: 0.0,
            ..Mouth::default()
        }
    }

    #[test]
    fn a_mouth_shut_by_the_lips_or_the_tongue_lets_little_sound_out() {
        let open = let_out(&Mouth::default());
        let by_the_tip = Mouth {
            shut: 1.0,
            ..Mouth::default()
        };
        let by_the_back = Mouth {
            touch: 0.62,
            shut: 1.0,
            ..Mouth::default()
        };
        for (shut, how) in [
            (shut_at_the_lips(), "lips"),
            (by_the_tip, "tip"),
            (by_the_back, "back"),
        ] {
            let out = let_out(&shut);
            assert!(out < open * 0.01, "{how}: {out} of {open}");
        }
    }

    #[test]
    fn where_the_tongue_would_touch_shapes_nothing_while_it_is_down() {
        let moved = Mouth {
            touch: 0.7,
            ..Mouth::default()
        };
        assert_eq!(let_out(&moved), let_out(&Mouth::default()));
    }

    #[test]
    fn a_shut_mouth_sounds_through_an_open_nose_low_and_soft() {
        let hummed = Mouth {
            nose: 1.0,
            ..shut_at_the_lips()
        };
        let (shut, open) = (let_out(&shut_at_the_lips()), let_out(&Mouth::default()));
        let out = let_out(&hummed);
        assert!(out > shut * 20.0, "{out} through the nose, {shut} without");
        assert!(out < open, "{out} through the nose, {open} from the mouth");
        // The hum of m, n and ŋ: a long tube with a narrow way out rings
        // low.
        let lowest = resonances(&hummed, 48000.0, 100.0, 1500.0)[0];
        assert!((150.0..450.0).contains(&lowest), "{lowest}");
    }

    #[test]
    fn a_nose_rings_out_and_leaves_nothing_once_it_is_shut() {
        let hummed = Mouth {
            nose: 1.0,
            ..shut_at_the_lips()
        };
        for rate in [TUBE_RATE.0, 48000.0, TUBE_RATE.1] {
            let mut tube = Tube::default();
            tube.shape(&hummed, rate);
            tube.step(1.0, 0.0);
            let mut loudest = 0.0f32;
            for _ in 0..rate as usize {
                loudest = loudest.max(tube.step(0.0, 0.0).abs());
            }
            let late: f32 = (0..480).map(|_| tube.step(0.0, 0.0).abs()).sum();
            assert!(loudest < 2.0, "{loudest} at {rate}");
            assert!(late < 1e-6, "{late} at {rate}");

            // Shut, the tube is the one that never had a nose.
            tube.step(1.0, 0.0);
            tube.shape(&Mouth::default(), rate);
            tube.silence();
            let mut plain = Tube::default();
            plain.shape(&Mouth::default(), rate);
            for i in 0..2000 {
                let click = if i == 0 { 1.0 } else { 0.0 };
                assert_eq!(tube.step(click, 0.0), plain.step(click, 0.0));
            }
        }
    }

    /// How strong a hiss that forms in a mouth of this shape is between
    /// two frequencies, once it has left the mouth.
    fn hiss_power(mouth: &Mouth, rate: f32, (from, to): (u32, u32)) -> f64 {
        let mut tube = Tube::default();
        tube.shape(mouth, rate);
        let mut random = 1u32;
        let hissed: Vec<f32> = (0..(rate * 0.2) as usize)
            .map(|_| {
                let white = crate::dsp::next_random(&mut random) as f32 / u32::MAX as f32 - 0.5;
                tube.step(0.0, white)
            })
            .collect();
        let mut power = 0.0f64;
        for hz in (from..to).step_by(100) {
            let w = TAU * hz as f32 / rate;
            let (mut re, mut im) = (0.0f64, 0.0f64);
            for (i, &x) in hissed.iter().enumerate() {
                re += f64::from(x) * f64::from((w * i as f32).cos());
                im += f64::from(x) * f64::from((w * i as f32).sin());
            }
            power += re * re + im * im;
        }
        power
    }

    #[test]
    fn a_hiss_is_higher_the_nearer_the_lips_it_forms() {
        // s and sh: the room in front of the narrow place is what colours
        // a hiss, and the smaller it is the higher it rings.
        let narrowed = |touch: f32| Mouth {
            touch,
            shut: 0.95,
            ..Mouth::default()
        };
        let (low, high) = ((1500, 3500), (4000, 7000));
        for rate in [44100.0, 48000.0, 96000.0] {
            let (s, sh) = (narrowed(0.89), narrowed(0.8));
            let s = hiss_power(&s, rate, high) / hiss_power(&s, rate, low);
            let sh = hiss_power(&sh, rate, high) / hiss_power(&sh, rate, low);
            assert!(s > 4.0, "s: {s} at {rate}");
            assert!(sh < 0.25, "sh: {sh} at {rate}");
        }
    }

    #[test]
    fn a_hiss_forms_in_front_of_the_narrowest_place() {
        let mut tube = Tube::default();
        let n = sections(Mouth::default().length, 48000.0);
        let touched = Mouth {
            touch: 0.8,
            shut: 0.9,
            ..Mouth::default()
        };
        tube.shape(&touched, 48000.0);
        let narrow_to = ((0.8 + TOUCH_REACH.0) * n as f32 - 0.5) as usize;
        assert_eq!(tube.hiss_at, narrow_to + 1);
        tube.shape(&shut_at_the_lips(), 48000.0);
        assert_eq!(tube.hiss_at, n - 1);
    }

    #[test]
    fn the_nose_fits_its_sections_at_every_rate() {
        let mut nose = Nose::default();
        nose.shape(1.0, TUBE_RATE.1);
        assert!(nose.sections < MAX_NOSE);
        nose.shape(1.0, TUBE_RATE.0);
        assert!(nose.sections >= 8);
    }
}
