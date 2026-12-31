//! Bundle save/load, backups, autosave, migrations and load speed.

use std::time::Instant;

use daw_core::plugin::PluginFormatKind;
use daw_core::time::{SampleTime, TickTime};
use daw_model::bundle::{self, BACKUPS_KEPT, Migration};
use daw_model::commands::*;
use daw_model::*;
use serde_json::Value;

mod common;

fn sample_project() -> Project {
    let mut p = Project::new("Song");
    let bus = Track::new(TrackKind::Bus, "Reverb");
    let mut audio = Track::new(TrackKind::Audio, "Vocals");
    audio.clips.push(
        Clip {
            gain_db: -1.5,
            fade_in: Fade::new(TickTime(240), FadeShape::EqualPower),
            fade_out: Fade::new(TickTime(480), FadeShape::SCurve),
            ..Clip::new(
                "Take 1",
                TickTime(960),
                TickTime(3840),
                "audio/take1.wav",
                SampleTime(4410),
            )
        }
        .into(),
    );
    let mut synth = Device::new(
        "Surge XT",
        DeviceSource::Plugin {
            format: PluginFormatKind::Clap,
            id: "org.surge-synth-team.surge-xt".into(),
        },
    );
    synth.params.insert(7, 0.1 + 0.2);
    synth.state = Some(vec![0, 1, 2, 255, 128].into());
    let mut inst = Track::new(TrackKind::Instrument, "Lead");
    let send = Send::new(bus.id);
    let mut lane = AutomationLane::new(AutomationTarget::DeviceParam {
        device: synth.id,
        param: 7,
    });
    lane.points.push(AutomationPoint {
        tick: TickTime(0),
        value: 1.0 / 3.0,
        curve: -0.25,
        step: false,
    });
    lane.points.push(AutomationPoint {
        tick: TickTime(1920),
        value: 0.9,
        curve: 0.0,
        step: true,
    });
    let mut send_lane = AutomationLane::new(AutomationTarget::SendLevel { send: send.id });
    send_lane.points.push(AutomationPoint {
        tick: TickTime(0),
        value: -6.0,
        curve: 0.0,
        step: false,
    });
    inst.devices.push(synth);
    inst.sends.push(send);
    inst.automation.extend([lane, send_lane]);
    for i in 0..16 {
        std::sync::Arc::make_mut(&mut inst.notes).push(Note::new(
            TickTime(i * 240),
            TickTime(200),
            60 + (i % 12) as u8,
            0.75,
        ));
    }
    std::sync::Arc::make_mut(&mut inst.notes)[3].muted = true;
    p.tempo.tempos.push(TempoPoint {
        tick: TickTime(7680),
        bpm: 132.5,
        ramp: true,
    });
    p.tempo.meters.push(MeterPoint {
        tick: TickTime(7680),
        numerator: 7,
        denominator: 8,
    });
    p.tracks = vec![audio.into(), inst.into(), bus.into()];
    p.validate().unwrap();
    p
}

#[test]
fn json_round_trip_is_lossless() {
    let p = sample_project();
    let json = bundle::to_json(&p).unwrap();
    assert_eq!(bundle::from_json(&json).unwrap(), p);
    assert!(json.contains("\"format\": \"kadence-project\""));
}

#[test]
fn save_and_open_bundle() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("My Song");
    let mut doc = Document::new(sample_project());
    doc.save_as(&path).unwrap();
    assert!(path.join("My Song.kadence").is_file());
    assert!(path.join("audio").is_dir());
    assert!(path.join("backups").is_dir());
    assert!(!doc.is_modified());

    let reopened = Document::open(&path).unwrap();
    assert_eq!(reopened.project(), doc.project());
    let by_file = Document::open(path.join("My Song.kadence")).unwrap();
    assert_eq!(by_file.project(), doc.project());
}

#[test]
fn opens_the_path_given_to_save_as() {
    // Saving as "My Song.kadence" makes the bundle directory "My Song"
    // (#133); that same path opens it again.
    let dir = tempfile::tempdir().unwrap();
    let mut doc = Document::new(sample_project());
    doc.save_as(dir.path().join("My Song")).unwrap();
    let reopened = Document::open(dir.path().join("My Song.kadence")).unwrap();
    assert_eq!(reopened.project(), doc.project());
    let any_case = Document::open(dir.path().join("My Song.KADENCE")).unwrap();
    assert_eq!(any_case.project(), doc.project());
    // Both paths name the same bundle, which the app relies on to tell
    // whether a project is already open.
    assert_eq!(
        Bundle::open(dir.path().join("My Song.kadence"))
            .unwrap()
            .root(),
        Bundle::open(dir.path().join("My Song")).unwrap().root()
    );
    // A missing project is still an error, naming the path asked for, also
    // when a folder without a project sits beside it.
    assert!(Document::open(dir.path().join("Other.kadence")).is_err());
    std::fs::create_dir(dir.path().join("Empty")).unwrap();
    let asked = dir.path().join("Empty.kadence");
    match Bundle::open(&asked) {
        Err(FormatError::Io { path, source }) => {
            assert_eq!(path, asked);
            assert_eq!(source.kind(), std::io::ErrorKind::NotFound);
        }
        other => panic!("expected NotFound, got {other:?}"),
    }
    // "..kadence" names no bundle beside it, not the parent folder.
    assert!(Bundle::open(dir.path().join("My Song").join("..kadence")).is_err());
}

#[test]
fn saves_keep_rotating_backups() {
    let dir = tempfile::tempdir().unwrap();
    let mut doc = Document::new(sample_project());
    doc.save_as(dir.path().join("B")).unwrap();
    let id = doc.project().tracks[0].id;
    for i in 0..BACKUPS_KEPT + 3 {
        doc.execute(SetTrack::new(id, TrackField::Name(format!("v{i}"))))
            .unwrap();
        doc.save().unwrap();
    }
    let backups = doc.bundle().unwrap().backups().unwrap();
    assert_eq!(backups.len(), BACKUPS_KEPT);
    // The newest backup is the save before last.
    let last =
        bundle::from_json(&std::fs::read_to_string(backups.last().unwrap()).unwrap()).unwrap();
    assert_eq!(last.tracks[0].name, format!("v{}", BACKUPS_KEPT + 1));
}

