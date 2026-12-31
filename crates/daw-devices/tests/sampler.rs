mod common;

use std::sync::Arc;

use common::*;
use daw_core::event::EventKind;
use daw_devices::devices::sampler::*;
use daw_devices::{Device, SampleBuffer, Sampler, Zone};

fn sampler_with(sample: Vec<f32>, rate: f64) -> Sampler {
    let mut s = Sampler::new();
    s.set_zones(vec![Zone::full(Arc::new(SampleBuffer::mono(sample, rate)))]);
    s
}

/// Length of the sounding part of a channel.
fn sounding(x: &[f32]) -> usize {
    x.iter().rposition(|&s| s != 0.0).map_or(0, |i| i + 1)
}

#[test]
fn golden() {
    let s = Setup::golden();
    let tone = sine(330.0, 0.8, s.sample_rate, 3000);
    let mut sampler = Sampler::new();
    let low = Arc::new(SampleBuffer::mono(tone.clone(), s.sample_rate));
    let high = Arc::new(SampleBuffer {
        channels: vec![tone.clone(), noise(7, 0.3, 3000)],
        sample_rate: 44100.0,
        source: None,
    });
    sampler.set_zones(vec![
        Zone::full(low).keys(0, 63, 60),
        Zone::full(high).keys(64, 127, 72),
    ]);
    sampler.set_param(RELEASE, 30.0);
    let events = [
        (0, note_on(60, 1.0)),
        (500, note_on(67, 0.5)),
        (900, note_on(48, 0.8)),
        (1500, note_off(60)),
        (2000, param(TUNE, 3.0)),
        (2200, note_on(72, 1.0)),
        (3000, param(MODE, MODE_ONE_SHOT)),
        (3100, note_on(61, 1.0)),
        (3300, note_off(61)),
    ];
    let r = render(&mut sampler, 6000, &[], &events, s);
    check_golden("sampler", &r.channels);
}

#[test]
fn key_mapping_transposes() {
    let s = Setup::default();
    let mut sampler = sampler_with(vec![0.5; 4800], s.sample_rate);
    let root = render(&mut sampler, 20000, &[], &[(0, note_on(60, 1.0))], s);
    let mut sampler = sampler_with(vec![0.5; 4800], s.sample_rate);
    let octave = render(&mut sampler, 20000, &[], &[(0, note_on(72, 1.0))], s);
    assert!(sounding(&root.channels[0]).abs_diff(4800) <= 2);
    assert!(sounding(&octave.channels[0]).abs_diff(2400) <= 2);
}

#[test]
fn sample_rate_is_converted() {
    let s = Setup::default();
    let mut sampler = sampler_with(vec![0.5; 2400], 24000.0);
    let r = render(&mut sampler, 20000, &[], &[(0, note_on(60, 1.0))], s);
    assert!(sounding(&r.channels[0]).abs_diff(4800) <= 2);
}

#[test]
fn one_shot_ignores_note_off_and_key() {
    let s = Setup::default();
    let mut sampler = sampler_with(vec![0.5; 4800], s.sample_rate);
    sampler.set_param(MODE, MODE_ONE_SHOT);
    let r = render(
        &mut sampler,
        20000,
        &[],
        &[(0, note_on(84, 1.0)), (100, note_off(84))],
        s,
    );
    assert!(sounding(&r.channels[0]).abs_diff(4800) <= 2);
}

/// A wildcard note off (a CLAP panic or choke) stops one-shot voices, like MIDI all notes off.
#[test]
fn one_shot_releases_on_a_wildcard_note_off() {
    let s = Setup::default();
    let mut sampler = sampler_with(vec![0.5; 48000], s.sample_rate);
    sampler.set_param(MODE, MODE_ONE_SHOT);
    sampler.set_param(RELEASE, 10.0);
    let off = EventKind::NoteOff {
        channel: 0,
        key: None,
        velocity: 0.0,
        note_id: -1,
    };
    let r = render(
        &mut sampler,
        48000,
        &[],
        &[(0, note_on(84, 1.0)), (1000, off)],
        s,
    );
    let len = sounding(&r.channels[0]);
    assert!(len > 1000 && len < 3000, "{len}");
}

