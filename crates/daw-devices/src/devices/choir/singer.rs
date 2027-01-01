//! One singer: a voice box under the tube of a throat and mouth, at a pitch
//! that is never quite still.

use std::f32::consts::{FRAC_PI_4, TAU};

use daw_core::event::NoteId;

use super::consonants::{Pose, glides_from};
use super::glottis::{Air, Glottis, Ring, Voicing};
use super::lyrics::Sound;
use super::mouthing::{pose_at, still_until};
use super::phrase::{MAX_LEAD, MAX_TAIL, Plan, Sung};
use super::tube::{Glide, TUBE_RATE, Tube};
use super::vowels::{Mouth, Voices};
use super::waver::Waver;
use crate::dsp::{Adsr, OnePole, key_to_hz, one_pole_coef, one_pole_lowpass_coef};
use crate::voices::Stealable;

/// Samples between two updates of a singer's pitch and mouth. Both move
/// slowly next to this (3 kHz at 48 kHz), and a tube costs far less when
/// its shape is not worked out for every sample.
const CONTROL_SAMPLES: u8 = 16;

/// How long the tube of a mouth takes to get two thirds of the way to
/// the shape of another vowel ([`Tube::glide`]). Singers who were
/// recorded took 100 to 300 ms from one vowel to the next.
const GLIDE_MS: f64 = 50.0;
/// How long it takes to open that far again after a consonant: a tongue
/// and lips are quicker than a jaw.
const LET_GO_MS: f64 = 20.0;

/// At full spread: how far a singer may be out of tune and come in late.
const DETUNE_CENTS: f32 = 14.0;
const LATE_MS: f32 = 30.0;
/// How fast the pitch gets to the next note of a line sung in one breath
/// (the time it takes to cover two thirds of the way), and how long the
/// mouth takes from where it is to the first sound of that note.
const SLIDE_MS: f64 = 25.0;
const JOINS_OVER: f64 = 0.025;
/// Vibrato comes in once a note has settled: none before the first time,
/// all of it from the second, in seconds.
const VIBRATO_ONSET_S: (f32, f32) = (0.15, 0.6);

/// At full spread: how far a singer's pitch usually wanders by itself, in
/// cents, and how far the drive of the folds, as a power of e: the folds
/// press harder and softer, and the overtones come and go with them.
/// Singers who were recorded holding a note "straight" moved about as
/// far as this.
const WAVER_CENTS: f32 = 18.0;
const WAVER_DRIVE: f32 = 0.36;

/// A voice blooms: the drive of the folds, and with it the overtones,
/// comes this many seconds after the voice itself, and until it has, the
/// voice is this much softer, and darker by this share of the frequency
/// where its overtones start to fall away.
const BLOOM_S: f32 = 0.2;
const BLOOM_SOFTER: f32 = 0.6;
const BLOOM_DARKER: f32 = 0.45;

/// A voice that is struck again as it dies away blooms anew: what it had
/// of its bloom goes in this many seconds, not at once.
const WILT_S: f32 = 0.02;

/// The darkest and the brightest voice: where the pulse's overtones start
/// to fall away faster, in Hz, at no effort and at full effort.
const TILT_HZ: (f32, f32) = (1000.0, 16000.0);

/// The pitch at which a singer is as loud as the settings say. A voice
/// carries more power the faster its pulses come, which would make high
/// notes much louder than low ones; each note is evened out against this
/// pitch, within [`EVENING_RANGE`].
const LEVEL_HZ: f32 = 220.0;
const EVENING_RANGE: (f32, f32) = (0.5, 1.3);

/// What the whole choir is asked to sing: the settings every singer shares.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Direction {
    pub pace: Pace,
    pub voices: Voices,
    pub vowel: Sound,
    /// Pitch bend, in semitones.
    pub bend: f32,
    /// Vibrato depth of a full-voiced singer, in cents.
    pub vibrato_cents: f32,
    /// 0 to 1: dark to bright.
    pub brightness: f32,
    /// 0 to 1: how much breath is heard in the voice.
    pub breath: f32,
}

/// How a singer's own rate relates to the rate of the output. A tube only
/// forms a mouth within [`TUBE_RATE`], so outside it a singer takes
/// several steps for each sample out, or one for several.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Pace {
    /// Steps a singer takes a second.
    pub rate: f32,
    /// Steps for each sample out, averaged.
    steps: u8,
    /// Samples out for each step, with a line drawn between two steps.
    stride: u8,
}

impl Pace {
    pub fn at(sample_rate: f64) -> Self {
        let sample_rate = sample_rate as f32;
        let steps = (TUBE_RATE.0 / sample_rate).ceil().clamp(1.0, 255.0);
        let stride = (sample_rate / TUBE_RATE.1).ceil().clamp(1.0, 255.0);
        Self {
            rate: sample_rate * steps / stride,
            steps: steps as u8,
            stride: stride as u8,
        }
    }
}

/// What makes one singer of the choir differ from the others. It follows
/// from the singer's number alone, so the same singer sounds the same on
/// every note: the first one is tuned to the note, on time and in the
/// middle, which makes a choir of one a plain solo voice. What every
/// singer does by itself, the first too, is to wander about its pitch
/// ([`Waver`]): with no spread at all, every voice is still.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Seat {
    detune_cents: f32,
    late_s: f32,
    /// How unlike the first singer's this one's mouth is, -1 to 1.
    build: f32,
    vibrato_hz: f32,
    vibrato_share: f32,
    /// How far this singer's pitch wanders, in cents, and the drive of
    /// its folds, as a power of e: each its usual distance.
    wanders: [f32; 2],
    left: f32,
    right: f32,
    /// How loud this singer is, so that a choir of any size is as loud as
    /// one singer alone. It stays with the singer: a choir that changes
    /// size while notes sound does not change their loudness.
    share: f32,
}

