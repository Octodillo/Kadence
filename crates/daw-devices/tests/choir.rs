mod common;

use common::*;
use daw_core::event::EventKind;
use daw_core::node::Node;
use daw_devices::devices::choir::*;
use daw_devices::{Choir, Device};

/// A choir of one plain voice: no vibrato, no breath, nothing spread.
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

/// How strongly `hz` is present in `x` (Goertzel).
fn strength(x: &[f32], hz: f64, sample_rate: f64) -> f64 {
    let w = std::f64::consts::TAU * hz / sample_rate;
    let coef = 2.0 * w.cos();
    let (mut s1, mut s2) = (0.0, 0.0);
    for &sample in x {
        let s = f64::from(sample) + coef * s1 - s2;
        s2 = s1;
        s1 = s;
    }
    (s1 * s1 + s2 * s2 - coef * s1 * s2).sqrt() / x.len() as f64
}

/// The strength of the overtones of a note of `f0` between two frequencies.
fn band(x: &[f32], f0: f64, from: f64, to: f64) -> f64 {
    (1..)
        .map(|n| f64::from(n) * f0)
        .skip_while(|&hz| hz < from)
        .take_while(|&hz| hz <= to)
        .map(|hz| strength(x, hz, 48000.0).powi(2))
        .sum::<f64>()
        .sqrt()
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
        let on = strength(&x, 220.0, sample_rate);
        for off in [207.0, 214.0, 226.0, 233.0] {
            let beside = strength(&x, off, sample_rate);
            assert!(
                on > 8.0 * beside,
                "{sample_rate}: {on} at 220, {beside} at {off}"
            );
        }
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
    let f0 = 130.81;
    let balance = |vowel: f64| {
        let mut tenor = soloist();
        tenor.set_param(SECTION, 3.0);
        tenor.set_param(VOWEL, vowel);
        let x = held(&mut tenor, 48, 0.8, Setup::default());
        let low = band(&x, f0, 500.0, 1300.0);
        let high = band(&x, f0, 1500.0, 2300.0);
        high / low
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

#[test]
fn a_note_sung_harder_is_louder_and_brighter() {
    let sung = |velocity: f32| {
        let x = held(&mut soloist(), 48, velocity, Setup::default());
        (
            rms(&x),
            band(&x, 130.81, 2000.0, 6000.0) / band(&x, 130.81, 100.0, 1000.0),
        )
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
        // Between the overtones there is only breath.
        let between: f64 = (30..40)
            .map(|n| strength(&x, (f64::from(n) + 0.5) * 130.81, 48000.0))
            .sum();
        (band(&x, 130.81, 3000.0, 8000.0), between)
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
    let (before, after) = (&before[12000..], &after[12000..]);
    // Overtones of the stolen A that neither the E nor the higher A has.
    for gone in [550.0, 770.0] {
        let (was, is) = (
            strength(before, gone, 48000.0),
            strength(after, gone, 48000.0),
        );
        assert!(was > 5.0 * is, "{gone} Hz: {was} before, {is} after");
    }
    let stays = 164.81;
    let (was, is) = (
        strength(before, stays, 48000.0),
        strength(after, stays, 48000.0),
    );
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
    let mut c = choir(&[(SINGERS, 16.0)]);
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
    let mut c = choir(&[(SINGERS, 4.0), (RELEASE, 400.0), (ATTACK, 200.0)]);
    let events = [
        (0, note_on(57, 0.8)),
        (24000, note_off(57)),
        (26400, note_on(57, 0.8)),
    ];
    let r = render(&mut c, 48000, &[], &events, Setup::default());
    assert_eq!(c.active_singers(), 4);
    let x = &r.channels[0];
    let (held, at_restart) = (rms(&x[19200..24000]), rms(&x[26400..27360]));
    assert!(at_restart > 0.3 * held, "{held}, then {at_restart}");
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
    let x = &r.channels[0][24000..];
    // An octave up from 110 Hz, all but the last step of the wheel.
    let up = 220.0 * 2f64.powf(-1.0 / 8192.0);
    assert!(strength(x, up, 48000.0) > 8.0 * strength(x, 110.0 * 1.5, 48000.0));
    assert!(strength(x, up, 48000.0) > 8.0 * strength(x, up * 1.03, 48000.0));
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
}