#[test]
fn key_mapped_releases_on_note_off() {
    let s = Setup::default();
    let mut sampler = sampler_with(vec![0.5; 48000], s.sample_rate);
    sampler.set_param(RELEASE, 10.0);
    let r = render(
        &mut sampler,
        48000,
        &[],
        &[(0, note_on(60, 1.0)), (1000, note_off(60))],
        s,
    );
    let len = sounding(&r.channels[0]);
    assert!(len > 1000 && len < 3000, "{len}");
}

#[test]
fn note_off_with_id_releases_note_without_id() {
    let s = Setup::default();
    let mut sampler = sampler_with(vec![0.5; 48000], s.sample_rate);
    sampler.set_param(RELEASE, 10.0);
    let off = EventKind::NoteOff {
        channel: 0,
        key: Some(60),
        velocity: 0.0,
        note_id: 7,
    };
    let events = [(0, EventKind::Midi([0x90, 60, 100])), (1000, off)];
    render(&mut sampler, 48000, &[], &events, s);
    assert_eq!(sampler.active_voices(), 0);
}

#[test]
fn voices_are_bounded() {
    let s = Setup::default();
    let mut sampler = sampler_with(vec![0.1; 48000], s.sample_rate);
    let events: Vec<_> = (0..100)
        .map(|i| (i * 10, note_on((i % 128) as u8, 1.0)))
        .collect();
    render(&mut sampler, 2000, &[], &events, s);
    assert_eq!(sampler.active_voices(), 32);
}

/// Stealing a sounding voice fades it out rather than cutting it mid-cycle.
#[test]
fn stealing_does_not_click() {
    let s = Setup::default();
    let mut sampler = sampler_with(sine(100.0, 0.05, s.sample_rate, 48000), s.sample_rate);
    let events: Vec<_> = (0..40).map(|i| (i * 100, note_on(60, 1.0))).collect();
    let r = render(&mut sampler, 6000, &[], &events, s);
    let step = |x: &[f32]| {
        x.windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0, f32::max)
    };
    let x = &r.channels[0];
    // Every voice plays the same quiet sine, offset in time; 32 of them sum to a
    // smooth signal whose largest step comes just before the first steal.
    let before = step(&x[..3200]);
    let after = step(&x[3200..]);
    assert!(
        after < before * 1.5,
        "step {after} after stealing vs {before}"
    );
}

#[test]
fn silence() {
    check_silence(&mut sampler_with(vec![0.5; 100], 48000.0));
}

#[test]
fn denormals() {
    let mut sampler = sampler_with(noise(3, 0.5, 4800), 48000.0);
    let events = [(0, note_on(60, 1.0)), (2000, note_off(60))];
    check_denormals(&mut sampler, &[], &events, 1.0);
}

#[test]
fn loads_samples_from_files() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("hit.wav");
    let data = daw_media::AudioData {
        sample_rate: 44_100,
        channels: vec![vec![0.5; 441], vec![-0.5; 441]],
    };
    daw_media::write_wav(&path, &data, daw_media::WavFormat::Float32).unwrap();

    let native = SampleBuffer::load(&path).unwrap();
    assert_eq!(native.sample_rate, 44_100.0);
    assert_eq!(native.channels, data.channels);

    let resampled = SampleBuffer::load_resampled(&path, 48_000).unwrap();
    assert_eq!(resampled.sample_rate, 48_000.0);
    assert!((resampled.len() as i64 - 480).abs() <= 1);

    assert!(SampleBuffer::load(dir.path().join("missing.wav")).is_err());
}

fn write_hit(dir: &std::path::Path, name: &str, level: f32) -> std::path::PathBuf {
    let path = dir.join(name);
    let data = daw_media::AudioData {
        sample_rate: 48_000,
        channels: vec![vec![level; 4800]],
    };
    daw_media::write_wav(&path, &data, daw_media::WavFormat::Float32).unwrap();
    path
}