impl Seat {
    /// The seat of singer `number` (from 0) in a choir of `size`, `spread`
    /// far apart in pitch and time and as far wandering, each by itself,
    /// and `width` wide across the stereo field (both 0 to 1).
    pub fn new(number: u8, size: usize, spread: f32, width: f32) -> Self {
        let n = u32::from(number);
        // Evenly scattered whatever the size of the choir: each next singer
        // is the golden ratio further along, wrapped.
        let scattered = |salt: f32| (n as f32 * 0.618_034 + salt).fract();
        let others = if number == 0 { 0.0 } else { spread };
        let position = if number == 0 {
            0.0
        } else {
            (scattered(0.0) * 2.0 - 1.0) * width
        };
        let angle = (position + 1.0) * FRAC_PI_4;
        Self {
            detune_cents: (scattered(0.37) * 2.0 - 1.0) * DETUNE_CENTS * others,
            late_s: scattered(0.71) * LATE_MS / 1000.0 * others,
            build: (scattered(0.13) * 2.0 - 1.0) * others,
            vibrato_hz: 5.0 + 1.2 * scattered(0.53),
            vibrato_share: 0.7 + 0.5 * scattered(0.89),
            wanders: [WAVER_CENTS * spread, WAVER_DRIVE * spread],
            left: angle.cos(),
            right: angle.sin(),
            share: 1.0 / (size.max(1) as f32).sqrt(),
        }
    }
}

/// One singer on one note.
#[derive(Clone, Copy, Default)]
pub(crate) struct Singer {
    pub key: u8,
    pub id: NoteId,
    /// Which singer of the choir this is, from 0.
    pub number: u8,
    seat: Seat,
    /// 0 to 1: how hard the note is sung.
    effort: f32,
    /// Samples still to wait before coming in.
    late: u32,
    /// Samples sung.
    age: u32,
    until_control: u8,
    envelope: Adsr,
    glottis: Glottis,
    /// How far the note moves through its cycle in one step.
    step: f32,
    voicing: Voicing,
    /// 0 to 1: how hard the folds are pressed once the note is under way.
    press: f32,
    /// Where vibrato starts in its cycle.
    wobble: f32,
    tilt: OnePole,
    ring: Ring,
    /// The length of mouth and the rate the ring is tuned for.
    ring_for: (f32, f32),
    /// The tilt of the voice at its usual drive, as the logarithm of
    /// what the filter keeps of each sample, and the filter's coefficient
    /// as the drive is now.
    tilt_keeps: f32,
    tilt_now: f32,
    /// The brightness and effort the tilt was worked out for.
    tilt_for: (f32, f32),
    waver: Waver,
    /// 0 to 1: how far the voice has bloomed ([`BLOOM_S`]).
    bloom: f32,
    /// How much nearer the bloom comes to the note with every update.
    blooms: f32,
    /// The bloom is on its way back to none, to begin again.
    wilting: bool,
    /// How much softer or louder the voice is, as a ratio, for not having
    /// bloomed and for where the drive of its folds has wandered to.
    soft: f32,
    /// Evens out the note's pitch and scales its effort.
    level: f32,
    /// The mouth that was last asked of the tube, and whether the tube is
    /// still on its way to it.
    mouth: Mouth,
    gliding: bool,
    /// The mouth the note asks for, and the vowel, voices and bend it was
    /// worked out for: on a held note none of them change, and working
    /// it out again at every update would cost as much as the voice.
    wanted: Mouth,
    wanted_for: Option<(Sound, Voices, f32)>,
    /// The mouths of the other vowels the note's lyric is made from,
    /// worked out along with it.
    known: [Option<(Sound, Mouth)>; 4],
    /// Whether the mouth is already somewhere: a new singer starts on the
    /// vowel instead of gliding to it.
    placed: bool,
    tube: Tube,
    /// The syllable the note is sung on, laid out in time, when it has a
    /// lyric.
    plan: Option<Plan>,
    /// Until when in the plan the singer holds the pose it has
    /// ([`still_until`]).
    still_until: f64,
    /// How many samples had been sung when the plan began.
    planned_at: u32,
    /// What the singer did when a plan began on a voice that carried on:
    /// the plan is joined from there.
    leaving: Option<Pose>,
    /// How far the pitch still is from the key, in keys, after another
    /// note was sung on from.
    slide: f32,
    /// How much of the voice sounds, and how loud air hisses in the mouth
    /// and rushes through the voice box: the rest of the singer's
    /// [`Pose`], whose mouth the tube has.
    voice: f32,
    hiss: f32,
    puff: f32,
    air: Air,
    /// The last two steps and how many samples of the stride are left,
    /// when a step lasts several samples.
    stepped: [f32; 2],
    stride_left: u8,
}

impl Stealable for Singer {
    fn is_releasing(&self) -> bool {
        self.envelope.is_releasing()
    }

    fn level(&self) -> f32 {
        self.envelope.level()
    }
}

impl Singer {
    /// Starts a note after the seat's wait, or on a singer that still
    /// sounds, sings it again at once from where the voice is. `chance` is a
    /// random number that sets where a new note's vibrato, wandering and
    /// breath start. A note with a lyric is sung from the start of `plan`,
    /// which is ahead of the note where consonants lead into it.
    pub fn sing(
        &mut self,
        (key, id, velocity): (u8, NoteId, f32),
        plan: Option<Plan>,
        seat: Seat,
        chance: u32,
        (sample_rate, rate): (f32, f32),
    ) {
        let sounding = self.envelope.is_active();
        // A singer that is still waiting to come in has sung nothing that
        // the note could be sung on from.
        let sung_on = sounding && self.placed;
        self.slide = if sung_on {
            self.slide + f32::from(self.key) - f32::from(key)
        } else {
            0.0
        };
        self.leaving = (sung_on && plan.is_some()).then_some(Pose {
            mouth: self.mouth,
            voice: self.voice,
            hiss: self.hiss,
            puff: self.puff,
        });
        self.key = key;
        self.id = id;
        // A voice that carries on wanders as far as it did: how far it has
        // wandered is not to jump with a changed spread.
        let wanders = self.seat.wanders;
        self.seat = seat;
        if sounding {
            self.seat.wanders = wanders;
        }
        self.effort = velocity;
        self.wanted_for = None;
        self.plan = plan;
        // The plan counts from here, also on a voice that carries on.
        self.planned_at = if sounding { self.age } else { 0 };
        self.until_control = 0;
        if !sounding {
            let part = |shift: u32| ((chance >> shift) & 0xff) as f32 / 256.0;
            self.wobble = part(0);
            self.glottis.start(part(24), chance);
            self.air.start(chance.rotate_left(16), rate);
            let controls = rate / f32::from(CONTROL_SAMPLES);
            self.waver.start(chance.rotate_left(7), controls);
            (self.bloom, self.blooms) = (0.0, 1.0 - (-1.0 / (BLOOM_S * controls)).exp());
            self.wilting = false;
            (self.voice, self.hiss, self.puff) = (1.0, 0.0, 0.0);
            self.tube.silence();
            self.tilt.reset();
            self.ring.reset();
            self.stepped = [0.0; 2];
            self.stride_left = 0;
            // A singer comes in late by the clock, whatever its own rate.
            self.late = (seat.late_s * sample_rate) as u32;
            self.age = 0;
            self.placed = false;
        }
        self.envelope.gate_on();
    }

