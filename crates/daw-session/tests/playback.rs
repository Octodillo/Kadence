//! Plays small projects through a session and checks what comes out.

use std::path::{Path, PathBuf};
use std::time::Duration;

use daw_core::event::EventList;
use daw_core::level::SILENCE_DB;
use daw_core::time::{PPQ, SampleTime, TempoMap, TickTime};
use daw_engine::{EngineConfig, EngineProcessor};
use daw_media::{AudioData, WavFormat, write_wav};
use daw_model::commands::{
    AddClip, AddTrack, ClipField, MoveClip, SetClip, SetTempo, SetTrack, TrackField,
};
use daw_model::{Clip, ClipId, Document, Fade, FadeShape, Project, Track, TrackId, TrackKind};
use daw_session::{Session, SessionConfig, Warning, effective_mutes};
use daw_test_support::no_alloc::assert_no_alloc;

daw_test_support::install_checker!();

const RATE: f64 = 48_000.0;
const BLOCK: usize = 256;
/// Samples per beat at the default 120 bpm.
const BEAT: i64 = 24_000;

fn config() -> SessionConfig {
    SessionConfig {
        engine: EngineConfig {
            sample_rate: RATE,
            max_frames: BLOCK as u32,
            ..Default::default()
        },
        inputs: 0,
        outputs: 2,
    }
}

/// A mono file of `frames` samples that are all `value`.
fn dc_file(dir: &Path, name: &str, frames: usize, value: f32) -> PathBuf {
    let path = dir.join(name);
    let data = AudioData {
        sample_rate: RATE as u32,
        channels: vec![vec![value; frames]],
    };
    write_wav(&path, &data, WavFormat::Float32).unwrap();
    path
}

struct Rig {
    doc: Document,
    session: Session,
    proc: EngineProcessor,
    track: TrackId,
    _dir: tempfile::TempDir,
}

impl Rig {
    fn new(memory_limit: f64) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let mut doc = Document::new(Project::new("test"));
        let track = Track::new(TrackKind::Audio, "Audio 1");
        let id = track.id;
        doc.execute(AddTrack::new(0, track)).unwrap();
        let (mut session, proc) = Session::new(config());
        session.media_mut().set_memory_limit(memory_limit);
        session.set_root(Some(dir.path().to_path_buf()));
        let mut rig = Self {
            doc,
            session,
            proc,
            track: id,
            _dir: dir,
        };
        rig.sync();
        rig
    }

    fn dir(&self) -> &Path {
        self._dir.path()
    }

    fn sync(&mut self) {
        let snap = self.doc.snapshot();
        self.session.sync(&snap).unwrap();
    }

    fn add_clip(&mut self, file: &str, start_beats: i64, length_beats: i64) -> ClipId {
        let clip = Clip::new(
            "clip",
            TickTime(start_beats * PPQ),
            TickTime(length_beats * PPQ),
            file,
            SampleTime(0),
        );
        let id = clip.id;
        self.doc.execute(AddClip::new(self.track, clip)).unwrap();
        self.sync();
        id
    }

    /// Runs `frames` samples and returns the left channel.
    fn run(&mut self, frames: usize) -> Vec<f32> {
        let mut out = Vec::with_capacity(frames);
        let mut l = vec![0.0; BLOCK];
        let mut r = vec![0.0; BLOCK];
        let events = EventList::with_capacity(0);
        let mut done = 0;
        while done < frames {
            let n = BLOCK.min(frames - done);
            let mut outs: [&mut [f32]; 2] = [&mut l[..n], &mut r[..n]];
            assert_no_alloc("process", || self.proc.process(n, &[], &mut outs, &events));
            out.extend_from_slice(&l[..n]);
            done += n;
        }
        out
    }

    /// Like [`run`](Self::run), but at roughly real-time pace so the disk
    /// streamer keeps up the way it does with a real backend.
    fn run_paced(&mut self, frames: usize) -> Vec<f32> {
        let mut out = Vec::with_capacity(frames);
        while out.len() < frames {
            out.extend(self.run(BLOCK.min(frames - out.len())));
            std::thread::sleep(Duration::from_micros(500));
        }
        out
    }
}

#[test]
fn memory_clip_plays_at_its_position() {
    let mut rig = Rig::new(60.0);
    dc_file(rig.dir(), "a.wav", 48_000, 0.5);
    rig.add_clip("a.wav", 1, 1);
    rig.session.play().unwrap();
    let out = rig.run(3 * BEAT as usize);
    let beat = BEAT as usize;
    assert!(
        out[..beat].iter().all(|&x| x == 0.0),
        "silent before the note"
    );
    // Past the edge fade the clip plays at full level.
    assert!((out[beat + 100] - 0.5).abs() < 1e-6, "{}", out[beat + 100]);
    assert!((out[2 * beat - 100] - 0.5).abs() < 1e-6);
    assert!(out[2 * beat..].iter().all(|&x| x == 0.0), "silent after");
}

#[test]
fn clip_and_fader_edits_do_not_rebuild_the_graph() {
    let mut rig = Rig::new(60.0);
    dc_file(rig.dir(), "a.wav", 48_000, 0.5);
    let clip = rig.add_clip("a.wav", 0, 1);
    rig.run(BLOCK);
    let swaps = rig.session.controller().graphs_swapped();

    rig.doc
        .execute(MoveClip::new(clip, rig.track, TickTime(2 * PPQ)))
        .unwrap();
    rig.doc
        .execute(SetClip::new(clip, ClipField::AudioGainDb(-6.0)))
        .unwrap();
    rig.doc
        .execute(SetTrack::new(rig.track, TrackField::VolumeDb(-6.0)))
        .unwrap();
    rig.sync();
    rig.session.play().unwrap();
    let out = rig.run(4 * BEAT as usize);
    assert_eq!(rig.session.controller().graphs_swapped(), swaps);

    let beat = BEAT as usize;
    assert!(out[..2 * beat].iter().all(|&x| x == 0.0), "moved away");
    let level = 0.5 * 10f32.powf(-12.0 / 20.0);
    assert!(
        (out[2 * beat + 200] - level).abs() < 1e-4,
        "{}",
        out[2 * beat + 200]
    );
}

#[test]
fn mute_and_solo_follow_the_model() {
    let mut rig = Rig::new(60.0);
    dc_file(rig.dir(), "a.wav", 48_000, 0.5);
    rig.add_clip("a.wav", 0, 1);
    let other = Track::new(TrackKind::Audio, "Audio 2");
    let other_id = other.id;
    rig.doc.execute(AddTrack::new(1, other)).unwrap();
    rig.doc
        .execute(SetTrack::new(other_id, TrackField::Solo(true)))
        .unwrap();
    let snap = rig.doc.snapshot();
    let muted = effective_mutes(&snap);
    assert!(muted.contains(&rig.track));
    assert!(!muted.contains(&other_id));
    rig.sync();
    rig.session.play().unwrap();
    assert!(rig.run(BEAT as usize).iter().all(|&x| x == 0.0));
}

#[test]
fn streamed_clip_loops_without_a_gap() {
    // Force streaming and loop the middle of a long clip, so every wrap has to
    // jump back in the file.
    let mut rig = Rig::new(0.0);
    dc_file(rig.dir(), "long.wav", 8 * BEAT as usize, 0.25);
    rig.add_clip("long.wav", 0, 8);
    rig.session
        .set_loop(Some((TickTime(2 * PPQ), TickTime(3 * PPQ))))
        .unwrap();
    rig.session.locate(TickTime(PPQ)).unwrap();
    // Let the streamer buffer the start position before playing.
    rig.run(BLOCK);
    std::thread::sleep(Duration::from_millis(200));
    rig.session.play().unwrap();
    // One beat to the loop, then three passes of the one-beat loop.
    let out = rig.run_paced(4 * BEAT as usize);
    let gaps = out.iter().filter(|&&x| x == 0.0).count();
    if let Some(first) = out.iter().position(|&x| x == 0.0) {
        eprintln!(
            "first gap at {first}, last at {:?}",
            out.iter().rposition(|&x| x == 0.0)
        );
    }
    assert_eq!(gaps, 0, "streamed playback had {gaps} silent samples");
}

#[test]
fn missing_file_is_a_warning_not_an_error() {
    let mut rig = Rig::new(60.0);
    rig.add_clip("nope.wav", 0, 1);
    assert!(
        rig.session
            .warnings()
            .iter()
            .any(|w| matches!(w, Warning::CannotRead { path } if path.ends_with("nope.wav"))),
        "{:?}",
        rig.session.warnings()
    );
    rig.session.play().unwrap();
    assert!(rig.run(BLOCK).iter().all(|&x| x == 0.0));
}

#[test]
fn adding_a_track_keeps_streams_playing() {
    // A structural edit rebuilds the graph; the running player (and its disk
    // readers) must carry over, so playback has no gap at the swap.
    let mut rig = Rig::new(0.0);
    dc_file(rig.dir(), "long.wav", 8 * BEAT as usize, 0.25);
    rig.add_clip("long.wav", 0, 8);
    rig.run(BLOCK);
    std::thread::sleep(Duration::from_millis(200));
    rig.session.play().unwrap();
    let mut out = rig.run_paced(BEAT as usize);
    let swaps = rig.session.controller().graphs_swapped();
    rig.doc
        .execute(AddTrack::new(1, Track::new(TrackKind::Audio, "Audio 2")))
        .unwrap();
    rig.sync();
    out.extend(rig.run_paced(BEAT as usize));
    assert!(
        rig.session.controller().graphs_swapped() > swaps,
        "graph was rebuilt"
    );
    // Skip the clip's fade-in at the very start.
    let gaps = out[100..].iter().filter(|&&x| x == 0.0).count();
    assert_eq!(gaps, 0, "{gaps} silent samples around the rebuild");
}