#[test]
fn saving_what_is_saved_keeps_the_backups() {
    let dir = tempfile::tempdir().unwrap();
    let mut doc = Document::new(sample_project());
    doc.save_as(dir.path().join("B")).unwrap();
    let id = doc.project().tracks[0].id;
    doc.execute(SetTrack::new(id, TrackField::Name("v1".into())))
        .unwrap();
    doc.save().unwrap();
    let bundle = doc.bundle().unwrap().clone();
    let before = bundle.backups().unwrap();
    assert_eq!(before.len(), 1);
    let saved = std::fs::metadata(bundle.project_file())
        .unwrap()
        .modified()
        .unwrap();

    // A habit of pressing Save must not push the one earlier version out.
    for _ in 0..BACKUPS_KEPT + 3 {
        doc.save().unwrap();
    }
    assert_eq!(bundle.backups().unwrap(), before);
    assert_eq!(
        std::fs::metadata(bundle.project_file())
            .unwrap()
            .modified()
            .unwrap(),
        saved,
        "nothing to write"
    );

    // It still clears an autosave, as any save does.
    bundle.write_autosave(doc.project()).unwrap();
    doc.save().unwrap();
    assert!(!bundle.has_autosave());

    // An edit undone to the same content is the same file again.
    doc.execute(SetTrack::new(id, TrackField::Name("v2".into())))
        .unwrap();
    doc.execute(SetTrack::new(id, TrackField::Name("v1".into())))
        .unwrap();
    doc.save().unwrap();
    assert!(!doc.is_modified());
    assert_eq!(bundle.backups().unwrap(), before);
}

/// Whether this user can write into a folder made read-only, as root can.
#[cfg(unix)]
fn ignores_permissions(dir: &std::path::Path) -> bool {
    let probe = dir.join("probe");
    let wrote = std::fs::write(&probe, b"").is_ok();
    let _ = std::fs::remove_file(probe);
    wrote
}

#[cfg(unix)]
fn set_mode(path: &std::path::Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
}

#[cfg(unix)]
#[test]
fn a_failed_save_leaves_no_backup() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("B");
    let mut doc = Document::new(sample_project());
    doc.save_as(&root).unwrap();
    let id = doc.project().tracks[0].id;
    doc.execute(SetTrack::new(id, TrackField::Name("v1".into())))
        .unwrap();
    // The project file cannot be replaced, but backups/ can be written.
    set_mode(&root, 0o555);
    if ignores_permissions(&root) {
        set_mode(&root, 0o755);
        eprintln!("skipped: this user writes into read-only folders");
        return;
    }
    for _ in 0..3 {
        assert!(doc.save().is_err());
    }
    set_mode(&root, 0o755);
    assert!(doc.is_modified());
    assert_eq!(
        doc.bundle().unwrap().backups().unwrap(),
        Vec::<std::path::PathBuf>::new()
    );
}

#[cfg(unix)]
#[test]
fn a_read_only_bundle_opens_at_its_saved_version() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("B");
    let mut doc = Document::new(sample_project());
    doc.save_as(&root).unwrap();
    let saved = doc.project().clone();
    let id = saved.tracks[0].id;
    doc.execute(SetTrack::new(id, TrackField::Mute(true)))
        .unwrap();
    assert!(doc.autosave().unwrap());
    set_mode(&root, 0o555);
    if ignores_permissions(&root) {
        set_mode(&root, 0o755);
        eprintln!("skipped: this user writes into read-only folders");
        return;
    }
    let opened = Document::open_discarding_autosave(&root);
    set_mode(&root, 0o755);
    assert_eq!(opened.unwrap().project(), &saved);
    // The autosave could not be removed, so it is offered again.
    assert!(matches!(
        Document::open(&root),
        Err(FormatError::AutosavePending(_))
    ));
}

#[test]
fn saving_never_brings_back_a_bundle_that_moved() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("Song");
    let moved = dir.path().join("Song final");
    let mut doc = Document::new(sample_project());
    doc.save_as(&root).unwrap();
    std::fs::write(root.join("audio/take1.wav"), b"take").unwrap();
    let id = doc.project().tracks[0].id;
    doc.execute(SetTrack::new(id, TrackField::Mute(true)))
        .unwrap();
    std::fs::rename(&root, &moved).unwrap();

    let not_found = |r: Result<(), FormatError>| match r {
        Err(FormatError::Io { path, source }) => {
            assert_eq!(path, root);
            assert_eq!(source.kind(), std::io::ErrorKind::NotFound);
        }
        other => panic!("{other:?}"),
    };
    not_found(doc.save());
    not_found(doc.autosave().map(drop));
    let bundle = doc.bundle().unwrap().clone();
    not_found(bundle.import_audio(moved.join("Song.kadence")).map(drop));
    // Where a take would be recorded.
    not_found(bundle.audio_dir_for_writing().map(drop));
    assert!(!root.exists(), "a second, empty bundle at the old place");

    // Saving as a new bundle would leave the audio the clips play behind.
    let copy = dir.path().join("Song 2");
    not_found(doc.save_as(&copy));
    assert!(!copy.join("Song 2.kadence").exists());
    assert!(doc.is_modified());
    assert_eq!(doc.bundle().unwrap().root(), root);

    // Moved back, everything works again.
    std::fs::rename(&moved, &root).unwrap();
    doc.save_as(&copy).unwrap();
    assert_eq!(
        std::fs::read(copy.join("audio/take1.wav")).unwrap(),
        b"take"
    );

    // A project that plays nothing from its bundle has nothing to lose.
    let lone = dir.path().join("Lone");
    let mut doc = Document::new(Project::new("Lone"));
    doc.save_as(&lone).unwrap();
    std::fs::remove_dir_all(&lone).unwrap();
    doc.save_as(dir.path().join("Lone 2")).unwrap();
    assert!(!doc.is_modified());
}

