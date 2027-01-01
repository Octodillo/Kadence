mod common;

use common::*;
use daw_core::event::EventKind;
use daw_core::node::Node;
use daw_devices::devices::choir::*;
use daw_devices::{Choir, Device};

/// A choir of one plain voice: no vibrato, no breath, and with no spread
/// a voice that does not wander, which is what can be measured.
fn soloist() -> Choir {
    let mut choir = Choir::new();
    for (p, v) in [(SINGERS, 1.0), (VIBRATO, 0.0), (BREATH, 0.0), (SPREAD, 0.0)] {
        choir.set_param(p, v);
    }
    choir
}

/// A choir with `settings` changed from the defaults.
fn choir(settings: &[(u32, f64)]) -> Choir {
    let mut choir = Choir::new();
    for &(p, v) in settings {
        choir.set_param(p, v);
    }
    choir
}

/// The second half of one second of `key` held, left channel.
fn held(choir: &mut Choir, key: u8, velocity: f32, setup: Setup) -> Vec<f32> {
    let frames = setup.sample_rate as usize;
    let r = render(choir, frames, &[], &[(0, note_on(key, velocity))], setup);
    r.channels[0][frames / 2..].to_vec()
}

/// What sounds in `x`, a recording at 48 kHz.
fn heard(x: &[f32]) -> Spectrum {
    Spectrum::of(x, 48000.0)
}

/// How near a pitch counts as that pitch, as a share of it: a third of a
/// semitone. No voice is on a pitch exactly, cycle after cycle.
const NEAR: f64 = 0.02;

/// How strongly a note of `hz` is present: all that sounds [`NEAR`] it.
/// A recording shorter than a hundred periods of the note is too short
/// to tell so little apart, and what is a semitone away is counted in
/// part.
fn strength(heard: &Spectrum, hz: f64) -> f64 {
    heard.between(hz * (1.0 - NEAR), hz * (1.0 + NEAR))
}

/// How far from `hz` the pitch is that sounds within two semitones of
/// it, in cents.
fn cents_off(heard: &Spectrum, hz: f64) -> f64 {
    1200.0 * (heard.middle(hz * 0.89, hz * 1.12) / hz).log2()
}

#[test]
fn the_measure_finds_a_tone_wherever_it_is_and_how_strong_it_is() {
    let cases = [
        (220.0, 24000, 48000.0),
        (223.7, 24000, 48000.0),
        (3210.0, 12000, 48000.0),
        (220.0, 16384, 44100.0),
        (9000.0, 11025, 22050.0),
        (440.0, 96000, 192000.0),
    ];
    for (hz, frames, rate) in cases {
        let x = sine(hz, 0.5, rate, frames);
        let heard = Spectrum::of(&x, rate);
        let at = strength(&heard, hz);
        assert!((at - 0.25).abs() < 0.005, "{hz} at {rate}: {at}");
        let beside = strength(&heard, hz * 1.06);
        assert!(beside < 0.01 * at, "{hz} at {rate}: {beside}");
        let off = cents_off(&heard, hz);
        assert!(off.abs() < 0.5, "{hz} at {rate}: {off} cents");
        assert!((cents_off(&heard, hz * 1.03) + 51.2).abs() < 0.5);
        let all = heard.between(20.0, rate / 2.0);
        assert!((all - 0.25).abs() < 0.005, "{hz} at {rate}: {all}");
    }
    // As much noise as there is, whatever the length.
    for frames in [1000, 24000] {
        let x = noise(7, 0.5, frames);
        let all = heard(&x).between(0.0, 24000.0);
        let is = f64::from(rms(&x)) / 2f64.sqrt();
        assert!((all / is - 1.0).abs() < 0.05, "{frames}: {all} of {is}");
    }
}

#[test]
#[should_panic(expected = "of a spectrum up to 11025 Hz")]
fn the_measure_refuses_what_a_recording_cannot_hold() {
    Spectrum::of(&sine(440.0, 0.5, 22050.0, 1000), 22050.0).between(10000.0, 20000.0);
}

#[test]
#[should_panic(expected = "of a spectrum up to 24000 Hz")]
fn the_measure_refuses_a_range_that_ends_before_it_begins() {
    heard(&sine(440.0, 0.5, 48000.0, 1000)).between(1000.0, 500.0);
}

/// Seconds to frames at the listening rate.
fn at(seconds: f64) -> usize {
    (seconds * 48000.0) as usize
}

/// `keys` held together from `from` to `to` seconds.
fn chord(keys: &[u8], from: f64, to: f64, velocity: f32) -> Vec<(usize, EventKind)> {
    keys.iter()
        .flat_map(|&key| [(at(from), note_on(key, velocity)), (at(to), note_off(key))])
        .collect()
}

/// Events and the frames they come at.
type Events = Vec<(usize, EventKind)>;