    /// The voice was dying away and is struck again, not sung on in its
    /// line: the note that follows blooms as a new one does.
    pub fn bloom_anew(&mut self) {
        self.wilting = true;
    }

    /// The note's syllable is laid out anew: what was sung of it stands,
    /// and the rest follows `plan`.
    pub fn replan(&mut self, plan: Plan) {
        self.plan = Some(plan);
        self.still_until = f64::NEG_INFINITY;
    }

    pub fn set_envelope(&mut self, attack_ms: f64, release_ms: f64, sample_rate: f64) {
        self.envelope
            .set(attack_ms, 1.0, 1.0, release_ms, sample_rate);
    }

    /// Ends the note now. A singer that had not come in yet never does.
    pub fn release(&mut self) {
        if self.late > 0 {
            self.late = 0;
            self.envelope.kill();
        } else {
            self.envelope.gate_off();
        }
    }

    /// The key of the note is let go. That ends the note, unless its
    /// lyric is about to end: then it is sung to the end, which ends the
    /// note by itself, so the last consonants are not cut off.
    pub fn let_go(&mut self, rate: f32) {
        if self.late > 0 || !self.ends_soon(rate) {
            self.release();
        }
    }

    /// Where the singer is in the plan of its lyric, in seconds from the
    /// start of the note.
    fn sung_to(&self, plan: &Plan, rate: f32) -> f64 {
        plan.start() + f64::from(self.age - self.planned_at) / f64::from(rate)
    }

    /// Whether the lyric ends within the time a plan may run on after its
    /// note, counted from a note that began as far ahead as a plan may.
    fn ends_soon(&self, rate: f32) -> bool {
        self.plan
            .is_some_and(|plan| plan.end() - self.sung_to(&plan, rate) <= MAX_LEAD + MAX_TAIL)
    }

    /// The singer's next sample, left and right, or `None` once the note
    /// has died away.
    #[inline]
    pub fn tick(&mut self, direction: &Direction) -> Option<(f32, f32)> {
        if self.late > 0 {
            self.late -= 1;
            return Some((0.0, 0.0));
        }
        let pace = direction.pace;
        let out = if pace.stride > 1 {
            if self.stride_left == 0 {
                self.stepped = [self.stepped[1], self.step(direction)?];
                self.stride_left = pace.stride;
            }
            self.stride_left -= 1;
            let [from, to] = self.stepped;
            to + (from - to) * f32::from(self.stride_left) / f32::from(pace.stride)
        } else {
            let mut sum = 0.0;
            for _ in 0..pace.steps {
                sum += self.step(direction)?;
            }
            sum / f32::from(pace.steps)
        };
        Some((out * self.seat.left, out * self.seat.right))
    }

    /// One step of the voice at the singer's own rate.
    #[inline]
    fn step(&mut self, direction: &Direction) -> Option<f32> {
        if self.until_control == 0 {
            self.control(direction);
            self.until_control = CONTROL_SAMPLES;
        }
        self.until_control -= 1;
        self.age = self.age.saturating_add(1);

        let source = self.glottis.tick(self.step, self.voicing, direction.breath);
        let voiced =
            self.ring.tick(self.tilt.process(source, self.tilt_now)) * self.voice * self.soft;
        let air = if self.hiss > 0.0 || self.puff > 0.0 {
            self.air.tick()
        } else {
            0.0
        };
        let sample = self.tube.step(voiced + air * self.puff, air * self.hiss);
        let envelope = self.envelope.tick();
        if !self.envelope.is_active() {
            return None;
        }
        Some(sample * envelope * self.level)
    }