fn kit(dir: &std::path::Path) -> Sampler {
    let kick = Arc::new(SampleBuffer::load(write_hit(dir, "kick.wav", 0.5)).unwrap());
    let snare = Arc::new(SampleBuffer::load(write_hit(dir, "snare.wav", 0.25)).unwrap());
    let mut snare_zone = Zone::full(snare).keys(38, 38, 38);
    snare_zone.gain_db = 3.0;
    let mut soft = Zone::full(kick.clone()).keys(42, 42, 42);
    soft.velocity_hi = 0.5;
    let mut hard = Zone::full(kick.clone()).keys(42, 42, 42);
    hard.velocity_lo = 0.5;
    hard.gain_db = -6.0;
    let mut s = Sampler::new();
    s.set_param(MODE, MODE_ONE_SHOT);
    s.set_zones(vec![
        Zone::full(kick).keys(36, 36, 36),
        snare_zone,
        soft,
        hard,
    ]);
    s
}

/// Source, root, key range, velocity range and gain of each zone.
type Mapping = (Option<std::path::PathBuf>, u8, u8, u8, f32, f32, f32);

fn mapping(s: &Sampler) -> Vec<Mapping> {
    s.zones()
        .iter()
        .map(|z| {
            (
                z.source.clone(),
                z.root_key,
                z.key_lo,
                z.key_hi,
                z.velocity_lo,
                z.velocity_hi,
                z.gain_db,
            )
        })
        .collect()
}

/// Issue #23: saving and reopening a sampler used to drop the zone map, leaving
/// the instrument silent.
#[test]
fn saved_state_keeps_zone_map() {
    let dir = tempfile::tempdir().unwrap();
    let a = kit(dir.path());
    let blob = a.save_state();

    let mut b = Sampler::new();
    b.load_state(&blob).unwrap();
    assert_eq!(mapping(&b), mapping(&a));
    assert_eq!(b.param_value(MODE), MODE_ONE_SHOT);
    // The same file is decoded once and shared between zones.
    assert!(Arc::ptr_eq(&b.zones()[0].sample, &b.zones()[2].sample));
    assert_eq!(b.zones()[1].sample.channels, a.zones()[1].sample.channels);

    let s = Setup::default();
    let r = render(&mut b, 4800, &[], &[(0, note_on(38, 1.0))], s);
    let expected = 0.25 * 10f32.powf(3.0 / 20.0);
    assert!(
        (r.channels[0][100] - expected).abs() < 1e-3,
        "{}",
        r.channels[0][100]
    );
}

#[test]
fn missing_sample_keeps_its_zone_and_path() {
    let dir = tempfile::tempdir().unwrap();
    let blob = kit(dir.path()).save_state();
    std::fs::remove_file(dir.path().join("snare.wav")).unwrap();

    let mut b = Sampler::new();
    b.load_state(&blob).unwrap();
    assert_eq!(b.zones().len(), 4);
    assert!(b.zones()[1].sample.is_empty());
    // Saving again keeps the reference, so restoring the file brings it back.
    write_hit(dir.path(), "snare.wav", 0.25);
    let mut c = Sampler::new();
    c.load_state(&b.save_state()).unwrap();
    assert_eq!(mapping(&c), mapping(&kit(dir.path())));
    assert!(!c.zones()[1].sample.is_empty());
}

#[test]
fn load_state_with_resolves_each_path_once() {
    let dir = tempfile::tempdir().unwrap();
    let blob = kit(dir.path()).save_state();
    let mut asked = Vec::new();
    let mut b = Sampler::new();
    b.load_state_with(&blob, |path| {
        asked.push(path.file_name().unwrap().to_owned());
        Some(Arc::new(SampleBuffer::mono(vec![0.1; 10], 48_000.0)))
    })
    .unwrap();
    assert_eq!(asked, ["kick.wav", "snare.wav"]);
    assert_eq!(b.zones().len(), 4);
}