#[test]
fn strips_have_meters() {
    let mut rig = Rig::new(60.0);
    dc_file(rig.dir(), "a.wav", 48_000, 0.5);
    rig.add_clip("a.wav", 0, 1);
    rig.session.play().unwrap();
    rig.run(4 * BLOCK);
    let meter = rig.session.track_meter(rig.track).expect("track meter");
    let peaks = meter.take();
    assert!(peaks.iter().all(|&p| (p - 0.5).abs() < 0.01), "{peaks:?}");
    let master = rig.doc.project().master.id;
    assert!(rig.session.track_meter(master).is_some(), "master meter");
}

#[test]
fn volume_automation_plays() {
    use daw_model::commands::AddLane;
    use daw_model::{AutomationLane, AutomationPoint, AutomationTarget};
    let mut rig = Rig::new(60.0);
    dc_file(rig.dir(), "a.wav", 48_000, 0.5);
    rig.add_clip("a.wav", 0, 2);
    let mut lane = AutomationLane::new(AutomationTarget::Volume);
    lane.points = vec![
        AutomationPoint {
            tick: TickTime(0),
            value: 0.0,
            curve: 0.0,
            step: true,
        },
        AutomationPoint {
            tick: TickTime(PPQ),
            value: -6.0206,
            curve: 0.0,
            step: true,
        },
    ];
    rig.doc
        .execute(AddLane {
            track: rig.track,
            lane,
        })
        .unwrap();
    rig.sync();
    rig.session.play().unwrap();
    let out = rig.run(2 * BEAT as usize - 200);
    let beat = BEAT as usize;
    assert!((out[beat / 2] - 0.5).abs() < 1e-3, "{}", out[beat / 2]);
    assert!(
        (out[beat + beat / 2] - 0.25).abs() < 1e-3,
        "{}",
        out[beat + beat / 2]
    );
}

/// A volume lane from 0 dB at the start to `to_db` two beats later, with
/// the first segment bent by `curve`.
fn ramp_lane(to_db: f64, curve: f64) -> daw_model::AutomationLane {
    use daw_model::{AutomationLane, AutomationPoint, AutomationTarget};
    let mut lane = AutomationLane::new(AutomationTarget::Volume);
    let mut start = AutomationPoint::new(TickTime(0), 0.0);
    start.curve = curve;
    lane.points = vec![start, AutomationPoint::new(TickTime(2 * PPQ), to_db)];
    lane
}

fn db(v: f64) -> f32 {
    10f64.powf(v / 20.0) as f32
}

#[test]
fn level_ramps_play_in_db_as_drawn_and_lane_edits_change_the_output() {
    use daw_model::commands::{AddLane, LaneField, SetLane};
    let mut rig = Rig::new(60.0);
    dc_file(rig.dir(), "a.wav", 48_000, 0.5);
    rig.add_clip("a.wav", 0, 2);
    let lane = ramp_lane(-20.0, 0.0);
    let id = lane.id;
    rig.doc
        .execute(AddLane {
            track: rig.track,
            lane,
        })
        .unwrap();
    rig.sync();
    rig.session.play().unwrap();
    let beat = BEAT as usize;
    let out = rig.run(2 * beat - 200);
    // Half way along a straight line in dB is -10 dB, not the half-way
    // linear gain the engine's own ramp would give (about -7.2 dB).
    let mid = out[beat];
    assert!((mid - 0.5 * db(-10.0)).abs() < 2e-3, "{mid}");

    // Flatten the lane at 0 dB: the same moment plays at full level.
    let mut flat = ramp_lane(0.0, 0.0).points;
    flat[0].value = 0.0;
    rig.doc
        .execute(SetLane {
            id,
            field: LaneField::Points(flat),
        })
        .unwrap();
    rig.sync();
    rig.session.locate(TickTime(0)).unwrap();
    let out = rig.run(2 * beat - 200);
    assert!((out[beat] - 0.5).abs() < 1e-3, "{}", out[beat]);

    // Bend it: rising early means most of the way down by the middle.
    let mut bent = ramp_lane(-20.0, 2.0).points;
    bent[0].curve = 2.0;
    rig.doc
        .execute(SetLane {
            id,
            field: LaneField::Points(bent),
        })
        .unwrap();
    rig.sync();
    rig.session.locate(TickTime(0)).unwrap();
    let out = rig.run(2 * beat - 200);
    // x^(2^-2) at x = 0.5 is 0.84 of the way to -20 dB.
    let want = 0.5 * db(-20.0 * 0.5f64.powf(0.25));
    assert!((out[beat] - want).abs() < 2e-3, "{} vs {want}", out[beat]);

    // A fade in from silence ramps from -60 dB, as the lane draws it: half
    // way is -30 dB, not the -72 dB a ramp from -144 dB would give.
    let mut fade = ramp_lane(0.0, 0.0).points;
    fade[0].value = SILENCE_DB;
    rig.doc
        .execute(SetLane {
            id,
            field: LaneField::Points(fade),
        })
        .unwrap();
    rig.sync();
    rig.session.locate(TickTime(0)).unwrap();
    let out = rig.run(2 * beat - 200);
    assert!(out[0].abs() < 1e-3, "{}", out[0]);
    let want = 0.5 * db(-30.0);
    assert!((out[beat] - want).abs() < 2e-3, "{} vs {want}", out[beat]);

    // Switched off, the lane is not heard.
    rig.doc
        .execute(SetLane {
            id,
            field: LaneField::Enabled(false),
        })
        .unwrap();
    rig.sync();
    rig.session.locate(TickTime(0)).unwrap();
    let out = rig.run(2 * beat - 200);
    assert!((out[beat] - 0.5).abs() < 1e-3, "{}", out[beat]);
}

#[test]
fn stream_edited_while_stopped_plays_without_gap() {
    let mut rig = Rig::new(0.0);
    dc_file(rig.dir(), "long.wav", 16 * BEAT as usize, 0.25);
    let clip = rig.add_clip("long.wav", 0, 8);
    rig.session.locate(TickTime(2 * PPQ)).unwrap();
    rig.run(BLOCK);
    std::thread::sleep(Duration::from_millis(200));
    // Move the clip half a beat left while stopped; it still covers the playhead.
    rig.doc
        .execute(MoveClip::new(clip, rig.track, TickTime(0)))
        .unwrap();
    rig.doc
        .execute(SetClip::new(
            clip,
            ClipField::AudioOffset(SampleTime(BEAT / 2)),
        ))
        .unwrap();
    rig.sync();
    rig.run(BLOCK);
    std::thread::sleep(Duration::from_millis(300));
    rig.run(BLOCK);
    std::thread::sleep(Duration::from_millis(300));
    rig.session.play().unwrap();
    let out = rig.run_paced(BEAT as usize / 2);
    let gaps = out.iter().filter(|&&x| x == 0.0).count();
    assert_eq!(
        gaps, 0,
        "{gaps} silent samples after play following a stopped edit"
    );
}

#[test]
fn a_loop_too_short_to_play_is_not_kept() {
    let mut rig = Rig::new(0.0);
    let beat = (TickTime(2 * PPQ), TickTime(3 * PPQ));
    rig.session.set_loop(Some(beat)).unwrap();
    assert_eq!(rig.session.loop_range(), Some(beat));
    // One tick is far below the engine's shortest loop; an empty or
    // backwards range is no loop either.
    for range in [(2 * PPQ, 2 * PPQ + 1), (PPQ, PPQ), (PPQ, 0)] {
        rig.session.set_loop(Some(beat)).unwrap();
        rig.session
            .set_loop(Some((TickTime(range.0), TickTime(range.1))))
            .unwrap();
        assert_eq!(rig.session.loop_range(), None, "{range:?}");
    }
}

#[test]
fn a_loop_a_tempo_change_makes_too_short_comes_back_with_the_tempo() {
    let mut rig = Rig::new(0.0);
    // A 64th note: 31 ms at 120 bpm, under 10 ms from about 375 bpm.
    let short = (TickTime(PPQ), TickTime(PPQ + PPQ / 16));
    rig.session.set_loop(Some(short)).unwrap();
    assert_eq!(rig.session.loop_range(), Some(short));
    for (bpm, played) in [(900.0, None), (120.0, Some(short))] {
        let mut tempo = rig.doc.project().tempo.clone();
        tempo.tempos[0].bpm = bpm;
        rig.doc.execute(SetTempo { tempo }).unwrap();
        rig.sync();
        assert_eq!(rig.session.loop_range(), played, "at {bpm} bpm");
    }
}

#[test]
fn loop_wraps_cleanly_after_offset_edit() {
    let mut rig = Rig::new(0.0);
    dc_file(rig.dir(), "long.wav", 16 * BEAT as usize, 0.25);
    let clip = rig.add_clip("long.wav", 0, 8);
    rig.session
        .set_loop(Some((TickTime(2 * PPQ), TickTime(3 * PPQ))))
        .unwrap();
    rig.session.locate(TickTime(2 * PPQ)).unwrap();
    rig.run(BLOCK);
    std::thread::sleep(Duration::from_millis(200));
    rig.session.play().unwrap();
    let _ = rig.run_paced(BEAT as usize / 4);
    // Change the file offset while playing (like a slip edit); the clip still spans the loop start.
    rig.doc
        .execute(SetClip::new(clip, ClipField::AudioOffset(SampleTime(BEAT))))
        .unwrap();
    rig.sync();
    // The edit itself re-seeks the playing reader; only the wraps after it
    // must be clean.
    let _ = rig.run_paced(BEAT as usize / 2);
    let rest = rig.run_paced(3 * BEAT as usize); // crosses several wraps
    let gaps = rest.iter().filter(|&&x| x == 0.0).count();
    assert_eq!(
        gaps, 0,
        "{gaps} silent samples at loop wraps after the edit"
    );
}