    /// Moves the pitch and the mouth to where they belong now.
    fn control(&mut self, d: &Direction) {
        let seat = &self.seat;
        let rate = d.pace.rate;
        let seconds = self.age as f32 / rate;
        let cycle = |start: f32, hz: f32| (TAU * (start + seconds * hz)).sin();
        let (none, all) = VIBRATO_ONSET_S;
        let settled = ((seconds - none) / (all - none)).clamp(0.0, 1.0);
        let cents = seat.detune_cents
            + d.vibrato_cents * seat.vibrato_share * settled * cycle(self.wobble, seat.vibrato_hz);
        // With no spread these leave the pitch and the drive as they are.
        let [pitch, folds] = self.waver.step();
        let cents = cents + seat.wanders[0] * pitch;
        let drive = (seat.wanders[1] * folds).exp();
        if self.slide != 0.0 {
            let per_control = SLIDE_MS / f64::from(CONTROL_SAMPLES);
            self.slide *= 1.0 - one_pole_coef(per_control, f64::from(rate));
            if self.slide.abs() < 1e-3 {
                self.slide = 0.0;
            }
        }
        let hz = key_to_hz(f32::from(self.key) + self.slide + d.bend + cents / 100.0);
        self.step = (hz / rate).min(0.45);

        // The bloom follows the note in while the voice sounds, not
        // through the consonants that lead into it, and a voice that has
        // bloomed stays so while the note dies away.
        let sounds = self.envelope.level();
        if self.wilting {
            self.bloom -= f32::from(CONTROL_SAMPLES) / (WILT_S * rate);
            self.wilting = self.bloom > 0.0;
            self.bloom = self.bloom.max(0.0);
        } else if self.voice > 0.0 && sounds > self.bloom {
            self.bloom += self.blooms * (sounds - self.bloom);
        }
        let unbloomed = 1.0 - self.bloom;
        // Half as far in loudness as in what the folds do, and the voice
        // alone: the air of a consonant is not the folds'.
        self.soft = (1.0 - BLOOM_SOFTER * unbloomed) * drive.sqrt();

        let (low, high) = EVENING_RANGE;
        self.level =
            (LEVEL_HZ / hz).sqrt().clamp(low, high) * (0.25 + 0.75 * self.effort) * seat.share;
        if self.tilt_for != (d.brightness, self.effort) || !self.placed {
            self.tilt_for = (d.brightness, self.effort);
            let effort = d.brightness * (0.3 + 0.7 * self.effort);
            let tilt_hz = TILT_HZ.0 * (TILT_HZ.1 / TILT_HZ.0).powf(effort);
            let coef = one_pole_lowpass_coef(f64::from(tilt_hz), f64::from(rate));
            self.tilt_keeps = (1.0 - coef).ln();
            self.press = effort;
        }
        // The tilt's frequency goes twice as far as the drive, and a
        // filter keeps e to the power of minus its frequency.
        let tilt = drive * drive * (1.0 - BLOOM_DARKER * unbloomed);
        self.tilt_now = -(self.tilt_keeps * tilt).exp_m1();
        // A note eases in and out: the folds meet gently before they are
        // pressed together, and part as gently.
        self.voicing = Voicing::at((self.press * self.bloom.min(sounds) * drive).min(1.0));

        // The mouth goes by the note that is meant, not by where vibrato
        // and the singer's wandering take it: it holds still on a held
        // note, and a tube that keeps its shape costs far less.
        let meant = key_to_hz(f32::from(self.key) + d.bend);
        let (voices, key, build) = (d.voices, f32::from(self.key), seat.build);
        let worked_out = |sound: Sound| voices.mouth(sound, key, meant).built(build);
        let asked = Some((d.vowel, d.voices, d.bend));
        if self.wanted_for != asked {
            self.wanted_for = asked;
            self.wanted = worked_out(d.vowel);
            // Every vowel of a voice has the same length of mouth.
            let size = (self.wanted.length, rate);
            if self.ring_for != size {
                self.ring_for = size;
                self.ring.tune(size.0, rate);
            }
            self.known = [None; 4];
            self.still_until = f64::NEG_INFINITY;
            // The vowels of the lyric, and those its j and w are made from.
            let spans = self.plan.iter().flat_map(Plan::spans);
            let glides = spans.filter_map(|span| match span.sung {
                Sung::Sound(sound) => glides_from(sound),
                _ => None,
            });
            let named = self.plan.iter().flat_map(Plan::vowels);
            for sound in named.chain(glides) {
                let known = |k: &Option<(Sound, Mouth)>| k.is_some_and(|(s, _)| s == sound);
                if sound != d.vowel
                    && !self.known.iter().any(known)
                    && let Some(free) = self.known.iter_mut().find(|k| k.is_none())
                {
                    *free = Some((sound, worked_out(sound)));
                }
            }
        }
        let wanted = self.wanted;
        let mouth = if let Some(plan) = self.plan {
            let t = self.sung_to(&plan, rate);
            if t >= plan.end() && !self.envelope.is_releasing() {
                self.envelope.gate_off();
            }
            if t < self.still_until {
                self.mouth
            } else {
                let (known, unwritten) = (self.known, d.vowel);
                let mouth_of = |sound: Sound| {
                    let known = known.iter().flatten().find(|(s, _)| *s == sound);
                    match known {
                        _ if sound == unwritten => wanted,
                        Some(&(_, mouth)) => mouth,
                        None => worked_out(sound),
                    }
                };
                let pose = pose_at(&plan, t, unwritten, mouth_of);
                let joined = (t - plan.start()) / JOINS_OVER;
                let pose = match self.leaving {
                    Some(from) if joined < 1.0 => from.toward(&pose, joined as f32),
                    _ => {
                        self.still_until = still_until(&plan, t);
                        pose
                    }
                };
                (self.voice, self.hiss, self.puff) = (pose.voice, pose.hiss, pose.puff);
                pose.mouth
            }
        } else {
            (self.voice, self.hiss, self.puff) = (1.0, 0.0, 0.0);
            wanted
        };
        // A tube that has arrived and is asked nothing new, as on every
        // held note, costs nothing more.
        if !self.placed {
            // A new singer starts on its first sound.
            self.tube.shape(&mouth, rate);
            (self.mouth, self.gliding) = (mouth, false);
        } else if mouth != self.mouth || self.gliding {
            let share = |ms: f64| one_pole_coef(ms / f64::from(CONTROL_SAMPLES), f64::from(rate));
            let pace = Glide {
                moves: share(GLIDE_MS),
                lets_go: share(LET_GO_MS),
            };
            self.mouth = mouth;
            self.gliding = !self.tube.glide(&mouth, pace, rate);
        }
        self.placed = true;
        self.tube.settle();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_singer_is_tuned_to_the_note_on_time_and_in_the_middle() {
        let first = Seat::new(0, 16, 1.0, 1.0);
        assert_eq!(first.detune_cents, 0.0);
        assert_eq!(first.late_s, 0.0);
        assert_eq!(first.build, 0.0);
        assert_eq!(first.wanders, [WAVER_CENTS, WAVER_DRIVE]);
        assert!((first.left - first.right).abs() < 1e-6);
    }

    #[test]
    fn the_others_differ_within_the_spread_and_the_width() {
        let mut lefts = 0;
        for number in 1..16 {
            let seat = Seat::new(number, 16, 1.0, 1.0);
            assert!(seat.detune_cents.abs() <= DETUNE_CENTS);
            assert!((0.0..=LATE_MS / 1000.0).contains(&seat.late_s));
            assert!(seat.build.abs() <= 1.0);
            assert!((seat.left * seat.left + seat.right * seat.right - 1.0).abs() < 1e-5);
            lefts += usize::from(seat.left > seat.right);
            assert_ne!(seat, Seat::new(number + 1, 16, 1.0, 1.0));
        }
        assert!((5..=10).contains(&lefts), "both sides are filled: {lefts}");
    }

    #[test]
    fn no_spread_and_no_width_make_every_singer_the_first() {
        let first = Seat::new(0, 16, 0.0, 0.0);
        for number in 1..16 {
            let seat = Seat::new(number, 16, 0.0, 0.0);
            assert_eq!(seat.detune_cents, 0.0);
            assert_eq!(seat.late_s, 0.0);
            assert_eq!(seat.build, 0.0);
            assert_eq!((seat.left, seat.right), (first.left, first.right));
        }
    }
}

#[cfg(test)]
mod pace_tests {
    use super::*;