#[test]
fn save_as_a_project_file_means_its_bundle() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("Song");
    let mut doc = Document::new(sample_project());
    // A name that is not there yet stands for the folder around it.
    doc.save_as(dir.path().join("Song.KADENCE")).unwrap();
    assert_eq!(doc.bundle().unwrap().root(), root);
    let own = root.join("Song.kadence");
    assert!(own.is_file());

    // The document's own file: a plain save, where the user chose.
    let id = doc.project().tracks[0].id;
    doc.execute(SetTrack::new(id, TrackField::Name("Edited".into())))
        .unwrap();
    doc.save_as(&own).unwrap();
    assert!(!doc.is_modified());
    assert_eq!(doc.bundle().unwrap().root(), root);
    assert!(!root.join("Song").exists(), "a bundle inside the bundle");
    assert_eq!(
        Document::open(&own).unwrap().project().tracks[0].name,
        "Edited"
    );

    // Another project's file is not replaced and nothing is put beside it.
    let mut other = Document::new(Project::new("Other"));
    match other.save_as(&own) {
        Err(FormatError::Io { path, source }) => {
            assert_eq!(path, own);
            assert_eq!(source.kind(), std::io::ErrorKind::AlreadyExists);
        }
        r => panic!("{r:?}"),
    }
    assert!(other.bundle().is_none());
    assert!(!root.join("Song").exists());
    assert_eq!(
        Document::open(&own).unwrap().project().tracks[0].name,
        "Edited"
    );

    // The document's own bundle by any other way of choosing it: its folder,
    // its autosave, its name typed beside the folder.
    for (i, chosen) in [
        root.clone(),
        root.join("Song.kadence.autosave"),
        dir.path().join("Song.kadence"),
    ]
    .into_iter()
    .enumerate()
    {
        doc.execute(SetTrack::new(id, TrackField::Name(format!("v{i}"))))
            .unwrap();
        doc.autosave().unwrap();
        doc.save_as(&chosen).unwrap();
        assert!(!doc.is_modified(), "{chosen:?}");
        assert_eq!(doc.bundle().unwrap().root(), root);
        assert!(!root.join("Song").exists(), "{chosen:?}");
        let saved = bundle::read_project(&own).unwrap();
        assert_eq!(saved.tracks[0].name, format!("v{i}"));
    }

    // Its project file is gone and only the autosave is left to recover:
    // choosing the file's name still means this bundle.
    doc.execute(SetTrack::new(id, TrackField::Name("Recovered".into())))
        .unwrap();
    doc.autosave().unwrap();
    std::fs::remove_file(&own).unwrap();
    let mut recovered = Document::recover(&root).unwrap();
    recovered.save_as(&own).unwrap();
    assert!(!root.join("Song").exists(), "a bundle inside the bundle");
    assert_eq!(
        bundle::read_project(&own).unwrap().tracks[0].name,
        "Recovered"
    );

    // A folder called Name.kadence is a bundle folder as it stands.
    let folder = dir.path().join("Live.kadence");
    std::fs::create_dir(&folder).unwrap();
    other.save_as(&folder).unwrap();
    assert!(folder.join("Live.kadence").is_file());
}

#[test]
fn a_failed_import_leaves_nothing_in_the_audio_folder() {
    let dir = tempfile::tempdir().unwrap();
    let bundle = Bundle::create(dir.path().join("B")).unwrap();
    // A folder opens but cannot be read as a file.
    let src = dir.path().join("take.wav");
    std::fs::create_dir(&src).unwrap();
    assert!(bundle.import_audio(&src).is_err());
    assert_eq!(std::fs::read_dir(bundle.audio_dir()).unwrap().count(), 0);
}

#[test]
fn autosave_and_recover() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("A");
    let mut doc = Document::new(sample_project());
    assert!(!doc.autosave().unwrap(), "no bundle yet");
    doc.save_as(&path).unwrap();
    assert!(!doc.autosave().unwrap(), "nothing changed");

    let id = doc.project().tracks[0].id;
    doc.execute(SetTrack::new(id, TrackField::Mute(true)))
        .unwrap();
    assert!(doc.autosave().unwrap());
    assert!(!doc.autosave().unwrap(), "already autosaved this revision");
    let bundle = doc.bundle().unwrap().clone();
    assert!(bundle.has_autosave());

    let recovered = Document::recover(&path).unwrap();
    assert!(recovered.is_modified());
    assert_eq!(recovered.project(), doc.project());
    assert!(matches!(
        Document::open(&path),
        Err(FormatError::AutosavePending(_))
    ));

    doc.save().unwrap();
    assert!(!bundle.autosave_file().exists(), "save clears the autosave");
}

#[test]
fn modified_flag_follows_undo_past_save() {
    let mut doc = Document::new(sample_project());
    let id = doc.project().tracks[0].id;
    doc.execute(SetTrack::new(id, TrackField::VolumeDb(-3.0)))
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    doc.save_as(dir.path().join("M")).unwrap();
    // A fader drag after saving must not merge into the saved step.
    doc.execute(SetTrack::new(id, TrackField::VolumeDb(-4.0)))
        .unwrap();
    assert!(doc.is_modified());
    doc.undo().unwrap();
    assert!(!doc.is_modified());
    doc.undo().unwrap();
    assert!(doc.is_modified());
}

#[test]
fn import_audio_avoids_name_clashes() {
    let dir = tempfile::tempdir().unwrap();
    let b = Bundle::create(dir.path().join("I")).unwrap();
    let src = dir.path().join("kick.wav");
    std::fs::write(&src, b"RIFF").unwrap();
    assert_eq!(
        b.import_audio(&src).unwrap(),
        std::path::Path::new("audio/kick.wav")
    );
    assert_eq!(
        b.import_audio(&src).unwrap(),
        std::path::Path::new("audio/kick-1.wav")
    );
    assert!(b.resolve("audio/kick-1.wav".as_ref()).is_file());
}

#[test]
fn rejects_newer_and_foreign_files() {
    let json = bundle::to_json(&Project::default()).unwrap();
    let mut v: Value = serde_json::from_str(&json).unwrap();
    v["version"] = (SCHEMA_VERSION + 1).into();
    assert!(matches!(
        bundle::from_json(&v.to_string()),
        Err(FormatError::TooNew { .. })
    ));
    v["version"] = SCHEMA_VERSION.into();
    v["format"] = "something-else".into();
    assert!(matches!(
        bundle::from_json(&v.to_string()),
        Err(FormatError::WrongFormat(_))
    ));
}

#[test]
fn rejects_inconsistent_files() {
    let mut p = sample_project();
    let bus = p.tracks[2].id;
    // The bus routes into a track that sends to it: a loop.
    std::sync::Arc::make_mut(&mut p.tracks[2])
        .sends
        .push(Send::new(bus));
    let json = bundle::to_json(&p).unwrap();
    assert!(matches!(
        bundle::from_json(&json),
        Err(FormatError::Model(_))
    ));
}