#[test]
fn stream_parked_then_played_has_no_gap() {
    let mut rig = Rig::new(0.0);
    dc_file(rig.dir(), "long.wav", 16 * BEAT as usize, 0.25);
    let _clip = rig.add_clip("long.wav", 0, 8);
    rig.session.locate(TickTime(2 * PPQ)).unwrap();
    rig.run(BLOCK);
    std::thread::sleep(Duration::from_millis(200));
    rig.run(BLOCK);
    std::thread::sleep(Duration::from_millis(300));
    rig.session.play().unwrap();
    let out = rig.run_paced(BEAT as usize / 2);
    let gaps = out.iter().filter(|&&x| x == 0.0).count();
    assert_eq!(gaps, 0, "{gaps} control");
}

#[test]
fn setting_the_same_root_keeps_the_graph() {
    let mut rig = Rig::new(60.0);
    dc_file(rig.dir(), "a.wav", 48_000, 0.5);
    let clip = rig.add_clip("a.wav", 0, 1);
    rig.run(BLOCK);
    let swaps = rig.session.controller().graphs_swapped();
    rig.doc
        .execute(MoveClip::new(clip, rig.track, TickTime(2 * PPQ)))
        .unwrap();
    // What AppState::sync does on every document change:
    let root = rig.dir().to_path_buf();
    rig.session.set_root(Some(root));
    rig.sync();
    rig.run(BLOCK);
    assert_eq!(
        rig.session.controller().graphs_swapped(),
        swaps,
        "a clip move rebuilt the graph"
    );
}

#[test]
fn split_clip_plays_through_the_cut_without_a_dip() {
    let mut rig = Rig::new(60.0);
    dc_file(rig.dir(), "pad.wav", 4 * BEAT as usize, 0.5);
    // The two halves of a split: the right one starts where the left ends,
    // two beats into the file.
    let left = rig.add_clip("pad.wav", 0, 2);
    let right = rig.add_clip("pad.wav", 2, 2);
    rig.doc
        .execute(SetClip::new(
            right,
            ClipField::AudioOffset(SampleTime(2 * BEAT)),
        ))
        .unwrap();
    rig.sync();
    assert!(rig.session.has_clip(rig.track, left));
    rig.session.play().unwrap();
    let out = rig.run(3 * BEAT as usize);
    let level = out[BEAT as usize];
    let cut = 2 * BEAT as usize;
    for (i, &x) in out[cut - 128..cut + 128].iter().enumerate() {
        assert!(
            (x - level).abs() < 1e-6,
            "dip at {}: {x} vs {level}",
            cut - 128 + i
        );
    }
}

/// A split of a file at another sample rate: the right half's offset is kept in the file's
/// frames, so at the engine's rate it can land a sample off where the left half stops. The
/// halves still continue each other.
#[test]
fn split_clip_of_a_file_at_another_rate_plays_through_the_cut() {
    use daw_core::time::{engine_to_file_frames, file_to_engine_frames};
    const FILE_RATE: f64 = 44_100.0;
    let mut rig = Rig::new(60.0);
    let data = AudioData {
        sample_rate: FILE_RATE as u32,
        channels: vec![vec![0.5; 4 * FILE_RATE as usize]],
    };
    write_wav(rig.dir().join("pad.wav"), &data, WavFormat::Float32).unwrap();
    // A cut a beat and 15 ticks in, as the arrange view's split makes it.
    let at = TickTime(PPQ + 15);
    let shift = rig.session.ticks_to_samples(at).0;
    let offset = engine_to_file_frames(shift, FILE_RATE, RATE);
    assert_ne!(
        file_to_engine_frames(offset, FILE_RATE, RATE),
        shift,
        "a cut that rounds apart at the engine's rate"
    );
    let left = Clip::new("left", TickTime(0), at, "pad.wav", SampleTime(0));
    let right = Clip::new(
        "right",
        at,
        TickTime(2 * PPQ),
        "pad.wav",
        SampleTime(offset),
    );
    rig.doc.execute(AddClip::new(rig.track, left)).unwrap();
    rig.doc.execute(AddClip::new(rig.track, right)).unwrap();
    rig.sync();
    rig.session.play().unwrap();
    let out = rig.run(2 * BEAT as usize);
    let cut = shift as usize;
    let level = out[cut - 2_000];
    assert!((level - 0.5).abs() < 1e-3, "{level}");
    for (i, &x) in out[cut - 128..cut + 128].iter().enumerate() {
        assert!(
            (x - level).abs() < 1e-3,
            "dip at {}: {x} vs {level}",
            cut - 128 + i
        );
    }
}

/// A file at another rate cut twice, the later cut first: the middle part's file end is two
/// rounded lengths from the file's start and the right part's offset one, a frame apart.
/// They still continue each other.
#[test]
fn parts_of_a_file_at_another_rate_cut_twice_play_through_the_cuts() {
    use daw_core::time::engine_to_file_frames;
    const FILE_RATE: f64 = 44_100.0;
    let mut rig = Rig::new(60.0);
    let data = AudioData {
        sample_rate: FILE_RATE as u32,
        channels: vec![vec![0.5; 4 * FILE_RATE as usize]],
    };
    write_wav(rig.dir().join("pad.wav"), &data, WavFormat::Float32).unwrap();
    let frames = |rig: &Rig, from: TickTime, to: TickTime| {
        let len = rig.session.ticks_to_samples(to).0 - rig.session.ticks_to_samples(from).0;
        engine_to_file_frames(len, FILE_RATE, RATE)
    };
    // A second cut (`a`) to the left of the first (`b`), where the roundings differ.
    let b = TickTime(PPQ + 15);
    let a = (1..PPQ)
        .map(TickTime)
        .find(|&a| {
            frames(&rig, TickTime(0), a) + frames(&rig, a, b) != frames(&rig, TickTime(0), b)
        })
        .expect("a cut where two rounded lengths are not the rounded sum");
    let mid_offset = frames(&rig, TickTime(0), a);
    let right_offset = frames(&rig, TickTime(0), b);
    for (name, start, len, offset) in [
        ("left", TickTime(0), a, 0),
        ("mid", a, TickTime(b.0 - a.0), mid_offset),
        ("right", b, TickTime(2 * PPQ), right_offset),
    ] {
        let clip = Clip::new(name, start, len, "pad.wav", SampleTime(offset));
        rig.doc.execute(AddClip::new(rig.track, clip)).unwrap();
    }
    rig.sync();
    rig.session.play().unwrap();
    let out = rig.run(2 * BEAT as usize);
    for cut in [a, b] {
        let cut = rig.session.ticks_to_samples(cut).0 as usize;
        for (i, &x) in out[cut.saturating_sub(128)..cut + 128].iter().enumerate() {
            assert!((x - 0.5).abs() < 1e-3, "dip {i} samples around {cut}: {x}");
        }
    }
}

#[test]
fn tempo_and_meter_edits_reach_the_engine() {
    let mut rig = Rig::new(f64::INFINITY);
    let mut tempo = rig.doc.project().tempo.clone();
    tempo.tempos[0].bpm = 90.0;
    tempo.meters[0].numerator = 3;
    rig.doc.execute(SetTempo { tempo }).unwrap();
    rig.sync();
    let timeline = rig.session.controller().timeline();
    assert_eq!(timeline.tempo.bpm_at(TickTime(0)), 90.0);
    assert_eq!(timeline.meter.points()[0].numerator, 3);
}

#[test]
fn live_params_hold_over_syncs_and_suspended_lanes_are_skipped() {
    use daw_engine::nodes::Strip;
    use daw_model::commands::AddLane;
    use daw_model::{AutomationLane, AutomationPoint, AutomationTarget};
    let mut rig = Rig::new(60.0);
    dc_file(rig.dir(), "a.wav", 48_000 * 4, 0.5);
    rig.add_clip("a.wav", 0, 8);
    let mut lane = AutomationLane::new(AutomationTarget::Volume);
    lane.points = vec![AutomationPoint {
        tick: TickTime(0),
        value: -6.0206,
        curve: 0.0,
        step: true,
    }];
    let lane_id = lane.id;
    rig.doc
        .execute(AddLane {
            track: rig.track,
            lane,
        })
        .unwrap();
    rig.sync();
    rig.session.play().unwrap();
    let level = |rig: &mut Rig| *rig.run(BLOCK * 4).last().unwrap();
    assert!((level(&mut rig) - 0.25).abs() < 1e-3, "the lane plays");

    // A held fader: its lane is left out and its value stays live over a
    // sync caused by another edit.
    let key = rig.session.strip_key(rig.track).unwrap();
    rig.session.set_suspended_lanes([lane_id].into());
    rig.session
        .set_live_param(key, Strip::GAIN, Some(0.2))
        .unwrap();
    rig.sync();
    assert!((level(&mut rig) - 0.1).abs() < 1e-3);
    rig.doc
        .execute(SetTrack::new(rig.track, TrackField::Name("Renamed".into())))
        .unwrap();
    rig.sync();
    assert!((level(&mut rig) - 0.1).abs() < 1e-3, "held over the sync");

    // Let go: the document's static value, then the lane again.
    rig.session.set_live_param(key, Strip::GAIN, None).unwrap();
    rig.sync();
    assert!((level(&mut rig) - 0.5).abs() < 1e-3);
    rig.session.set_suspended_lanes(Default::default());
    rig.sync();
    assert!((level(&mut rig) - 0.25).abs() < 1e-3);
}

/// An instrument track with the built-in synth and a held note over beats
/// 1 to 3.
fn synth_rig() -> (Rig, TrackId) {
    instrument_rig("daw.synth")
}

/// An instrument track with the built-in instrument `kind` and a held
/// middle C over beats 1 to 3.
fn instrument_rig(kind: &str) -> (Rig, TrackId) {
    let mut rig = Rig::new(f64::INFINITY);
    let track = Track::new(TrackKind::Instrument, "Keys");
    let tid = track.id;
    rig.doc.execute(AddTrack::new(1, track)).unwrap();
    let instrument = daw_model::Device::new(
        "Instrument",
        daw_model::DeviceSource::Builtin { kind: kind.into() },
    );
    rig.doc
        .execute(daw_model::commands::AddDevice {
            track: tid,
            index: 0,
            device: instrument,
        })
        .unwrap();
    let note = daw_model::Note::new(TickTime(PPQ), TickTime(2 * PPQ), 60, 0.8);
    rig.doc
        .execute(daw_model::commands::AddNotes {
            home: daw_model::NoteHome::Track(tid),
            notes: vec![note],
        })
        .unwrap();
    rig.sync();
    (rig, tid)
}