/// One sung note of a line: its syllable in IPA, key, start and length in
/// seconds.
type Sung = (&'static str, u8, f64, f64);

/// The lyric of each note, under the name it is announced with.
type Lyrics = Vec<(u64, &'static str)>;

/// The lyrics and the events of `line`, sung by one part, with note
/// numbers from `first`, as a note player sends them at `rate` frames a
/// second: each note is announced as far ahead as the choir asks, or at
/// frame 0 with what notice is left.
fn sung_at(line: &[Sung], first: i32, velocity: f32, rate: f64) -> (Lyrics, Events) {
    let frame = |seconds: f64| (seconds * rate) as usize;
    let notice = (NOTICE * rate).ceil() as usize;
    let mut lyrics = Vec::new();
    let mut events = Vec::new();
    for (i, &(ipa, key, start, length)) in line.iter().enumerate() {
        let note_id = first + i as i32;
        let uid = note_id as u64;
        lyrics.push((uid, ipa));
        let (on, off) = (frame(start), frame(start + length));
        let told = on.saturating_sub(notice);
        let ahead = EventKind::NoteAhead {
            channel: 0,
            key,
            velocity,
            note_id,
            starts_in: (on - told) as u32,
            length: (off - on) as u32,
            uid,
        };
        events.push((told, ahead));
        events.push((on, note_on_id(key, velocity, note_id)));
        events.push((off, note_off_id(key, note_id)));
    }
    // In the order they come, and the notes in the order they start.
    events.sort_by_key(|&(frame, _)| frame);
    (lyrics, events)
}

/// [`sung_at`] the listening rate.
fn sung(line: &[Sung], first: i32, velocity: f32) -> (Lyrics, Events) {
    sung_at(line, first, velocity, 48000.0)
}

fn note_on_id(key: u8, velocity: f32, note_id: i32) -> EventKind {
    EventKind::NoteOn {
        channel: 0,
        key,
        velocity,
        note_id,
    }
}

fn note_off_id(key: u8, note_id: i32) -> EventKind {
    EventKind::NoteOff {
        channel: 0,
        key: Some(key),
        velocity: 0.0,
        note_id,
    }
}

/// `choir` with `lyrics` as the words of its track.
fn with_words(mut choir: Choir, lyrics: Lyrics) -> Choir {
    let mut feed = choir.open_words_feed().expect("a choir sings words");
    let sent = feed.send(Words::new(lyrics).into());
    sent.expect("a new feed has room");
    choir
}

/// A choir that sings `parts`, each a line of its own, and the events of
/// all of them.
fn singing(choir: Choir, parts: &[&[Sung]]) -> (Choir, Vec<(usize, EventKind)>) {
    let mut lyrics = Vec::new();
    let mut events = Vec::new();
    for (i, part) in parts.iter().enumerate() {
        let (l, e) = sung(part, 1000 * i as i32, 0.75);
        lyrics.extend(l);
        events.extend(e);
    }
    events.sort_by_key(|&(frame, _)| frame);
    (with_words(choir, lyrics), events)
}

/// A short performance that uses most of what the choir does.
fn performance(setup: Setup) -> Vec<Vec<f32>> {
    let mut choir = choir(&[(SINGERS, 3.0), (RELEASE, 40.0)]);
    let events = [
        (0, note_on(48, 1.0)),
        (0, note_on(55, 0.7)),
        (300, note_on(64, 0.5)),
        (1200, param(VOWEL, 4.0)),
        (2000, EventKind::Midi([0xE0, 0, 0x60])),
        (2500, note_off(48)),
        (2600, param(SECTION, 1.0)),
        (3000, note_off(55)),
        (3000, note_off(64)),
        (3500, note_on(84, 1.0)),
        (5000, EventKind::Midi([0x80, 84, 0])),
    ];
    render(&mut choir, 8000, &[], &events, setup).channels
}

/// At the rate of the other devices' golden files a singer takes two steps
/// for each sample.
#[test]
fn golden() {
    check_golden("choir", &performance(Setup::golden()));
}

/// At the usual rates a singer takes one.
#[test]
fn golden_at_48_khz() {
    let setup = Setup {
        sample_rate: 48000.0,
        ..Setup::golden()
    };
    check_golden("choir-48k", &performance(setup));
}

/// A is 220 Hz, at every sample rate: also where a singer steps more or
/// less often than the output does.
#[test]
fn sings_in_tune_and_as_loud_at_every_sample_rate() {
    let level_at = |sample_rate: f64| {
        let setup = Setup {
            sample_rate,
            ..Setup::default()
        };
        let x = held(&mut soloist(), 57, 0.8, setup);
        // Within five cents, over half a second.
        let off = cents_off(&Spectrum::of(&x, sample_rate), 220.0);
        assert!(off.abs() < 5.0, "{sample_rate}: {off} cents");
        f64::from(rms(&x))
    };
    let usual = level_at(48000.0);
    for sample_rate in [22050.0, 32000.0, 44100.0, 88200.0, 96000.0, 192000.0] {
        let level = level_at(sample_rate);
        assert!(
            (0.6..1.6).contains(&(level / usual)),
            "{sample_rate}: {level} next to {usual}"
        );
    }
}

/// What tells vowels apart is where the second resonance is: low for "oo",
/// high for "ee", with "ah" loudest in between.
#[test]
fn vowels_are_told_apart_by_their_resonances() {
    let balance = |vowel: f64| {
        let mut tenor = soloist();
        tenor.set_param(SECTION, 3.0);
        tenor.set_param(VOWEL, vowel);
        let x = held(&mut tenor, 48, 0.8, Setup::default());
        let heard = heard(&x);
        heard.between(1500.0, 2300.0) / heard.between(500.0, 1300.0)
    };
    let [oo, oh, ah, eh, ee] = [0.0, 1.0, 2.0, 3.0, 4.0].map(balance);
    assert!(
        ee > 4.0 * ah && eh > 4.0 * ah,
        "oo {oo} oh {oh} ah {ah} eh {eh} ee {ee}"
    );
    assert!(
        ah > 2.0 * oo.min(oh),
        "oo {oo} oh {oh} ah {ah} eh {eh} ee {ee}"
    );
}

/// No note blares and none is lost. A resonance of the mouth that sits on
/// the note itself makes it many times louder than its neighbours (60
/// times, before the mouth opened for high notes), and a note far above
/// every resonance all but disappears. Vowels and voices do differ in
/// loudness, as they do when sung: this holds them within 20 dB.
#[test]
fn no_voice_vowel_or_pitch_blares_or_is_lost() {
    let mut levels = Vec::new();
    for section in 0..5 {
        for vowel in 0..5 {
            // C2 to D6: the lowest bass to the highest soprano.
            for key in (36u8..=86).step_by(5) {
                let mut solo = soloist();
                solo.set_param(SECTION, f64::from(section));
                solo.set_param(VOWEL, f64::from(vowel));
                let x = held(&mut solo, key, 1.0, Setup::default());
                assert!(peak(&x) < 0.3, "{section} {vowel} {key}: {}", peak(&x));
                levels.push((rms(&x), section, vowel, key));
            }
        }
    }
    let by_level = |a: &(f32, i32, i32, u8), b: &(f32, i32, i32, u8)| a.0.total_cmp(&b.0);
    let quietest = levels.iter().copied().min_by(by_level).unwrap();
    let loudest = levels.iter().copied().max_by(by_level).unwrap();
    assert!(
        loudest.0 < 10.0 * quietest.0,
        "(level, section, vowel, key): {quietest:?} to {loudest:?}"
    );
}

/// What singers were measured to have on every vowel: little above
/// 5 kHz. All that sounds there, the overtones and what the unevenness
/// of the folds makes of them, is under a fourteenth of what is below
/// 1 kHz for every voice and vowel and a fiftieth over them all at
/// 48 kHz, where the voice was set against the singers; a mouth's high
/// resonances fall elsewhere at another rate, where it is a little more.
#[test]
fn a_held_vowel_has_little_at_the_top_at_every_sample_rate() {
    for sample_rate in [22050.0, 44100.0, 48000.0, 88200.0, 96000.0, 192000.0] {
        let (most, most_of_all) = if sample_rate == 48000.0 {
            (0.07, 0.02)
        } else {
            (0.08, 0.025)
        };
        let mut all = 0.0;
        for section in [0.0, 1.0, 2.0, 3.0, 4.0] {
            for vowel in [0.0, 1.0, 2.0, 3.0, 4.0] {
                let mut solo = soloist();
                solo.set_param(SECTION, section);
                solo.set_param(VOWEL, vowel);
                let setup = Setup {
                    sample_rate,
                    ..Setup::default()
                };
                let x = held(&mut solo, 48, 0.8, setup);
                let heard = Spectrum::of(&x, sample_rate);
                let (top, low) = (heard.between(5000.0, 8000.0), heard.between(100.0, 1000.0));
                assert!(
                    top < most * low,
                    "{sample_rate}, section {section}, vowel {vowel}: {top} over {low}"
                );
                all += top / low;
            }
        }
        assert!(all / 25.0 < most_of_all, "{sample_rate}: {}", all / 25.0);
    }
}

/// How bright `x` is: what sounds from 2 to 6 kHz next to what sounds
/// below 1 kHz.
fn brightness(x: &[f32], sample_rate: f64) -> f64 {
    let heard = Spectrum::of(x, sample_rate);
    heard.between(2000.0, 6000.0) / heard.between(100.0, 1000.0)
}

/// Nine seconds of one voice on the A of 220 Hz at `sample_rate`, plain
/// but for its `spread`.
fn long_note(sample_rate: f64, spread: f64) -> Vec<f32> {
    let setup = Setup {
        sample_rate,
        ..Setup::default()
    };
    let mut solo = soloist();
    solo.set_param(SPREAD, spread);
    let frames = (9.0 * sample_rate) as usize;
    let events = [(0, note_on(57, 0.8))];
    render(&mut solo, frames, &[], &events, setup).channels[0].clone()
}

/// A voice blooms: the note is there at once, soft and dark, and its
/// strength and overtones come in over the first half second. A note
/// that is whole from its first moment is a struck one.
#[test]
fn a_note_blooms_at_every_sample_rate() {
    for sample_rate in [44100.0, 48000.0, 96000.0] {
        let x = long_note(sample_rate, 0.0);
        let span =
            |from: f64, to: f64| &x[(from * sample_rate) as usize..(to * sample_rate) as usize];
        let (first, soon, whole) = (span(0.03, 0.11), span(0.4, 0.6), span(0.6, 0.9));
        let softer = rms(first) / rms(whole);
        assert!((0.35..0.55).contains(&softer), "{sample_rate}: {softer}");
        let darker = brightness(first, sample_rate) / brightness(whole, sample_rate);
        assert!((0.25..0.6).contains(&darker), "{sample_rate}: {darker}");
        let nearly = rms(soon) / rms(whole);
        assert!((0.9..1.0).contains(&nearly), "{sample_rate}: {nearly}");
    }
}

/// The consonants that lead into a note are as loud as ever: it is the
/// voice that blooms, not the air.
#[test]
fn what_leads_into_a_note_is_not_softened_by_its_bloom() {
    let vowel = solo_line(&[("ɑ", 52, 0.5, 1.5)], 2.5);
    let sung = rms(&vowel[at(1.5)..at(1.9)]);
    for (led, least, most) in [("sɑ", 0.15, 0.5), ("ʃɑ", 0.15, 0.5)] {
        let x = solo_line(&[(led, 52, 0.5, 1.5)], 2.5);
        let loud = rms(&x[at(0.44)..at(0.48)]) / sung;
        assert!(
            (least..most).contains(&loud),
            "{led} is {loud} of the vowel"
        );
    }
}

/// The middle of `all` and the usual distance from it.
fn wanders(all: &[f64]) -> (f64, f64) {
    let middle = all.iter().sum::<f64>() / all.len() as f64;
    let apart = all.iter().map(|v| (v - middle).powi(2)).sum::<f64>() / all.len() as f64;
    (middle, apart.sqrt())
}

/// How a long note moves from one quarter of a second to the next, from
/// where it has bloomed: how far off its pitch is in the middle and how
/// far it wanders in cents, and how far its loudness and its brightness
/// wander in dB.
fn stillness(sample_rate: f64, spread: f64) -> (f64, [f64; 3]) {
    let decibels = |ratio: f64| 20.0 * ratio.log10();
    let x = long_note(sample_rate, spread);
    let quarters: Vec<&[f32]> = x[sample_rate as usize..]
        .chunks_exact((sample_rate / 4.0) as usize)
        .collect();
    let of = |measure: &dyn Fn(&[f32]) -> f64| {
        let all: Vec<f64> = quarters.iter().map(|q| measure(q)).collect();
        wanders(&all)
    };
    let (off, pitch) = of(&|q| cents_off(&Spectrum::of(q, sample_rate), 220.0));
    let (_, level) = of(&|q| decibels(f64::from(rms(q))));
    let (_, bright) = of(&|q| decibels(brightness(q, sample_rate)));
    (off, [pitch, level, bright])
}

/// No voice holds still: over a long note the pitch, the loudness and
/// the brightness all wander a little, about where they belong, and
/// further with more spread. With none the voice is as still as the
/// unevenness of its folds leaves it.
#[test]
fn a_held_note_wanders_with_the_spread_about_its_pitch_at_every_sample_rate() {
    for sample_rate in [44100.0, 48000.0, 96000.0] {
        let (off, [pitch, level, bright]) = stillness(sample_rate, 0.0);
        assert!(off.abs() < 1.0, "{sample_rate}: {off} cents off");
        assert!(pitch < 2.5, "{sample_rate}: {pitch} cents");
        assert!(level < 0.1, "{sample_rate}: {level} dB");
        assert!(bright < 0.1, "{sample_rate}: {bright} dB brighter");

        let (off, [pitch, level, bright]) = stillness(sample_rate, 0.5);
        assert!(off.abs() < 5.0, "{sample_rate}: {off} cents off");
        assert!((4.0..11.0).contains(&pitch), "{sample_rate}: {pitch} cents");
        assert!((0.2..1.0).contains(&level), "{sample_rate}: {level} dB");
        assert!(
            (1.0..4.0).contains(&bright),
            "{sample_rate}: {bright} dB brighter"
        );

        let (_, [further, ..]) = stillness(sample_rate, 1.0);
        assert!(further > 1.5 * pitch, "{sample_rate}: {further} cents");
    }
}

#[test]
fn a_note_sung_harder_is_louder_and_brighter() {
    let sung = |velocity: f32| {
        let x = held(&mut soloist(), 48, velocity, Setup::default());
        (rms(&x), brightness(&x, 48000.0))
    };
    let (soft, soft_bright) = sung(0.2);
    let (hard, hard_bright) = sung(1.0);
    assert!(hard > 1.5 * soft, "{soft} to {hard}");
    assert!(
        hard_bright > 1.5 * soft_bright,
        "{soft_bright} to {hard_bright}"
    );
}

#[test]
fn brightness_and_breath_are_heard() {
    let top = |settings: &[(u32, f64)]| {
        let mut solo = soloist();
        for &(p, v) in settings {
            solo.set_param(p, v);
        }
        let x = held(&mut solo, 48, 0.8, Setup::default());
        // At the very top there is next to nothing but breath.
        let heard = heard(&x);
        (
            heard.between(3000.0, 8000.0),
            heard.between(10000.0, 20000.0),
        )
    };
    let (dark, _) = top(&[(BRIGHTNESS, 0.0)]);
    let (bright, dry) = top(&[(BRIGHTNESS, 1.0)]);
    let (_, airy) = top(&[(BRIGHTNESS, 1.0), (BREATH, 1.0)]);
    assert!(bright > 3.0 * dark, "{dark} to {bright}");
    assert!(airy > 3.0 * dry, "{dry} to {airy}");
}

/// One singer stands in the middle; a choir fills the width it is given.
#[test]
fn singers_are_spread_over_the_width() {
    let sides = |settings: &[(u32, f64)]| {
        let frames = 48000;
        let mut c = choir(settings);
        let r = render(
            &mut c,
            frames,
            &[],
            &[(0, note_on(57, 0.8))],
            Setup::default(),
        );
        let differ = r.channels[0]
            .iter()
            .zip(&r.channels[1])
            .any(|(l, r)| l != r);
        (
            differ,
            rms(&r.channels[0][frames / 2..]),
            rms(&r.channels[1][frames / 2..]),
        )
    };
    assert!(!sides(&[(SINGERS, 1.0)]).0, "one singer is in the middle");
    assert!(
        !sides(&[(SINGERS, 8.0), (WIDTH, 0.0)]).0,
        "no width: all in the middle"
    );
    let (differ, left, right) = sides(&[(SINGERS, 8.0), (WIDTH, 1.0)]);
    assert!(differ);
    assert!((0.5..2.0).contains(&(left / right)), "{left} and {right}");
}

/// The Singers setting changes how many sing, not how loud the choir is.
#[test]
fn a_larger_choir_is_fuller_not_louder() {
    let level = |singers: f64| {
        let mut c = choir(&[(SINGERS, singers)]);
        let x = held(&mut c, 57, 0.8, Setup::default());
        (rms(&x), c.active_singers())
    };
    let (one, alone) = level(1.0);
    assert_eq!(alone, 1);
    for singers in [2.0, 6.0, 16.0] {
        let (many, sounding) = level(singers);
        assert_eq!(sounding, singers as usize);
        assert!(
            (0.5..2.0).contains(&(many / one)),
            "{singers}: {many} next to {one}"
        );
    }
}

#[test]
fn a_key_struck_again_is_sung_by_the_same_singers() {
    let s = Setup::default();
    let mut c = choir(&[(SINGERS, 6.0)]);
    let events = [
        (0, note_on(60, 0.8)),
        (4000, note_on(60, 0.8)),
        (8000, note_off(60)),
        (9000, note_on(60, 0.8)),
    ];
    render(&mut c, 12000, &[], &events, s);
    assert_eq!(c.active_singers(), 6);
}

/// A singer who would have come in late does not come in after the note
/// has ended.
#[test]
fn a_note_that_ends_before_a_singer_comes_in_is_not_sung_by_them() {
    let s = Setup::default();
    let mut c = choir(&[
        (SINGERS, 16.0),
        (SPREAD, 1.0),
        (RELEASE, 1.0),
        (ATTACK, 1.0),
    ]);
    let events = [(0, note_on(60, 0.8)), (48, note_off(60))];
    let r = render(&mut c, 4800, &[], &events, s);
    assert_eq!(c.active_singers(), 0);
    assert!(r.channels[0][480..].iter().all(|&x| x == 0.0));
    assert!(
        peak(&r.channels[0][..480]) > 0.0,
        "the first singer was on time"
    );
}

#[test]
fn polyphony_counts_notes_and_the_choir_stays_bounded_and_realtime_safe() {
    let s = Setup::default();
    let mut c = choir(&[(SINGERS, 4.0), (POLYPHONY, 3.0)]);
    let mut events: Vec<_> = (0..200)
        .map(|i| (i * 97, note_on(30 + (i * 7 % 60) as u8, 1.0)))
        .collect();
    events.extend(
        (0..200)
            .filter(|i| i % 3 == 0)
            .map(|i| (i * 97 + 40, note_off(30 + (i * 7 % 60) as u8))),
    );
    events.sort_by_key(|e| e.0);
    let r = render(&mut c, 48000, &[], &events, s);
    assert!(c.active_singers() <= 12, "{}", c.active_singers());
    assert!(r.channels[0].iter().all(|x| x.is_finite() && x.abs() < 4.0));
}

/// The largest choir on the most notes is capped, and the cap is lower
/// where each singer takes more steps a second.
#[test]
fn the_largest_choir_is_capped_by_the_sample_rate() {
    for (sample_rate, most) in [(48000.0, MAX_SINGING), (96000.0, MAX_SINGING / 2)] {
        let setup = Setup {
            sample_rate,
            ..Setup::default()
        };
        let mut c = choir(&[(SINGERS, 16.0), (POLYPHONY, 16.0)]);
        let events: Vec<_> = (0..16)
            .map(|i| (i * 10, note_on(40 + 2 * i as u8, 1.0)))
            .collect();
        let r = render(&mut c, 9600, &[], &events, setup);
        assert_eq!(c.active_singers(), most, "{sample_rate}");
        assert!(r.channels[0].iter().all(|x| x.is_finite() && x.abs() < 4.0));
    }
}

/// A note beyond the polyphony takes the place of the oldest one, all of
/// its singers at once.
#[test]
fn the_oldest_note_is_stolen_whole() {
    let mut c = choir(&[
        (SINGERS, 4.0),
        (POLYPHONY, 2.0),
        (VIBRATO, 0.0),
        (SPREAD, 0.0),
    ]);
    let events = [
        (0, note_on(45, 0.8)),
        (100, note_on(52, 0.8)),
        (24000, note_on(57, 0.8)),
    ];
    let r = render(&mut c, 48000, &[], &events, Setup::default());
    assert_eq!(c.active_singers(), 8);
    let (before, after) = r.channels[0].split_at(24000);
    let (before, after) = (heard(&before[12000..]), heard(&after[12000..]));
    // Overtones of the stolen A that neither the E nor the higher A has.
    for gone in [550.0, 770.0] {
        let (was, is) = (strength(&before, gone), strength(&after, gone));
        assert!(was > 5.0 * is, "{gone} Hz: {was} before, {is} after");
    }
    let stays = 164.81;
    let (was, is) = (strength(&before, stays), strength(&after, stays));
    assert!(is > 0.7 * was, "the E: {was} before, {is} after");
}

/// Another kind of voice has a longer or shorter throat. The sound in it
/// carries on while it changes: no gap and no bang.
#[test]
fn a_section_change_under_a_held_note_leaves_no_gap() {
    let mut solo = soloist();
    solo.set_param(SECTION, 1.0);
    let events = [(0, note_on(57, 0.8)), (24000, param(SECTION, 4.0))];
    let r = render(&mut solo, 48000, &[], &events, Setup::default());
    let x = &r.channels[0];
    let silent = x[12000..].iter().filter(|&&v| v == 0.0).count();
    assert_eq!(silent, 0);
    let (before, during) = (peak(&x[12000..24000]), peak(&x[24000..36000]));
    assert!(during < 1.5 * before, "{before} to {during}");
    assert!(steepest(&x[24000..36000]) < 2.0 * steepest(&x[12000..24000]));
}

/// Notes that sound keep their singers, and their loudness, when the size
/// of the choir changes under them.
#[test]
fn a_change_of_size_leaves_sounding_notes_as_they_are() {
    let mut c = choir(&[(SINGERS, 16.0), (SPREAD, 0.0)]);
    let events = [(0, note_on(57, 0.8)), (24000, param(SINGERS, 1.0))];
    let r = render(&mut c, 48000, &[], &events, Setup::default());
    assert_eq!(c.active_singers(), 16);
    let x = &r.channels[0];
    let (before, after) = (rms(&x[12000..24000]), rms(&x[36000..]));
    assert!(
        (0.8..1.25).contains(&(after / before)),
        "{before} to {after}"
    );
}

#[test]
fn a_note_dies_away_over_its_release() {
    let mut c = choir(&[(SINGERS, 4.0), (RELEASE, 100.0)]);
    let events = [(0, note_on(57, 0.8)), (24000, note_off(57))];
    let r = render(&mut c, 48000, &[], &events, Setup::default());
    let x = &r.channels[0];
    let (held, early, late) = (
        rms(&x[19200..24000]),
        rms(&x[24480..25440]),
        rms(&x[28800..33600]),
    );
    assert!(early < held && early > 0.05 * held, "{held}, then {early}");
    assert!(late < 0.02 * held, "{held}, then {late}");
    assert_eq!(c.active_singers(), 0);
    assert!(x[40000..].iter().all(|&v| v == 0.0));
}

/// A key struck again while its note dies away is sung on by the same
/// singers from where their voices are, not from silence.
#[test]
fn a_key_struck_again_while_it_dies_away_carries_on() {
    let settings = [
        (SINGERS, 4.0),
        (SPREAD, 0.0),
        (RELEASE, 400.0),
        (ATTACK, 200.0),
    ];
    let mut c = choir(&settings);
    let events = [
        (0, note_on(57, 0.8)),
        (24000, note_off(57)),
        (26400, note_on(57, 0.8)),
    ];
    let r = render(&mut c, 48000, &[], &events, Setup::default());
    assert_eq!(c.active_singers(), 4);
    let x = &r.channels[0];
    // It is a new note, which blooms, and so a little softer at first.
    let (held, at_restart) = (rms(&x[19200..24000]), rms(&x[26400..27360]));
    assert!(at_restart > 0.2 * held, "{held}, then {at_restart}");
    assert!(steepest(&x[26300..26600]) < 2.0 * steepest(&x[19200..24000]));
}

#[test]
fn reset_in_the_middle_of_a_note_starts_afresh() {
    let s = Setup::default();
    let events = [(0, note_on(57, 0.8)), (0, note_on(64, 0.8))];
    let timeline = daw_core::time::Timeline::constant(s.bpm, 4, 4);
    let mut c = Choir::new();
    let fresh = render(&mut c, 4800, &[], &events, s).channels;
    c.reset();
    assert_eq!(c.active_singers(), 0);
    let again = render_prepared(&mut c, 4800, &[], &events, s, &timeline).channels;
    assert_eq!(fresh, again);
}

/// The same notes give the same sound, whatever the block size and however
/// often it is played: nothing is left to chance but what `reset` seeds.
#[test]
fn the_same_performance_sounds_the_same_every_time() {
    let events = [
        (0, param(VOWEL, 2.0)),
        (0, note_on(48, 1.0)),
        (100, note_on(55, 0.7)),
        (1300, param(VOWEL, 0.0)),
        (2500, note_off(48)),
        (3001, note_on(67, 0.9)),
    ];
    let sing = |c: &mut Choir, block: usize| {
        let setup = Setup {
            block,
            ..Setup::default()
        };
        render(c, 9600, &[], &events, setup).channels
    };
    let mut c = Choir::new();
    let first = sing(&mut c, 64);
    assert_eq!(first, sing(&mut c, 64), "played again");
    assert_eq!(first, sing(&mut c, 257), "another block size");
    assert_eq!(first, sing(&mut Choir::new(), 1), "another choir");
}

#[test]
fn pitch_bend_moves_the_note_by_its_range() {
    let mut solo = soloist();
    solo.set_param(BEND_RANGE, 12.0);
    let events = [
        (0, EventKind::Midi([0xE0, 0x7F, 0x7F])),
        (0, note_on(45, 0.8)),
    ];
    let r = render(&mut solo, 48000, &[], &events, Setup::default());
    let heard = heard(&r.channels[0][24000..]);
    // An octave up from 110 Hz, all but the last step of the wheel: the
    // note is there to within five cents, and no longer where it was.
    let up = 220.0 * 2f64.powf(-1.0 / 8192.0);
    let off = cents_off(&heard, up);
    assert!(off.abs() < 5.0, "{off} cents");
    for below in [110.0, 165.0] {
        assert!(strength(&heard, up) > 8.0 * strength(&heard, below));
    }
}

#[test]
fn all_sound_off_silences_at_once() {
    let s = Setup::default();
    let mut c = choir(&[(RELEASE, 5000.0)]);
    let events = [
        (0, note_on(60, 1.0)),
        (2000, EventKind::Midi([0xB0, 120, 0])),
    ];
    let r = render(&mut c, 9600, &[], &events, s);
    assert_eq!(c.active_singers(), 0);
    assert!(r.channels[0][4800..].iter().all(|&x| x == 0.0));
}

#[test]
fn silence() {
    check_silence(&mut Choir::new());
}

#[test]
fn denormals() {
    let events = [
        (0, note_on(60, 1.0)),
        (0, note_on(67, 1.0)),
        (4800, note_off(60)),
        (4800, note_off(67)),
    ];
    check_denormals(&mut Choir::new(), &[], &events, 2.0);
}

/// One plain tenor that sings `line`, left channel, for `seconds`.
fn solo_line(line: &[Sung], seconds: f64) -> Vec<f32> {
    let (mut choir, events) = singing(soloist(), &[line]);
    let setup = Setup::default();
    render(&mut choir, at(seconds), &[], &events, setup).channels[0].clone()
}

/// How much of `x` is hiss: the size of its sample-to-sample steps next to
/// its own size. A sung vowel is far below 1, a hiss is above it.
fn hissiness(x: &[f32]) -> f32 {
    let steps: Vec<f32> = x.windows(2).map(|w| w[1] - w[0]).collect();
    rms(&steps) / rms(x).max(1e-12)
}

#[test]
fn a_stop_is_silent_and_then_let_go_and_a_hiss_is_a_hiss() {
    // Each on a note of one second that starts at 0.5 s; the consonants
    // after the vowel end with the note.
    let vowel = solo_line(&[("ɑ", 52, 0.5, 1.0)], 2.0);
    let sung = rms(&vowel[at(1.0)..at(1.4)]);
    assert!(hissiness(&vowel[at(1.0)..at(1.4)]) < 0.5);

    for stop in ["ɑp", "ɑt", "ɑk"] {
        let x = solo_line(&[(stop, 52, 0.5, 1.0)], 2.0);
        let shut = rms(&x[at(1.455)..at(1.48)]);
        assert!(shut < sung * 1e-2, "{stop} is held shut: {shut} of {sung}");
        let let_go = peak(&x[at(1.5)..at(1.53)]);
        assert!(let_go > sung * 0.1, "{stop} is let go: {let_go}");
        assert!(let_go < sung * 6.0, "{stop} is no bang: {let_go}");
    }
    let plain = hissiness(&vowel[at(1.0)..at(1.4)]);
    for (hiss, least, most) in [("ɑs", 0.15, 0.5), ("ɑʃ", 0.15, 0.5), ("ɑf", 0.05, 0.2)] {
        let x = solo_line(&[(hiss, 52, 0.5, 1.0)], 2.0);
        let held = &x[at(1.44)..at(1.49)];
        assert!(hissiness(held) > 3.0 * plain, "{hiss}: {}", hissiness(held));
        let loud = rms(held) / sung;
        assert!(
            (least..most).contains(&loud),
            "{hiss} is {loud} of the vowel"
        );
    }
    // A hum is the voice, softer and darker than the vowel.
    let x = solo_line(&[("ɑm", 52, 0.5, 1.0)], 2.0);
    let hum = &x[at(1.45)..at(1.49)];
    let loud = rms(hum) / sung;
    assert!((0.1..0.8).contains(&loud), "m is {loud} of the vowel");
    assert!(hissiness(hum) < plain);
}

#[test]
fn a_note_with_a_lyric_ends_by_itself_and_keeps_its_last_consonant() {
    // The key is let go 40 ms early, in the middle of the s.
    let (lyrics, mut events) = sung(&[("ɑs", 52, 0.0, 1.0)], 7, 0.8);
    let mut choir = with_words(soloist(), lyrics);
    choir.set_param(RELEASE, 5.0);
    events.last_mut().unwrap().0 = at(0.96);
    let x = render(&mut choir, at(2.0), &[], &events, Setup::default()).channels[0].clone();
    let end = &x[at(0.965)..at(0.995)];
    assert!(
        hissiness(end) > 0.4 && rms(end) > 1e-3,
        "{}",
        hissiness(end)
    );
    assert_eq!(peak(&x[at(1.6)..]), 0.0, "and the note is over");
    assert_eq!(choir.active_singers(), 0);
}

#[test]
fn all_notes_off_ends_a_lyric_at_once_and_a_live_note_has_none() {
    // A short note that starts at 0.1 s; all notes off comes 0.1 s in.
    let (lyrics, mut events) = sung(&[("lɑt", 52, 0.1, 0.3)], 7, 0.8);
    let mut choir = with_words(soloist(), lyrics);
    choir.set_param(RELEASE, 5.0);
    events.pop();
    events.push((at(0.2), EventKind::Midi([0xB0, 123, 0])));
    let x = render(&mut choir, at(1.0), &[], &events, Setup::default()).channels[0].clone();
    assert!(rms(&x[at(0.15)..at(0.2)]) > 1e-3);
    assert_eq!(
        peak(&x[at(0.3)..]),
        0.0,
        "nothing of the lyric is sung after it"
    );
    assert_eq!(choir.active_singers(), 0);

    // A note played live is not announced, so it has no lyric: it is
    // held until its key is let go.
    let events = [(0, note_on(52, 0.8)), (at(0.9), note_off(52))];
    let x = render(&mut choir, at(1.0), &[], &events, Setup::default()).channels[0].clone();
    assert!(rms(&x[at(0.6)..at(0.9)]) > 1e-3);
}

#[test]
fn a_line_is_sung_in_one_breath_and_the_pitch_slides() {
    let legato = [
        ("lɑ", 52, 0.5, 0.5),
        ("lɑ", 57, 1.0, 0.5),
        ("ɑ", 55, 1.5, 0.5),
    ];
    let settings = [(SINGERS, 3.0), (SPREAD, 0.0), (RELEASE, 200.0)];
    let (mut choir, events) = singing(choir(&settings), &[&legato]);
    // Just after the second note has begun, and the key of the first
    // was let go, its three singers are the only ones.
    render(&mut choir, at(1.02), &[], &events, Setup::default());
    assert_eq!(
        choir.active_singers(),
        3,
        "the singers of the first note sing on"
    );
    let x = render(&mut choir, at(2.0), &[], &events, Setup::default()).channels[0].clone();
    // The voice does not stop between the notes, and each is in tune.
    for joint in [1.0, 1.5] {
        let around = rms(&x[at(joint - 0.08)..at(joint + 0.02)]);
        assert!(
            around > 0.3 * rms(&x[at(0.7)..at(0.9)]),
            "at {joint}: {around}"
        );
    }
    for (key, from) in [(52.0, 0.7), (57.0, 1.2), (55.0, 1.7)] {
        let hz = 440.0 * 2f64.powf((key - 69.0) / 12.0);
        let off = cents_off(&heard(&x[at(from)..at(from + 0.25)]), hz);
        assert!(off.abs() < 15.0, "key {key}: {off} cents");
    }

    // With time between two notes, the second is a new breath: the voice
    // stops between them, and other singers begin.
    let apart = [("lɑ", 52, 0.5, 0.4), ("lɑ", 57, 1.2, 0.5)];
    let (mut choir, events) = singing(self::choir(&[(SINGERS, 3.0), (RELEASE, 20.0)]), &[&apart]);
    let x = render(&mut choir, at(2.0), &[], &events, Setup::default()).channels[0].clone();
    let between = rms(&x[at(0.96)..at(1.03)]);
    assert!(between < 0.02 * rms(&x[at(0.6)..at(0.8)]), "{between}");
    assert!(rms(&x[at(1.3)..at(1.6)]) > 1e-3);
}

#[test]
fn the_choir_asks_to_hear_of_notes_ahead_and_begins_their_consonants_before_them() {
    for sample_rate in [44100.0, 48000.0, 96000.0] {
        let mut choir = Choir::new();
        choir.prepare(sample_rate, 64);
        let asked = f64::from(choir.look_ahead()) / sample_rate;
        assert!((NOTICE..NOTICE + 1e-4).contains(&asked), "{asked}");
    }
    let line = [("sɑ", 52, 1.0, 0.5)];
    let x = solo_line(&line, 2.0);
    assert_eq!(peak(&x[..at(0.85)]), 0.0);
    let before = &x[at(0.94)..at(0.99)];
    assert!(rms(before) > 1e-4 && hissiness(before) > 0.4, "the s");
    let on = &x[at(1.1)..at(1.4)];
    assert!(rms(on) > 1e-3 && hissiness(on) < 0.3, "the vowel");

    // Told of only as it starts, the note is sung on its lyric all the
    // same, late: the s is on the note.
    let (lyrics, mut events) = sung(&line, 0, 0.75);
    let on_at = at(1.0);
    let EventKind::NoteAhead { starts_in, .. } = &mut events[0].1 else {
        panic!("the note is told of first");
    };
    *starts_in = 0;
    events[0].0 = on_at;
    let mut choir = with_words(soloist(), lyrics.clone());
    let x = render(&mut choir, at(2.0), &[], &events, Setup::default()).channels[0].clone();
    assert_eq!(peak(&x[..on_at]), 0.0);
    let late = &x[at(1.0)..at(1.03)];
    assert!(rms(late) > 1e-4 && hissiness(late) > 0.4, "the s, late");
    let on = &x[at(1.2)..at(1.4)];
    assert!(rms(on) > 1e-3 && hissiness(on) < 0.3);

    // Not told of at all, it is a note played live: no s.
    let mut choir = with_words(soloist(), lyrics);
    let x = render(&mut choir, at(2.0), &[], &events[1..], Setup::default()).channels[0].clone();
    let start = &x[at(1.0)..at(1.03)];
    assert!(
        rms(start) > 1e-4 && hissiness(start) < 0.4,
        "{}",
        hissiness(start)
    );
}

#[test]
fn a_note_that_is_called_off_is_not_sung_and_the_note_before_has_its_end_again() {
    // A note off for a note that was told of and has not started.
    let alone = [("lɑ", 52, 0.2, 1.0)];
    let line = [alone[0], ("stɑ", 55, 1.2, 0.5)];
    let (lyrics, events) = sung(&line, 0, 0.75);
    let told = events
        .iter()
        .position(|(_, e)| matches!(e, EventKind::NoteAhead { note_id: 1, .. }))
        .unwrap();
    for called_off in [events[told].0 + 100, at(1.15)] {
        let mut events: Events = events
            .iter()
            .filter(|(_, e)| !matches!(e, EventKind::NoteOn { note_id: 1, .. }))
            .filter(|(_, e)| !matches!(e, EventKind::NoteOff { note_id: 1, .. }))
            .copied()
            .collect();
        events.push((called_off, note_off_id(55, 1)));
        events.sort_by_key(|&(frame, _)| frame);
        let mut choir = with_words(soloist(), lyrics.clone());
        choir.set_param(RELEASE, 5.0);
        let x = render(&mut choir, at(2.5), &[], &events, Setup::default()).channels[0].clone();
        assert_eq!(peak(&x[at(1.3)..]), 0.0, "called off at {called_off}");
        assert_eq!(choir.active_singers(), 0);
        if called_off < at(1.0) {
            // The first note is sung as if nothing had followed it.
            let mut choir = with_words(soloist(), lyrics.clone());
            choir.set_param(RELEASE, 5.0);
            let (_, events) = sung(&alone, 0, 0.75);
            let whole = render(&mut choir, at(2.5), &[], &events, Setup::default());
            assert_eq!(x, whole.channels[0]);
        } else {
            // Its consonants had begun: they stop there.
            let begun = &x[at(1.1)..at(1.15)];
            assert!(rms(begun) > 1e-4, "{}", rms(begun));
        }
    }
}

#[test]
fn a_note_being_sung_ends_early_for_the_consonants_of_the_next() {
    // A rest too short for the s: the vowel before it gives up the rest
    // of the time, though it had begun before the choir knew of the s.
    let line = [("lɑ", 52, 0.2, 1.0), ("sɑ", 52, 1.23, 0.5)];
    let (lyrics, events) = sung(&line, 0, 0.75);
    let mut choir = with_words(soloist(), lyrics);
    choir.set_param(RELEASE, 5.0);
    let x = render(&mut choir, at(2.0), &[], &events, Setup::default()).channels[0].clone();
    let vowel = rms(&x[at(0.6)..at(1.0)]);
    let s = &x[at(1.18)..at(1.22)];
    assert!(hissiness(s) > 0.4, "{}", hissiness(s));
    assert!(rms(s) < 0.3 * vowel, "{} of {vowel}", rms(s));
}

#[test]
fn a_note_being_sung_closes_early_too_for_the_consonants_of_the_next() {
    // The t that closes the first note is shut and let go before the s,
    // which takes the rest and some of the end of the note.
    let line = [("lɑt", 52, 0.2, 1.0), ("sɑ", 52, 1.23, 0.5)];
    let x = solo_line(&line, 2.0);
    let vowel = rms(&x[at(0.6)..at(1.0)]);
    let shut = rms(&x[at(1.085)..at(1.105)]);
    assert!(shut < 0.01 * vowel, "{shut} of {vowel}");
    let let_go = &x[at(1.115)..at(1.13)];
    assert!(rms(let_go) > 0.2 * vowel && hissiness(let_go) > 0.5);
    let s = &x[at(1.15)..at(1.2)];
    assert!(rms(s) > 0.05 * vowel && hissiness(s) > 0.5);
}

#[test]
fn singers_begin_a_syllable_at_its_frame_wherever_that_is_in_a_block() {
    let setup = Setup {
        block: 1024,
        ..Setup::default()
    };
    for start in [1.0, 1.0113] {
        let (lyrics, events) = sung(&[("sɑ", 52, start, 0.5)], 0, 0.75);
        let mut choir = with_words(soloist(), lyrics);
        let x = render(&mut choir, at(1.2), &[], &events, setup).channels[0].clone();
        let first = x.iter().position(|&sample| sample != 0.0).unwrap();
        // The s takes 100 ms, and its air a few samples to get out.
        let begins = at(start) - at(0.1);
        assert!((begins..begins + 48).contains(&first), "{first} {begins}");
    }
}

#[test]
fn a_note_whose_singers_were_stopped_ahead_of_it_is_sung_all_the_same() {
    let line = [("sɑ", 52, 1.0, 0.5)];
    let (lyrics, events) = sung(&line, 0, 0.75);
    // Whether the stopped singers have died away by the note on or not.
    for release in [5.0, 400.0] {
        let rendered = |events: &Events| {
            let mut choir = with_words(soloist(), lyrics.clone());
            choir.set_param(RELEASE, release);
            let x = render(&mut choir, at(4.0), &[], events, Setup::default());
            (x.channels[0].clone(), choir.active_singers())
        };
        let (whole, _) = rendered(&events);
        let stops = [
            EventKind::Midi([0xB0, 123, 0]),
            EventKind::Midi([0xB0, 120, 0]),
            note_off(52),
        ];
        for stop in stops {
            let mut events = events.clone();
            events.push((at(0.95), stop));
            events.sort_by_key(|&(frame, _)| frame);
            let (x, left) = rendered(&events);
            let (sung, wanted) = (rms(&x[at(1.1)..at(1.4)]), rms(&whole[at(1.1)..at(1.4)]));
            assert!(
                (0.8..1.25).contains(&(sung / wanted)),
                "{stop:?}: {sung} of {wanted}"
            );
            assert_eq!(
                (peak(&x[at(3.9)..]), left),
                (0.0, 0),
                "and it ends as written"
            );
        }
    }
}

/// Words that come when a note was told of already are sung that time
/// round, as if they had been there from the start, unless singers have
/// begun the note: those keep the lyric they began.
#[test]
fn a_lyric_written_before_singers_begin_its_note_is_sung_that_time() {
    let line = |second: &'static str| [("lɑ", 52, 0.5, 1.0), (second, 55, 1.5, 1.0)];
    let (_, events) = sung(&line("stɑ"), 0, 0.75);
    let words = |second: &'static str| -> std::sync::Arc<Words> {
        Words::new(sung(&line(second), 0, 0.75).0).into()
    };
    let setup = Setup::default();
    let timeline = daw_core::time::Timeline::constant(setup.bpm, 4, 4);
    // The choir has the words `first`, and `then` from `when` seconds on.
    let rendered = |first: &'static str, then: &'static str, when: f64| {
        let mut choir = soloist();
        let mut feed = choir.open_words_feed().expect("a choir sings words");
        feed.send(words(first)).expect("a new feed has room");
        let split = at(when) / setup.block * setup.block;
        let mut x = render(&mut choir, split, &[], &events, setup).channels[0].clone();
        feed.send(words(then)).expect("the choir took the first");
        let later = events.iter().filter(|(frame, _)| *frame >= split);
        let later: Events = later.map(|&(frame, kind)| (frame - split, kind)).collect();
        let rest = render_prepared(&mut choir, at(3.0) - split, &[], &later, setup, &timeline);
        x.extend(&rest.channels[0]);
        x
    };
    let always = |lyric: &'static str| rendered(lyric, lyric, 0.1);
    let differs = |a: &[f32], b: &[f32]| a.iter().zip(b).any(|(a, b)| a != b);
    assert!(differs(&always("stɑ"), &always("mi")) && differs(&always("stɑ"), &always("")));

    // Half a second before the note: written, changed and taken off.
    assert_eq!(rendered("", "stɑ", 1.0), always("stɑ"));
    assert_eq!(rendered("stɑ", "mi", 1.0), always("mi"));
    assert_eq!(rendered("stɑ", "", 1.0), always(""));
    // As the s is sung, just before the note.
    assert_eq!(rendered("stɑ", "mi", 1.49), always("stɑ"));
}

#[test]
fn notes_begun_ahead_whose_singers_were_taken_for_others_are_not_begun_again() {
    // Three notes at once where two can sound: the note ons leave the
    // two that sing as they are, their vowels on the beat.
    let chord = [
        ("sɑ", 50, 1.0, 0.5),
        ("sɑ", 54, 1.0, 0.5),
        ("sɑ", 57, 1.0, 0.5),
    ];
    let on_the_beat = |notes: &[Sung]| {
        let parts: Vec<&[Sung]> = notes.chunks(1).collect();
        let (mut choir, events) = singing(choir(&[(SINGERS, 1.0), (POLYPHONY, 2.0)]), &parts);
        let x = render(&mut choir, at(2.0), &[], &events, Setup::default()).channels[0].clone();
        let beat = x[at(1.0)..at(1.04)].to_vec();
        (rms(&beat), hissiness(&beat))
    };
    let (two, _) = on_the_beat(&chord[1..]);
    let (loud, hiss) = on_the_beat(&chord);
    assert!(loud > 0.7 * two && hiss < 0.3, "{loud} of {two}, {hiss}");
}

#[test]
fn a_note_let_go_early_is_not_the_one_a_later_note_follows() {
    // A long note is let go at 1.0 s. Where it was written to end, a
    // second line goes from one note to the next.
    let (held, line) = (
        ("ɑ", 55, 0.2, 2.8),
        [("lɑt", 50, 2.0, 1.0), ("stɑ", 53, 3.0, 0.5)],
    );
    let rendered = |held_for: f64, let_go: f64, off: Option<EventKind>| {
        let (mut lyrics, mut events) = sung(&[(held.0, held.1, held.2, held_for)], 0, 0.75);
        let (l, e) = sung(&line, 10, 0.75);
        lyrics.extend(l);
        events.extend(e);
        let own = events
            .iter_mut()
            .find(|(_, e)| matches!(e, EventKind::NoteOff { note_id: 0, .. }));
        let own = own.unwrap();
        (own.0, own.1) = (at(let_go), off.unwrap_or(own.1));
        events.sort_by_key(|&(frame, _)| frame);
        let mut choir = with_words(soloist(), lyrics);
        choir.set_param(RELEASE, 5.0);
        render(&mut choir, at(4.0), &[], &events, Setup::default()).channels[0].clone()
    };
    let written_short = rendered(0.8, 1.0, None);
    assert!(rms(&written_short[at(2.2)..at(2.8)]) > 1e-3);
    // By its own note off, by a key let go without a note's number, by
    // all notes off and by all sound off.
    let offs = [
        None,
        Some(note_off(held.1)),
        Some(EventKind::Midi([0xB0, 123, 0])),
        Some(EventKind::Midi([0xB0, 120, 0])),
    ];
    for off in offs {
        let let_go_early = rendered(held.3, 1.0, off);
        assert_eq!(written_short[at(1.5)..], let_go_early[at(1.5)..], "{off:?}");
    }
}

#[test]
fn a_reset_forgets_the_notes_the_choir_was_told_of() {
    let (lyrics, events) = sung(&[("sɑt", 52, 0.5, 0.3)], 0, 0.75);
    let mut choir = with_words(soloist(), lyrics);
    choir.set_param(RELEASE, 5.0);
    render(&mut choir, at(0.3), &[], &events, Setup::default());
    choir.reset();
    // The note on alone is a note played live, held until its key is let
    // go; the lyric would have ended it.
    let events = [(0, note_on_id(52, 0.75, 0))];
    let x = render_prepared(
        &mut choir,
        at(1.0),
        &[],
        &events,
        Setup::default(),
        &daw_core::time::Timeline::constant(120.0, 4, 4),
    );
    assert!(rms(&x.channels[0][at(0.8)..]) > 1e-3);
}

#[test]
fn a_note_without_a_number_of_its_own_cannot_be_told_of() {
    // Its note on and off are those of a note played live, whatever was
    // announced under "no number": it is held until its key is let go.
    let (_, mut events) = sung(&[("sɑt", 52, 0.5, 0.3)], -1, 0.75);
    events.pop();
    let mut choir = with_words(soloist(), vec![(u64::MAX, "sɑt")]);
    let x = render(&mut choir, at(1.5), &[], &events, Setup::default()).channels[0].clone();
    assert_eq!(peak(&x[..at(0.5)]), 0.0);
    assert!(rms(&x[at(1.2)..]) > 1e-3);
}

#[test]
fn sung_words_stay_bounded_at_every_rate() {
    let words = [
        "stɹɑŋ", "tʃɑtʃ", "dʒʌdʒ", "ʃaɪn", "θɪŋks", "ʒu", "ðə", "kwɪk", "splæʃ", "hɑ", "ŋɑ", "xɑx",
    ];
    let line: Vec<Sung> = words
        .iter()
        .enumerate()
        .map(|(i, &ipa)| (ipa, [40, 52, 64][i % 3], 0.3 + i as f64 * 0.3, 0.3))
        .collect();
    for sample_rate in [44100.0, 48000.0, 96000.0, 192000.0] {
        let (lyrics, scaled) = sung_at(&line, 0, 1.0, sample_rate);
        let mut choir = with_words(choir(&[(SINGERS, 4.0)]), lyrics);
        let setup = Setup {
            sample_rate,
            ..Setup::default()
        };
        let frames = (4.5 * sample_rate) as usize;
        let r = render(&mut choir, frames, &[], &scaled, setup);
        for channel in &r.channels {
            assert!(channel.iter().all(|v| v.is_finite()), "{sample_rate}");
            let loudest = peak(channel);
            assert!((0.01..1.0).contains(&loudest), "{sample_rate}: {loudest}");
        }
        assert_eq!(choir.active_singers(), 0, "{sample_rate}");
    }
}

/// Writes short pieces sung by the choir as WAV files into the folder named
/// by `KADENCE_CHOIR_LISTEN`, for judging the sound by ear. Does nothing
/// without it.
#[test]
fn listening_examples() {
    let Some(dir) = std::env::var_os("KADENCE_CHOIR_LISTEN") else {
        eprintln!("skipped: set KADENCE_CHOIR_LISTEN to a folder to write the examples");
        return;
    };
    let dir = std::path::PathBuf::from(dir);
    let write =
        |name: &str, choir: &mut Choir, seconds: f64, mut events: Vec<(usize, EventKind)>| {
            events.sort_by_key(|e| e.0);
            let setup = Setup {
                block: 256,
                ..Setup::default()
            };
            let r = render(choir, at(seconds), &[], &events, setup);
            let data = daw_media::AudioData {
                sample_rate: 48000,
                channels: r.channels,
            };
            let path = dir.join(format!("{name}.wav"));
            daw_media::write_wav(&path, &data, daw_media::WavFormat::Pcm24).expect("write");
        };

    // One tenor, up a scale, then held.
    let mut solo = Choir::new();
    solo.set_param(SINGERS, 1.0);
    let scale = [48u8, 50, 52, 53, 55, 57, 59, 60];
    let mut events: Vec<_> = scale
        .iter()
        .enumerate()
        .flat_map(|(i, &key)| chord(&[key], i as f64 * 0.6, i as f64 * 0.6 + 0.55, 0.8))
        .collect();
    events.extend(chord(&[55], 5.0, 8.0, 0.8));
    write("1-solo-scale", &mut solo, 9.0, events);

    // Four parts, six singers each: a short progression on "ah".
    let progression: [&[u8]; 5] = [
        &[48, 55, 64, 72],
        &[45, 57, 64, 72],
        &[41, 57, 65, 72],
        &[43, 55, 62, 71],
        &[48, 55, 64, 72],
    ];
    let hymn = || -> Vec<(usize, EventKind)> {
        progression
            .iter()
            .enumerate()
            .flat_map(|(i, keys)| chord(keys, i as f64 * 2.0, i as f64 * 2.0 + 1.9, 0.7))
            .collect()
    };
    write("2-choir-ah", &mut Choir::new(), 11.0, hymn());

    // One tenor on one note, through the vowels.
    let mut events = chord(&[52], 0.0, 9.8, 0.8);
    for (i, vowel) in [0.0, 1.0, 2.0, 3.0, 4.0].into_iter().enumerate() {
        events.push((at(i as f64 * 2.0), param(VOWEL, vowel)));
    }
    let mut solo = Choir::new();
    solo.set_param(SINGERS, 1.0);
    write("6-solo-vowels", &mut solo, 10.5, events);

    // The same, moving through the vowels.
    let mut events = hymn();
    for (i, vowel) in [0.0, 1.0, 2.0, 3.0, 4.0].into_iter().enumerate() {
        events.push((at(i as f64 * 2.0), param(VOWEL, vowel)));
    }
    write("3-choir-vowels", &mut Choir::new(), 11.0, events);

    // Sopranos alone, high, sixteen of them.
    let mut sopranos = Choir::new();
    sopranos.set_param(SINGERS, 16.0);
    sopranos.set_param(SECTION, 1.0);
    let melody = [72u8, 76, 79, 84, 83, 79, 81, 77, 76];
    let events = melody
        .iter()
        .enumerate()
        .flat_map(|(i, &key)| chord(&[key], i as f64, i as f64 + 0.98, 0.75))
        .collect();
    write("4-sopranos-high", &mut sopranos, 10.0, events);

    // One held chord, soft to loud by how hard each note is sung.
    let events = [0.2f32, 0.5, 0.8, 1.0]
        .into_iter()
        .enumerate()
        .flat_map(|(i, v)| chord(&[43, 55, 62, 67], i as f64 * 2.0, i as f64 * 2.0 + 1.8, v))
        .collect();
    write("5-soft-to-loud", &mut Choir::new(), 9.0, events);

    // Words. Each line starts half a second in, so that the consonants of
    // its first note have their room.
    let words = |name: &str, choir: Choir, seconds: f64, parts: &[&[Sung]]| {
        let (mut choir, events) = singing(choir, parts);
        write(name, &mut choir, seconds, events);
    };
    let solo = || choir(&[(SINGERS, 1.0)]);
    // A line of `syllables` on `keys`, one every `step` seconds, legato.
    fn line(syllables: &[&'static str], keys: &[u8], step: f64) -> Vec<Sung> {
        syllables
            .iter()
            .zip(keys.iter().cycle())
            .enumerate()
            .map(|(i, (&ipa, &key))| (ipa, key, 0.5 + i as f64 * step, step))
            .collect()
    }

    // Every consonant before and after "ah", one tenor on one note.
    let tour = [
        "lɑ", "ɹɑ", "wɑ", "jɑ", "mɑ", "nɑ", "ɑŋ", "sɑ", "ʃɑ", "fɑ", "θɑ", "hɑ", "zɑ", "ʒɑ", "vɑ",
        "ðɑ", "pɑ", "tɑ", "kɑ", "bɑ", "dɑ", "ɡɑ", "tʃɑ", "dʒɑ", "ɑl", "ɑm", "ɑn", "ɑs", "ɑʃ", "ɑf",
        "ɑp", "ɑt", "ɑk",
    ];
    let notes = line(&tour, &[52], 0.7);
    words("7-solo-every-consonant", solo(), 24.5, &[&notes]);

    // "Alleluia, amen", one tenor.
    let alleluia = ["ɑ", "le", "lu", "jɑ", "ɑ", "mɛn"];
    let mut notes = line(&alleluia, &[52, 55, 57, 55, 53, 52], 0.9);
    notes[3].3 = 1.6;
    notes[4].2 += 1.0;
    notes[5].2 += 1.0;
    notes[5].3 = 2.0;
    words("8-solo-alleluia-amen", solo(), 9.5, &[&notes]);

    // English with diphthongs and clusters: "shine my light, sing a song
    // of joy".
    let english = ["ʃaɪn", "maɪ", "laɪt", "sɪŋ", "ə", "sɔŋ", "ʌv", "dʒɔɪ"];
    let mut notes = line(&english, &[50, 54, 57, 57, 55, 54, 52, 50], 0.8);
    notes[7].3 = 2.0;
    words("9-solo-english", solo(), 9.0, &[&notes]);

    // Four parts sing "Alleluia, amen" on the progression above.
    let parts: Vec<Vec<Sung>> = (0..4)
        .map(|part| {
            let keys: Vec<u8> = [0usize, 1, 2, 3, 2, 4]
                .iter()
                .map(|&chord| progression[chord][part])
                .collect();
            let mut notes = line(&alleluia, &keys, 1.2);
            notes[3].3 = 2.0;
            notes[4].2 += 1.2;
            notes[5].2 += 1.2;
            notes[5].3 = 2.6;
            notes
        })
        .collect();
    let parts: Vec<&[Sung]> = parts.iter().map(Vec::as_slice).collect();
    words("10-choir-alleluia-amen", Choir::new(), 12.0, &parts);

    // Four parts sing "Kyrie eleison".
    let kyrie = ["ki", "ɹi", "e", "e", "le", "i", "sɔn"];
    let parts: Vec<Vec<Sung>> = (0..4)
        .map(|part| {
            let keys: Vec<u8> = [0usize, 1, 2, 3, 3, 2, 4]
                .iter()
                .map(|&chord| progression[chord][part])
                .collect();
            let mut notes = line(&kyrie, &keys, 1.0);
            notes[2].3 = 1.6;
            for late in &mut notes[3..] {
                late.2 += 1.0;
            }
            notes[6].3 = 2.4;
            notes
        })
        .collect();
    let parts: Vec<&[Sung]> = parts.iter().map(Vec::as_slice).collect();
    words("11-choir-kyrie-eleison", Choir::new(), 12.0, &parts);
}

/// Notes of one length struck one after the other are as loud as each
/// other, whether or not the one before still dies away when the next is
/// struck: each is a new note to bloom.
#[test]
fn repeated_short_notes_are_as_loud_as_each_other() {
    // The note before has died away, is just dying away, and has hardly
    // begun to, when the next is struck.
    for release in [50.0, 130.0, 300.0, 1000.0] {
        let mut solo = soloist();
        for (p, v) in [(ATTACK, 5.0), (RELEASE, release)] {
            solo.set_param(p, v);
        }
        let starts = (0..8).map(|n| 0.25 * f64::from(n));
        let events: Vec<_> = starts
            .clone()
            .flat_map(|t| [(at(t), note_on(57, 0.8)), (at(t + 0.125), note_off(57))])
            .collect();
        let x = render(&mut solo, at(2.0), &[], &events, Setup::default()).channels[0].clone();
        let loud: Vec<f32> = starts.map(|t| rms(&x[at(t)..at(t + 0.125)])).collect();
        for l in &loud {
            assert!((l / loud[0] - 1.0).abs() < 0.06, "{release}: {loud:?}");
        }
    }
}

/// The loudest a voice gets where it wanders furthest: the voice, vowel
/// and key that were measured to reach the highest of them all.
#[test]
fn a_voice_that_wanders_furthest_leaves_headroom() {
    let mut solo = soloist();
    for (p, v) in [(SECTION, 1.0), (VOWEL, 2.0), (SPREAD, 1.0)] {
        solo.set_param(p, v);
    }
    let events = [(0, note_on(41, 1.0))];
    let x = render(&mut solo, at(12.0), &[], &events, Setup::default()).channels[0].clone();
    assert!((0.4..0.6).contains(&peak(&x)), "{}", peak(&x));
}

/// A note sung on in its line is not a new one to bloom, also where the
/// key of the note before was let go a moment earlier.
#[test]
fn a_note_sung_on_just_after_the_one_before_was_let_go_does_not_bloom_again() {
    let line = [("ɑ", 52, 0.5, 0.995), ("ɑ", 55, 1.5, 0.5)];
    let settings = [
        (SINGERS, 1.0),
        (SPREAD, 0.0),
        (VIBRATO, 0.0),
        (RELEASE, 200.0),
    ];
    let (mut choir, events) = singing(choir(&settings), &[&line]);
    let x = render(&mut choir, at(2.0), &[], &events, Setup::default()).channels[0].clone();
    assert_eq!(choir.active_singers(), 1);
    let (before, after) = (rms(&x[at(1.3)..at(1.45)]), rms(&x[at(1.53)..at(1.58)]));
    assert!(after > 0.6 * before, "{before}, then {after}");
}