#[test]
fn migrations_run_in_order() {
    // Pretend the current schema is 3 and the file is version 1, where the
    // project name was called "title" and sample rate was missing.
    fn v1_to_v2(mut v: Value) -> Result<Value, FormatError> {
        let title = v.as_object_mut().unwrap().remove("title").unwrap();
        v["name"] = title;
        Ok(v)
    }
    fn v2_to_v3(mut v: Value) -> Result<Value, FormatError> {
        v["sample_rate"] = 44_100.into();
        Ok(v)
    }
    const TABLE: &[Migration] = &[v1_to_v2, v2_to_v3];

    let mut v: Value =
        serde_json::from_str(&bundle::to_json(&Project::new("Old")).unwrap()).unwrap();
    let project = v["project"].as_object_mut().unwrap();
    let name = project.remove("name").unwrap();
    project.remove("sample_rate");
    project.insert("title".into(), name);
    v["version"] = 1.into();

    let p = bundle::from_json_with(&v.to_string(), 3, TABLE).unwrap();
    assert_eq!(p.name, "Old");
    assert_eq!(p.sample_rate, 44_100);
    assert!(matches!(
        bundle::from_json_with(&v.to_string(), 3, &TABLE[..1]),
        Err(FormatError::NoMigration(2))
    ));
}

/// `project` as an older build wrote it in version 1, with the given names.
fn v1_file(project: &Project, name: &str, master: &str) -> String {
    let mut v: Value = serde_json::from_str(&bundle::to_json(project).unwrap()).unwrap();
    common::as_version_4(&mut v);
    v["version"] = 1.into();
    v["project"]["name"] = name.into();
    v["project"]["master"]["name"] = master.into();
    v.to_string()
}

#[test]
fn version_1_default_names_become_empty() {
    // New projects leave both names empty for the UI to translate.
    let p = Project::default();
    assert_eq!(p.name, "");
    assert_eq!(p.master.name, "");

    let song = sample_project();
    let p = bundle::from_json(&v1_file(&song, "Untitled", "Master")).unwrap();
    assert_eq!(p.name, "");
    assert_eq!(p.master.name, "");
    // Everything else survives the migration.
    assert_eq!(p.tracks, song.tracks);
    assert_eq!(p.master.id, song.master.id);

    // Names the user chose are kept, even ones close to the defaults.
    let p = bundle::from_json(&v1_file(&song, "Untitled 2", "master")).unwrap();
    assert_eq!(p.name, "Untitled 2");
    assert_eq!(p.master.name, "master");
    // Only the master's default name was English; a track called "Master" is
    // the user's.
    let mut v: Value = serde_json::from_str(&v1_file(&song, "Song", "Main")).unwrap();
    v["project"]["tracks"][0]["name"] = "Master".into();
    let p = bundle::from_json(&v.to_string()).unwrap();
    assert_eq!(p.name, "Song");
    assert_eq!(p.master.name, "Main");
    assert_eq!(p.tracks[0].name, "Master");
}

#[test]
fn snapshots_share_untouched_tracks() {
    let mut doc = Document::new(sample_project());
    let a = doc.snapshot();
    assert_eq!(doc.snapshot().revision(), a.revision());
    let id = doc.project().tracks[0].id;
    doc.execute(SetTrack::new(id, TrackField::Solo(true)))
        .unwrap();
    let b = doc.snapshot();
    assert!(b.revision() > a.revision());
    assert!(!a.tracks[0].solo, "old snapshot is unchanged");
    assert!(b.tracks[0].solo);
    assert!(std::sync::Arc::ptr_eq(&a.tracks[1], &b.tracks[1]));
    assert!(!std::sync::Arc::ptr_eq(&a.tracks[0], &b.tracks[0]));
}

/// The plan's target: a 1,000-track project loads in under a second.
#[test]
fn thousand_track_project_loads_fast() {
    let mut p = Project::new("Big");
    for i in 0..1000 {
        let mut t = Track::new(
            if i % 2 == 0 {
                TrackKind::Audio
            } else {
                TrackKind::Instrument
            },
            format!("Track {i}"),
        );
        for c in 0..4 {
            let start = TickTime(c * 3840);
            if t.kind == TrackKind::Audio {
                let source = format!("audio/{i}-{c}.wav");
                t.clips
                    .push(Clip::new("c", start, TickTime(3840), source, SampleTime(0)).into());
            } else {
                for n in 0..32 {
                    std::sync::Arc::make_mut(&mut t.notes).push(Note::new(
                        TickTime(start.0 + n * 120),
                        TickTime(100),
                        36 + (n % 48) as u8,
                        0.8,
                    ));
                }
            }
        }
        std::sync::Arc::make_mut(&mut t.notes).sort_by_key(|n| (n.start, n.key, n.id));
        let mut d = Device::new(
            "Gain",
            DeviceSource::Builtin {
                kind: "gain".into(),
            },
        );
        d.params.insert(0, -3.0);
        d.state = Some(vec![7u8; 256].into());
        let mut lane = AutomationLane::new(AutomationTarget::Volume);
        lane.points = (0..16)
            .map(|k| AutomationPoint {
                tick: TickTime(k * 960),
                value: -(k as f64),
                curve: 0.0,
                step: false,
            })
            .collect();
        t.devices.push(d);
        t.automation.push(lane);
        p.tracks.push(t.into());
    }
    let dir = tempfile::tempdir().unwrap();
    let b = Bundle::create(dir.path().join("Big")).unwrap();
    b.save(&p, Link::Replace).unwrap();

    let started = Instant::now();
    let loaded = b.load().unwrap();
    let took = started.elapsed();
    assert_eq!(loaded, p);
    let size = std::fs::metadata(b.project_file()).unwrap().len();
    eprintln!("1,000 tracks: {size} bytes, loaded in {took:?}");
    assert!(took.as_secs_f64() < 1.0, "load took {took:?}");
}