    #[test]
    fn a_singer_keeps_the_output_rate_where_a_tube_can() {
        for rate in [44100.0, 48000.0, 88200.0, 96000.0] {
            let pace = Pace::at(rate);
            assert_eq!((pace.rate, pace.steps, pace.stride), (rate as f32, 1, 1));
        }
    }

    #[test]
    fn a_singer_steps_more_or_less_often_outside_it() {
        let slow = Pace::at(22050.0);
        assert_eq!((slow.rate, slow.steps, slow.stride), (44100.0, 2, 1));
        let fast = Pace::at(192000.0);
        assert_eq!((fast.rate, fast.steps, fast.stride), (96000.0, 1, 2));
        for rate in [8000.0, 11025.0, 32000.0, 176400.0, 384000.0] {
            let pace = Pace::at(rate);
            assert!((TUBE_RATE.0..=TUBE_RATE.1).contains(&pace.rate), "{rate}");
        }
    }
}

#[cfg(test)]
mod singing_tests {
    use super::*;

    fn direction(vibrato_cents: f32) -> Direction {
        Direction {
            pace: Pace::at(48000.0),
            voices: Voices::Sopranos,
            vowel: Sound::U,
            bend: 0.0,
            vibrato_cents,
            brightness: 0.5,
            breath: 0.2,
        }
    }

    /// A singer at full spread on a note above the lowest resonance of
    /// its vowel, where the mouth opens for the pitch.
    fn high_note() -> Singer {
        let mut singer = Singer::default();
        singer.set_envelope(10.0, 100.0, 48000.0);
        singer.sing(
            (76, 1, 0.8),
            None,
            Seat::new(5, 16, 1.0, 1.0),
            12345,
            (48000.0, 48000.0),
        );
        singer
    }

    /// Shaping the tube is most of what a singer can cost, so the mouth
    /// must not follow vibrato or the singer's wandering pitch.
    /// The plan of `ipa` on a note of three seconds by itself.
    fn lyric(ipa: &str) -> Option<Plan> {
        use crate::devices::choir::lyrics::Syllable;
        use crate::devices::choir::phrase::{Room, plan};
        Some(plan(&Syllable::parse(ipa), Room::alone(3.0)))
    }

    #[test]
    fn a_note_sung_on_from_another_slides_to_its_pitch_and_moves_on_from_its_mouth() {
        let d = direction(0.0);
        let seat = Seat::new(0, 16, 1.0, 1.0);
        let mut singer = Singer::default();
        sung(&mut singer, 60, seat);
        let (was, step) = (singer.mouth, singer.step);
        // An octave up, on a syllable that begins with the mouth shut.
        singer.sing((72, 1, 0.8), lyric("tɑ"), seat, 1, (48000.0, 48000.0));
        singer.tick(&d);
        assert_eq!(singer.mouth, was, "the mouth starts from where it was");
        assert!(
            singer.step > step && singer.step < step * 1.2,
            "so does the pitch"
        );
        for _ in 0..480 {
            singer.tick(&d);
        }
        assert!(singer.step > step * 1.2 && singer.step < step * 1.9);
        for _ in 0..1200 {
            singer.tick(&d);
        }
        assert!(singer.mouth.shut > 0.9, "the t is shut 35 ms in");
        for _ in 0..12000 {
            singer.tick(&d);
        }
        // As near as two wanderings at their furthest leave it.
        let wandered = 2f32.powf(2.0 * seat.wanders[0] * Waver::FURTHEST / 1200.0);
        assert!(
            (2.0 / wandered..2.0 * wandered).contains(&(singer.step / step)),
            "the octave is reached"
        );
        assert_eq!(singer.slide, 0.0);

        // A singer that has not come in yet has nothing to sing on from.
        let late = Seat::new(5, 16, 1.0, 1.0);
        assert!(late.late_s > 0.0);
        let mut singer = Singer::default();
        singer.sing((60, 0, 0.8), None, late, 1, (48000.0, 48000.0));
        singer.tick(&d);
        singer.sing((72, 1, 0.8), lyric("tɑ"), late, 1, (48000.0, 48000.0));
        assert_eq!((singer.slide, singer.leaving), (0.0, None));
    }

    #[test]
    fn a_lyric_is_sung_on_its_own_vowels_whatever_the_choir_is_set_to() {
        let seat = Seat::new(0, 16, 1.0, 1.0);
        // The choir is set to u; one singer has a lyric on i, the other is
        // in a choir set to i.
        let on_u = direction(0.0);
        let on_i = Direction {
            vowel: Sound::I,
            ..direction(0.0)
        };
        let start = |plan| {
            let mut singer = Singer::default();
            singer.set_envelope(5.0, 50.0, 48000.0);
            singer.sing((76, 0, 0.8), plan, seat, 1, (48000.0, 48000.0));
            singer
        };
        let (mut with_lyric, mut plain) = (start(lyric("i")), start(None));
        let mut settle = |with: &Direction, without: &Direction| {
            for _ in 0..36000 {
                with_lyric.tick(with);
                plain.tick(without);
            }
            (with_lyric.mouth, plain.mouth)
        };
        let (sung, set) = settle(&on_u, &on_i);
        assert_eq!(set, sung);
        // The mouth follows a bend and another kind of voice.
        let changed = |d: &Direction| Direction {
            bend: 3.0,
            voices: Voices::Altos,
            ..*d
        };
        let (bent, set) = settle(&changed(&on_u), &changed(&on_i));
        assert_eq!(set, bent);
        assert_ne!(bent, sung);

        // A lyric that names no vowel is sung on the choir's, also when
        // that changes under the note.
        let mut hummed = start(lyric("m"));
        let mut hum = |d: &Direction| {
            for _ in 0..2400 {
                hummed.tick(d);
            }
            hummed.mouth
        };
        assert_ne!(hum(&on_u), hum(&on_i));
    }

    #[test]
    fn the_mouth_holds_still_on_a_held_note_whatever_the_vibrato() {
        let d = direction(50.0);
        let mut singer = high_note();
        for _ in 0..12000 {
            singer.tick(&d);
        }
        let settled = singer.mouth;
        let mut steps = Vec::new();
        for _ in 0..48000 {
            singer.tick(&d);
            steps.push(singer.step);
        }
        assert_eq!(singer.mouth, settled);
        let (low, high) = steps
            .iter()
            .fold((f32::MAX, 0.0f32), |(l, h), &s| (l.min(s), h.max(s)));
        assert!(high > low * 1.03, "the pitch does move: {low} to {high}");
    }