fn peak(s: &[f32]) -> f32 {
    s.iter().fold(0.0, |m, v| m.max(v.abs()))
}

#[test]
fn a_track_plays_its_notes_through_the_instrument() {
    let (mut rig, _) = synth_rig();
    rig.session.play().unwrap();
    let out = rig.run(4 * BEAT as usize);
    assert!(peak(&out[..20_000]) < 1e-4, "silent before the note");
    assert!(peak(&out[30_000..70_000]) > 1e-3, "the note sounds");
}

#[test]
fn note_edits_reach_the_player_without_a_rebuild() {
    let (mut rig, track) = synth_rig();
    rig.run(BLOCK);
    let swaps = rig.session.controller().graphs_swapped();
    let home = daw_model::NoteHome::Track(track);
    let mut notes = rig.doc.project().notes(home).unwrap().to_vec();
    notes[0].start = TickTime(3 * PPQ);
    rig.doc
        .execute(daw_model::commands::EditNotes { home, notes })
        .unwrap();
    rig.sync();
    rig.session.play().unwrap();
    let out = rig.run(4 * BEAT as usize);
    assert_eq!(
        rig.session.controller().graphs_swapped(),
        swaps,
        "no rebuild"
    );
    assert!(peak(&out[..70_000]) < 1e-4, "the note moved later");
    assert!(peak(&out[74_000..]) > 1e-3, "and plays there");
}

#[test]
fn a_muted_note_is_silent_until_it_is_unmuted() {
    let (mut rig, track) = synth_rig();
    let home = daw_model::NoteHome::Track(track);
    let play = |rig: &mut Rig| {
        rig.sync();
        rig.session.locate(TickTime(0)).unwrap();
        rig.session.play().unwrap();
        let out = rig.run(4 * BEAT as usize);
        rig.session.stop().unwrap();
        peak(&out)
    };
    let set_muted = |rig: &mut Rig, muted: bool| {
        let mut notes = rig.doc.project().notes(home).unwrap().to_vec();
        notes[0].muted = muted;
        rig.doc
            .execute(daw_model::commands::EditNotes { home, notes })
            .unwrap();
    };
    assert!(play(&mut rig) > 1e-3, "the note plays");
    set_muted(&mut rig, true);
    assert!(play(&mut rig) < 1e-4, "muted, it is silent");
    set_muted(&mut rig, false);
    assert!(play(&mut rig) > 1e-3, "and plays again");
}

#[test]
fn a_linked_region_plays_in_every_instance_without_a_rebuild() {
    use daw_model::commands::{EditRegions, InstanceField, RegionEdit, linking};
    use daw_model::{Color, Instance, Region};

    let (mut rig, track) = synth_rig();
    rig.run(BLOCK);
    let swaps = rig.session.controller().graphs_swapped();
    let sounds = |out: &[f32], from_beat: usize, to_beat: usize| {
        peak(&out[from_beat * BEAT as usize + 6_000..to_beat * BEAT as usize]) > 1e-3
    };
    let play = |rig: &mut Rig| {
        rig.sync();
        rig.session.locate(TickTime(0)).unwrap();
        rig.session.play().unwrap();
        let out = rig.run(12 * BEAT as usize);
        rig.session.stop().unwrap();
        out
    };

    // The note of beats 1 to 3 goes into a one-bar region, used again
    // from beat 8.
    let region = Region::new("Verse", Color(1, 2, 3), TickTime(4 * PPQ), [track]);
    let first = Instance::new(region.id, TickTime(0));
    let second = Instance::new(region.id, TickTime(8 * PPQ));
    let (first_id, second_id) = (first.id, second.id);
    let link = linking::link(rig.doc.project(), region, first).unwrap();
    rig.doc.execute(link).unwrap();
    let add = EditRegions::one(RegionEdit::AddInstance(second));
    rig.doc.execute(add).unwrap();
    let out = play(&mut rig);
    assert!(sounds(&out, 1, 3) && sounds(&out, 9, 11), "both instances");
    assert!(peak(&out[4 * BEAT as usize..9 * BEAT as usize]) < 1e-4);

    // A moved box and a muted one reach the player too.
    let moved = RegionEdit::MoveInstance(second_id, TickTime(4 * PPQ));
    rig.doc.execute(EditRegions::one(moved)).unwrap();
    let muted = RegionEdit::SetInstance(first_id, InstanceField::Muted(true));
    rig.doc.execute(EditRegions::one(muted)).unwrap();
    let out = play(&mut rig);
    assert!(peak(&out[..5 * BEAT as usize]) < 1e-4, "the first is muted");
    assert!(sounds(&out, 5, 7), "the second plays where it was moved");
    assert!(peak(&out[8 * BEAT as usize..]) < 1e-4);
    let swapped = rig.session.controller().graphs_swapped();
    assert_eq!(swapped, swaps, "no rebuild");
}

/// Issue #178: a sampler is given its sample through its saved state, as
/// the device panel does, with the file relative to the project. The
/// running session picks the change up, and undo takes it back.
#[test]
fn a_sampler_given_a_sample_plays_it_and_undo_takes_it_back() {
    use daw_model::commands::{DeviceField, SetDevice};
    let (mut rig, track) = instrument_rig("daw.sampler");
    dc_file(rig.dir(), "hit.wav", 2 * BEAT as usize, 0.5);
    let device = rig.doc.project().track(track).unwrap().devices[0].id;
    let play = |rig: &mut Rig| {
        rig.session.locate(TickTime(0)).unwrap();
        rig.session.play().unwrap();
        let out = rig.run(4 * BEAT as usize);
        rig.session.stop().unwrap();
        out
    };
    let empty = play(&mut rig);
    assert!(peak(&empty) < 1e-6, "an empty sampler is silent");

    let state = daw_devices::Sampler::state_with_sample("hit.wav");
    rig.doc
        .execute(SetDevice {
            id: device,
            field: DeviceField::State(Some(state.into())),
        })
        .unwrap();
    rig.doc.seal();
    rig.sync();
    assert_eq!(rig.session.warnings(), &[]);
    let loaded = play(&mut rig);
    assert!(peak(&loaded[..20_000]) < 1e-6, "silent before the note");
    // Middle C is the zone's root, so the file plays as recorded, at the
    // note's velocity of 0.8.
    assert!(
        loaded[30_000..70_000]
            .iter()
            .all(|v| (v - 0.4).abs() < 1e-3),
        "the note plays the sample"
    );

    // A parameter edit keeps the node and its decoded sample.
    let swaps = rig.session.controller().graphs_swapped();
    rig.doc
        .execute(daw_model::commands::SetParam {
            device,
            param: daw_devices::devices::sampler::GAIN,
            value: Some(-6.0),
        })
        .unwrap();
    rig.sync();
    assert_eq!(rig.session.controller().graphs_swapped(), swaps);
    let quieter = play(&mut rig);
    let half = 0.4 * 10f32.powf(-6.0 / 20.0);
    assert!(
        quieter[30_000..70_000]
            .iter()
            .all(|v| (v - half).abs() < 1e-3),
        "the same node still plays the sample, 6 dB down"
    );
    rig.doc.undo().unwrap();

    rig.doc.undo().unwrap();
    rig.sync();
    let undone = play(&mut rig);
    assert!(peak(&undone) < 1e-6, "undo empties the sampler again");
}

/// A sampler that lists samples plays the one its Sample parameter is
/// set to in the document. A listed file that cannot be read is a
/// warning and silence for the notes that choose it, not for the rest.
#[test]
fn a_sampler_plays_the_listed_sample_its_parameter_chooses() {
    use daw_devices::devices::sampler::SAMPLE;
    use daw_model::commands::{DeviceField, SetDevice, SetParam};
    let (mut rig, track) = instrument_rig("daw.sampler");
    dc_file(rig.dir(), "loud.wav", 2 * BEAT as usize, 0.5);
    dc_file(rig.dir(), "soft.wav", 2 * BEAT as usize, 0.25);
    let device = rig.doc.project().track(track).unwrap().devices[0].id;
    let list = ["loud.wav", "gone.wav", "soft.wav"].map(std::path::PathBuf::from);
    let state = daw_devices::Sampler::state_with_choices(None, &list).unwrap();
    rig.doc
        .execute(SetDevice {
            id: device,
            field: DeviceField::State(Some(state.into())),
        })
        .unwrap();
    rig.sync();
    assert_eq!(
        rig.session.warnings(),
        &[Warning::CannotRead {
            path: rig.dir().join("gone.wav")
        }],
        "only the file that is not there"
    );
    let level = |rig: &mut Rig, sample: f64| {
        rig.doc
            .execute(SetParam {
                device,
                param: SAMPLE,
                value: Some(sample),
            })
            .unwrap();
        rig.sync();
        rig.session.locate(TickTime(0)).unwrap();
        rig.session.play().unwrap();
        let out = rig.run(4 * BEAT as usize);
        rig.session.stop().unwrap();
        // The note's velocity is 0.8.
        peak(&out[30_000..70_000]) / 0.8
    };
    assert!((level(&mut rig, 0.0) - 0.5).abs() < 1e-3);
    assert!(level(&mut rig, 1.0) < 1e-6, "the missing one is silent");
    assert!((level(&mut rig, 2.0) - 0.25).abs() < 1e-3);
    assert!(
        (level(&mut rig, 9.0) - 0.25).abs() < 1e-3,
        "past the list: the last"
    );
}