#[test]
fn older_tracks_get_default_arm_and_midi_input() {
    let mut song = sample_project();
    let mut v: Value = serde_json::from_str(&bundle::to_json(&song).unwrap()).unwrap();
    common::as_version_4(&mut v);
    v["version"] = 2.into();
    for t in v["project"]["tracks"].as_array_mut().unwrap() {
        let t = t.as_object_mut().unwrap();
        t.remove("armed");
        t.remove("midi_input");
    }
    let p = bundle::from_json(&v.to_string()).unwrap();
    assert_eq!(p.tracks, song.tracks);
    assert!(
        p.tracks
            .iter()
            .all(|t| !t.armed && t.midi_input == MidiInput::default())
    );

    // Both round-trip.
    let t = std::sync::Arc::make_mut(&mut song.tracks[0]);
    t.armed = true;
    t.midi_input = MidiInput {
        device: Some("Midi-Bridge:Keys (capture)".into()),
        channel: Some(9),
    };
    let p = bundle::from_json(&bundle::to_json(&song).unwrap()).unwrap();
    assert_eq!(p.tracks, song.tracks);

    // A channel out of range is refused on load.
    let mut v: Value = serde_json::from_str(&bundle::to_json(&song).unwrap()).unwrap();
    v["project"]["tracks"][0]["midi_input"]["channel"] = 16.into();
    assert!(bundle::from_json(&v.to_string()).is_err());
}

#[test]
fn arming_and_midi_input_are_undoable_track_edits() {
    let mut doc = Document::new(sample_project());
    let id = doc.project().tracks[0].id;
    doc.execute(SetTrack::new(id, TrackField::Armed(true)))
        .unwrap();
    assert_eq!(doc.history().undo_label().as_deref(), Some("Arm Track"));
    let input = MidiInput {
        device: None,
        channel: Some(0),
    };
    doc.execute(SetTrack::new(id, TrackField::MidiInput(input.clone())))
        .unwrap();
    assert_eq!(
        doc.history().undo_label().as_deref(),
        Some("Change MIDI Input")
    );
    let track = doc.project().track(id).unwrap();
    assert!(track.armed);
    assert_eq!(track.midi_input, input);
    assert!(
        doc.execute(SetTrack::new(
            id,
            TrackField::MidiInput(MidiInput {
                device: None,
                channel: Some(16),
            })
        ))
        .is_err()
    );
    doc.undo().unwrap();
    doc.undo().unwrap();
    let track = doc.project().track(id).unwrap();
    assert!(!track.armed);
    assert_eq!(track.midi_input, MidiInput::default());
}

/// Every key a project file can hold, as `path.key` lines: `[]` for the
/// items of a list, `<kind>` for the variant a `type` key names, `{}` for
/// the entries of a map.
fn key_paths(value: &Value, path: &str, out: &mut std::collections::BTreeSet<String>) {
    match value {
        Value::Object(map) => {
            let path = match map.get("type").and_then(Value::as_str) {
                Some(kind) => format!("{path}<{kind}>"),
                None => path.to_owned(),
            };
            // Keyed by what the user made (parameter numbers), not by the schema.
            let free_keys = path.ends_with(".params");
            for (key, v) in map {
                let key = if free_keys { "{}" } else { key };
                let child = format!("{path}.{key}");
                out.insert(child.clone());
                key_paths(v, &child, out);
            }
        }
        Value::Array(items) => {
            for v in items {
                key_paths(v, &format!("{path}[]"), out);
            }
        }
        _ => {}
    }
}

/// Guards the rule in docs/project-format.md that every added field bumps
/// `SCHEMA_VERSION`: an older build drops a field it does not know when it
/// saves, so it has to refuse the file instead.
#[test]
fn the_keys_of_a_project_file_are_those_of_its_schema_version() {
    let p = project_with_every_key();
    let json: Value = serde_json::from_str(&bundle::to_json(&p).unwrap()).unwrap();
    let found = keys_of(&json);
    let file = keys_file(bundle::SCHEMA_VERSION);
    let expected = std::fs::read_to_string(&file).unwrap_or_default();
    assert!(
        found == expected,
        "the keys a project file holds differ from {file}.\n\
         A field was added, removed or renamed. Do not edit that list: raise \
         SCHEMA_VERSION, append a migration, add a row to the History table in \
         docs/project-format.md, and save the list below as the new version's \
         file.\n\n{found}"
    );
}

/// The project the keys tests look at: the sample with what it leaves
/// empty filled in, so every key shows. The list can only hold what this
/// project holds: a new variant that carries data (an automation target, a
/// device source) has to be added here to be guarded.
fn project_with_every_key() -> Project {
    let mut p = sample_project();
    let mut tracks = p.tracks.clone();
    let bus = tracks[2].id;
    let inst = std::sync::Arc::make_mut(&mut tracks[1]);
    inst.color = Some(Color(1, 2, 3));
    inst.audio_input.channels = InputChannels::Stereo(2);
    inst.output = TrackOutput::Bus(bus);
    inst.midi_input = MidiInput {
        device: Some("Keys".into()),
        channel: Some(0),
    };
    inst.devices.push(Device::new(
        "Gain",
        DeviceSource::Builtin {
            kind: "gain".into(),
        },
    ));
    inst.automation
        .push(AutomationLane::new(AutomationTarget::Volume));
    inst.automation
        .push(AutomationLane::new(AutomationTarget::Pan));
    std::sync::Arc::make_mut(&mut inst.notes)[0].lyric = Lyric::new("Glo", "glɔ");
    let inst = inst.id;
    p.tracks = tracks;
    // A linked region with a nested one, and an instance that leaves
    // things out.
    let mut note = Note::new(TickTime(0), TickTime(120), 60, 0.5);
    note.muted = true;
    note.lyric = Lyric::new("ri", "ri");
    let mut fill = Region::new("Fill", Color(4, 5, 6), TickTime(480), [inst]);
    fill.parts[0] = RegionPart::new(inst, vec![note.clone()]);
    let nested = NestedInstance::new(fill.id, TickTime(480));
    let mut verse = Region::new("Verse", Color(7, 8, 9), TickTime(1920), [inst]);
    verse.nested.push(nested);
    let mut instance = Instance::new(verse.id, TickTime(1 << 20));
    instance.muted = true;
    instance.exceptions.push(Exception {
        id: ExceptionId::new(),
        start: TickTime(0),
        length: TickTime(480),
        low_key: 0,
        high_key: 127,
        tracks: vec![inst],
    });
    instance.removed.push(RemovedNote {
        path: vec![nested.id],
        note: note.id,
    });
    p.regions = vec![fill.into(), verse.into()];
    p.instances = vec![instance];
    assert_eq!(p.validate(), Ok(()));
    p
}