/// Issue #178: the app gives a sampler its sample by writing this state.
#[test]
fn state_with_one_sample_plays_it_over_every_key() {
    let dir = tempfile::tempdir().unwrap();
    write_hit(dir.path(), "hit.wav", 0.5);
    let blob = Sampler::state_with_sample("audio/hit.wav");
    assert_eq!(
        Sampler::saved_samples(&blob).unwrap(),
        [std::path::PathBuf::from("audio/hit.wav")]
    );

    let mut b = Sampler::new();
    b.load_state_with(&blob, |p| {
        assert_eq!(p, std::path::Path::new("audio/hit.wav"));
        SampleBuffer::load(dir.path().join("hit.wav"))
            .ok()
            .map(Arc::new)
    })
    .unwrap();
    let full = Zone::full(Arc::new(SampleBuffer::missing("audio/hit.wav")));
    let mut expected = Sampler::new();
    expected.set_zones(vec![full]);
    assert_eq!(mapping(&b), mapping(&expected));
    for p in daw_devices::param_specs(INFO.id).unwrap() {
        assert_eq!(b.param_value(p.id), p.default, "{}", p.key);
    }
    let s = Setup::default();
    for key in [0, 60, 127] {
        let r = render(&mut b, 480, &[], &[(0, note_on(key, 0.1))], s);
        assert!(r.channels[0].iter().any(|&v| v != 0.0), "key {key}");
    }
}

#[test]
fn saved_samples_lists_each_file_once() {
    let dir = tempfile::tempdir().unwrap();
    let samples = Sampler::saved_samples(&kit(dir.path()).save_state()).unwrap();
    let names: Vec<_> = samples.iter().map(|p| p.file_name().unwrap()).collect();
    assert_eq!(names, ["kick.wav", "snare.wav"]);
    let old = br#"{"device":"daw.sampler","version":1,"params":{"gain":-20.0}}"#;
    assert_eq!(
        Sampler::saved_samples(old).unwrap(),
        Vec::<std::path::PathBuf>::new()
    );
    let eq = daw_devices::create("daw.eq").unwrap().save_state();
    assert!(Sampler::saved_samples(&eq).is_err());
}

/// Issue #268: relinking and collecting rewrite a sampler's files.
#[test]
fn relinked_state_moves_only_the_files_given() {
    use std::path::{Path, PathBuf};
    let dir = tempfile::tempdir().unwrap();
    let mut a = kit(dir.path());
    a.set_param(GAIN, -6.0);
    let blob = a.save_state();
    let kick = dir.path().join("kick.wav");
    let moved = Sampler::relinked_state(&blob, |p| {
        (p == kick).then(|| PathBuf::from("audio/kick.wav"))
    })
    .unwrap()
    .expect("the kick moved");
    let samples = Sampler::saved_samples(&moved).unwrap();
    assert_eq!(samples[0], Path::new("audio/kick.wav"));
    assert_eq!(samples[1], dir.path().join("snare.wav"));

    // Everything else comes back as it was.
    let mut b = Sampler::new();
    b.load_state_with(&moved, |_| {
        Some(Arc::new(SampleBuffer::mono(vec![0.1; 10], 48_000.0)))
    })
    .unwrap();
    let unsourced = |s: &Sampler| -> Vec<Mapping> {
        mapping(s)
            .into_iter()
            .map(|(_, root, lo, hi, vlo, vhi, gain)| (None, root, lo, hi, vlo, vhi, gain))
            .collect()
    };
    assert_eq!(unsourced(&b), unsourced(&a));
    assert_eq!(b.param_value(GAIN), -6.0);
    assert_eq!(b.param_value(MODE), MODE_ONE_SHOT);

    let same = |p: &Path| Some(p.to_path_buf());
    assert!(Sampler::relinked_state(&blob, same).unwrap().is_none());
    assert!(Sampler::relinked_state(&blob, |_| None).unwrap().is_none());
    let old = br#"{"device":"daw.sampler","version":1,"params":{"gain":-20.0}}"#;
    assert!(Sampler::relinked_state(old, same).unwrap().is_none());
}

/// Saved state names files as text, so a file whose name is not text
/// leaves the zone as it was rather than saving a mangled name.
#[cfg(unix)]
#[test]
fn relinked_state_keeps_a_file_for_a_name_that_is_not_text() {
    use std::os::unix::ffi::OsStrExt;
    let blob = Sampler::state_with_sample("audio/hit.wav");
    let latin1 = std::path::PathBuf::from(std::ffi::OsStr::from_bytes(b"/mnt/caf\xe9.wav"));
    assert!(
        Sampler::relinked_state(&blob, |_| Some(latin1.clone()))
            .unwrap()
            .is_none()
    );
}