/// A sampler's new node is the only new one: a synth on another track
/// keeps its node, and so the note it holds, through the swap.
#[test]
fn giving_a_sampler_a_sample_leaves_other_devices_playing() {
    use daw_model::commands::{AddDevice, DeviceField, SetDevice};
    let (mut rig, _) = synth_rig();
    dc_file(rig.dir(), "hit.wav", BEAT as usize, 0.5);
    let drums = Track::new(TrackKind::Instrument, "Drums");
    let drums_id = drums.id;
    rig.doc.execute(AddTrack::new(2, drums)).unwrap();
    let sampler = daw_model::Device::new(
        "Sampler",
        daw_model::DeviceSource::Builtin {
            kind: "daw.sampler".into(),
        },
    );
    let device = sampler.id;
    rig.doc
        .execute(AddDevice {
            track: drums_id,
            index: 0,
            device: sampler,
        })
        .unwrap();
    rig.sync();
    rig.session.play().unwrap();
    rig.run(2 * BEAT as usize); // Inside the synth's held note.

    let swaps = rig.session.controller().graphs_swapped();
    let state = daw_devices::Sampler::state_with_sample("hit.wav");
    rig.doc
        .execute(SetDevice {
            id: device,
            field: DeviceField::State(Some(state.into())),
        })
        .unwrap();
    rig.sync();
    let out = rig.run(BEAT as usize / 2);
    assert_eq!(
        rig.session.controller().graphs_swapped(),
        swaps + 1,
        "the sampler's new node came in one swap"
    );
    assert!(
        peak(&out[BEAT as usize / 4..]) > 1e-3,
        "the synth still holds its note"
    );
}

/// A file something already decoded (the app, checking it before it is
/// loaded) is not read a second time for the sampler's node.
#[test]
fn a_sampler_takes_a_sample_already_decoded() {
    use daw_model::commands::{DeviceField, SetDevice};
    let (mut rig, track) = instrument_rig("daw.sampler");
    let file = dc_file(rig.dir(), "hit.wav", 2 * BEAT as usize, 0.5);
    let device = rig.doc.project().track(track).unwrap().devices[0].id;
    // Not what the file holds, to tell the two apart.
    let decoded = std::sync::Arc::new(daw_devices::SampleBuffer::mono(
        vec![0.25; 2 * BEAT as usize],
        RATE,
    ));
    rig.session.hold_sample(file.clone(), &decoded);
    let load = |rig: &mut Rig| {
        let state = daw_devices::Sampler::state_with_sample("hit.wav");
        rig.doc
            .execute(SetDevice {
                id: device,
                field: DeviceField::State(Some(state.into())),
            })
            .unwrap();
        rig.sync();
        rig.session.locate(TickTime(0)).unwrap();
        rig.session.play().unwrap();
        let out = rig.run(4 * BEAT as usize);
        rig.session.stop().unwrap();
        out
    };
    let held = load(&mut rig);
    assert!(
        held[30_000..70_000].iter().all(|v| (v - 0.2).abs() < 1e-3),
        "the buffer handed over plays"
    );

    // A file written again since is read again.
    rig.doc.undo().unwrap();
    rig.sync();
    dc_file(rig.dir(), "hit.wav", 3 * BEAT as usize, 0.5);
    let read = load(&mut rig);
    assert!(
        read[30_000..70_000].iter().all(|v| (v - 0.4).abs() < 1e-3),
        "the changed file is decoded"
    );
    drop(decoded);
}

/// Issue #268: undo and redo of a sample given to a sampler find the
/// buffer it played, though no node played it in between, instead of
/// decoding the file again.
#[test]
fn undo_and_redo_of_a_sample_play_the_buffer_decoded_before() {
    use daw_model::commands::{DeviceField, SetDevice};
    let (mut rig, track) = instrument_rig("daw.sampler");
    let file = dc_file(rig.dir(), "hit.wav", 2 * BEAT as usize, 0.5);
    let device = rig.doc.project().track(track).unwrap().devices[0].id;
    // Not what the file holds, to tell the two apart. Nothing but the
    // session keeps it.
    rig.session.hold_sample(
        file,
        &std::sync::Arc::new(daw_devices::SampleBuffer::mono(
            vec![0.25; 2 * BEAT as usize],
            RATE,
        )),
    );
    let play = |rig: &mut Rig| {
        rig.sync();
        rig.session.locate(TickTime(0)).unwrap();
        rig.session.play().unwrap();
        let out = rig.run(4 * BEAT as usize);
        rig.session.stop().unwrap();
        out
    };
    let state = daw_devices::Sampler::state_with_sample("hit.wav");
    rig.doc
        .execute(SetDevice {
            id: device,
            field: DeviceField::State(Some(state.into())),
        })
        .unwrap();
    let held = |out: &[f32]| out[30_000..70_000].iter().all(|v| (v - 0.2).abs() < 1e-3);
    assert!(held(&play(&mut rig)), "the buffer handed over plays");

    rig.doc.undo().unwrap();
    assert!(peak(&play(&mut rig)) < 1e-6, "undo empties the sampler");
    rig.doc.redo().unwrap();
    assert!(held(&play(&mut rig)), "redo plays the same buffer again");
}

#[test]
fn switching_the_instrument_off_and_on_leaves_no_hanging_note() {
    let (mut rig, track) = synth_rig();
    rig.session.play().unwrap();
    rig.run(2 * BEAT as usize); // Inside the held note.
    let device = rig.doc.project().track(track).unwrap().devices[0].id;
    let set_enabled = |rig: &mut Rig, on: bool| {
        rig.doc
            .execute(daw_model::commands::SetDevice {
                id: device,
                field: daw_model::commands::DeviceField::Enabled(on),
            })
            .unwrap();
        rig.sync();
    };
    set_enabled(&mut rig, false);
    // The note ends at beat 3 while the synth is off.
    rig.run(2 * BEAT as usize);
    rig.session.stop().unwrap();
    set_enabled(&mut rig, true);
    let out = rig.run(BEAT as usize);
    assert!(
        peak(&out[BEAT as usize / 2..]) < 1e-4,
        "no voice left sounding"
    );
}

/// Gain of a fade `d` samples into a fade of `len` samples, as the player
/// samples it (at the middle of each sample).
fn fade_at(shape: FadeShape, d: i64, len: i64) -> f32 {
    shape.gain((d as f32 + 0.5) / len as f32)
}

fn set_fades(rig: &mut Rig, clip: ClipId, fade_in: Fade, fade_out: Fade) {
    rig.doc
        .execute(SetClip::new(clip, ClipField::FadeIn(fade_in)))
        .unwrap();
    rig.doc
        .execute(SetClip::new(clip, ClipField::FadeOut(fade_out)))
        .unwrap();
    rig.sync();
}

#[test]
fn fades_and_clip_gain_shape_a_memory_clip() {
    let mut rig = Rig::new(60.0);
    dc_file(rig.dir(), "a.wav", 2 * BEAT as usize, 0.5);
    let clip = rig.add_clip("a.wav", 0, 2);
    let swaps = rig.session.controller().graphs_swapped();
    // Half a beat of linear fade-in, half a beat of equal-power fade-out.
    set_fades(
        &mut rig,
        clip,
        Fade::new(TickTime(PPQ / 2), FadeShape::Linear),
        Fade::new(TickTime(PPQ / 2), FadeShape::EqualPower),
    );
    rig.doc
        .execute(SetClip::new(clip, ClipField::AudioGainDb(-6.0)))
        .unwrap();
    rig.sync();
    assert_eq!(
        rig.session.controller().graphs_swapped(),
        swaps,
        "fade and gain edits reach the player without a graph rebuild"
    );
    rig.session.play().unwrap();
    let out = rig.run(3 * BEAT as usize);

    let level = 0.5 * 10f32.powf(-6.0 / 20.0);
    let half = BEAT / 2;
    for d in [100, half / 2, half - 1] {
        let want = level * fade_at(FadeShape::Linear, d, half);
        assert!(
            (out[d as usize] - want).abs() < 1e-4,
            "fade-in at {d}: {} vs {want}",
            out[d as usize]
        );
    }
    assert!((out[(half + 10) as usize] - level).abs() < 1e-5);
    assert!((out[(2 * BEAT - half - 10) as usize] - level).abs() < 1e-5);
    let end = 2 * BEAT;
    for d in [100, half / 2, half - 1] {
        let at = (end - 1 - d) as usize;
        let want = level * fade_at(FadeShape::EqualPower, d, half);
        assert!(
            (out[at] - want).abs() < 1e-4,
            "fade-out {d} before the end: {} vs {want}",
            out[at]
        );
    }
    // Rises and falls without a step anywhere.
    for w in out[..end as usize].windows(2) {
        assert!((w[1] - w[0]).abs() < 0.01, "{} -> {}", w[0], w[1]);
    }
}

#[test]
fn fades_longer_than_the_clip_shrink_together() {
    let mut rig = Rig::new(60.0);
    dc_file(rig.dir(), "a.wav", 2 * BEAT as usize, 0.5);
    let clip = rig.add_clip("a.wav", 0, 2);
    // Two beats each on a two-beat clip (as after a trim): one beat each.
    set_fades(
        &mut rig,
        clip,
        Fade::new(TickTime(2 * PPQ), FadeShape::Linear),
        Fade::new(TickTime(2 * PPQ), FadeShape::Linear),
    );
    rig.session.play().unwrap();
    let out = rig.run(2 * BEAT as usize);
    let mid = BEAT / 2;
    let want = 0.5 * fade_at(FadeShape::Linear, mid, BEAT);
    assert!(
        (out[mid as usize] - want).abs() < 1e-4,
        "{}",
        out[mid as usize]
    );
    let peak = out.iter().copied().fold(0.0f32, f32::max);
    assert!(
        peak > 0.49 && peak <= 0.5,
        "peaks where the fades meet: {peak}"
    );
}