fn keys_of(file: &Value) -> String {
    let mut keys = std::collections::BTreeSet::new();
    key_paths(file, "file", &mut keys);
    keys.iter().map(|k| format!("{k}\n")).collect()
}

fn keys_file(version: u64) -> String {
    format!(
        "{}/tests/schema/v{version}.keys",
        env!("CARGO_MANIFEST_DIR")
    )
}

/// The tests of older versions start from [`common::as_version_4`]; this
/// holds it to the keys version 4 really wrote.
#[test]
fn the_version_4_form_the_tests_use_has_the_keys_of_version_4() {
    let p = project_with_every_key();
    let mut file: Value = serde_json::from_str(&bundle::to_json(&p).unwrap()).unwrap();
    common::as_version_4(&mut file);
    let expected = std::fs::read_to_string(keys_file(4)).unwrap();
    assert_eq!(keys_of(&file), expected);
}

/// A version 4 instrument track with MIDI clips, as `(start, length,
/// muted, notes)` with notes as `(start, length, key)` from the clip's
/// start.
type OldClip = (i64, i64, bool, &'static [(i64, i64, u8)]);

fn version_4_file(clips: &[OldClip]) -> String {
    let mut p = Project::new("Old");
    p.tracks
        .push(Track::new(TrackKind::Instrument, "Keys").into());
    let mut file: Value = serde_json::from_str(&bundle::to_json(&p).unwrap()).unwrap();
    common::as_version_4(&mut file);
    file["version"] = 4.into();
    let clips: Vec<Value> = clips
        .iter()
        .map(|&(start, length, muted, notes)| {
            let notes: Vec<Value> = notes
                .iter()
                .map(|&(start, length, key)| {
                    serde_json::json!({
                        "id": NoteUid::new(), "start": start, "length": length,
                        "channel": 0, "key": key, "velocity": 0.5,
                    })
                })
                .collect();
            serde_json::json!({
                "id": ClipId::new(), "name": "Verse", "start": start,
                "length": length, "muted": muted,
                "content": { "type": "midi", "notes": notes },
            })
        })
        .collect();
    file["project"]["tracks"][0]["clips"] = clips.into();
    file.to_string()
}

/// `(start, length, key, muted)` of the notes on the first track.
fn lane(p: &Project) -> Vec<(i64, i64, u8, bool)> {
    let notes = p.tracks[0].notes.iter();
    notes
        .map(|n| (n.start.0, n.length.0, n.key, n.muted))
        .collect()
}

#[test]
fn version_4_midi_clips_become_the_notes_that_were_heard() {
    let file = version_4_file(&[
        // Starts at the clip's end and after it: never heard, so dropped.
        // The note over the end is cut where the clip cut it.
        (
            1000,
            500,
            false,
            &[(0, 100, 60), (450, 200, 62), (500, 10, 64), (900, 10, 65)],
        ),
        // Over the first clip: both were heard, so both stay.
        (1200, 400, false, &[(0, 100, 60), (-10, 50, 59)]),
        // A muted clip's notes are kept, muted.
        (0, 2000, true, &[(1000, 100, 61)]),
    ]);
    let p = bundle::from_json(&file).unwrap();
    assert_eq!(
        lane(&p),
        [
            (1000, 100, 60, false),
            (1000, 100, 61, true),
            (1200, 100, 60, false),
            (1450, 50, 62, false),
        ]
    );
    assert!(p.tracks[0].clips.is_empty());
    let heard = p.heard_notes(p.tracks[0].id);
    let heard: Vec<i64> = heard.iter().map(|h| h.note.start.0).collect();
    assert_eq!(heard, [1000, 1200, 1450]);
    // What it becomes is a project of today.
    assert_eq!(bundle::from_json(&bundle::to_json(&p).unwrap()).unwrap(), p);
}

#[test]
fn a_version_4_file_is_kept_once_beside_the_backups() {
    let dir = tempfile::tempdir().unwrap();
    let mut doc = Document::new(Project::new("Old"));
    doc.save_as(dir.path().join("Old")).unwrap();
    let bundle = doc.bundle().unwrap().clone();
    let kept = bundle.unmigrated_file();
    assert!(!kept.exists(), "a file of today needs no such copy");

    let old = version_4_file(&[(0, 500, false, &[(0, 100, 60)])]);
    std::fs::write(bundle.project_file(), &old).unwrap();
    let mut doc = Document::open(bundle.project_file()).unwrap();
    assert!(!kept.exists(), "opening writes nothing");
    let id = doc.project().tracks[0].id;
    for i in 0..BACKUPS_KEPT + 3 {
        doc.execute(SetTrack::new(id, TrackField::Name(format!("v{i}"))))
            .unwrap();
        doc.save().unwrap();
        // Never rotated out, and never replaced by a later save.
        assert_eq!(std::fs::read_to_string(&kept).unwrap(), old);
    }
    assert!(
        Bundle::open(&kept).is_err(),
        "it is a backup, not a project"
    );
}

/// A bundle with a version 4 project file and a newer version 4
/// autosave, as Kadence 0.1 left them: the bundle and the two files' text.
fn version_4_bundle_with_autosave(dir: &std::path::Path) -> (Bundle, String, String) {
    let mut doc = Document::new(Project::new("Old"));
    doc.save_as(dir.join("Old")).unwrap();
    let bundle = doc.bundle().unwrap().clone();
    let saved = version_4_file(&[(0, 500, false, &[(0, 100, 60)])]);
    let newer = version_4_file(&[(0, 900, false, &[(0, 100, 60), (600, 100, 64)])]);
    std::fs::write(bundle.project_file(), &saved).unwrap();
    std::fs::write(bundle.autosave_file(), &newer).unwrap();
    (bundle, saved, newer)
}

/// Renames the first track, so that there is something to save.
fn rename(doc: &mut Document, name: &str) {
    let id = doc.project().tracks[0].id;
    doc.execute(SetTrack::new(id, TrackField::Name(name.into())))
        .unwrap();
}

/// The work Kadence 0.1 autosaved is in no other file: whatever first
/// replaces the autosave once it is recovered keeps it as it was, beside
/// the older project file.
#[test]
fn a_recovered_version_4_autosave_is_kept_too() {
    let read = |file: std::path::PathBuf| std::fs::read_to_string(file).unwrap();

    // The autosave timer comes first, as it does in the app.
    let dir = tempfile::tempdir().unwrap();
    let (bundle, saved, newer) = version_4_bundle_with_autosave(dir.path());
    let kept = bundle.recovered_unmigrated_file();
    let mut doc = Document::recover(bundle.project_file()).unwrap();
    assert!(!kept.exists(), "recovering writes nothing");
    assert!(doc.autosave().unwrap());
    assert_eq!(read(kept.clone()), newer);
    assert_ne!(read(bundle.autosave_file()), newer);
    // Later autosaves and saves only clear theirs away, and the copy
    // stays.
    for i in 0..BACKUPS_KEPT + 3 {
        rename(&mut doc, &format!("v{i}"));
        assert!(doc.autosave().unwrap());
        doc.save().unwrap();
        assert_eq!(read(kept.clone()), newer);
    }
    assert!(!bundle.autosave_file().exists());
    assert_eq!(read(bundle.unmigrated_file()), saved);
    assert!(bundle.backups().unwrap().contains(&kept));

    // A save comes first.
    let dir = tempfile::tempdir().unwrap();
    let (bundle, _, newer) = version_4_bundle_with_autosave(dir.path());
    let mut doc = Document::recover(bundle.project_file()).unwrap();
    doc.save().unwrap();
    assert!(!bundle.autosave_file().exists());
    assert_eq!(read(bundle.recovered_unmigrated_file()), newer);

    // Save As comes first: the copy stays with the old project.
    let dir = tempfile::tempdir().unwrap();
    let (bundle, _, newer) = version_4_bundle_with_autosave(dir.path());
    let mut doc = Document::recover(bundle.project_file()).unwrap();
    doc.save_as(dir.path().join("New")).unwrap();
    assert!(!bundle.autosave_file().exists());
    assert_eq!(read(bundle.recovered_unmigrated_file()), newer);

    // Choosing not to recover it drops it.
    let dir = tempfile::tempdir().unwrap();
    let (bundle, ..) = version_4_bundle_with_autosave(dir.path());
    Document::open_discarding_autosave(bundle.project_file()).unwrap();
    assert!(!bundle.autosave_file().exists());
    assert!(!bundle.recovered_unmigrated_file().exists());
}

/// Something else at the copy's name is no copy: the autosave stays, to
/// be offered again.
#[test]
fn a_version_4_autosave_stays_while_it_cannot_be_kept() {
    let dir = tempfile::tempdir().unwrap();
    let (bundle, _, newer) = version_4_bundle_with_autosave(dir.path());
    let kept = bundle.recovered_unmigrated_file();
    std::fs::create_dir_all(&kept).unwrap();
    let mut doc = Document::recover(bundle.project_file()).unwrap();
    assert!(doc.autosave().is_err());
    doc.save().unwrap();
    let autosave = std::fs::read_to_string(bundle.autosave_file()).unwrap();
    assert_eq!(autosave, newer);

    // Nor does undoing back to the saved state clear it away.
    rename(&mut doc, "v1");
    doc.undo().unwrap();
    assert!(doc.autosave().is_err());
    assert!(bundle.autosave_file().exists());

    // Once the name is free it is kept.
    std::fs::remove_dir(&kept).unwrap();
    rename(&mut doc, "v1");
    doc.save().unwrap();
    assert_eq!(std::fs::read_to_string(&kept).unwrap(), newer);
    assert!(!bundle.autosave_file().exists());
}

/// What a bundle from somewhere else has at the autosave's name is not
/// read by a save: a link is removed, not followed.
#[cfg(unix)]
#[test]
fn a_save_does_not_read_a_link_at_the_autosaves_name() {
    let dir = tempfile::tempdir().unwrap();
    let (bundle, _, newer) = version_4_bundle_with_autosave(dir.path());
    let outside = dir.path().join("outside.kadence");
    std::fs::rename(bundle.autosave_file(), &outside).unwrap();
    let mut doc = Document::open(bundle.project_file()).unwrap();
    std::os::unix::fs::symlink(&outside, bundle.autosave_file()).unwrap();
    rename(&mut doc, "v1");
    doc.save().unwrap();
    assert!(bundle.autosave_file().symlink_metadata().is_err());
    assert!(!bundle.recovered_unmigrated_file().exists());
    assert_eq!(std::fs::read_to_string(&outside).unwrap(), newer);
}

/// A version 4 file could hold a MIDI clip on any track. Only an
/// instrument track keeps notes now, so such a file is refused whole,
/// not opened with the notes dropped.
#[test]
fn version_4_notes_on_a_track_that_is_no_instrument_are_refused() {
    let old = version_4_file(&[(0, 500, false, &[(0, 100, 60)])]);
    let mut file: Value = serde_json::from_str(&old).unwrap();
    file["project"]["tracks"][0]["kind"] = "audio".into();
    assert!(bundle::from_json(&file.to_string()).is_err());
    // Without notes that were heard, there is nothing to refuse.
    let silent = version_4_file(&[(0, 500, false, &[(500, 100, 60)])]);
    let mut file: Value = serde_json::from_str(&silent).unwrap();
    file["project"]["tracks"][0]["kind"] = "audio".into();
    assert!(
        bundle::from_json(&file.to_string()).unwrap().tracks[0]
            .notes
            .is_empty()
    );
}

#[test]
fn a_version_4_clip_out_of_range_is_an_error_not_a_panic() {
    let old = version_4_file(&[(i64::MAX, 500, false, &[(50, 100, 60)])]);
    assert!(bundle::from_json(&old).is_err());
}

#[cfg(unix)]
#[test]
fn a_failed_save_of_a_version_4_file_keeps_no_copy_of_it() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("Old");
    let mut doc = Document::new(Project::new("Old"));
    doc.save_as(&root).unwrap();
    let bundle = doc.bundle().unwrap().clone();
    let old = version_4_file(&[(0, 500, false, &[(0, 100, 60)])]);
    std::fs::write(bundle.project_file(), &old).unwrap();
    let mut doc = Document::open(bundle.project_file()).unwrap();
    let id = doc.project().tracks[0].id;
    doc.execute(SetTrack::new(id, TrackField::Name("v1".into())))
        .unwrap();
    // The project file cannot be replaced, but backups/ can be written.
    std::fs::create_dir_all(bundle.unmigrated_file().parent().unwrap()).unwrap();
    set_mode(&root, 0o555);
    if ignores_permissions(&root) {
        set_mode(&root, 0o755);
        eprintln!("skipped: this user writes into read-only folders");
        return;
    }
    assert!(doc.save().is_err());
    set_mode(&root, 0o755);
    assert!(!bundle.unmigrated_file().exists());
    // The next save that works keeps it.
    doc.save().unwrap();
    assert_eq!(
        std::fs::read_to_string(bundle.unmigrated_file()).unwrap(),
        old
    );
}