#[test]
fn zone_without_source_is_saved_as_placeholder() {
    let mut a = sampler_with(vec![0.5; 10], 48_000.0);
    let mut b = Sampler::new();
    b.load_state(&a.save_state()).unwrap();
    assert_eq!(mapping(&b), mapping(&a));
    assert!(b.zones()[0].sample.is_empty());
    // Non-finite mapping values are sanitized, so the state stays loadable.
    let mut z = a.zones()[0].clone();
    z.gain_db = f32::NAN;
    z.velocity_hi = f32::INFINITY;
    a.set_zones(vec![z]);
    b.load_state(&a.save_state()).unwrap();
    assert_eq!(b.zones()[0].gain_db, 0.0);
    assert_eq!(b.zones()[0].velocity_hi, 1.0);
    // So is a gain far past what a gain factor can hold.
    let mut z = a.zones()[0].clone();
    z.gain_db = 1.0e6;
    a.set_zones(vec![z]);
    b.load_state(&a.save_state()).unwrap();
    assert_eq!(b.zones()[0].gain_db, 24.0);
}

#[test]
fn invalid_zone_state_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let mut b = kit(dir.path());
    let before = mapping(&b);
    let bad = br#"{"device":"daw.sampler","version":1,"params":{"gain":-20.0},"extra":{"zones":[{"root_key":300}]}}"#;
    assert!(b.load_state(bad).is_err());
    assert_eq!(mapping(&b), before);
    assert_eq!(b.param_value(GAIN), 0.0);
    // State saved before zones were stored keeps the current zones.
    let old = br#"{"device":"daw.sampler","version":1,"params":{"gain":-20.0}}"#;
    b.load_state(old).unwrap();
    assert_eq!(mapping(&b), before);
    assert_eq!(b.param_value(GAIN), -20.0);
}

/// Paths resolved against a project root are saved back as they were stored,
/// even when the resolver's buffer has no source or an absolute one.
#[test]
fn resolved_paths_are_saved_as_stored() {
    let dir = tempfile::tempdir().unwrap();
    write_hit(dir.path(), "kick.wav", 0.5);
    let mut a = Sampler::new();
    let kick = SampleBuffer::mono(vec![0.5; 10], 48_000.0).with_source("kick.wav");
    a.set_zones(vec![Zone::full(Arc::new(kick))]);
    let blob = a.save_state();

    let mut b = Sampler::new();
    b.load_state_with(&blob, |p| {
        SampleBuffer::load(dir.path().join(p)).ok().map(Arc::new)
    })
    .unwrap();
    assert_eq!(b.zones()[0].sample.len(), 4800);
    let mut c = Sampler::new();
    c.load_state_with(&b.save_state(), |_| {
        Some(Arc::new(SampleBuffer::mono(vec![0.1; 10], 48_000.0)))
    })
    .unwrap();
    for s in [&b, &c] {
        assert_eq!(
            s.zones()[0].source.as_deref(),
            Some(std::path::Path::new("kick.wav"))
        );
    }
    assert_eq!(mapping(&c), mapping(&a));

    // A buffer from a shared pool is used as is, not copied.
    let pooled = Arc::new(SampleBuffer::load(dir.path().join("kick.wav")).unwrap());
    let mut d = Sampler::new();
    d.load_state_with(&blob, |_| Some(pooled.clone())).unwrap();
    assert!(Arc::ptr_eq(&d.zones()[0].sample, &pooled));
    assert_eq!(mapping(&d), mapping(&a));
}

#[cfg(unix)]
#[test]
fn non_utf8_sample_path_does_not_break_saving() {
    use std::os::unix::ffi::OsStrExt;
    let path = std::path::Path::new(std::ffi::OsStr::from_bytes(b"/tmp/k\xffick.wav"));
    let mut a = Sampler::new();
    let kick = SampleBuffer::mono(vec![0.5; 10], 48_000.0).with_source(path);
    a.set_zones(vec![Zone::full(Arc::new(kick))]);
    let mut b = Sampler::new();
    b.load_state(&a.save_state()).unwrap();
    assert_eq!(b.zones().len(), 1);
}

