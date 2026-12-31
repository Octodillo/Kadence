//! A choir that sings vowels: every note is sung by several singers, each a
//! voice box under the tube of a throat and mouth ([`singer`]), a little
//! apart from the others in pitch, time and place.
//!
//! There is no recorded voice in it. The sound is worked out from how a
//! voice makes it: [`glottis`] is the pulse of air through the vocal
//! folds, [`tube`] the air in the mouth, and [`vowels`] the shape of the
//! mouth for each vowel and kind of voice.
//!
//! Words are on their way: [`lyrics`] reads a note's lyric into sounds and
//! [`phrase`] says when each is sung. The singers do not sing them yet.

mod glottis;
pub mod lyrics;
pub mod phrase;
mod singer;
mod tube;
mod vowels;

use daw_core::event::{NoteId, ParamId};
use daw_core::node::{Node, PortLayout, ProcessContext};

use self::singer::{Direction, Pace, Seat, Singer};
use self::vowels::{Voices, Vowel};
use crate::dsp::{DEVICE_FLOOR_DB, Smoother, device_gain, next_random};
use crate::events::{Note, Segmented, output, process_segmented, releases, takes_over};
use crate::param::{ParamSpec, ParamStore, ParamUnit};
use crate::voices::{Stealable, VoicePool};
use crate::{DeviceCategory, DeviceInfo, impl_device};

pub static INFO: DeviceInfo = DeviceInfo {
    id: "daw.choir",
    name: "Choir",
    category: DeviceCategory::Instrument,
    description: "Voices that sing vowels, several singers to a note",
};

pub const SECTION: ParamId = 0;
pub const VOWEL: ParamId = 1;
pub const SINGERS: ParamId = 2;
pub const SPREAD: ParamId = 3;
pub const WIDTH: ParamId = 4;
pub const VIBRATO: ParamId = 5;
pub const BRIGHTNESS: ParamId = 6;
pub const BREATH: ParamId = 7;
pub const ATTACK: ParamId = 8;
pub const RELEASE: ParamId = 9;
pub const GAIN: ParamId = 10;
pub const POLYPHONY: ParamId = 11;
pub const BEND_RANGE: ParamId = 12;

/// The most singers on one note.
pub const MAX_SINGERS: usize = 16;
/// Highest value of the polyphony parameter.
pub const MAX_POLYPHONY: usize = 16;
/// The most singers sounding at once, whatever the two settings above
/// multiply to: what keeps the cost of a large choir on many notes bounded.
/// Beyond it the oldest notes are stolen. At rates above [`USUAL_RATE`] it
/// is lowered in proportion.
pub const MAX_SINGING: usize = 128;
/// The highest rate at which [`MAX_SINGING`] singers may sound.
const USUAL_RATE: f32 = 48000.0;
/// Spare slots in which stolen singers fade out: enough for four notes of
/// the largest choir stolen at once. A larger chord that steals more cuts
/// the rest short.
const POOL: usize = MAX_SINGING + 4 * MAX_SINGERS;

/// Vibrato depth at the top of the Vibrato setting, in cents.
const VIBRATO_CENTS: f32 = 50.0;
/// Brings one full-voiced singer on an open vowel to about a quarter of
/// full scale. Each singer of a larger choir is quieter by the root of its
/// size ([`Seat`]), as voices that are not in step add up.
const SINGER_GAIN: f32 = 0.1;
/// Seeds the choir's random numbers, so it sings the same after a reset.
const SEED: u32 = 0x9E37_79B9;