#[test]
fn view_settings_are_kept_beside_the_project_and_default_when_unreadable() {
    use daw_model::{NoteView, ViewSettings};
    let dir = tempfile::tempdir().unwrap();
    let mut doc = Document::new(sample_project());
    doc.save_as(dir.path().join("B")).unwrap();
    let bundle = doc.bundle().unwrap();
    assert_eq!(bundle.load_view(), ViewSettings::default(), "none saved");

    let mut view = ViewSettings::default();
    let track = doc.project().tracks[0].id;
    view.set_view(track, NoteView::Faded);
    bundle.save_view(&view).unwrap();
    assert_eq!(bundle.load_view(), view);
    // They are no part of the project: it is not another version of it.
    assert_eq!(bundle.backups().unwrap(), Vec::<std::path::PathBuf>::new());
    assert_eq!(bundle.load().unwrap(), *doc.project());

    std::fs::write(bundle.view_file(), "not json").unwrap();
    assert_eq!(bundle.load_view(), ViewSettings::default());
}

/// The first track's notes in the JSON of `p`.
fn notes_json(p: &Project) -> Vec<Value> {
    let file: Value = serde_json::from_str(&bundle::to_json(p).unwrap()).unwrap();
    file["project"]["tracks"][0]["notes"]
        .as_array()
        .unwrap()
        .clone()
}

