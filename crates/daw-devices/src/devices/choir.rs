//! A choir that sings vowels and words: every note is sung by several
//! singers, each a voice box under the tube of a throat and mouth
//! ([`singer`]), a little apart from the others in pitch, time and place.
//!
//! There is no recorded voice in it. The sound is worked out from how a
//! voice makes it: [`glottis`] is the pulse of air through the vocal
//! folds and the hiss of air, [`tube`] the air in the mouth and nose, and
//! [`vowels`] the shape of the mouth for each vowel and kind of voice.
//!
//! A written note that has a lyric ([`Words`]) is sung on it: [`lyrics`]
//! reads the lyric into sounds, [`phrase`] says when each is sung,
//! [`consonants`] how each is made and [`mouthing`] how the mouth gets
//! from one to the next. The consonants that begin a syllable come before
//! the vowel, so the choir asks to hear of written notes ahead of their
//! time ([`Node::look_ahead`]) and [`score`] works out from what it is
//! told when each note is begun and which is sung on from which. A note
//! played live has no lyric and is sung on the vowel the choir is set to.

mod consonants;
mod feed;
mod glottis;
pub mod lyrics;
mod mouthing;
pub mod phrase;
mod score;
mod singer;
mod tube;
mod vowels;
mod waver;

use std::sync::Arc;

use daw_core::event::{NoteId, ParamId};
use daw_core::node::{Node, PortLayout, ProcessContext};

pub use self::feed::WordsFeed;
use self::feed::{Inbox, words_feed};
use self::lyrics::Syllable;
use self::phrase::Plan;
pub use self::score::NOTICE;
use self::score::Score;
use self::singer::{Direction, Pace, Seat, Singer};
use self::vowels::{Voices, Vowel};
use crate::dsp::{DEVICE_FLOOR_DB, Smoother, device_gain, next_random};
use crate::events::{Ahead, Note, Segmented, output, process_segmented, releases, takes_over};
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
/// full scale while its voice is still. A voice that wanders is at times
/// louder: it was measured to reach 0.4 at the usual spread and 0.55 at
/// the most. Each singer of a larger choir is quieter by the root of its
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

/// The lyrics of a track's written notes: the syllable of each note that
/// has one, under the lasting name the note is announced with (the `uid`
/// of [`EventKind::NoteAhead`](daw_core::event::EventKind::NoteAhead)).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Words {
    /// Ordered by note.
    notes: Vec<(u64, Syllable)>,
}

impl Words {
    /// Reads each note's lyric, written in IPA. A lyric that holds
    /// nothing gives its note no word. Where a note is named more than
    /// once, its last lyric counts.
    pub fn new<'a>(notes: impl IntoIterator<Item = (u64, &'a str)>) -> Self {
        let written = notes.into_iter().filter(|(_, ipa)| !ipa.trim().is_empty());
        let mut notes: Vec<_> = written
            .map(|(note, ipa)| (note, Syllable::parse(ipa)))
            .collect();
        notes.reverse();
        notes.sort_by_key(|&(note, _)| note);
        notes.dedup_by_key(|&mut (note, _)| note);
        Self { notes }
    }

    /// The syllable of `note`, if it has a lyric.
    pub fn of(&self, note: u64) -> Option<&Syllable> {
        let at = self.notes.binary_search_by_key(&note, |&(note, _)| note);
        at.ok().map(|at| &self.notes[at].1)
    }
}

pub struct Choir {
    params: ParamStore,
    words: Arc<Words>,
    /// Where newer words arrive, once a feed for them was asked for.
    inbox: Option<Inbox>,
    /// The written notes the choir has been told of.
    score: Score,
    /// Frames rendered, and at which of them the next note with a lyric
    /// is to be begun.
    clock: u64,
    next_due: Option<u64>,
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
            words: Arc::default(),
            inbox: None,
            score: Score::new(),
            clock: 0,
            next_due: None,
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

    /// Singers begin a note: on `plan` when it has a lyric, and from
    /// where the singers of the note `after` are when it is sung on from
    /// that one.
    fn begin(
        &mut self,
        (key, velocity, id): (u8, f32, NoteId),
        plan: Option<Plan>,
        after: Option<NoteId>,
    ) {
        let size = self.choir_size();
        let notes = self.params.get_index(POLYPHONY).clamp(1, MAX_POLYPHONY);
        let limit = (notes * size).min(self.most_singing());
        let (spread, width) = (self.params.get_f32(SPREAD), self.params.get_f32(WIDTH));
        let (attack, release) = (self.params.get(ATTACK), self.params.get(RELEASE));
        for number in 0..size as u8 {
            let chance = next_random(&mut self.chance);
            // Each singer continues its own voice when the key is struck
            // again, as the synth's one voice does, and from the note
            // before this one in its line.
            let same_line = |s: &Singer| after.is_some_and(|after| after >= 0 && s.id == after);
            let (singer, _) = self.singers.start_or_reuse(limit, |s| {
                s.number == number
                    && (same_line(s) || takes_over(key, id, s.key, s.id, s.is_releasing()))
            });
            if singer.is_releasing() && !same_line(singer) {
                singer.bloom_anew();
            }
            singer.number = number;
            singer.set_envelope(attack, release, f64::from(self.pace.rate));
            singer.sing(
                (key, id, velocity),
                plan,
                Seat::new(number, size, spread, width),
                chance,
                (self.sample_rate as f32, self.pace.rate),
            );
        }
    }