pub(crate) static PARAMS: &[ParamSpec] = &[
    ParamSpec::choice(SECTION, "section", "Section", Voices::LABELS, 0),
    ParamSpec::choice(VOWEL, "vowel", "Vowel", Vowel::LABELS, 2),
    ParamSpec::new(
        SINGERS,
        "singers",
        "Singers",
        1.0,
        MAX_SINGERS as f64,
        6.0,
        ParamUnit::None,
    )
    .integer(),
    ParamSpec::new(
        SPREAD,
        "spread",
        "Spread",
        0.0,
        1.0,
        0.5,
        ParamUnit::Percent,
    ),
    ParamSpec::new(WIDTH, "width", "Width", 0.0, 1.0, 0.7, ParamUnit::Percent),
    ParamSpec::new(
        VIBRATO,
        "vibrato",
        "Vibrato",
        0.0,
        1.0,
        0.35,
        ParamUnit::Percent,
    ),
    ParamSpec::new(
        BRIGHTNESS,
        "brightness",
        "Brightness",
        0.0,
        1.0,
        0.65,
        ParamUnit::Percent,
    ),
    ParamSpec::new(
        BREATH,
        "breath",
        "Breath",
        0.0,
        1.0,
        0.2,
        ParamUnit::Percent,
    ),
    ParamSpec::new(
        ATTACK,
        "attack",
        "Attack",
        1.0,
        2000.0,
        80.0,
        ParamUnit::Milliseconds,
    )
    .log(),
    ParamSpec::new(
        RELEASE,
        "release",
        "Release",
        1.0,
        5000.0,
        250.0,
        ParamUnit::Milliseconds,
    )
    .log(),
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
        "Polyphony",
        1.0,
        MAX_POLYPHONY as f64,
        8.0,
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

pub struct Choir {
    params: ParamStore,
    singers: VoicePool<Singer, POOL>,
    sample_rate: f64,
    /// The singers' own rate next to it; their envelopes run at theirs.
    pace: Pace,
    bend: f32,
    gain: Smoother,
    chance: u32,
}

impl Default for Choir {
    fn default() -> Self {
        Self::new()
    }
}

impl Choir {
    pub fn new() -> Self {
        let mut choir = Self {
            params: ParamStore::new(PARAMS),
            singers: VoicePool::new(48000.0),
            sample_rate: 48000.0,
            pace: Pace::at(48000.0),
            bend: 0.0,
            gain: Smoother::new(0.0),
            chance: SEED,
        };
        choir.prepare(48000.0, 0);
        choir
    }

    /// Singers currently sounding, not counting stolen ones fading out.
    pub fn active_singers(&self) -> usize {
        self.singers.playing()
    }

    /// Singers on each note.
    fn choir_size(&self) -> usize {
        self.params.get_index(SINGERS).clamp(1, MAX_SINGERS)
    }

    /// The gain setting, for one singer.
    fn level(&self) -> f32 {
        (device_gain(self.params.get(GAIN)) * f64::from(SINGER_GAIN)) as f32
    }

    /// The most singers that may sound at once: [`MAX_SINGING`] at the
    /// usual rates, and fewer the more steps a second each singer takes,
    /// so that the largest choir costs about the same at every rate.
    fn most_singing(&self) -> usize {
        let share = (USUAL_RATE / self.pace.rate).min(1.0);
        ((MAX_SINGING as f32 * share) as usize).max(MAX_SINGERS)
    }

    fn apply_param(&mut self, id: ParamId) {
        match id {
            ATTACK | RELEASE => {
                let (attack, release) = (self.params.get(ATTACK), self.params.get(RELEASE));
                for singer in self.singers.iter_all_mut() {
                    singer.set_envelope(attack, release, f64::from(self.pace.rate));
                }
            }
            GAIN => self.gain.set_target(self.level()),
            _ => {}
        }
    }

    fn note_on(&mut self, key: u8, velocity: f32, id: NoteId) {
        let size = self.choir_size();
        let notes = self.params.get_index(POLYPHONY).clamp(1, MAX_POLYPHONY);
        let limit = (notes * size).min(self.most_singing());
        let (spread, width) = (self.params.get_f32(SPREAD), self.params.get_f32(WIDTH));
        let (attack, release) = (self.params.get(ATTACK), self.params.get(RELEASE));
        for number in 0..size as u8 {
            let chance = next_random(&mut self.chance);
            // Each singer continues its own voice when the key is struck
            // again, as the synth's one voice does.
            let (singer, _) = self.singers.start_or_reuse(limit, |s| {
                s.number == number && takes_over(key, id, s.key, s.id, s.is_releasing())
            });
            singer.number = number;
            singer.set_envelope(attack, release, f64::from(self.pace.rate));
            singer.sing(
                (key, id, velocity),
                Seat::new(number, size, spread, width),
                chance,
                self.sample_rate as f32,
            );
        }
    }

    fn note_off(&mut self, key: Option<u8>, id: NoteId) {
        for singer in self.singers.iter_playing_mut() {
            if releases(key, id, singer.key, singer.id) {
                singer.release();
            }
        }
    }
}

impl_device!(Choir, INFO, PARAMS, {
    fn snap_smoothing(&mut self) {
        self.gain.reset(self.gain.target());
    }
});

impl Segmented for Choir {
    fn note_event(&mut self, note: Note) {
        match note {
            Note::On { key, velocity, id } => self.note_on(key, velocity, id),
            Note::Off { key, id } => self.note_off(key, id),
            Note::AllOff => {
                for singer in self.singers.iter_playing_mut() {
                    singer.release();
                }
            }
            Note::SoundOff => {
                self.singers.sound_off();
                self.bend = 0.0;
            }
            Note::Bend(bend) => self.bend = bend,
        }
    }

    fn render(&mut self, ctx: &mut ProcessContext, start: usize, end: usize) {
        let p = &self.params;
        let direction = Direction {
            pace: self.pace,
            voices: Voices::from_index(p.get_index(SECTION)),
            vowel: Vowel::from_index(p.get_index(VOWEL)).sound(),
            bend: self.bend * p.get_f32(BEND_RANGE),
            vibrato_cents: p.get_f32(VIBRATO) * VIBRATO_CENTS,
            brightness: p.get_f32(BRIGHTNESS),
            breath: p.get_f32(BREATH),
        };
        for i in start..end {
            let (mut left, mut right) = (0.0, 0.0);
            self.singers.render(|singer, fade| {
                let Some((l, r)) = singer.tick(&direction) else {
                    return false;
                };
                left += l * fade;
                right += r * fade;
                true
            });
            let gain = self.gain.tick();
            output(ctx, i, left * gain, right * gain);
        }
    }
}

impl Node for Choir {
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
        self.pace = Pace::at(sample_rate);
        self.singers.set_sample_rate(sample_rate);
        self.gain.set_time(10.0, sample_rate);
        self.gain.reset(self.level());
        self.reset();
    }

    fn process(&mut self, ctx: &mut ProcessContext) {
        process_segmented(self, ctx);
    }

    fn reset(&mut self) {
        self.singers.clear();
        self.bend = 0.0;
        self.chance = SEED;
    }
}