/// Builds from before the zone map refuse state that has one, rather than
/// loading it and dropping the zones on the next save.
#[test]
fn zone_state_has_a_newer_version() {
    let blob = sampler_with(vec![0.5; 10], 48_000.0).save_state();
    let json: serde_json::Value = serde_json::from_slice(&blob).unwrap();
    assert_eq!(json["version"], 2);
    let other = daw_devices::create("daw.eq").unwrap().save_state();
    let json: serde_json::Value = serde_json::from_slice(&other).unwrap();
    assert_eq!(json["version"], 1);
}

/// Issue #27: Gain at its -inf minimum added to a positive zone gain in dB,
/// so the sampler wasn't silent.
#[test]
fn minimum_gain_is_silent_whatever_the_zone_gain() {
    let s = Setup::default();
    let mut sampler = Sampler::new();
    let mut zone = Zone::full(Arc::new(SampleBuffer::mono(vec![0.5; 4800], 48_000.0)));
    zone.gain_db = 12.0;
    sampler.set_zones(vec![zone]);
    sampler.set_param(GAIN, -70.0);
    let r = render(&mut sampler, 2000, &[], &[(0, note_on(60, 1.0))], s);
    assert!(r.channels[0].iter().all(|&x| x == 0.0));
}

/// Issue #27: a zone with sample rate 0 or NaN left voices stuck forever.
#[test]
fn invalid_sample_rate_plays_nothing() {
    let s = Setup::default();
    for rate in [0.0, f64::NAN, -48_000.0, f64::INFINITY] {
        let mut sampler = sampler_with(vec![0.5; 4800], rate);
        let r = render(&mut sampler, 2000, &[], &[(0, note_on(60, 1.0))], s);
        assert_eq!(sampler.active_voices(), 0, "{rate}");
        assert!(r.channels[0].iter().all(|&x| x == 0.0), "{rate}");
    }
}

/// Issue #27: All Sound Off (CC 120) only released voices, so a long release
/// kept sounding. It now fades them out within a few milliseconds.
#[test]
fn all_sound_off_silences_quickly() {
    let s = Setup::default();
    let mut sampler = sampler_with(vec![0.5; 480_000], s.sample_rate);
    sampler.set_param(RELEASE, 10_000.0);
    let events = [
        (0, note_on(60, 1.0)),
        (0, note_on(64, 1.0)),
        (1000, EventKind::Midi([0xB0, 120, 0])),
    ];
    let r = render(&mut sampler, 2000, &[], &events, s);
    assert_eq!(sampler.active_voices(), 0);
    assert!(r.channels[0][1000 + 200..].iter().all(|&x| x == 0.0));
    // A fade, not a cut: the first sample after the message is still loud.
    assert!(r.channels[0][1001] > 0.5);

    // All Notes Off (CC 123) still uses the release.
    let mut sampler = sampler_with(vec![0.5; 480_000], s.sample_rate);
    sampler.set_param(RELEASE, 10_000.0);
    let events = [
        (0, note_on(60, 1.0)),
        (1000, EventKind::Midi([0xB0, 123, 0])),
    ];
    let r = render(&mut sampler, 2000, &[], &events, s);
    assert!(r.channels[0][1999] > 0.4);
}

/// Issue #178: Gain was latched into each voice at note-on, so turning it
/// down did nothing to a sample that was already playing.
#[test]
fn gain_changes_reach_sounding_voices_smoothly() {
    let s = Setup::default();
    let mut sampler = sampler_with(vec![0.5; 48_000], s.sample_rate);
    let events = [(0, note_on(60, 1.0)), (1000, param(GAIN, -70.0))];
    let r = render(&mut sampler, 12000, &[], &events, s);
    let out = &r.channels[0];
    assert_eq!(out[999], 0.5);
    assert!(out[10000..].iter().all(|&x| x == 0.0));
    // A glide, not a step.
    let steepest = steepest(&out[1..]);
    assert!(steepest < 0.005, "{steepest}");
}

/// Issue #178: Tune was latched at note-on too.
#[test]
fn tune_changes_reach_sounding_voices() {
    let s = Setup::default();
    let mut sampler = sampler_with(vec![0.5; 4800], s.sample_rate);
    let events = [(0, note_on(60, 1.0)), (2400, param(TUNE, 12.0))];
    let r = render(&mut sampler, 20000, &[], &events, s);
    // The second half of the sample plays an octave up, in half the time.
    assert!(sounding(&r.channels[0]).abs_diff(3600) <= 2);
}

