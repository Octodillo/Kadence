//! The throat and mouth as a tube: sound travels up and down a row of
//! short sections of different width and is partly thrown back wherever
//! the width changes (a Kelly-Lochbaum waveguide). The resonances of a
//! vowel are not set anywhere: they follow from the shape of the tube.
//!
//! Consonants need three things more. The tongue can go up to the roof of
//! the mouth and shut it. The nose is a second tube that leaves the first
//! half way up, behind a door. And air that is forced through a narrow
//! place hisses there.

use std::f32::consts::{PI, TAU};

use super::vowels::Mouth;

/// The most sections a mouth has: the longest throat at the highest rate
/// a tube runs at ([`TUBE_RATE`]).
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

/// The folds are soft. Sound above this, in Hz, they throw back less and
/// less of, so the high resonances of a mouth do not ring on as its low
/// ones do: left to ring, they are the buzz no voice has.
const VOICE_BOX_DULLS_HZ: f32 = 4000.0;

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

/// How far from a section the place where the tongue touches the roof of
/// the mouth may be, as a share of the tube's length, for the section to
/// be narrowed in full, and beyond that less and less out to the second.
/// The section the tongue touches in is always narrowed in full, so a
/// tongue that shuts the tube shuts it at any rate and length.
const TOUCH_REACH: (f32, f32) = (0.02, 0.05);

/// The share of its width a tongue that shuts the mouth leaves it: less
/// than [`NARROWEST`] of the widest mouth.
const SHUT_LEAVES: f32 = 1e-5;

/// Where the way to the nose leaves the throat, from the voice box (0) to
/// the lips (1).
const NOSE_AT: f32 = 0.5;
/// The nose, from the throat to the nostrils, in cm, and the most sections
/// that makes at the highest rate.
const NOSE_CM: f32 = 11.0;
const MAX_NOSE: usize = 32;
/// The width of the door to the nose when it is wide open, of the nose at
/// its widest and of the nostrils, in cm².
const NOSE_DOOR: f32 = 1.2;
const NOSE_WIDEST: f32 = 3.5;
const NOSTRILS: f32 = 0.7;
/// How long the door is, in cm: the same stretch at every rate, however
/// many sections that is.
const DOOR_CM: f32 = 0.9;
/// A door narrower than this is shut.
const DOOR_SHUT: f32 = 0.01;
/// Sound dies away faster in the soft, folded walls of the nose than in
/// the mouth: the width, in Hz, this gives its resonances.
const NOSE_LOSS_HZ: f32 = 120.0;
/// How much of the sound comes back from the nostrils.
const NOSTRIL_RETURN: f32 = 0.9;

/// Places a section's width is measured at. One alone would make the shape
/// jump as the tongue moves past the section's edges.
const MEASURES: usize = 4;

/// The narrowest a section gets, in cm²: what a shut mouth is.
const NARROWEST: f32 = 1e-4;

/// The sections a tube of `length_cm` has at `rate` steps a second, were
/// there no limit to them.
fn sections_of(length_cm: f32, rate: f32) -> usize {
    (length_cm * rate / SOUND_SPEED).round() as usize
}

/// The sections the tube of a mouth `length_cm` long has at `rate`.
pub(crate) fn sections(length_cm: f32, rate: f32) -> usize {
    sections_of(length_cm, rate).clamp(4, MAX_SECTIONS)
}

/// The width of `mouth` at `x` of the way from the voice box (0) to the
/// lips (1), in cm², were the tongue not touching the roof of the mouth.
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

/// How much of its width is left to section `i` of `n` by a tongue that
/// goes up to the roof of the mouth, 0 to 1. It goes by how far the place
/// is from the section, not from its middle, so it changes evenly as the
/// place moves and the section the place is in gets all of it.
fn touch_leaves(mouth: &Mouth, i: usize, n: usize) -> f32 {
    let (all, some) = TOUCH_REACH;
    let middle = (i as f32 + 0.5) / n as f32;
    if middle * mouth.length < VOICE_BOX_CM {
        // No tongue reaches down to the voice box.
        return 1.0;
    }
    let away = ((middle - mouth.touch).abs() - 0.5 / n as f32).max(0.0);
    let reached = ((some - away) / (some - all)).clamp(0.0, 1.0);
    // By ratio, not by amount: next to a narrow place a small amount is
    // a large change.
    (1.0 - mouth.shut).max(SHUT_LEAVES).powf(reached)
}

/// The width of the nose at `x` of the way from its door (0) to the
/// nostrils (1), in cm².
fn nose_area_at(x: f32) -> f32 {
    let wide = NOSE_WIDEST * (PI * x).sin().sqrt();
    let ends = NOSE_DOOR + (NOSTRILS - NOSE_DOOR) * x;
    wide.max(ends)
}

/// The open end of a pipe: low sound is thrown back into it, high sound
/// leaves it, the more so the wider the opening.
#[derive(Clone, Copy)]
struct OpenEnd {
    returned: f32,
    coef: f32,
    state: f32,
}

impl Default for OpenEnd {
    fn default() -> Self {
        Self {
            returned: 0.9,
            coef: 1.0,
            state: 0.0,
        }
    }
}

impl OpenEnd {
    /// An opening `area` cm² wide that throws `returned` of the low sound
    /// back, at `rate` steps a second.
    fn open(&mut self, area: f32, returned: f32, rate: f32) {
        self.returned = returned;
        // Sound whose wave is shorter than the opening leaves the pipe.
        let leaves_hz = (1.5 * SOUND_SPEED / (TAU * (area / PI).sqrt())).min(0.45 * rate);
        self.coef = 1.0 - (-TAU * leaves_hz / rate).exp();
    }

    /// Takes the sound that arrives at the end. Returns what flows out,
    /// and what goes back into the pipe.
    #[inline]
    fn step(&mut self, arriving: f32) -> (f32, f32) {
        let back = self.returned * self.state;
        self.state += self.coef * (arriving - self.state);
        (arriving + back, -back)
    }
}