    #[test]
    fn a_glide_to_another_vowel_ends() {
        let mut d = direction(0.0);
        let mut singer = high_note();
        for _ in 0..4800 {
            singer.tick(&d);
        }
        assert!(!singer.gliding, "a held vowel is where it belongs");
        let before = singer.tube;
        d.vowel = Sound::I;
        // Two thirds of the way in GLIDE_MS: not there after 10 ms, nor
        // after 100.
        for (ticks, told) in [(480, "it moves"), (4320, "and takes its time")] {
            for _ in 0..ticks {
                singer.tick(&d);
            }
            assert!(singer.gliding, "{told}");
            assert_ne!(singer.tube.widths(), before.widths(), "{told}");
        }
        for _ in 0..48000 {
            singer.tick(&d);
        }
        let wanted = d
            .voices
            .mouth(d.vowel, 76.0, key_to_hz(76.0))
            .built(singer.seat.build);
        assert_eq!(singer.mouth, wanted);
        let mut there = Tube::default();
        there.shape(&wanted, 48000.0);
        assert!(!singer.gliding, "it ends");
        assert_eq!(singer.tube.widths(), there.widths(), "where it belongs");
    }

    /// A singer that has sung `key` from `seat` for a second.
    fn sung(singer: &mut Singer, key: u8, seat: Seat) {
        singer.set_envelope(5.0, 50.0, 48000.0);
        singer.sing((key, 0, 0.8), None, seat, 1, (48000.0, 48000.0));
        for _ in 0..48000 {
            singer.tick(&direction(0.0));
        }
    }

    #[test]
    fn a_singer_given_another_key_or_seat_takes_the_mouth_of_that_one() {
        // The mouth a note asks for is kept between updates, and must
        // not be kept from one note to the next.
        let (first, other) = (Seat::new(0, 16, 1.0, 1.0), Seat::new(3, 16, 1.0, 1.0));
        for (key, seat) in [(76, first), (43, other), (76, other)] {
            let mut fresh = Singer::default();
            sung(&mut fresh, key, seat);
            let mut again = Singer::default();
            sung(&mut again, 43, first);
            assert_ne!(again.mouth, fresh.mouth, "{key}");
            sung(&mut again, key, seat);
            assert_eq!(again.mouth, fresh.mouth, "{key}");
        }
    }

    /// The first singer of `voices`, who has just begun `key`.
    fn begun(voices: Voices, key: u8) -> Singer {
        let direction = Direction {
            voices,
            ..direction(0.0)
        };
        let mut singer = Singer::default();
        singer.set_envelope(10.0, 10.0, 48000.0);
        let seat = Seat::new(0, 1, 0.0, 0.0);
        singer.sing((key, 1, 0.8), None, seat, 7, (48000.0, 48000.0));
        singer.tick(&direction);
        singer
    }

    #[test]
    fn the_ring_above_the_folds_is_tuned_to_the_size_of_the_voice() {
        let (bass, soprano) = (begun(Voices::Basses, 60), begun(Voices::Sopranos, 60));
        assert!(
            (2800.0..3300.0).contains(&bass.ring.hz()),
            "{}",
            bass.ring.hz()
        );
        assert!(
            soprano.ring.hz() > 1.1 * bass.ring.hz(),
            "{}",
            soprano.ring.hz()
        );
        assert_eq!(bass.ring_for, (bass.wanted.length, 48000.0));
    }

    #[test]
    fn a_singer_that_sings_again_after_its_note_died_away_starts_as_a_new_one() {
        let direction = direction(0.0);
        let sung = |singer: &mut Singer| -> Vec<(f32, f32)> {
            let seat = Seat::new(0, 1, 0.0, 0.0);
            singer.sing((60, 1, 0.8), None, seat, 7, (48000.0, 48000.0));
            (0..2000).map_while(|_| singer.tick(&direction)).collect()
        };
        let mut singer = Singer::default();
        singer.set_envelope(10.0, 10.0, 48000.0);
        let first = sung(&mut singer);
        assert_eq!(first.len(), 2000);
        singer.release();
        while singer.tick(&direction).is_some() {}
        assert_eq!(sung(&mut singer), first);
    }

    #[test]
    fn a_mouth_let_go_by_tongue_or_lips_is_open_for_its_vowel_soon_at_every_rate() {
        // Quicker than one vowel becomes another (GLIDE_MS), and no
        // jump: within a tenth of the vowel's widths 40 to 75 ms after
        // the note's start, where the stop is let go a moment before.
        let seat = Seat::new(0, 1, 0.0, 0.0);
        for rate in [44100.0, 48000.0, 96000.0] {
            let d = Direction {
                pace: Pace::at(f64::from(rate)),
                ..direction(0.0)
            };
            let mut vowel = Singer::default();
            vowel.sing((60, 1, 0.8), lyric("ɑ"), seat, 7, (rate, rate));
            vowel.tick(&d);
            for ipa in ["tɑ", "kɑ", "pɑ", "mɑ"] {
                let mut singer = Singer::default();
                let plan = lyric(ipa);
                let lead = -plan.unwrap().start();
                singer.sing((60, 1, 0.8), plan, seat, 7, (rate, rate));
                let open = |singer: &Singer| {
                    let widths = singer.tube.widths().iter().zip(vowel.tube.widths());
                    widths
                        .clone()
                        .all(|(now, vowel)| (now / vowel - 1.0).abs() < 0.1)
                };
                let ticks_to = |s: f64| ((lead + s) * f64::from(rate)) as usize;
                for _ in 0..ticks_to(0.04) {
                    singer.tick(&d);
                }
                assert!(!open(&singer), "{ipa} at {rate}: not yet");
                for _ in ticks_to(0.04)..ticks_to(0.075) {
                    singer.tick(&d);
                }
                assert!(open(&singer), "{ipa} at {rate}: by now");
            }
        }
    }