#[test]
fn a_lyric_is_saved_with_its_note_and_only_what_it_holds() {
    let mut p = Project::new("Song");
    let mut track = Track::new(TrackKind::Instrument, "Choir");
    let note = |start: i64, lyric: Lyric| Note {
        lyric,
        ..Note::new(TickTime(start), TickTime(100), 60, 0.5)
    };
    track.notes = vec![
        note(0, Lyric::default()),
        note(100, Lyric::new("Glo", "glɔ")),
        // Spelled and not yet singable, and sung without a spelling.
        note(200, Lyric::new("ri", "")),
        note(300, Lyric::new("", "a")),
    ]
    .into();
    p.tracks.push(track.into());
    let notes = notes_json(&p);
    assert_eq!(notes[0].get("lyric"), None);
    assert_eq!(
        notes[1]["lyric"],
        serde_json::json!({"text": "Glo", "ipa": "glɔ"})
    );
    assert_eq!(notes[2]["lyric"], serde_json::json!({"text": "ri"}));
    assert_eq!(notes[3]["lyric"], serde_json::json!({"ipa": "a"}));
    let back = bundle::from_json(&bundle::to_json(&p).unwrap()).unwrap();
    assert_eq!(back, p);
}

#[test]
fn a_version_6_file_has_no_lyrics_and_loads_as_it_is() {
    let mut p = Project::new("Song");
    let mut track = Track::new(TrackKind::Instrument, "Keys");
    track.notes = vec![Note::new(TickTime(0), TickTime(100), 60, 0.5)].into();
    p.tracks.push(track.into());
    let mut file: Value = serde_json::from_str(&bundle::to_json(&p).unwrap()).unwrap();
    file["version"] = 6.into();
    assert_eq!(bundle::from_json(&file.to_string()).unwrap(), p);
    assert_eq!(bundle::SCHEMA_VERSION, 7);
}

#[test]
fn a_lyric_no_one_could_have_typed_is_refused() {
    let with = |lyric: Lyric| {
        let mut p = Project::new("Song");
        let mut track = Track::new(TrackKind::Instrument, "Choir");
        let mut note = Note::new(TickTime(0), TickTime(100), 60, 0.5);
        note.lyric = lyric;
        track.notes = vec![note].into();
        p.tracks.push(track.into());
        p.validate()
    };
    let most = "é".repeat(MAX_LYRIC_BYTES / 2);
    assert_eq!(with(Lyric::new(most.clone(), most.clone())), Ok(()));
    assert!(with(Lyric::new(format!("{most}a"), "")).is_err());
    assert!(with(Lyric::new("", format!("{most}a"))).is_err());
    assert_eq!(MAX_LYRIC_BYTES, 256, "docs/project-format.md names it");
    assert!(with(Lyric::new("Glo\nri", "")).is_err());
    assert!(with(Lyric::new("", "a\u{0}")).is_err());
    // Unicode's own line breaks are no control characters.
    assert!(with(Lyric::new("Glo\u{2028}ri", "")).is_err());
    assert!(with(Lyric::new("", "a\u{2029}")).is_err());
    // A lyric of white space would show as nothing.
    assert!(with(Lyric::new(" ", "")).is_err());
    assert!(with(Lyric::new("Glo ", "")).is_err());
    assert!(with(Lyric::new("", "\u{a0}a")).is_err());
    // Within a lyric a space is a word break, and a joiner shapes text.
    assert_eq!(with(Lyric::new("in ex", "می\u{200c}خواهم")), Ok(()));
}

#[test]
fn a_note_without_words_pays_one_pointer_for_them() {
    assert_eq!(size_of::<Lyric>(), size_of::<usize>());
    assert_eq!(Lyric::new("", ""), Lyric::default());
    assert!(Lyric::new("", "").is_empty());
    let lyric = Lyric::new("Glo", "glɔ");
    assert_eq!((lyric.text(), lyric.ipa()), ("Glo", "glɔ"));
    // A file may hold the key with nothing in it: still no lyric.
    let empty: Lyric = serde_json::from_str("{}").unwrap();
    assert_eq!(empty, Lyric::default());
}