/// A row of up to `N` sections with an open end. What comes in at its
/// first section is the business of whoever owns the pipe.
///
/// The two waves in it, the one going up to the open end and the one
/// coming back, are waves of flow, kept twice: now and next, which swap
/// every step. `now` in the methods says which of the two is current.
///
/// The fields stay in this order in memory: in the order the compiler
/// chose by itself, the largest choir was measured to cost a tenth more
/// at 44.1 kHz (and about the same at 48 and 96 kHz).
#[derive(Clone, Copy)]
#[repr(C)]
struct Pipe<const N: usize> {
    sections: usize,
    /// How much is thrown back between a section and the one before it:
    /// their difference in width over their sum. The first is unused.
    turn: [f32; N],
    up: [[f32; N]; 2],
    down: [[f32; N]; 2],
    /// The width of each section, in cm².
    area: [f32; N],
    /// What is left of the sound after a step along the walls.
    wall: f32,
    end: OpenEnd,
}

impl<const N: usize> Default for Pipe<N> {
    fn default() -> Self {
        Self {
            sections: 4,
            area: [1.0; N],
            turn: [0.0; N],
            up: [[0.0; N]; 2],
            down: [[0.0; N]; 2],
            wall: 1.0,
            end: OpenEnd::default(),
        }
    }
}

impl<const N: usize> Pipe<N> {
    /// Gives the pipe `n` sections of the widths `area_of` says, with
    /// walls that give its resonances a width of `loss_hz` at `rate`.
    ///
    /// The sound in it carries on. Where a section changes width, what is
    /// in it keeps its energy (flow squared over width) and no more: left
    /// as it is, the flow in a section that narrows would be that much
    /// more sound, and a mouth that shuts and opens would grow louder
    /// without end.
    fn shape(
        &mut self,
        now: usize,
        n: usize,
        (loss_hz, rate): (f32, f32),
        area_of: impl Fn(usize) -> f32,
    ) {
        let n = n.clamp(4, N);
        let last_was = self.area[self.sections - 1];
        let (up, down) = (&mut self.up[now], &mut self.down[now]);
        let mut before = 0.0;
        for i in 0..n {
            let area = area_of(i).max(NARROWEST);
            if i >= self.sections {
                // What joins the pipe is empty, whatever was left there
                // when it was last this long.
                (up[i], down[i]) = (0.0, 0.0);
            } else if area != self.area[i] {
                let kept = (area / self.area[i]).sqrt();
                up[i] *= kept;
                down[i] *= kept;
            }
            self.area[i] = area;
            self.turn[i] = if i == 0 {
                0.0
            } else {
                (before - area) / (before + area)
            };
            before = area;
        }
        // The open end remembers what flowed in the last section, which
        // may be another one now.
        self.end.state *= (self.area[n - 1] / last_was).sqrt();
        self.sections = n;
        self.wall = (-PI * loss_hz / rate).exp();
    }

    /// The energy of the sound in the pipe, in the measure that a
    /// section that changes width keeps.
    #[cfg(test)]
    fn energy(&self, now: usize) -> f32 {
        (0..self.sections)
            .map(|i| (self.up[now][i].powi(2) + self.down[now][i].powi(2)) / self.area[i])
            .sum()
    }

    /// Moves the sound one section on, everywhere but into the first
    /// section. Returns what flows out of the open end.
    #[inline]
    fn step(&mut self, now: usize) -> f32 {
        let n = self.sections;
        let wall = self.wall;
        let [a, b] = &mut self.up;
        let (up, next_up) = if now == 0 { (&*a, b) } else { (&*b, a) };
        let [a, b] = &mut self.down;
        let (down, next_down) = if now == 0 { (&*a, b) } else { (&*b, a) };
        let (up, down) = (&up[..n], &down[..n]);
        let turn = &self.turn[..n];
        let (next_up, next_down) = (&mut next_up[..n], &mut next_down[..n]);
        // Every place two sections meet, at once: none depends on another
        // within a step.
        let met = up[..n - 1].iter().zip(&down[1..]).zip(&turn[1..]);
        let moved = next_up[1..].iter_mut().zip(&mut next_down[..n - 1]);
        for (((&rising, &falling), &turn), (on, back)) in met.zip(moved) {
            let turned = turn * (rising + falling);
            *on = wall * (rising - turned);
            *back = wall * (falling + turned);
        }
        let (out, back) = self.end.step(up[n - 1]);
        next_down[n - 1] = wall * back;
        out
    }

    fn silence(&mut self) {
        self.up = [[0.0; N]; 2];
        self.down = [[0.0; N]; 2];
        self.end.state = 0.0;
    }

    #[cfg(test)]
    fn is_silent(&self) -> bool {
        let waves = self.up.iter().chain(&self.down).flatten();
        self.end.state == 0.0 && waves.copied().all(|v| v == 0.0)
    }

    /// Whether the sound in the pipe is still numbers.
    fn is_sound(&self, now: usize) -> bool {
        let n = self.sections;
        let waves = self.up[now][..n].iter().chain(&self.down[now][..n]);
        self.end.state.is_finite() && waves.copied().all(f32::is_finite)
    }
}

/// How near the width it glides to a section counts as there, and the
/// tube's length likewise: as the logarithm of their ratio.
const ARRIVED: f32 = 0.004;
/// How wide a mouth that is let go is at once, in cm²: a crack
/// ([`Tube::glide`]).
const CRACK: f32 = 0.2;

/// How much of the way a tube gets in one [`Tube::glide`], 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Glide {
    /// From the shape of one vowel to that of the next.
    pub moves: f32,
    /// Open again after a consonant.
    pub lets_go: f32,
}

impl Glide {
    pub const AT_ONCE: Self = Self {
        moves: 1.0,
        lets_go: 1.0,
    };
}

/// A throat and mouth with the nose that branches off it.
#[derive(Clone, Copy)]
pub(crate) struct Tube {
    mouth: Pipe<MAX_SECTIONS>,
    /// The tube on its way from one mouth to the next ([`Tube::glide`]):
    /// how long it is now, in cm, how wide each section would be with
    /// nothing shutting the mouth, in cm², and how much of that a
    /// consonant leaves it. A tube that has no shape yet has no length.
    length: f32,
    open: [f32; MAX_SECTIONS],
    kept: [f32; MAX_SECTIONS],
    /// Stepped only while its door is open.
    nose: Pipe<MAX_NOSE>,
    /// What the voice box throws back: the sound that came down to it,
    /// dulled ([`VOICE_BOX_DULLS_HZ`]), and how much of each new sample
    /// that takes in.
    thrown_back: f32,
    dulls: f32,
    door_open: bool,
    /// The door to the nose lies between this section of the mouth and
    /// the one before it.
    door_at: usize,
    /// The section a hiss is let in at, and how much of it goes in there
    /// and how much straight out between the lips.
    hiss_at: usize,
    hiss_in: f32,
    hiss_out: f32,
    /// Which of the two sets of waves is the current one.
    now: bool,
}