#[test]
fn fades_shape_a_streamed_clip() {
    let mut rig = Rig::new(0.0);
    dc_file(rig.dir(), "long.wav", 4 * BEAT as usize, 0.25);
    let clip = rig.add_clip("long.wav", 1, 2);
    set_fades(
        &mut rig,
        clip,
        Fade::new(TickTime(PPQ), FadeShape::SCurve),
        Fade::default(),
    );
    rig.run(BLOCK);
    std::thread::sleep(Duration::from_millis(200));
    rig.session.play().unwrap();
    let out = rig.run_paced(3 * BEAT as usize);
    let b = BEAT as usize;
    assert!(out[..b].iter().all(|&x| x == 0.0));
    for d in [BEAT / 4, BEAT / 2, 3 * BEAT / 4] {
        let want = 0.25 * fade_at(FadeShape::SCurve, d, BEAT);
        let got = out[b + d as usize];
        assert!((got - want).abs() < 1e-4, "{d}: {got} vs {want}");
    }
    assert!((out[2 * b + 100] - 0.25).abs() < 1e-5);
}

#[test]
fn metronome_turns_on_and_off_without_a_rebuild() {
    let mut rig = Rig::new(f64::INFINITY);
    rig.session.play().unwrap();
    assert_eq!(peak(&rig.run(BEAT as usize)), 0.0, "off by default");
    let swaps = rig.session.controller().graphs_swapped();
    let on = daw_session::MetronomeSettings {
        enabled: true,
        volume_db: -6.0,
    };
    rig.session.set_metronome(on).unwrap();
    // The beat at sample 24 000 clicks.
    let loud = peak(&rig.run(BEAT as usize));
    assert!(loud > 0.1, "{loud}");
    rig.session
        .set_metronome(daw_session::MetronomeSettings {
            volume_db: -26.0,
            ..on
        })
        .unwrap();
    let quiet = peak(&rig.run(BEAT as usize));
    assert!((quiet / loud - 0.1).abs() < 0.02, "{quiet} vs {loud}");
    rig.session
        .set_metronome(daw_session::MetronomeSettings {
            enabled: false,
            ..on
        })
        .unwrap();
    assert_eq!(peak(&rig.run(2 * BEAT as usize)[1000..]), 0.0);
    assert_eq!(rig.session.controller().graphs_swapped(), swaps);

    // The setting outlives a rebuild.
    rig.session.set_metronome(on).unwrap();
    rig.doc
        .execute(AddTrack::new(1, Track::new(TrackKind::Bus, "Bus")))
        .unwrap();
    rig.sync();
    assert!(peak(&rig.run(2 * BEAT as usize)) > 0.1);
}

#[test]
fn count_in_holds_playback_and_clicks() {
    let mut rig = Rig::new(f64::INFINITY);
    dc_file(rig.dir(), "a.wav", 4 * BEAT as usize, 0.5);
    rig.add_clip("a.wav", 0, 4);
    // Metronome off: the count-in clicks anyway, then playback is silent
    // but for the clip.
    rig.session.play_with_count_in(1).unwrap();
    let count_in = rig.run(4 * BEAT as usize);
    assert_eq!(rig.session.controller().position(), SampleTime(0));
    // Four clicks, and no clip audio between them.
    for beat in 0..4 {
        let at = beat * BEAT as usize;
        assert!(peak(&count_in[at..at + 2000]) > 0.1, "click {beat}");
        assert!(count_in[at + 20_000].abs() < 1e-3, "nothing else at {beat}");
    }
    let after = rig.run(BEAT as usize);
    assert!(!rig.session.is_counting_in());
    assert!((after[12_000] - 0.5).abs() < 1e-3, "{}", after[12_000]);
    assert_eq!(rig.session.controller().position(), SampleTime(BEAT));
}

#[test]
fn recording_waits_for_the_count_in() {
    let (mut rig, track) = synth_rig();
    rig.session.midi_player(track).unwrap().set_armed(true);
    rig.session.play_with_count_in(1).unwrap();
    let note = |key| {
        let mut e = EventList::with_capacity(1);
        e.push(daw_core::event::Event {
            frame: 10,
            kind: daw_core::event::EventKind::NoteOn {
                channel: 0,
                key,
                velocity: 0.8,
                note_id: -1,
            },
        })
        .unwrap();
        e
    };
    let play = |rig: &mut Rig, key| {
        let (mut l, mut r) = ([0.0; BLOCK], [0.0; BLOCK]);
        rig.proc
            .process(BLOCK, &[], &mut [&mut l[..], &mut r[..]], &note(key));
    };
    // Played during the count-in: heard, not recorded.
    play(&mut rig, 40);
    rig.run(4 * BEAT as usize - BLOCK);
    assert_eq!(rig.session.controller().position(), SampleTime(0));
    // Played right after it: recorded there.
    play(&mut rig, 41);
    let captured: Vec<_> = rig
        .session
        .midi_player(track)
        .unwrap()
        .drain_captured()
        .collect();
    let notes: Vec<_> = captured
        .iter()
        .filter_map(|c| match c {
            daw_midi::player::Captured::Event { time, kind } => Some((*time, *kind)),
            _ => None,
        })
        .collect();
    assert_eq!(notes.len(), 1, "{captured:?}");
    assert_eq!(notes[0].0, SampleTime(10));
    assert!(matches!(
        notes[0].1,
        daw_core::event::EventKind::NoteOn { key: 41, .. }
    ));
}

#[test]
fn a_tempo_change_keeps_clips_on_their_beat() {
    let mut rig = Rig::new(f64::INFINITY);
    dc_file(rig.dir(), "a.wav", 48_000, 0.5);
    // At beat 2: one second in at 120 bpm.
    rig.add_clip("a.wav", 2, 1);
    let mut tempo = rig.doc.project().tempo.clone();
    tempo.tempos[0].bpm = 60.0;
    rig.doc.execute(SetTempo { tempo }).unwrap();
    rig.sync();
    rig.session.play().unwrap();
    let out = rig.run(3 * 48_000);
    // Still at beat 2, which is now two seconds in.
    assert!(out[..95_000].iter().all(|&x| x == 0.0));
    assert!((out[100_000] - 0.5).abs() < 1e-3);
    rig.doc.undo().unwrap();
    rig.sync();
    assert_eq!(
        rig.session.ticks_to_samples(TickTime(2 * PPQ)),
        SampleTime(48_000)
    );
}

#[test]
fn a_stopped_playhead_keeps_its_beat_through_a_tempo_change() {
    let mut rig = Rig::new(f64::INFINITY);
    rig.session.locate(TickTime(4 * PPQ)).unwrap();
    rig.run(BLOCK);
    assert_eq!(rig.session.music().bar, 1);
    let mut tempo = rig.doc.project().tempo.clone();
    tempo.tempos[0].bpm = 60.0;
    rig.doc.execute(SetTempo { tempo }).unwrap();
    rig.sync();
    rig.run(BLOCK);
    assert_eq!(rig.session.controller().position(), SampleTime(4 * 48_000));
    let music = rig.session.music();
    assert_eq!((music.bar, music.beats), (1, 4.0));
}

#[test]
fn the_playhead_is_where_it_was_sent_before_the_audio_thread_says_so() {
    let mut rig = Rig::new(f64::INFINITY);
    let bar = TickTime(4 * PPQ);
    rig.session.locate(bar).unwrap();
    assert_eq!(rig.session.position(), TickTime(0));
    assert_eq!(rig.session.playhead(), bar);
    // Stopping what is not playing leaves it there.
    rig.session.stop().unwrap();
    assert_eq!(rig.session.playhead(), bar);

    // Playing, it is where playback has got to; and so it is after a stop.
    rig.session.play().unwrap();
    rig.run(BLOCK);
    let played = rig.session.position();
    assert!(played > bar);
    assert_eq!(rig.session.playhead(), played);
    rig.session.stop().unwrap();
    rig.run(BLOCK);
    assert_eq!(rig.session.playhead(), rig.session.position());
}

/// The project's tempo set to `bpm`, synced, with no audio run after.
fn set_bpm(rig: &mut Rig, bpm: f64) {
    let mut tempo = rig.doc.project().tempo.clone();
    tempo.tempos[0].bpm = bpm;
    rig.doc.execute(SetTempo { tempo }).unwrap();
    rig.sync();
}

#[test]
fn tempo_edits_before_the_audio_thread_catches_up_keep_the_beat() {
    let mut rig = Rig::new(f64::INFINITY);
    rig.session.locate(TickTime(16 * PPQ)).unwrap();
    rig.run(BLOCK);
    // A locate the audio thread hasn't applied, then a tempo change: the
    // playhead goes where it was sent, not back to where it was.
    rig.session.locate(TickTime(0)).unwrap();
    set_bpm(&mut rig, 60.0);
    rig.run(BLOCK);
    assert_eq!(rig.session.position(), TickTime(0));
    // Several changes between two audio blocks (a fast drag).
    rig.session.locate(TickTime(16 * PPQ)).unwrap();
    rig.run(BLOCK);
    for bpm in [70.0, 80.0, 90.0] {
        set_bpm(&mut rig, bpm);
    }
    rig.run(BLOCK);
    assert_eq!(rig.session.position(), TickTime(16 * PPQ));
}

#[test]
fn a_faster_tempo_while_looping_keeps_the_playhead_in_the_loop() {
    let mut rig = Rig::new(f64::INFINITY);
    // Bars 1 and 2, playing from beat 6.
    rig.session
        .set_loop(Some((TickTime(0), TickTime(8 * PPQ))))
        .unwrap();
    rig.session.locate(TickTime(6 * PPQ)).unwrap();
    rig.session.play().unwrap();
    rig.run(BLOCK);
    set_bpm(&mut rig, 240.0);
    rig.run(2 * BEAT as usize);
    let at = rig.session.position();
    assert!(at < TickTime(8 * PPQ), "{at:?} left the loop");
}