    #[test]
    fn a_singer_that_sings_again_starts_on_its_first_sound_at_once() {
        // Its tube has the shape of the note before, from which it must
        // not glide: a new note begins on its own vowel.
        let d = direction(0.0);
        let seat = Seat::new(0, 1, 0.0, 0.0);
        let begun = |singer: &mut Singer, key: u8| {
            singer.sing((key, 1, 0.8), None, seat, 7, (48000.0, 48000.0));
            singer.tick(&d);
            (singer.tube, singer.gliding)
        };
        let mut singer = Singer::default();
        singer.set_envelope(10.0, 10.0, 48000.0);
        let (low, _) = begun(&mut singer, 43);
        singer.release();
        while singer.tick(&d).is_some() {}
        let (again, gliding) = begun(&mut singer, 84);
        let (fresh, _) = begun(&mut Singer::default(), 84);
        assert_ne!(low.widths(), fresh.widths(), "another mouth");
        assert_eq!(again.widths(), fresh.widths());
        assert!(!gliding);
    }

    /// A still voice at `rate` that has just begun a note, and what
    /// directs it.
    fn still_voice(rate: f32, plan: Option<Plan>) -> (Singer, Direction) {
        let d = Direction {
            pace: Pace::at(f64::from(rate)),
            ..direction(0.0)
        };
        let mut singer = Singer::default();
        singer.set_envelope(1.0, 300.0, f64::from(rate));
        let seat = Seat::new(0, 1, 0.0, 0.0);
        singer.sing((60, 1, 0.8), plan, seat, 7, (rate, rate));
        (singer, d)
    }

    fn sing_for(singer: &mut Singer, d: &Direction, seconds: f32) {
        for _ in 0..(seconds * d.pace.rate) as usize {
            singer.tick(d);
        }
    }

    /// Where the overtones of `singer` start to fall away now, next to
    /// where they do at its usual drive.
    fn tilt_next_to_usual(singer: &Singer) -> f32 {
        (1.0 - singer.tilt_now).ln() / singer.tilt_keeps
    }

    /// The drive of the folds follows a note in over [`BLOOM_S`], at any
    /// rate. As the note dies away the folds part gently, and the voice
    /// is no softer or darker for it than the dying away makes it.
    #[test]
    fn a_voice_blooms_after_its_note_and_stays_in_bloom_as_it_dies_away() {
        for rate in [44100.0f32, 48000.0, 96000.0] {
            let (mut singer, d) = still_voice(rate, None);
            // It begins soft, dark and with gentle folds.
            singer.tick(&d);
            assert!(singer.bloom < 0.01, "{rate}");
            assert!((singer.soft - 0.4).abs() < 0.01, "{rate}: {}", singer.soft);
            let dark = tilt_next_to_usual(&singer);
            assert!((dark - 0.55).abs() < 0.01, "{rate}: {dark}");

            sing_for(&mut singer, &d, BLOOM_S);
            // All but 1/e of the way after its time.
            let bloom = singer.bloom;
            assert!((0.58..0.68).contains(&bloom), "{rate}: {bloom}");
            assert_eq!(singer.voicing, Voicing::at(singer.press * bloom), "{rate}");

            sing_for(&mut singer, &d, 5.0 * BLOOM_S);
            assert!(singer.bloom > 0.99, "{rate}: {}", singer.bloom);
            assert!(singer.soft > 0.99, "{rate}: {}", singer.soft);
            let bright = tilt_next_to_usual(&singer);
            assert!((bright - 1.0).abs() < 0.01, "{rate}: {bright}");

            let in_voice = singer.voicing;
            singer.release();
            sing_for(&mut singer, &d, 0.1);
            let dying = singer.envelope.level();
            assert!(dying > 0.0 && dying < 0.9, "{rate}: {dying}");
            assert!(singer.soft > 0.99, "{rate}: {}", singer.soft);
            let bright = tilt_next_to_usual(&singer);
            assert!((bright - 1.0).abs() < 0.01, "{rate}: {bright}");
            // The folds are no longer pressed as in full voice.
            assert!(singer.voicing != in_voice, "{rate}");
            assert!(singer.voicing != Voicing::at(0.0), "{rate}");
        }
    }

    /// The consonants that lead into a note are not the voice: they are
    /// not softened, and the voice has all of its bloom left after them.
    #[test]
    fn a_voice_blooms_from_where_it_first_sounds_not_through_what_leads_into_it() {
        let (mut singer, d) = still_voice(48000.0, lyric("stɑ"));
        let mut led = 0;
        singer.tick(&d);
        while singer.voice == 0.0 {
            singer.tick(&d);
            led += 1;
        }
        assert!(led > 4800, "s and t take their time: {led}");
        assert!(singer.bloom < 0.01, "{}", singer.bloom);
        // What softens the voice is not in what every sound is scaled by.
        let (mut plain, _) = still_voice(48000.0, None);
        sing_for(&mut plain, &d, 2.0);
        sing_for(&mut singer, &d, 2.0);
        assert!(singer.soft > 0.99 && singer.level == plain.level);

        // A stop in the middle of a note leaves the voice in bloom.
        let (mut singer, d) = still_voice(48000.0, lyric("ɑt"));
        sing_for(&mut singer, &d, 2.0);
        let mut least = singer.bloom;
        let mut stopped = 0;
        for _ in 0..48000 {
            singer.tick(&d);
            if singer.voice == 0.0 {
                stopped += 1;
                least = least.min(singer.bloom);
            }
        }
        assert!(stopped > 480 && least > 0.99, "{stopped}: {least}");
    }

    /// A singer who sings on from another note is in full voice already
    /// and wanders on from where it was.
    #[test]
    fn a_note_sung_on_from_another_neither_blooms_nor_sets_off_again() {
        let d = direction(0.0);
        let seat = Seat::new(0, 1, 1.0, 0.0);
        let mut singer = Singer::default();
        sung(&mut singer, 60, seat);
        let (bloomed, wandered) = (singer.bloom, singer.waver);
        assert!(bloomed > 0.99);
        singer.sing((62, 1, 0.8), None, seat, 9, (48000.0, 48000.0));
        assert_eq!(singer.waver, wandered);
        singer.tick(&d);
        assert!(singer.bloom >= bloomed);
    }