impl Default for Tube {
    fn default() -> Self {
        Self {
            mouth: Pipe::default(),
            length: 0.0,
            open: [1.0; MAX_SECTIONS],
            kept: [1.0; MAX_SECTIONS],
            nose: Pipe::default(),
            thrown_back: 0.0,
            dulls: 0.0,
            door_open: false,
            door_at: 0,
            hiss_at: 0,
            hiss_in: 0.0,
            hiss_out: 0.0,
            now: false,
        }
    }
}

/// `share` of the way from `was` to `goal`, by ratio, and whether that is
/// there.
fn glided(was: f32, goal: f32, share: f32) -> (f32, bool) {
    let far = (goal / was).ln();
    if far.abs() <= ARRIVED {
        (goal, true)
    } else {
        (was * (far * share).exp(), false)
    }
}

/// What each of `n` sections holds where each of `had` held `was`: the
/// same at the same place along a tube of another number of sections.
fn stretched(was: &[f32; MAX_SECTIONS], had: usize, n: usize) -> [f32; MAX_SECTIONS] {
    let mut now = *was;
    for (i, now) in now[..n].iter_mut().enumerate() {
        let place = ((i as f32 + 0.5) / n as f32 * had as f32 - 0.5).max(0.0);
        let (before, after) = (place as usize, (place as usize + 1).min(had - 1));
        *now = was[before] + (was[after] - was[before]) * place.fract();
    }
    now
}

impl Tube {
    /// Gives the tube the shape of `mouth` at once, at `rate` steps a
    /// second. The sound in it carries on, also when the tube gets longer
    /// or shorter.
    pub fn shape(&mut self, mouth: &Mouth, rate: f32) {
        self.glide(mouth, Glide::AT_ONCE, rate);
    }

    /// How wide each section of the tube is now, in cm².
    #[cfg(test)]
    pub fn widths(&self) -> &[f32] {
        &self.mouth.area[..self.mouth.sections]
    }

    /// Moves the tube on from the shape it has to that of `mouth`, as
    /// much of the way as `pace` says, and says whether it is there. A
    /// tube without a shape takes it at once.
    ///
    /// What glides is the width of each section, by ratio, and the
    /// length: every resonance then moves evenly from where it was to
    /// where it belongs. A mouth that moves by its own measures does not
    /// do that: its tongue slides along, and the third resonance of "ee"
    /// on the way to "ah" falls far below both.
    ///
    /// That is the shape of the vowel. What a consonant does to it is
    /// kept apart: a tongue up at the roof of the mouth (`shut`) and
    /// lips that close (`lips_shut`). They narrow the tube on time, as
    /// far as they are asked to at once, so that a consonant is what it
    /// is for as long as it lasts however short. Let go, the tube is a
    /// [`CRACK`] wide at once, which is the burst of a stop, and opens
    /// from there at a pace of its own.
    pub fn glide(&mut self, mouth: &Mouth, pace: Glide, rate: f32) -> bool {
        let now = usize::from(self.now);
        let at_once = self.length == 0.0 || pace == Glide::AT_ONCE;
        let had = self.mouth.sections;
        let (length, mut there) = if at_once {
            (mouth.length, true)
        } else {
            glided(self.length, mouth.length, pace.moves)
        };
        self.length = length;
        let n = sections(length, rate);
        if !at_once && n != had {
            self.open = stretched(&self.open, had, n);
            self.kept = stretched(&self.kept, had, n);
        }
        let asked = Mouth { length, ..*mouth };
        // What a consonant leaves of the lips, as it does of the width
        // under the tongue ([`touch_leaves`]).
        let lips_left = (1.0 - asked.lips_shut).max(SHUT_LEAVES);
        let closed = Mouth {
            lips: asked.lips * lips_left,
            ..asked
        };
        let mut widths = [0.0; MAX_SECTIONS];
        for (i, width) in widths[..n].iter_mut().enumerate() {
            let measured = |mouth: &Mouth| {
                let at = |m: usize| (i * MEASURES + m) as f32 + 0.5;
                let areas = (0..MEASURES).map(|m| area_at(mouth, at(m) / (n * MEASURES) as f32));
                areas.sum::<f32>() / MEASURES as f32
            };
            let open = measured(&asked).max(NARROWEST);
            let lips = if asked.lips_shut > 0.0 {
                measured(&closed) / open
            } else {
                1.0
            };
            let kept = lips * touch_leaves(&asked, i, n);
            if at_once {
                (self.open[i], self.kept[i]) = (open, kept);
            } else {
                let (now, arrived) = glided(self.open[i], open, pace.moves);
                self.open[i] = now;
                there &= arrived;
                if kept <= self.kept[i] {
                    self.kept[i] = kept;
                } else {
                    let crack = (CRACK / now).min(kept);
                    let (now, arrived) = glided(self.kept[i].max(crack), kept, pace.lets_go);
                    self.kept[i] = now;
                    there &= arrived;
                }
            }
            *width = self.open[i] * self.kept[i];
        }
        self.mouth
            .shape(now, n, (WALL_LOSS_HZ, rate), |i: usize| widths[i]);
        self.dulls = 1.0 - (-TAU * VOICE_BOX_DULLS_HZ / rate).exp();
        // The opening is as wide as the lips are by now.
        let lips = widths[n - 1];
        let returned = 0.98 - 0.18 * (lips / 5.0).min(1.0);
        self.mouth.end.open(lips, returned, rate);

        // A hiss forms where the air comes out of a narrow place: in the
        // first section in front of the tongue that the tongue leaves
        // alone, and with no tongue up, at the lips, where it goes
        // straight out. It brings the same energy whatever the width of
        // the section it enters, which for a flow is the root of the
        // width: a hiss let into a narrow section as it is would be a
        // bang once the section opens.
        if mouth.shut > 0.0 {
            let in_front = |&i: &usize| {
                (i as f32 + 0.5) / n as f32 > mouth.touch && touch_leaves(&asked, i, n) == 1.0
            };
            self.hiss_at = (0..n).find(in_front).unwrap_or(n - 1);
            self.hiss_in = self.mouth.area[self.hiss_at].sqrt();
            self.hiss_out = 0.0;
        } else {
            (self.hiss_in, self.hiss_out) = (0.0, 1.0);
        }

        self.door_at = (NOSE_AT * n as f32) as usize;
        let door = NOSE_DOOR * mouth.nose.clamp(0.0, 1.0);
        let open = door >= DOOR_SHUT;
        if open {
            // The door is the first stretch of the nose, and as wide as
            // it stands open.
            let nose = sections_of(NOSE_CM, rate);
            let door_sections = sections_of(DOOR_CM, rate).max(1);
            let width = |i: usize| {
                if i < door_sections {
                    door
                } else {
                    nose_area_at((i as f32 + 0.5) / nose as f32)
                }
            };
            self.nose.shape(now, nose, (NOSE_LOSS_HZ, rate), width);
            self.nose.end.open(NOSTRILS, NOSTRIL_RETURN, rate);
        } else if self.door_open {
            // What is left in a nose that is shut is never heard.
            self.nose.silence();
        }
        self.door_open = open;
        there
    }