/// An audio track playing a steady 0.5 through `kinds` (built-in device
/// ids), in that order. Returns the rig and the devices' ids.
fn effect_rig(kinds: &[&str]) -> (Rig, Vec<daw_model::DeviceId>) {
    let mut rig = Rig::new(60.0);
    dc_file(rig.dir(), "a.wav", 8 * BEAT as usize, 0.5);
    rig.add_clip("a.wav", 0, 8);
    let mut ids = Vec::new();
    for (i, kind) in kinds.iter().enumerate() {
        let device = daw_model::Device::new(
            *kind,
            daw_model::DeviceSource::Builtin {
                kind: (*kind).into(),
            },
        );
        ids.push(device.id);
        rig.doc
            .execute(daw_model::commands::AddDevice {
                track: rig.track,
                index: i,
                device,
            })
            .unwrap();
    }
    rig.sync();
    rig.session.play().unwrap();
    (rig, ids)
}

/// The level the track settles at: the last sample of a beat's run.
fn settled(rig: &mut Rig) -> f32 {
    *rig.run(BEAT as usize).last().unwrap()
}

#[test]
fn device_param_edits_play_without_a_rebuild_and_reset_to_default() {
    use daw_devices::devices::eq;
    use daw_model::commands::SetParam;
    let (mut rig, ids) = effect_rig(&["daw.eq"]);
    let eq = ids[0];
    let before = settled(&mut rig);
    assert!((before - 0.5).abs() < 1e-3, "{before}");
    let swaps = rig.session.controller().graphs_swapped();

    let set = |rig: &mut Rig, value: Option<f64>| {
        rig.doc
            .execute(SetParam {
                device: eq,
                param: eq::OUTPUT,
                value,
            })
            .unwrap();
        rig.sync();
    };
    set(&mut rig, Some(-6.0));
    // A separate gesture, so undo doesn't merge it with the reset.
    rig.doc.seal();
    let cut = settled(&mut rig);
    assert!((cut - 0.5 * 10f32.powf(-6.0 / 20.0)).abs() < 1e-3, "{cut}");

    // Back to the default (no value in the document): heard at once.
    set(&mut rig, None);
    let reset = settled(&mut rig);
    assert!((reset - before).abs() < 1e-4, "{reset}");

    // Undo brings the edit back the same way.
    rig.doc.undo().unwrap();
    rig.sync();
    let undone = settled(&mut rig);
    assert!((undone - cut).abs() < 1e-4, "{undone}");
    assert_eq!(
        rig.session.controller().graphs_swapped(),
        swaps,
        "parameter edits don't rebuild the graph"
    );
}

#[test]
fn compressor_threshold_changes_the_output() {
    use daw_devices::devices::compressor;
    let (mut rig, ids) = effect_rig(&["daw.compressor"]);
    // 0.5 is about -6 dBFS, above the default -18 dB threshold.
    let squeezed = settled(&mut rig);
    rig.doc
        .execute(daw_model::commands::SetParam {
            device: ids[0],
            param: compressor::THRESHOLD,
            value: Some(0.0),
        })
        .unwrap();
    rig.sync();
    rig.run(BEAT as usize); // Let the release finish.
    let open = settled(&mut rig);
    assert!(
        open > squeezed * 1.5,
        "a higher threshold compresses less: {squeezed} -> {open}"
    );
}

#[test]
fn bypass_and_reorder_keep_device_state() {
    use daw_devices::devices::{eq, utility};
    use daw_model::commands::{DeviceField, MoveDevice, SetDevice, SetParam};
    let (mut rig, ids) = effect_rig(&["daw.eq", "daw.utility"]);
    let (eq_id, util) = (ids[0], ids[1]);
    rig.doc
        .execute(SetParam {
            device: eq_id,
            param: eq::OUTPUT,
            value: Some(-6.0),
        })
        .unwrap();
    rig.doc
        .execute(SetParam {
            device: util,
            param: utility::GAIN,
            value: Some(6.0),
        })
        .unwrap();
    rig.sync();
    let both = settled(&mut rig);
    assert!((both - 0.5).abs() < 2e-3, "-6 then +6 dB: {both}");

    let set_enabled = |rig: &mut Rig, id, on| {
        rig.doc
            .execute(SetDevice {
                id,
                field: DeviceField::Enabled(on),
            })
            .unwrap();
        rig.sync();
    };
    set_enabled(&mut rig, eq_id, false);
    let bypassed = settled(&mut rig);
    assert!(
        (bypassed - 0.5 * 10f32.powf(6.0 / 20.0)).abs() < 2e-3,
        "only the utility: {bypassed}"
    );
    set_enabled(&mut rig, eq_id, true);
    // Moving keeps each device's settings: still -6 + 6 dB.
    rig.doc.execute(MoveDevice::new(eq_id, 1)).unwrap();
    rig.sync();
    let devices: Vec<_> = rig.doc.project().track(rig.track).unwrap().devices.clone();
    assert_eq!(devices[1].id, eq_id);
    let moved = settled(&mut rig);
    assert!((moved - 0.5).abs() < 2e-3, "{moved}");
}

#[test]
fn a_removed_device_lane_puts_the_parameter_back() {
    use daw_devices::devices::eq;
    use daw_model::commands::{AddLane, LaneField, RemoveLane, SetLane, SetParam};
    use daw_model::{AutomationLane, AutomationPoint, AutomationTarget};
    let (mut rig, ids) = effect_rig(&["daw.eq"]);
    let device = ids[0];
    let at = |db: f32| 0.5 * 10f32.powf(db / 20.0);
    let lane = |rig: &mut Rig| {
        let mut lane = AutomationLane::new(AutomationTarget::DeviceParam {
            device,
            param: eq::OUTPUT,
        });
        lane.points.push(AutomationPoint {
            tick: TickTime(0),
            value: -12.0,
            curve: 0.0,
            step: true,
        });
        let id = lane.id;
        rig.doc
            .execute(AddLane {
                track: rig.track,
                lane,
            })
            .unwrap();
        rig.doc.seal();
        rig.sync();
        id
    };

    // Left at its default: the lane's value is heard, then the default again.
    let id = lane(&mut rig);
    let automated = settled(&mut rig);
    assert!((automated - at(-12.0)).abs() < 1e-3, "{automated}");
    rig.doc.execute(RemoveLane::new(id)).unwrap();
    rig.sync();
    let back = settled(&mut rig);
    assert!((back - 0.5).abs() < 1e-3, "back to the default: {back}");

    // Undo brings the lane back, and switching it off works like removing it.
    rig.doc.undo().unwrap();
    rig.sync();
    let again = settled(&mut rig);
    assert!((again - at(-12.0)).abs() < 1e-3, "{again}");
    rig.doc
        .execute(SetLane {
            id,
            field: LaneField::Enabled(false),
        })
        .unwrap();
    rig.sync();
    let off = settled(&mut rig);
    assert!((off - 0.5).abs() < 1e-3, "switched off: {off}");
    rig.doc.execute(RemoveLane::new(id)).unwrap();
    rig.doc.seal();

    // Set by hand: the hand-set value comes back.
    rig.doc
        .execute(SetParam {
            device,
            param: eq::OUTPUT,
            value: Some(-6.0),
        })
        .unwrap();
    rig.doc.seal();
    let id = lane(&mut rig);
    let automated = settled(&mut rig);
    assert!((automated - at(-12.0)).abs() < 1e-3, "{automated}");
    rig.doc.execute(RemoveLane::new(id)).unwrap();
    rig.sync();
    let back = settled(&mut rig);
    assert!(
        (back - at(-6.0)).abs() < 1e-3,
        "back to the hand-set value: {back}"
    );
}

#[test]
fn stop_lets_tails_ring_and_silence_cuts_them() {
    let (mut rig, _) = effect_rig(&["daw.delay", "daw.reverb"]);
    rig.run(BEAT as usize);
    rig.session.stop().unwrap();
    // A block for the stop to reach the audio thread.
    rig.run(BLOCK);
    let tail = peak(&rig.run(BLOCK));
    assert!(tail > 1e-3, "stopping leaves the tail ringing: {tail}");

    rig.session.silence().unwrap();
    assert!(!rig.session.is_playing());
    let after = peak(&rig.run(4 * BLOCK));
    assert_eq!(after, 0.0, "silence cuts the tail");

    // Playing again still sounds: the devices were reset, not broken.
    rig.session.play().unwrap();
    let again = peak(&rig.run(BEAT as usize));
    assert!(again > 0.1, "{again}");
}

/// Sends the engine commands until its queue is full but for `room` places.
fn fill_queue(rig: &mut Rig, room: usize) {
    let capacity = config().engine.command_capacity;
    // Empty to start with.
    rig.run(BLOCK);
    for _ in 0..capacity - room {
        rig.session.locate(TickTime(0)).unwrap();
    }
}

/// A graph the engine could not take (its command queue was full) is sent again by a later
/// tick, and built on what is running: the players keep playing.
#[test]
fn a_refused_graph_is_sent_again() {
    let mut rig = Rig::new(60.0);
    dc_file(rig.dir(), "a.wav", 8 * BEAT as usize, 0.5);
    let clip = rig.add_clip("a.wav", 0, 8);
    rig.session.play().unwrap();
    rig.run(BLOCK);
    let swaps = rig.session.controller().graphs_swapped();

    fill_queue(&mut rig, 0);
    let other = Track::new(TrackKind::Audio, "Audio 2");
    rig.doc.execute(AddTrack::new(1, other)).unwrap();
    assert!(rig.session.sync(&rig.doc.snapshot()).is_err(), "refused");
    assert!(
        rig.session.has_clip(rig.track, clip),
        "still the old graph's"
    );

    // The audio thread catches up; a tick after the wait sends the graph.
    rig.run(BLOCK);
    std::thread::sleep(Duration::from_millis(50));
    let report = rig.session.tick();
    assert!(report.error.is_none(), "{:?}", report.error);
    let out = rig.run(4 * BLOCK);
    assert_eq!(rig.session.controller().graphs_swapped(), swaps + 1);
    assert!(
        out.iter().all(|&x| (x - 0.5).abs() < 1e-6),
        "the clip's player was reused and played through"
    );
    // And nothing more is owed.
    std::thread::sleep(Duration::from_millis(50));
    rig.session.tick();
    rig.run(BLOCK);
    assert_eq!(rig.session.controller().graphs_swapped(), swaps + 1);
}