/// Velocity Sensitivity is read at note-on only; sounding voices keep theirs.
#[test]
fn velocity_sensitivity_applies_from_the_next_note() {
    let s = Setup::default();
    let mut sampler = sampler_with(vec![0.5; 4800], s.sample_rate);
    let events = [
        (0, note_on(60, 0.5)),
        (1000, param(VELOCITY, 0.0)),
        (6000, note_on(60, 0.5)),
    ];
    let r = render(&mut sampler, 8000, &[], &events, s);
    assert_eq!(r.channels[0][500], 0.25);
    assert_eq!(r.channels[0][2000], 0.25);
    assert_eq!(r.channels[0][7000], 0.5);
}

/// Snapping (as loading state does) jumps to the new gain instead of gliding.
#[test]
fn snapped_gain_does_not_glide() {
    let s = Setup::default();
    let mut sampler = sampler_with(vec![0.5; 4800], s.sample_rate);
    daw_core::node::Node::prepare(&mut sampler, s.sample_rate, s.block as u32);
    sampler.set_param(GAIN, -6.0);
    sampler.snap_smoothing();
    let timeline = daw_core::time::Timeline::constant(s.bpm, 4, 4);
    let r = render_prepared(
        &mut sampler,
        64,
        &[],
        &[(0, note_on(60, 1.0))],
        s,
        &timeline,
    );
    let expected = 0.5 * 10f32.powf(-6.0 / 20.0);
    assert!(
        (r.channels[0][0] - expected).abs() < 1e-6,
        "{}",
        r.channels[0][0]
    );
}

fn paths(of: &[&str]) -> Vec<std::path::PathBuf> {
    of.iter().map(std::path::PathBuf::from).collect()
}

#[test]
fn a_list_of_samples_is_saved_and_read_back_in_its_order() {
    let first = Sampler::state_with_sample("audio/a.wav");
    assert_eq!(
        Sampler::saved_choices(&first).unwrap(),
        paths(&["audio/a.wav"]),
        "one sample is a list of one"
    );
    let list = paths(&["audio/a.wav", "audio/b.wav"]);
    let both = Sampler::state_with_choices(Some(&first), &list).unwrap();
    assert_eq!(Sampler::saved_choices(&both).unwrap(), list);
    assert_eq!(
        Sampler::saved_samples(&both).unwrap(),
        list,
        "so collecting and relinking see them all"
    );

    // Back to one, the state is the plain one-sample state again, which
    // an older Kadence reads too.
    let one = Sampler::state_with_choices(Some(&both), &list[1..]).unwrap();
    assert_eq!(one, Sampler::state_with_sample("audio/b.wav"));
    // No sample at all.
    let none = Sampler::state_with_choices(Some(&both), &[]).unwrap();
    assert!(Sampler::saved_choices(&none).unwrap().is_empty());
    assert!(Sampler::saved_samples(&none).unwrap().is_empty());
    // Never more than the list holds.
    let many: Vec<std::path::PathBuf> = (0..MAX_CHOICES + 3)
        .map(|i| format!("audio/{i}.wav").into())
        .collect();
    let full = Sampler::state_with_choices(None, &many).unwrap();
    assert_eq!(Sampler::saved_choices(&full).unwrap(), many[..MAX_CHOICES]);

    let moved = Sampler::relinked_state(&both, |p| {
        (p == std::path::Path::new("audio/b.wav")).then(|| "audio/z.wav".into())
    })
    .unwrap()
    .unwrap();
    assert_eq!(
        Sampler::saved_choices(&moved).unwrap(),
        paths(&["audio/a.wav", "audio/z.wav"])
    );
}