    /// Lets `input` in at the voice box and `hiss` in where the air leaves
    /// the narrow place of the mouth, and moves the sound one section
    /// on. Returns what flows out between the lips and from the nose.
    #[inline]
    pub fn step(&mut self, input: f32, hiss: f32) -> f32 {
        let now = usize::from(self.now);
        let next = 1 - now;
        let mut out = self.mouth.step(now);
        let mouth = &mut self.mouth;
        self.thrown_back += self.dulls * (mouth.down[now][0] - self.thrown_back);
        mouth.up[next][0] = mouth.wall * (VOICE_BOX_RETURN * self.thrown_back + input);
        if self.door_open {
            out += self.nose.step(now);
            // Three ways meet at the door: from the throat, from the
            // mouth and from the nose. The pressure there is one, and
            // what flows in flows out: each way gets its width's share
            // of the pressure, less what it brought.
            let (nose, at) = (&mut self.nose, self.door_at);
            let (rising, falling, from_nose) = (
                mouth.up[now][at - 1],
                mouth.down[now][at],
                nose.down[now][0],
            );
            let (behind, ahead, door) = (mouth.area[at - 1], mouth.area[at], nose.area[0]);
            let pressure = 2.0 * (rising + falling + from_nose) / (behind + ahead + door);
            mouth.down[next][at - 1] = mouth.wall * (behind * pressure - rising);
            mouth.up[next][at] = mouth.wall * (ahead * pressure - falling);
            nose.up[next][0] = nose.wall * (door * pressure - from_nose);
        }
        mouth.up[next][self.hiss_at] += hiss * self.hiss_in;
        self.now = !self.now;
        out + hiss * self.hiss_out
    }

    /// Clears a tube whose sound is not a number any more, which would
    /// never recover by itself.
    pub fn settle(&mut self) {
        let now = usize::from(self.now);
        let sound = self.mouth.is_sound(now) && self.thrown_back.is_finite();
        if !(sound && (!self.door_open || self.nose.is_sound(now))) {
            self.silence();
        }
    }