/// A file that could not be read is looked for again by every sync, a file that changed is
/// read again when its track's clips are next sent, and a new document has every file
/// looked at afresh.
#[test]
fn a_file_that_appears_or_changes_is_read_again() {
    let mut rig = Rig::new(60.0);
    let clip = rig.add_clip("late.wav", 0, 4);
    let path = rig.dir().join("late.wav");
    assert_eq!(
        rig.session.warnings(),
        [Warning::CannotRead { path: path.clone() }]
    );
    rig.session.play().unwrap();
    assert_eq!(rig.run(BLOCK)[BLOCK - 1], 0.0);

    // The drive is mounted; nothing in the document changes.
    dc_file(rig.dir(), "late.wav", 4 * BEAT as usize, 0.5);
    rig.sync();
    assert!(rig.session.warnings().is_empty());
    assert!(rig.session.has_clip(rig.track, clip));
    assert_eq!(rig.run(2 * BLOCK)[2 * BLOCK - 1], 0.5);
    rig.sync();
    assert!(!rig.session.wants_sync());

    // Written over (another length each time, so it shows whatever the clock's grain):
    // the next edit of the track's clips reads it again.
    dc_file(rig.dir(), "late.wav", 5 * BEAT as usize, 0.25);
    rig.add_clip("late.wav", 6, 1);
    assert_eq!(rig.run(2 * BLOCK)[2 * BLOCK - 1], 0.25);
    // And so does opening the project again.
    dc_file(rig.dir(), "late.wav", 6 * BEAT as usize, 0.125);
    rig.session.reload_media();
    rig.sync();
    assert_eq!(rig.run(2 * BLOCK)[2 * BLOCK - 1], 0.125);
}

/// A file that is there but is no audio is not decoded again by every sync, nor are its
/// track's clips sent again: only once it has changed.
#[test]
fn a_file_that_is_no_audio_is_tried_again_once_it_changed() {
    let mut rig = Rig::new(60.0);
    let path = rig.dir().join("bad.wav");
    std::fs::write(&path, b"not audio").unwrap();
    rig.add_clip("bad.wav", 0, 4);
    assert_eq!(
        rig.session.warnings(),
        [Warning::CannotRead { path: path.clone() }]
    );
    rig.sync();
    assert!(rig.session.warnings().is_empty(), "not tried again");

    dc_file(rig.dir(), "bad.wav", 4 * BEAT as usize, 0.5);
    rig.sync();
    assert!(rig.session.warnings().is_empty());
    rig.session.play().unwrap();
    assert_eq!(rig.run(2 * BLOCK)[2 * BLOCK - 1], 0.5);
}

/// A streamed file that changed is opened again: the clip does not keep the readers of the
/// file as it was.
#[test]
fn a_streamed_file_that_changed_is_opened_again() {
    let mut rig = Rig::new(0.0);
    dc_file(rig.dir(), "long.wav", 4 * BEAT as usize, 0.5);
    rig.add_clip("long.wav", 0, 4);
    rig.session.play().unwrap();
    let out = rig.run_paced(BEAT as usize);
    assert_eq!(out[BEAT as usize - 1], 0.5);

    std::fs::remove_file(rig.dir().join("long.wav")).unwrap();
    dc_file(rig.dir(), "long.wav", 5 * BEAT as usize, 0.25);
    rig.session.reload_media();
    rig.sync();
    rig.session.locate(TickTime(0)).unwrap();
    let out = rig.run_paced(BEAT as usize);
    assert_eq!(out[BEAT as usize - 1], 0.25);
}

/// A loop the engine could not take (its queue was full) is owed: the session asks for a
/// sync, which sends it.
#[test]
fn a_refused_loop_is_set_by_the_next_sync() {
    let mut rig = Rig::new(60.0);
    dc_file(rig.dir(), "a.wav", 8 * BEAT as usize, 0.5);
    rig.add_clip("a.wav", 0, 1);
    fill_queue(&mut rig, 0);
    let range = Some((TickTime(0), TickTime(2 * PPQ)));
    assert!(rig.session.set_loop(range).is_err());
    assert!(rig.session.wants_sync());
    rig.run(BLOCK);
    rig.sync();
    assert!(!rig.session.wants_sync());
    rig.session.play().unwrap();
    // Around the loop: the clip's beat plays a second time.
    let out = rig.run(3 * BEAT as usize);
    assert_eq!(out[2 * BEAT as usize + 1_000], 0.5);
}

/// The engine takes the new tempo and then refuses the next command: what is kept in
/// samples (here a clip's position) still follows, on the next sync.
#[test]
fn a_tempo_change_cut_short_is_finished_by_the_next_sync() {
    let mut rig = Rig::new(60.0);
    dc_file(rig.dir(), "a.wav", BEAT as usize, 0.5);
    rig.add_clip("a.wav", 1, 1);
    rig.session
        .set_loop(Some((TickTime(0), TickTime(4 * PPQ))))
        .unwrap();

    // Room for the timeline, none for the loop that follows it.
    fill_queue(&mut rig, 1);
    let mut tempo = rig.doc.project().tempo.clone();
    tempo.tempos[0].bpm = 60.0;
    rig.doc.execute(SetTempo { tempo }).unwrap();
    assert!(rig.session.sync(&rig.doc.snapshot()).is_err());
    assert!(rig.session.wants_sync(), "the rest is owed");

    rig.run(BLOCK);
    rig.sync();
    assert!(!rig.session.wants_sync());
    rig.session.locate(TickTime(0)).unwrap();
    rig.session.play().unwrap();
    // At 60 bpm the second beat starts a second in, not half of one.
    let out = rig.run(3 * BEAT as usize);
    assert_eq!(
        out[BEAT as usize + 1_000],
        0.0,
        "not at the old tempo's place"
    );
    assert_eq!(out[2 * BEAT as usize + 1_000], 0.5);
}

/// Saving a project to a new place moves its root. Without samplers nothing in the graph
/// depends on it: the players get their clips from the new place and the graph stays.
#[test]
fn moving_the_root_keeps_the_graph() {
    let mut rig = Rig::new(60.0);
    dc_file(rig.dir(), "a.wav", 8 * BEAT as usize, 0.5);
    rig.add_clip("a.wav", 0, 8);
    rig.session.play().unwrap();
    rig.run(BLOCK);
    let swaps = rig.session.controller().graphs_swapped();

    let elsewhere = rig.dir().join("elsewhere");
    std::fs::create_dir_all(&elsewhere).unwrap();
    dc_file(&elsewhere, "a.wav", 8 * BEAT as usize, 0.25);
    rig.session.set_root(Some(elsewhere));
    assert!(rig.session.wants_sync());
    rig.sync();
    let out = rig.run(4 * BLOCK);
    assert_eq!(out[4 * BLOCK - 1], 0.25, "the file in the new place");
    assert_eq!(rig.session.controller().graphs_swapped(), swaps);
}

#[test]
fn a_held_lane_steps_at_every_point() {
    use daw_core::plugin::{Stepped, Steps};
    use daw_engine::Curve;
    use daw_model::{AutomationLane, AutomationPoint, AutomationTarget};
    let (session, _proc) = Session::new(config());
    let mut lane = AutomationLane::new(AutomationTarget::Pan);
    let mut bent = AutomationPoint::new(TickTime(0), 0.0);
    bent.curve = 1.0;
    lane.points = vec![
        bent,
        // Drawn before the parameter was known to be stepped.
        AutomationPoint::new(TickTime(PPQ), 1.4),
        AutomationPoint::new(TickTime(2 * PPQ), 3.0),
    ];
    // A stepped parameter's lane holds each value, curved or not, on its
    // nearest step.
    let stepped = Stepped::new(Steps(3), 0.0, 3.0);
    let held = session.playback_lane(&lane, |v| v, Some(stepped));
    assert_eq!(
        held.points().iter().map(|p| p.value).collect::<Vec<_>>(),
        [0.0, 1.0, 3.0]
    );
    assert!(held.points().iter().all(|p| p.curve == Curve::Step));
    // Otherwise it ramps, the bend in short straight pieces.
    let ramped = session.playback_lane(&lane, |v| v, None);
    assert!(ramped.points().len() > 3);
    assert_eq!(ramped.points()[0].curve, Curve::Linear);
}

#[test]
fn a_switch_lane_holds_between_points() {
    use daw_devices::devices::utility;
    use daw_model::commands::AddLane;
    use daw_model::{AutomationLane, AutomationPoint, AutomationTarget};
    let (mut rig, ids) = effect_rig(&["daw.utility"]);
    // Off at the start, on four beats later, joined by a straight segment.
    let mut lane = AutomationLane::new(AutomationTarget::DeviceParam {
        device: ids[0],
        param: utility::INVERT_L,
    });
    lane.points = vec![
        AutomationPoint::new(TickTime(0), 0.0),
        AutomationPoint::new(TickTime(4 * PPQ), 1.0),
    ];
    rig.doc
        .execute(AddLane {
            track: rig.track,
            lane,
        })
        .unwrap();
    rig.sync();
    // Three beats in, a ramp would be past half way and invert the left
    // channel; the switch is held off until the next point.
    let out = rig.run(3 * BEAT as usize);
    assert!(out.iter().all(|&s| s >= 0.0), "inverted before the point");
    let on = rig.run(2 * BEAT as usize);
    assert!((on.last().unwrap() + 0.5).abs() < 1e-3, "{:?}", on.last());
}