    /// The pitch of a singer at full spread over `seconds` from half a
    /// second into a note begun with `chance`, in cents from the note,
    /// at every update.
    fn wandering(rate: f32, chance: u32, seconds: f32) -> Vec<f32> {
        let d = Direction {
            pace: Pace::at(f64::from(rate)),
            ..direction(0.0)
        };
        let mut singer = Singer::default();
        singer.set_envelope(1.0, 300.0, f64::from(rate));
        let seat = Seat::new(0, 1, 1.0, 0.0);
        singer.sing((69, 1, 0.8), None, seat, chance, (rate, rate));
        sing_for(&mut singer, &d, 0.5);
        let updates = (seconds * rate) as usize / usize::from(CONTROL_SAMPLES);
        (0..updates)
            .map(|_| {
                for _ in 0..CONTROL_SAMPLES {
                    singer.tick(&d);
                }
                1200.0 * (singer.step * rate / 440.0).log2()
            })
            .collect()
    }

    fn usual_distance(of: impl Iterator<Item = f32> + Clone) -> f32 {
        let count = of.clone().count() as f32;
        let mean = of.clone().sum::<f32>() / count;
        (of.map(|v| (v - mean).powi(2)).sum::<f32>() / count).sqrt()
    }

    #[test]
    fn a_singer_wanders_as_far_and_as_fast_at_every_rate_and_not_at_all_with_no_spread() {
        // How far, and how far from where it was a hundredth of a second
        // ago: a wandering told of the wrong rate is as far and too fast
        // or too slow.
        let measured = |rate: f32| {
            let cents = wandering(rate, 7, 60.0);
            let apart = (rate / f32::from(CONTROL_SAMPLES) / 100.0) as usize;
            (
                usual_distance(cents.iter().copied()),
                usual_distance(cents.windows(apart + 1).map(|w| w[apart] - w[0])),
            )
        };
        for rate in [44100.0, 48000.0, 96000.0] {
            let (far, fast) = measured(rate);
            assert!((far / 18.0 - 1.0).abs() < 0.15, "{rate}: {far} cents");
            assert!((fast / 3.2 - 1.0).abs() < 0.15, "{rate}: {fast} cents");
        }

        let (mut still, d) = still_voice(48000.0, None);
        sing_for(&mut still, &d, 3.0);
        let step = still.step;
        for _ in 0..4800 {
            still.tick(&d);
            assert_eq!(still.step, step);
        }
        assert!((tilt_next_to_usual(&still) - 1.0).abs() < 1e-3);
    }

    #[test]
    fn every_note_of_a_singer_wanders_its_own_way_and_the_same_way_every_time() {
        let (one, same, other) = (
            wandering(48000.0, 7, 2.0),
            wandering(48000.0, 7, 2.0),
            wandering(48000.0, 8, 2.0),
        );
        assert_eq!(one, same);
        let apart = usual_distance(one.iter().zip(&other).map(|(a, b)| a - b));
        assert!(apart > 5.0, "{apart} cents");
    }

    /// The drive of the folds wanders, and takes the loudness half as
    /// far and the tilt of the voice twice as far.
    #[test]
    fn the_drive_of_the_folds_moves_the_loudness_the_tilt_and_the_folds() {
        let d = direction(0.0);
        let begun = |spread: f32| {
            let mut singer = Singer::default();
            singer.set_envelope(1.0, 300.0, 48000.0);
            let seat = Seat::new(0, 1, spread, 0.0);
            singer.sing((60, 1, 0.8), None, seat, 7, (48000.0, 48000.0));
            sing_for(&mut singer, &d, 3.0);
            singer
        };
        let (mut singer, still) = (begun(1.0), begun(0.0));
        let (mut folds, mut pressed) = (Vec::new(), 0);
        for _ in 0..30000 {
            sing_for(&mut singer, &d, 0.001);
            let drive = singer.soft * singer.soft;
            folds.push(drive.ln());
            let tilt = tilt_next_to_usual(&singer);
            assert!(
                (tilt / (drive * drive) - 1.0).abs() < 0.02,
                "{tilt} at {drive}"
            );
            pressed += usize::from(singer.voicing != still.voicing);
        }
        let far = usual_distance(folds.iter().copied());
        assert!((far / 0.36 - 1.0).abs() < 0.15, "{far}");
        assert!(pressed > 29000, "{pressed}");
        // What every sound is scaled by does not wander.
        assert!((singer.level / still.level - (still.step / singer.step).sqrt()).abs() < 1e-4);
    }

    /// A voice struck again as it dies away loses its bloom within a
    /// fiftieth of a second, at every rate, and blooms again.
    #[test]
    fn a_voice_told_to_bloom_anew_wilts_quickly_and_blooms_again() {
        for rate in [44100.0, 48000.0, 96000.0] {
            let (mut singer, d) = still_voice(rate, None);
            sing_for(&mut singer, &d, 3.0);
            singer.release();
            sing_for(&mut singer, &d, 0.01);
            singer.bloom_anew();
            let seat = singer.seat;
            singer.sing((60, 2, 0.8), None, seat, 9, (rate, rate));
            sing_for(&mut singer, &d, 0.01);
            assert!(
                (0.45..0.55).contains(&singer.bloom),
                "{rate}: {}",
                singer.bloom
            );
            sing_for(&mut singer, &d, 0.011);
            assert!(singer.bloom < 0.02, "{rate}: {}", singer.bloom);
            sing_for(&mut singer, &d, 0.2);
            assert!(
                (0.55..0.7).contains(&singer.bloom),
                "{rate}: {}",
                singer.bloom
            );
        }
    }

    /// A voice that carries on into a note keeps how far it wanders, so
    /// that a changed spread does not move it at once; a new voice takes
    /// the new.
    #[test]
    fn a_voice_that_carries_on_wanders_as_far_as_it_did() {
        let d = direction(0.0);
        let mut singer = Singer::default();
        singer.set_envelope(1.0, 300.0, 48000.0);
        let (wide, still) = (Seat::new(0, 1, 1.0, 0.0), Seat::new(0, 1, 0.0, 0.0));
        singer.sing((60, 1, 0.8), None, wide, 7, (48000.0, 48000.0));
        sing_for(&mut singer, &d, 1.0);
        singer.sing((62, 2, 0.8), None, still, 8, (48000.0, 48000.0));
        assert_eq!(singer.seat.wanders, wide.wanders);
        singer.envelope.kill();
        singer.sing((62, 3, 0.8), None, still, 9, (48000.0, 48000.0));
        assert_eq!(singer.seat.wanders, [0.0; 2]);
    }
}