    pub fn silence(&mut self) {
        self.mouth.silence();
        self.nose.silence();
        self.thrown_back = 0.0;
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::devices::choir::vowels::TOUCH_AT_REST;

    /// How strongly `hz` is present in `signal`.
    fn power_at(signal: &[f32], hz: f32, rate: f32) -> f64 {
        let w = TAU * hz / rate;
        let (mut re, mut im) = (0.0f64, 0.0f64);
        for (i, &x) in signal.iter().enumerate() {
            re += f64::from(x) * f64::from((w * i as f32).cos());
            im += f64::from(x) * f64::from((w * i as f32).sin());
        }
        re * re + im * im
    }

    /// The frequencies between `from` and `to` at which a tube of this
    /// shape rings most, lowest first: its resonances.
    pub(crate) fn resonances(mouth: &Mouth, rate: f32, from: f32, to: f32) -> Vec<f32> {
        let mut tube = Tube::default();
        tube.shape(mouth, rate);
        rings_at(tube, rate, from, to)
    }

    /// The resonances of `tube` as it is, see [`resonances`].
    fn rings_at(mut tube: Tube, rate: f32, from: f32, to: f32) -> Vec<f32> {
        tube.silence();
        let ring: Vec<f32> = (0..(rate * 0.3) as usize)
            .map(|i| tube.step(if i == 0 { 1.0 } else { 0.0 }, 0.0))
            .collect();
        let strength = |hz: f32| power_at(&ring, hz, rate);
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
            lips_shut: 0.0,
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
    fn the_high_resonances_of_a_pipe_ring_less_than_its_low_ones_at_every_rate() {
        // A narrow pipe loses little at its open end, so what is lost is
        // lost at the voice box and along the walls.
        for rate in [44100.0, 48000.0, 96000.0] {
            let mut tube = Tube::default();
            tube.shape(&pipe(17.5), rate);
            let ring: Vec<f32> = (0..(rate * 0.3) as usize)
                .map(|i| tube.step(if i == 0 { 1.0 } else { 0.0 }, 0.0))
                .collect();
            let found = resonances(&pipe(17.5), rate, 100.0, 8000.0);
            assert!(found.len() >= 7, "{found:?}");
            let strength = |hz: f32| power_at(&ring, hz, rate);
            let (first, fifth, seventh) =
                (strength(found[0]), strength(found[4]), strength(found[6]));
            let told = format!("at {rate}: {first}, {fifth} at {} Hz, {seventh}", found[4]);
            assert!(fifth < 0.2 * first, "{told}");
            assert!(seventh < 0.7 * fifth, "{told}");
        }
    }

    #[test]
    fn a_tube_that_is_silenced_is_thrown_nothing_back() {
        let mut tube = Tube::default();
        tube.shape(&pipe(17.5), 48000.0);
        for _ in 0..100 {
            tube.step(1.0, 0.0);
        }
        tube.silence();
        assert!((0..100).all(|_| tube.step(0.0, 0.0) == 0.0));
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
        // The longest mouth of the choir fits at the highest rate.
        assert!(sections_of(18.2, TUBE_RATE.1) <= MAX_SECTIONS);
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

    fn hummed() -> Mouth {
        Mouth {
            nose: 1.0,
            ..shut_at_the_lips()
        }
    }

    #[test]
    fn a_nose_rings_out_at_every_rate() {
        for rate in [TUBE_RATE.0, 48000.0, TUBE_RATE.1] {
            let mut tube = Tube::default();
            tube.shape(&hummed(), rate);
            tube.step(1.0, 0.0);
            let mut loudest = 0.0f32;
            for _ in 0..rate as usize {
                loudest = loudest.max(tube.step(0.0, 0.0).abs());
            }
            let late: f32 = (0..480).map(|_| tube.step(0.0, 0.0).abs()).sum();
            assert!(loudest < 2.0, "{loudest} at {rate}");
            assert!(late < 1e-6, "{late} at {rate}");
        }
    }

    #[test]
    fn a_nose_that_shuts_is_emptied_and_stepped_no_more() {
        let mut tube = Tube::default();
        tube.shape(&hummed(), 48000.0);
        for _ in 0..200 {
            tube.step(1.0, 0.0);
        }
        assert!(!tube.nose.is_silent());
        // Nearly shut is shut: a door that glides to nothing gets there.
        let nearly = Mouth {
            nose: 0.5 * DOOR_SHUT / NOSE_DOOR,
            ..hummed()
        };
        tube.shape(&nearly, 48000.0);
        assert!(!tube.door_open && tube.nose.is_silent());
        for _ in 0..200 {
            tube.step(1.0, 0.0);
        }
        assert!(tube.nose.is_silent());
        // And it opens again with nothing in it.
        tube.shape(&hummed(), 48000.0);
        assert!(tube.door_open && tube.nose.is_silent());
    }

    #[test]
    fn a_nose_that_gets_longer_starts_empty_where_it_grew() {
        let mut tube = Tube::default();
        tube.shape(&hummed(), TUBE_RATE.1);
        for _ in 0..500 {
            tube.step(1.0, 0.0);
        }
        tube.shape(&hummed(), TUBE_RATE.0);
        for _ in 0..TUBE_RATE.0 as usize {
            tube.step(0.0, 0.0);
        }
        tube.shape(&hummed(), TUBE_RATE.1);
        let loudest = (0..2000).fold(0.0f32, |most, _| most.max(tube.step(0.0, 0.0).abs()));
        assert!(loudest < 1e-6, "{loudest}");
    }

    #[test]
    fn a_sound_in_the_nose_that_is_not_a_number_is_cleared() {
        let mut tube = Tube::default();
        tube.shape(&hummed(), 48000.0);
        tube.step(1.0, 0.0);
        tube.nose.end.state = f32::INFINITY;
        tube.settle();
        assert!(tube.nose.is_silent() && tube.mouth.is_silent());
        tube.nose.up[0][3] = f32::NAN;
        tube.nose.up[1][3] = f32::NAN;
        tube.settle();
        assert!((0..100).all(|_| tube.step(0.0, 0.0) == 0.0));
    }

    #[test]
    fn a_mouth_that_moves_as_fast_as_it_can_adds_no_sound() {
        // A section that narrows under the sound in it would hold more
        // sound if its flow were left as it is, and a mouth that shuts
        // and opens over and over would grow louder without end.
        let open = Mouth::default();
        let moves = [
            Mouth { shut: 1.0, ..open },
            Mouth { lips: 0.0, ..open },
            Mouth { nose: 1.0, ..open },
            hummed(),
            Mouth {
                tongue: 0.8,
                gap: 0.05,
                length: 15.0,
                ..open
            },
            // The last section is another one and another width at once.
            Mouth {
                lips: 0.0,
                length: 15.0,
                ..open
            },
            Mouth {
                touch: 0.97,
                shut: 1.0,
                length: 15.0,
                ..open
            },
            Mouth {
                lips: 0.05,
                length: 16.8,
                ..open
            },
        ];
        for (which, other) in moves.iter().enumerate() {
            for every in [2, 7, 16, 60, 64, 128] {
                let mut tube = Tube::default();
                tube.shape(&open, 48000.0);
                let mut loudest = 0.0f32;
                for i in 0..48000 {
                    if i % every == 0 {
                        let to = if (i / every) % 2 == 0 { other } else { &open };
                        tube.shape(to, 48000.0);
                    }
                    let click = if i == 0 { 1.0 } else { 0.0 };
                    loudest = loudest.max(tube.step(click, 0.0).abs());
                }
                assert!(loudest < 4.0, "move {which} every {every}: {loudest}");
                assert!(loudest > 0.0, "move {which} every {every}");
            }
        }
    }

    #[test]
    fn the_sound_changes_evenly_as_the_tongue_moves_along_the_roof() {
        let narrowed = |touch: f32| Mouth {
            touch,
            shut: 0.95,
            ..Mouth::default()
        };
        for rate in [TUBE_RATE.0, 48000.0, TUBE_RATE.1] {
            let out = |touch: f32| {
                let mut tube = Tube::default();
                tube.shape(&narrowed(touch), rate);
                (0..2400)
                    .map(|i| tube.step(if i == 0 { 1.0 } else { 0.0 }, 0.0).powi(2))
                    .sum::<f32>()
            };
            let mut before = out(0.7);
            for step in 1..=250 {
                let now = out(0.7 + step as f32 * 0.001);
                let ratio = now / before;
                // The flip of a section from narrow to wide, which is
                // what one measure a section gave, was a quarter.
                assert!(
                    (0.83..1.2).contains(&ratio),
                    "{ratio} at step {step}, {rate}"
                );
                before = now;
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
        (from..to)
            .step_by(100)
            .map(|hz| power_at(&hissed, hz as f32, rate))
            .sum()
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
    fn a_hiss_forms_in_front_of_the_tongue_or_else_at_the_lips() {
        let mut tube = Tube::default();
        for rate in [TUBE_RATE.0, 44100.0, 48000.0, 96000.0, TUBE_RATE.1] {
            for touch in [0.62, 0.8, 0.89, 0.93] {
                for (shut, lips) in [(0.3, 0.3), (0.95, 0.5), (1.0, 5.0), (1.0, 0.0)] {
                    let touched = Mouth {
                        touch,
                        shut,
                        lips,
                        ..Mouth::default()
                    };
                    tube.shape(&touched, rate);
                    let (n, at) = (tube.mouth.sections, tube.hiss_at);
                    let told = format!("{touch}, {shut}, {lips} at {rate}");
                    // In front of the touch, near it, and in a section
                    // the tongue leaves as wide as the vowel has it.
                    assert!((at as f32 + 0.5) / n as f32 > touch, "{told}");
                    assert!(at as f32 / n as f32 - touch < 0.12, "{told}");
                    assert!(
                        at == n - 1 || touch_leaves(&touched, at, n) == 1.0,
                        "{told}"
                    );
                    assert_eq!(tube.hiss_out, 0.0, "{told}");
                    assert_eq!(tube.hiss_in, tube.mouth.area[at].sqrt(), "{told}");
                }
            }
            tube.shape(&shut_at_the_lips(), rate);
            assert_eq!((tube.hiss_in, tube.hiss_out), (0.0, 1.0));
        }
    }

    /// The loudest a tube gets when a steady hiss is let into the mouth
    /// `held` for 50 ms and the mouth then opens to a vowel over
    /// `opens_ms`.
    fn burst_of_hiss(held: &Mouth, opens_ms: f32, rate: f32) -> f32 {
        let (mut tube, mut random) = (Tube::default(), 1u32);
        let open = Mouth::default();
        tube.shape(held, rate);
        let (holds, opens) = ((0.05 * rate) as usize, (opens_ms / 1000.0 * rate) as usize);
        let mut loudest = 0.0f32;
        for i in 0..holds + opens + (0.05 * rate) as usize {
            if i >= holds && i % 16 == 0 {
                let opened = ((i - holds) as f32 / opens as f32).min(1.0);
                tube.shape(&held.toward(&open, opened), rate);
            }
            let white = crate::dsp::next_random(&mut random) as f32 / u32::MAX as f32 - 0.5;
            loudest = loudest.max(tube.step(0.0, white).abs());
        }
        loudest
    }

    #[test]
    fn a_hiss_in_a_mouth_that_opens_is_no_bang() {
        // The same hiss through the open vowel reaches about 2.
        let open = Mouth::default();
        let stops = [
            Mouth { lips: 0.0, ..open },
            Mouth {
                touch: 0.9,
                shut: 1.0,
                ..open
            },
            Mouth {
                touch: 0.8,
                shut: 1.0,
                ..open
            },
            Mouth {
                touch: 0.62,
                shut: 1.0,
                ..open
            },
        ];
        for rate in [TUBE_RATE.0, 44100.0, 48000.0, 96000.0] {
            for (which, stop) in stops.iter().enumerate() {
                for opens_ms in [5.0, 15.0, 30.0] {
                    let loudest = burst_of_hiss(stop, opens_ms, rate);
                    assert!(
                        loudest < 8.0,
                        "stop {which} over {opens_ms} ms at {rate}: {loudest}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_hiss_is_heard_also_where_it_forms_at_the_door_of_an_open_nose() {
        let mut tube = Tube::default();
        let mut found = 0;
        for step in 0..150 {
            let touched = Mouth {
                touch: 0.35 + step as f32 * 0.001,
                shut: 0.95,
                nose: 1.0,
                ..Mouth::default()
            };
            tube.silence();
            tube.shape(&touched, 48000.0);
            if tube.hiss_at != tube.door_at {
                continue;
            }
            found += 1;
            let out: f32 = (0..2000)
                .map(|i| tube.step(0.0, (i % 7) as f32 - 3.0).abs())
                .sum();
            assert!(out > 1.0, "{out} at step {step}");
        }
        assert!(found > 0);
    }

    #[test]
    fn a_tongue_that_shuts_the_mouth_shuts_a_section_at_every_rate_and_length() {
        let mut tube = Tube::default();
        for rate in [TUBE_RATE.0, 44100.0, 48000.0, 96000.0, TUBE_RATE.1] {
            for length in [14.0, 15.4, 17.2, 18.2] {
                for step in 0..=160 {
                    let shut = Mouth {
                        touch: 0.2 + step as f32 * 0.005,
                        shut: 1.0,
                        length,
                        ..Mouth::default()
                    };
                    tube.shape(&shut, rate);
                    let n = tube.mouth.sections;
                    let narrowest = tube.mouth.area[..n]
                        .iter()
                        .copied()
                        .fold(f32::INFINITY, f32::min);
                    assert!(
                        narrowest <= 1.01 * NARROWEST,
                        "{shut:?} at {rate}: {narrowest}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_door_that_stands_part_open_adds_no_sound() {
        // Where the three ways meet, what flows in flows out, whatever
        // the width of the door.
        for nose in [0.03, 0.1, 0.3, 0.6, 1.0] {
            for rate in [TUBE_RATE.0, 48000.0, TUBE_RATE.1] {
                let mut tube = Tube::default();
                tube.shape(&Mouth { nose, ..hummed() }, rate);
                tube.step(1.0, 0.0);
                let energy = |tube: &Tube| {
                    let now = usize::from(tube.now);
                    tube.mouth.energy(now) + tube.nose.energy(now)
                };
                let began = energy(&tube);
                for i in 0..2000 {
                    tube.step(0.0, 0.0);
                    let now = energy(&tube);
                    assert!(
                        now <= began * 1.001,
                        "{nose} at {rate}, step {i}: {now} of {began}"
                    );
                }
            }
        }
    }

    #[test]
    fn the_nose_fits_its_sections_at_every_rate() {
        assert!(sections_of(NOSE_CM, TUBE_RATE.1) <= MAX_NOSE);
        assert!(sections_of(NOSE_CM, TUBE_RATE.0) >= 8);
    }

    /// A tenor's "ee" and "ah".
    fn ee_and_ah() -> (Mouth, Mouth) {
        use crate::devices::choir::lyrics::Sound;
        use crate::devices::choir::vowels::Voices;
        let mouth = |sound| Voices::Tenors.mouth(sound, 52.0, 164.8);
        (mouth(Sound::I), mouth(Sound::Ah))
    }

    const RATES: [f32; 3] = [44100.0, 48000.0, 96000.0];
    /// A glide so slow that one of it leaves everything about where it
    /// was, but for what happens at once.
    const HARDLY: Glide = Glide {
        moves: 0.001,
        lets_go: 0.001,
    };

    fn shaped(mouth: &Mouth, rate: f32) -> Tube {
        let mut tube = Tube::default();
        tube.shape(mouth, rate);
        tube
    }

    /// `tube` after every one of `steps` glides to `mouth`.
    fn gliding(
        tube: &mut Tube,
        mouth: &Mouth,
        moves: f32,
        (steps, rate): (usize, f32),
    ) -> Vec<Tube> {
        let pace = Glide {
            moves,
            lets_go: moves,
        };
        (0..steps)
            .map(|_| {
                tube.glide(mouth, pace, rate);
                *tube
            })
            .collect()
    }

    #[test]
    fn every_resonance_of_a_gliding_tube_goes_straight_to_where_it_belongs() {
        let (ee, ah) = ee_and_ah();
        for rate in RATES {
            let rings = |tube: Tube| rings_at(tube, rate, 150.0, 3000.0);
            let mut tube = shaped(&ee, rate);
            let (from, to) = (rings(tube), resonances(&ah, rate, 150.0, 3000.0));
            assert_eq!((from.len(), to.len()), (3, 3), "{from:?} {to:?}");
            // What the glide is for: a third of the way by the mouth's own
            // measures, the third resonance is far below both ends.
            let by_measures = resonances(&ee.toward(&ah, 1.0 / 3.0), rate, 150.0, 3000.0);
            assert!(
                by_measures[2] < from[2].min(to[2]) - 200.0,
                "{by_measures:?}"
            );
            let mut last = from.clone();
            for (step, tube) in gliding(&mut tube, &ah, 0.2, (12, rate))
                .into_iter()
                .enumerate()
            {
                let now = rings(tube);
                assert_eq!(now.len(), 3, "{rate} {step}: {now:?}");
                for i in 0..3 {
                    // Never back, and never far past either end.
                    let (low, high) = (from[i].min(to[i]) - 60.0, from[i].max(to[i]) + 60.0);
                    assert!((low..=high).contains(&now[i]), "{rate} {step}: {now:?}");
                    let onward = (now[i] - last[i]) * (to[i] - from[i]).signum();
                    assert!(onward >= -30.0, "{rate} {step}: {last:?} then {now:?}");
                }
                last = now;
            }
            for i in 0..3 {
                assert!((last[i] - to[i]).abs() < 0.1 * (to[i] - from[i]).abs() + 30.0);
            }
        }
    }

    #[test]
    fn a_gliding_tube_arrives_exactly_and_says_so_at_every_rate_and_length() {
        let (ee, ah) = ee_and_ah();
        // A smaller voice: the tube gets shorter on the way, by sections.
        let small = Mouth { length: 14.6, ..ah };
        let pace = Glide {
            moves: 0.1,
            lets_go: 0.2,
        };
        for rate in RATES {
            for (from, to) in [(ee, ah), (ah, ee), (ee, small), (small, ee)] {
                let mut tube = Tube::default();
                assert!(tube.glide(&from, pace, rate), "a new tube is there at once");
                assert_eq!(tube.widths(), shaped(&from, rate).widths());

                assert!(!tube.glide(&to, pace, rate), "{rate}");
                let steps = (0..400)
                    .take_while(|_| !tube.glide(&to, pace, rate))
                    .count();
                assert!((20..399).contains(&steps), "{rate}: {steps}");
                assert_eq!(tube.widths(), shaped(&to, rate).widths(), "{rate}");
                assert!(tube.glide(&to, pace, rate), "and stays");
            }
        }
    }

    #[test]
    fn a_tube_that_gets_shorter_keeps_its_shape_on_the_way() {
        // Nothing but the length changes, and a tongue is up: what is
        // open and what is shut stay where they are along the tube.
        let (_, ah) = ee_and_ah();
        let long = Mouth {
            touch: 0.6,
            shut: 0.8,
            ..ah
        };
        let small = Mouth {
            length: 14.6,
            ..long
        };
        for rate in RATES {
            let mut tube = shaped(&long, rate);
            let mut counts = vec![tube.widths().len()];
            let mut was = tube;
            for tube in gliding(&mut tube, &small, 0.02, (300, rate)) {
                let (had, n) = (was.widths().len(), tube.widths().len());
                if n != had {
                    counts.push(n);
                    // Each width is what the longer tube had at its place,
                    // as near as a glide of a fiftieth leaves it. The
                    // first sections are the voice box, which is as long
                    // as it is in every tube.
                    let fixed = (VOICE_BOX_CM / long.length * had as f32).ceil() as usize + 1;
                    for (i, &width) in tube.widths().iter().enumerate().skip(fixed) {
                        let place = (i as f32 + 0.5) / n as f32 * had as f32 - 0.5;
                        let near = [place.floor(), place.ceil()]
                            .map(|at| was.widths()[(at.max(0.0) as usize).min(had - 1)]);
                        let (low, high) = (near[0].min(near[1]), near[0].max(near[1]));
                        assert!(
                            (0.9 * low..=1.1 * high).contains(&width),
                            "{rate}, {had} to {n}, section {i}: {width} not {low} to {high}"
                        );
                    }
                }
                was = tube;
            }
            assert!(counts.len() >= 3, "{rate}, section by section: {counts:?}");
            assert!(counts.windows(2).all(|pair| pair[1] + 1 == pair[0]));
            gliding(&mut tube, &small, 0.02, (300, rate));
            assert_eq!(tube.widths(), shaped(&small, rate).widths());
        }
    }

    /// The mouths of consonants in the mouth of `vowel`: by the tongue,
    /// from a touch that lets the voice by to one that shuts, and by the
    /// lips.
    fn consonants(vowel: Mouth) -> Vec<Mouth> {
        let tongue =
            [(0.89, 0.5), (0.89, 0.8), (0.8, 0.95), (0.62, 1.0)].map(|(touch, shut)| Mouth {
                touch,
                shut,
                ..vowel
            });
        let lips = [0.5, 0.9, 1.0].map(|lips_shut| Mouth { lips_shut, ..vowel });
        tongue.into_iter().chain(lips).collect()
    }

    #[test]
    fn a_consonant_narrows_the_tube_at_once_whatever_the_vowel_and_the_rate() {
        let (ee, ah) = ee_and_ah();
        let same = |a: f32, b: f32| (a - b).abs() <= 1e-5 * b;
        for rate in RATES {
            for vowel in [ee, ah] {
                for consonant in consonants(vowel) {
                    let mut tube = shaped(&vowel, rate);
                    assert!(
                        tube.glide(&consonant, HARDLY, rate),
                        "nothing is left to do"
                    );
                    let asked = shaped(&consonant, rate);
                    let widths = tube.widths().iter().zip(asked.widths());
                    assert!(
                        widths.clone().all(|(&a, &b)| same(a, b)),
                        "{rate} {widths:?}"
                    );
                    assert!(same(tube.mouth.end.coef, asked.mouth.end.coef));
                }
            }
        }
    }

    #[test]
    fn a_consonant_in_the_mouth_of_another_vowel_is_formed_while_the_vowel_glides() {
        let (ee, ah) = ee_and_ah();
        for rate in RATES {
            let (was, vowel) = (shaped(&ee, rate), shaped(&ah, rate));
            for consonant in consonants(ah) {
                let mut tube = was;
                assert!(!tube.glide(&consonant, HARDLY, rate));
                let asked = shaped(&consonant, rate);
                for (i, &width) in tube.widths().iter().enumerate() {
                    // Of the width the tube still has, what the consonant
                    // leaves of the vowel it is asked in.
                    let left = asked.widths()[i] / vowel.widths()[i];
                    let most = (was.widths()[i] * left).max(NARROWEST);
                    assert!(
                        width <= 1.01 * most,
                        "{rate} {consonant:?} section {i}: {width}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_mouth_that_is_let_go_is_a_crack_wide_at_once_and_opens_at_its_own_pace() {
        let (ee, ah) = ee_and_ah();
        let front = |tube: &Tube| {
            let front = &tube.widths()[tube.widths().len() - 5..];
            front.iter().copied().fold(f32::MAX, f32::min)
        };
        for rate in RATES {
            for vowel in [ee, ah] {
                let shuts = [
                    Mouth {
                        touch: 0.89,
                        shut: 1.0,
                        ..vowel
                    },
                    Mouth {
                        lips_shut: 1.0,
                        ..vowel
                    },
                ];
                // Shut from the vowel, or from the first: a tube that
                // begins shut knows what it opens to all the same.
                let begun = shuts.map(|shut| (shut, shaped(&shut, rate)));
                let shut_later = shuts.map(|shut| {
                    let mut tube = shaped(&vowel, rate);
                    tube.glide(&shut, HARDLY, rate);
                    (shut, tube)
                });
                for (_, mut tube) in begun.into_iter().chain(shut_later) {
                    let open = front(&shaped(&vowel, rate));
                    assert!(front(&tube) <= 1.01 * NARROWEST);

                    // As far as a crack in one step, and no further.
                    assert!(!tube.glide(&vowel, HARDLY, rate));
                    let let_go = front(&tube);
                    let crack = CRACK.min(open);
                    assert!(
                        (0.99 * crack..1.1 * crack).contains(&let_go),
                        "{rate}: {let_go}"
                    );

                    // From there by `lets_go`, not by `moves`.
                    let mut slow = tube;
                    let quick = Glide {
                        lets_go: 0.5,
                        ..HARDLY
                    };
                    assert!(!tube.glide(&vowel, quick, rate));
                    let opening = front(&tube);
                    assert!(
                        opening > 1.4 * let_go && opening <= 1.01 * open,
                        "{rate}: {opening}"
                    );
                    slow.glide(
                        &vowel,
                        Glide {
                            moves: 0.5,
                            ..HARDLY
                        },
                        rate,
                    );
                    assert!(front(&slow) < 1.01 * let_go, "{rate}: {}", front(&slow));
                }
            }
        }
    }

    #[test]
    fn a_stop_that_is_let_go_into_a_hiss_goes_no_wider_than_the_hiss() {
        // In "ee" the tongue is up where the mouth is narrow, and a crack
        // is wider than the hiss.
        let (ee, ah) = ee_and_ah();
        let stops = [ee, ah].map(|vowel| Mouth {
            touch: 0.8,
            shut: 1.0,
            ..vowel
        });
        for (rate, stop) in RATES
            .into_iter()
            .flat_map(|rate| stops.map(|stop| (rate, stop)))
        {
            let hiss = Mouth { shut: 0.95, ..stop };
            let mut tube = shaped(&stop, rate);
            let asked = shaped(&hiss, rate);
            for _ in 0..200 {
                tube.glide(
                    &hiss,
                    Glide {
                        moves: 0.1,
                        lets_go: 0.3,
                    },
                    rate,
                );
                let wider = tube
                    .widths()
                    .iter()
                    .zip(asked.widths())
                    .all(|(now, asked)| *now <= 1.001 * asked);
                assert!(wider, "{rate}");
            }
            assert_eq!(tube.widths(), asked.widths());
        }
    }

    #[test]
    fn the_opening_at_the_lips_is_as_wide_as_the_lips_are_by_now() {
        // Lips that are rounded and on their way to open throw back and
        // let out what rounded lips do.
        let (_, ah) = ee_and_ah();
        let rounded = Mouth { lips: 0.4, ..ah };
        let mut tube = shaped(&rounded, 48000.0);
        tube.glide(&ah, HARDLY, 48000.0);
        let (now, was, will) = (
            tube.mouth.end,
            shaped(&rounded, 48000.0).mouth.end,
            shaped(&ah, 48000.0).mouth.end,
        );
        assert!((now.coef - was.coef).abs() < 0.01 * (will.coef - was.coef).abs());
        assert!((now.returned - was.returned).abs() < 0.01 * (will.returned - was.returned).abs());
    }
}