    /// Begins every note with a lyric whose time has come.
    fn begin_due(&mut self) {
        while let Some(note) = self.score.due(self.clock) {
            self.begin((note.key, note.velocity, note.id), note.plan, note.after);
        }
        self.next_due = self.score.next_due();
    }

    /// The singers of `note` go by its plan as it is now: the note after
    /// it was told of, or called off, and its end is another.
    fn lay_out_anew(&mut self, note: Option<NoteId>) {
        let Some(note) = note else { return };
        let Some(plan) = self.score.sung_now(note) else {
            return;
        };
        for singer in self.singers.iter_playing_mut() {
            if singer.id == note {
                singer.replan(plan);
            }
        }
    }

    fn note_on(&mut self, key: u8, velocity: f32, id: NoteId) {
        // A written note was told of first; anything else is played live.
        let Some(note) = self.score.get_mut(id).filter(|_| id >= 0) else {
            return self.begin((key, velocity, id), None, None);
        };
        note.started = true;
        let begun = std::mem::replace(&mut note.begun, true);
        let (plan, after) = (note.plan, note.after);
        // Singers that began it ahead and were stopped since, by all
        // notes off or a key let go, begin it again: the note is sung
        // all the same. Singers taken for other notes stay with those.
        if !begun || std::mem::take(&mut note.let_go) {
            self.begin((key, velocity, id), plan, after);
            self.next_due = self.score.next_due();
        }
    }

    /// The words are others: the notes told of that no singer has begun
    /// are sung on the lyrics they have now.
    fn reword(&mut self) {
        let words = &self.words;
        let lyric = |note: u64| words.of(note).copied();
        if !self.score.reword(self.clock, lyric) {
            return;
        }
        // A note that is sung may end otherwise for the note after it.
        for singer in self.singers.iter_playing_mut() {
            if let Some(plan) = self.score.sung_now(singer.id) {
                singer.replan(plan);
            }
        }
        self.begin_due();
    }

    /// A note that was told of will not start: whoever began it stops.
    fn call_off(&mut self, id: NoteId) {
        let before = self.score.call_off(id, self.clock);
        for singer in self.singers.iter_playing_mut() {
            if singer.id == id {
                singer.release();
            }
        }
        self.lay_out_anew(before);
        self.next_due = self.score.next_due();
    }

    fn note_off(&mut self, key: Option<u8>, id: NoteId) {
        if id >= 0 && self.score.get_mut(id).is_some_and(|note| !note.started) {
            return self.call_off(id);
        }
        if id >= 0 {
            self.score.ended(id, self.clock);
        } else {
            self.score.let_go(key, self.clock);
        }
        for singer in self.singers.iter_playing_mut() {
            if releases(key, id, singer.key, singer.id) {
                singer.let_go(self.pace.rate);
            }
        }
    }
}

impl_device!(Choir, INFO, PARAMS, {
    /// A written note that has a lyric is sung on it; the others are sung
    /// on the vowel the choir is set to. Words that come when singers
    /// have begun a note are for the next time it plays. A second feed
    /// takes the place of the first, which the choir lets go of then and
    /// there.
    fn open_words_feed(&mut self) -> Option<WordsFeed> {
        let (feed, inbox) = words_feed();
        self.inbox = Some(inbox);
        Some(feed)
    }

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
                self.score.let_go(None, self.clock);
                for singer in self.singers.iter_playing_mut() {
                    singer.release();
                }
            }
            Note::SoundOff => {
                self.score.let_go(None, self.clock);
                self.singers.sound_off();
                self.bend = 0.0;
            }
            Note::Bend(bend) => self.bend = bend,
        }
    }

    fn note_ahead(&mut self, ahead: Ahead) {
        // Only a note with a number of its own can be told of: the note
        // on and off of any other are those of a note played live.
        if ahead.id < 0 {
            return;
        }
        let syllable = self.words.of(ahead.uid).copied();
        let before = self.score.announce(self.clock, ahead, syllable);
        self.lay_out_anew(before);
        self.begin_due();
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
            if self.next_due.is_some_and(|due| due <= self.clock) {
                self.begin_due();
            }
            self.clock += 1;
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
        self.score.set_rate(sample_rate);
        self.gain.set_time(10.0, sample_rate);
        self.gain.reset(self.level());
        self.reset();
    }

    fn process(&mut self, ctx: &mut ProcessContext) {
        // Before the block's notes: words sent ahead of a note's
        // announcement are the ones it is sung on, and so are words that
        // come later, while no singer has begun the note.
        if let Some(inbox) = &mut self.inbox
            && inbox.take(&mut self.words)
        {
            self.reword();
        }
        process_segmented(self, ctx);
    }

    fn look_ahead(&self) -> u32 {
        (NOTICE * self.sample_rate).ceil() as u32
    }

    fn reset(&mut self) {
        self.singers.clear();
        self.score.clear();
        (self.clock, self.next_due) = (0, None);
        self.bend = 0.0;
        self.chance = SEED;
    }
}