/// A list is something a build from before it would get wrong (it would
/// play the first sample for every note), so its state has a version that
/// build refuses. One sample alone is saved as it always was.
#[test]
fn a_list_of_samples_raises_the_state_version() {
    let version = |state: &[u8]| {
        let json: serde_json::Value = serde_json::from_slice(state).unwrap();
        json["version"].clone()
    };
    let one = Sampler::state_with_choices(None, &paths(&["a"])).unwrap();
    assert_eq!(version(&one), 2);
    let two = Sampler::state_with_choices(Some(&one), &paths(&["a", "b"])).unwrap();
    assert_eq!(version(&two), 3);
    // Through the device, and through relinking, too.
    let mut sampler = Sampler::new();
    sampler.load_state_with(&two, |_| None).unwrap();
    assert_eq!(version(&sampler.save_state()), 3);
    let moved = Sampler::relinked_state(&two, |_| Some("z".into()))
        .unwrap()
        .unwrap();
    assert_eq!(version(&moved), 3);
    let back = Sampler::state_with_choices(Some(&two), &paths(&["b"])).unwrap();
    assert_eq!(version(&back), 2);
}

/// A single zone's own mapping (as an older project or another program
/// may have saved it) stays when its sample is replaced or joined.
#[test]
fn changing_the_list_keeps_a_single_zones_mapping() {
    let mut sampler = Sampler::new();
    let mut zone = Zone::full(Arc::new(SampleBuffer::missing("a"))).keys(36, 48, 40);
    zone.gain_db = -3.0;
    sampler.set_zones(vec![zone]);
    let listed =
        Sampler::state_with_choices(Some(&sampler.save_state()), &paths(&["b", "c"])).unwrap();
    let mut back = Sampler::new();
    back.load_state_with(&listed, |_| None).unwrap();
    let z = &back.zones()[0];
    assert_eq!(
        (z.key_lo, z.key_hi, z.root_key, z.gain_db),
        (36, 48, 40, -3.0)
    );
    assert_eq!(z.source.as_deref(), Some(std::path::Path::new("b")));
}

#[test]
fn a_value_of_the_sample_parameter_chooses_the_nearest_sample() {
    assert_eq!(chosen_sample(0.0, 0), None);
    assert_eq!(chosen_sample(0.4, 3), Some(0));
    assert_eq!(chosen_sample(0.6, 3), Some(1));
    assert_eq!(chosen_sample(40.0, 3), Some(2), "past the list: the last");
    assert_eq!(chosen_sample(-2.0, 3), Some(0));
    assert_eq!(chosen_sample(f64::NAN, 3), Some(0));
}

/// The parameters (how the sample is played) stay when the list changes.
#[test]
fn changing_the_list_keeps_the_parameters() {
    let mut sampler = Sampler::new();
    sampler.set_param(TUNE, 7.0);
    let state = sampler.save_state();
    let listed = Sampler::state_with_choices(Some(&state), &paths(&["a", "b"])).unwrap();
    let mut back = Sampler::new();
    back.load_state_with(&listed, |_| None).unwrap();
    assert_eq!(back.param_value(TUNE), 7.0);
}

#[test]
fn the_sample_parameter_picks_what_new_notes_play() {
    let s = Setup::default();
    let first = Sampler::state_with_sample("a");
    let both = Sampler::state_with_choices(Some(&first), &paths(&["a", "b"])).unwrap();
    let load = |state: &[u8]| {
        let mut sampler = Sampler::new();
        sampler
            .load_state_with(state, |p| {
                let level = if p.as_os_str() == "a" { 0.25 } else { 0.5 };
                Some(Arc::new(SampleBuffer::mono(
                    vec![level; 4800],
                    s.sample_rate,
                )))
            })
            .unwrap();
        sampler
    };
    let play = |sampler: &mut Sampler| {
        render(sampler, 1000, &[], &[(0, note_on(60, 1.0))], s).channels[0][500]
    };
    let quiet = play(&mut load(&both));
    let mut sampler = load(&both);
    sampler.set_param(SAMPLE, 1.0);
    let loud = play(&mut sampler);
    assert!((loud - 2.0 * quiet).abs() < 1e-4, "{quiet} {loud}");

    // A sounding note keeps its sample; past the list, the last one plays.
    let mut sampler = load(&both);
    let out = render(
        &mut sampler,
        2000,
        &[],
        &[(0, note_on(60, 1.0)), (500, param(SAMPLE, 1.0))],
        s,
    );
    assert!((out.channels[0][1000] - quiet).abs() < 1e-4);
    let mut sampler = load(&both);
    sampler.set_param(SAMPLE, 40.0);
    assert!((play(&mut sampler) - loud).abs() < 1e-4);
}
