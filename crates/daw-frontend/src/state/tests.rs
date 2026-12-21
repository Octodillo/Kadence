//! Tests of what happens to unsaved work when the project is saved, closed
//! or replaced.

use std::time::Duration;

use daw_model::commands::AddTrack;
use daw_model::{Track, TrackKind};

use super::*;
use crate::engine::StubEngine;
use crate::settings::MemoryStore;

fn state() -> AppState {
    AppState::with_engine(Box::new(StubEngine::default()))
}

/// Adds an armed audio track.
pub(crate) fn arm_audio_track(s: &mut AppState) -> TrackId {
    let mut track = Track::new(TrackKind::Audio, "Guitar");
    track.armed = true;
    let id = track.id;
    s.doc.execute(AddTrack::new(0, track)).unwrap();
    s.sync();
    id
}

/// Starts a take on the armed tracks and lets it run for a moment.
pub(crate) fn record_a_moment(s: &mut AppState) {
    s.start_recording().unwrap();
    assert!(s.is_recording(), "{:?}", s.status);
    std::thread::sleep(Duration::from_millis(150));
}

fn clips(s: &AppState, track: TrackId) -> usize {
    s.doc.project().track(track).unwrap().clips.len()
}

#[test]
fn ending_a_take_makes_it_an_unsaved_edit() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = state();
    let track = arm_audio_track(&mut s);
    s.save_as(&dir.path().join("Song")).unwrap();
    record_a_moment(&mut s);
    // Nothing in the document says so yet: whoever closes or replaces the
    // project ends the take first.
    assert!(!s.doc.is_modified());

    s.stop_recording();
    assert_eq!(clips(&s, track), 1);
    assert!(s.doc.is_modified());
}

#[test]
fn saving_leaves_a_take_running() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = state();
    let track = arm_audio_track(&mut s);
    s.save_as(&dir.path().join("Song")).unwrap();
    record_a_moment(&mut s);

    s.save().unwrap();
    assert!(s.is_recording() && !s.doc.is_modified());
    s.stop_recording();
    assert_eq!(clips(&s, track), 1);
    assert!(s.doc.is_modified());
}

#[test]
fn saving_as_ends_the_take_and_saves_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = state();
    let track = arm_audio_track(&mut s);
    s.save_as(&dir.path().join("Song")).unwrap();
    record_a_moment(&mut s);

    let copy = dir.path().join("Copy");
    s.save_as(&copy).unwrap();
    assert!(!s.is_recording() && !s.doc.is_modified());
    let saved = Document::open(&copy).unwrap();
    let clip = &saved.project().track(track).unwrap().clips[0];
    assert!(saved.bundle().unwrap().resolve(&clip.source).is_file());
}

// ---------------------------------------------------------------------------
// Autosave, recovery and the audio of a project that was never saved.

/// Starts the session with its scratch folders under `base`.
fn start_session(s: &mut AppState, base: &Path) {
    s.start_session(Box::new(MemoryStore::default()), Some(base));
}

/// The one audio clip's source, as the project stores it.
fn take_source(s: &AppState, track: TrackId) -> PathBuf {
    let clip = &s.doc.project().track(track).unwrap().clips[0];
    clip.source.clone()
}

/// Records a short take on a new armed track and returns the track.
fn record_a_take(s: &mut AppState) -> TrackId {
    let track = arm_audio_track(s);
    record_a_moment(s);
    s.stop_recording();
    assert_eq!(clips(s, track), 1, "{:?}", s.status);
    track
}

fn file_count(dir: &Path) -> usize {
    std::fs::read_dir(dir).map_or(0, Iterator::count)
}

#[test]
fn the_autosave_of_undone_edits_goes_when_the_project_is_left() {
    for leave in [AppState::shutdown, AppState::new_document] {
        let dir = tempfile::tempdir().unwrap();
        let mut s = state();
        s.save_as(&dir.path().join("Song")).unwrap();
        let autosave = s.doc.bundle().unwrap().autosave_file();

        s.set_bpm(90.0).unwrap();
        s.autosave();
        assert!(autosave.is_file());
        // Back at the saved state, and gone before the timer comes round.
        s.doc.undo().unwrap();
        assert!(!s.doc.is_modified());
        leave(&mut s);
        assert!(!autosave.exists());
    }
}

#[test]
fn an_unsaved_projects_take_lives_in_its_scratch_folder() {
    let base = tempfile::tempdir().unwrap();
    let mut s = state();
    start_session(&mut s, base.path());
    let track = record_a_take(&mut s);

    // Stored like a bundle's audio, relative to the folder.
    let source = take_source(&s, track);
    assert!(source.starts_with("audio"), "{source:?}");
    assert!(s.media_root().starts_with(base.path()));
    assert!(s.media_root().join(&source).is_file());
    assert!(s.missing_files().is_empty());

    // Dropped with the project.
    let audio = recovery::audio_dir(&s.media_root());
    s.new_document();
    assert!(!audio.exists());
}

#[test]
fn the_first_save_brings_the_takes_into_the_bundle() {
    let base = tempfile::tempdir().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let mut s = state();
    start_session(&mut s, base.path());
    let track = record_a_take(&mut s);
    let source = take_source(&s, track);
    let scratch_audio = recovery::audio_dir(&s.media_root());

    let song = dir.path().join("Song");
    s.save_as(&song).unwrap();
    assert!(!s.doc.is_modified());
    // The same relative path, now inside the bundle; nothing left behind.
    assert_eq!(take_source(&s, track), source);
    assert!(song.join(&source).is_file());
    assert!(!scratch_audio.exists());
    assert!(s.missing_files().is_empty());
    assert_eq!(s.external_file_count(), 0);

    // The history still works: redoing the take finds its file.
    s.doc.undo().unwrap();
    s.doc.redo().unwrap();
    assert!(s.missing_files().is_empty());

    // And the saved project plays it.
    let saved = Document::open(&song).unwrap();
    assert!(
        daw_model::files::missing_audio(
            saved.project(),
            saved.bundle(),
            &daw_session::BuiltinStateFiles
        )
        .is_empty()
    );
}

#[test]
fn a_failed_first_save_leaves_the_takes_where_they_were() {
    let base = tempfile::tempdir().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let mut s = state();
    start_session(&mut s, base.path());
    let track = record_a_take(&mut s);
    let source = take_source(&s, track);

    // A folder that already has audio under the take's name.
    let song = dir.path().join("Song");
    std::fs::create_dir_all(song.join("audio")).unwrap();
    std::fs::write(song.join(&source), b"someone else's").unwrap();
    assert!(s.save_as(&song).is_err());
    assert!(s.doc.bundle().is_none());
    assert_eq!(
        std::fs::read(song.join(&source)).unwrap(),
        b"someone else's"
    );
    assert!(s.missing_files().is_empty());
}

#[test]
fn without_a_session_takes_go_to_a_temporary_folder_of_this_state() {
    let mut s = state();
    let track = record_a_take(&mut s);
    let root = s.media_root();
    assert!(root.starts_with(std::env::temp_dir()));
    assert!(root.join(take_source(&s, track)).is_file());
    drop(s);
    assert!(!root.exists());
}

#[test]
fn a_crashed_unsaved_project_is_recovered_with_its_takes() {
    let base = tempfile::tempdir().unwrap();
    let mut crashed = state();
    start_session(&mut crashed, base.path());
    // An autosave just now: the next is a while off.
    crashed.set_bpm(90.0).unwrap();
    crashed.autosave();
    let track = record_a_take(&mut crashed);
    // A take is autosaved on the next tick all the same.
    crashed.autosave();
    let folder = crashed.media_root();
    // As a crash would: nothing is cleaned up.
    drop(crashed);

    let mut s = state();
    start_session(&mut s, base.path());
    assert_eq!(s.recovery.len(), 1);
    s.recover_offered(0).unwrap();
    assert!(s.recovery.is_empty());
    assert_eq!(s.media_root(), folder);
    assert_eq!(clips(&s, track), 1);
    assert!(s.missing_files().is_empty());

    // Discarded at a clean exit, with its audio.
    s.shutdown();
    assert_eq!(file_count(base.path()), 0);
}

#[test]
fn unsaved_work_stays_on_offer_until_it_is_dealt_with() {
    let base = tempfile::tempdir().unwrap();
    let mut crashed = state();
    start_session(&mut crashed, base.path());
    crashed.set_bpm(90.0).unwrap();
    crashed.autosave();
    let folder = crashed.media_root();
    let autosave = folder.join("Untitled.kadence.autosave");
    let good = std::fs::read(&autosave).unwrap();
    drop(crashed);

    let mut s = state();
    start_session(&mut s, base.path());
    assert_eq!(s.recovery.len(), 1);

    // A recovery that fails can be tried again.
    std::fs::write(&autosave, b"not a project").unwrap();
    assert!(s.recover_offered(0).is_err());
    assert_eq!(s.recovery.len(), 1);

    // Recovered by another Kadence meanwhile: not ours to discard or open.
    std::fs::write(&autosave, good).unwrap();
    let other = recovery::Scratch::adopt(&folder).unwrap().unwrap();
    let offered = s.recovery.clone();
    assert!(matches!(s.discard_offered(0), Err(Message::AlreadyOpen(_))));
    assert!(autosave.is_file());
    assert!(s.recovery.is_empty());
    s.recovery = offered.clone();
    assert!(matches!(s.recover_offered(0), Err(Message::AlreadyOpen(_))));
    assert!(s.recovery.is_empty());

    // Saved or dropped there since: nothing to recover or discard, and no
    // entry left that can do neither.
    other.remove();
    for deal_with in [AppState::recover_offered, AppState::discard_offered] {
        s.recovery = offered.clone();
        let _ = deal_with(&mut s, 0);
        assert!(s.recovery.is_empty());
    }
}

#[test]
fn takes_from_before_the_session_come_along_into_the_scratch_folder() {
    let base = tempfile::tempdir().unwrap();
    let mut s = state();
    let track = record_a_take(&mut s);
    start_session(&mut s, base.path());
    assert!(s.media_root().starts_with(base.path()));
    assert!(s.media_root().join(take_source(&s, track)).is_file());
    assert!(s.missing_files().is_empty());
}

#[test]
fn a_saved_projects_unsaved_work_is_recovered_from_the_offer() {
    let dir = tempfile::tempdir().unwrap();
    let base = tempfile::tempdir().unwrap();
    let song = dir.path().join("Song");
    let mut crashed = state();
    crashed.save_as(&song).unwrap();
    crashed.set_bpm(90.0).unwrap();
    crashed.autosave();
    drop(crashed);

    let mut s = state();
    s.recovery = recovery::find(Some(base.path()), std::slice::from_ref(&song));
    assert_eq!(s.recovery.len(), 1);
    s.recover_offered(0).unwrap();
    assert!(s.recovery.is_empty());
    assert_eq!(s.bundle_root().as_deref(), Some(song.as_path()));
    assert!(s.doc.is_modified());
}

/// An instrument track with a sampler, open in a device panel.
fn add_sampler(s: &mut AppState) -> crate::device_panel::DevicePanel {
    let track = Track::new(TrackKind::Instrument, "Drums");
    let tid = track.id;
    s.doc.execute(AddTrack::new(0, track)).unwrap();
    let device = daw_model::Device::new(
        "Sampler",
        daw_model::DeviceSource::Builtin {
            kind: "daw.sampler".into(),
        },
    );
    let id = device.id;
    s.doc
        .execute(daw_model::commands::AddDevice {
            track: tid,
            index: 0,
            device,
        })
        .unwrap();
    s.doc.seal();
    let mut panel = crate::device_panel::DevicePanel::default();
    panel.open(id);
    panel
}

fn loaded_sample(s: &AppState, panel: &crate::device_panel::DevicePanel) -> Option<PathBuf> {
    panel.view(s.doc.project()).unwrap().sampler.unwrap().sample
}

#[test]
fn a_sample_is_copied_into_the_bundle_and_named_relative_to_it() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("kick.wav");
    let data = daw_media::AudioData {
        sample_rate: 48_000,
        channels: vec![vec![0.5; 480]],
    };
    daw_media::write_wav(&file, &data, daw_media::WavFormat::Float32).unwrap();
    let mut s = state();
    let panel = add_sampler(&mut s);
    s.save_as(&dir.path().join("Song")).unwrap();

    s.load_sample(&panel, &file).unwrap();
    let source = loaded_sample(&s, &panel).unwrap();
    assert!(source.is_relative(), "{source:?}");
    let bundle = s.doc.bundle().unwrap();
    assert_eq!(
        std::fs::read(bundle.resolve(&source)).unwrap(),
        std::fs::read(&file).unwrap()
    );
    s.doc.undo().unwrap();
    assert_eq!(loaded_sample(&s, &panel), None, "undo takes it back");
}

#[test]
fn a_file_that_is_not_audio_is_refused_and_not_copied() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("notes.txt");
    std::fs::write(&file, "not audio").unwrap();
    let mut s = state();
    let panel = add_sampler(&mut s);
    s.save_as(&dir.path().join("Song")).unwrap();
    let revision = s.doc.revision();

    let e = s.load_sample(&panel, &file).unwrap_err();
    let fields = e.fields();
    assert_eq!(
        (fields.context, fields.reason, fields.file),
        (
            Context::Import,
            crate::message::Reason::CannotDecode,
            Some(file)
        )
    );
    assert_eq!(s.doc.revision(), revision, "nothing changed");
    let audio = s.doc.bundle().unwrap().root().join("audio");
    assert!(!audio.exists() || std::fs::read_dir(audio).unwrap().next().is_none());
}

fn write_tone(file: &Path) {
    let data = daw_media::AudioData {
        sample_rate: 48_000,
        channels: vec![vec![0.5; 480]],
    };
    daw_media::write_wav(file, &data, daw_media::WavFormat::Float32).unwrap();
}

fn audio_copies(s: &AppState) -> usize {
    let audio = s.doc.bundle().unwrap().root().join("audio");
    std::fs::read_dir(audio).map_or(0, |d| d.count())
}

#[test]
fn a_sample_for_a_panel_with_no_sampler_open_is_not_copied() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("kick.wav");
    write_tone(&file);
    let mut s = state();
    let mut panel = add_sampler(&mut s);
    s.save_as(&dir.path().join("Song")).unwrap();
    panel.close();
    let revision = s.doc.revision();

    s.load_sample(&panel, &file).unwrap();
    assert_eq!(s.doc.revision(), revision, "nothing changed");
    assert_eq!(audio_copies(&s), 0);
}

/// Saved state names a sample as text. A project with a folder of its own
/// copies the file under a name that is; one without would have to save
/// the path as it is.
#[cfg(unix)]
#[test]
fn a_sample_whose_path_is_not_text_is_refused_until_the_project_is_saved() {
    use std::os::unix::ffi::OsStrExt;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join(std::ffi::OsStr::from_bytes(b"caf\xe9.wav"));
    write_tone(&file);
    let mut s = state();
    let panel = add_sampler(&mut s);

    let e = s.load_sample(&panel, &file).unwrap_err();
    assert_eq!(e.fields().reason, crate::message::Reason::NameNotText);
    assert_eq!(loaded_sample(&s, &panel), None);

    s.save_as(&dir.path().join("Song")).unwrap();
    s.load_sample(&panel, &file).unwrap();
    assert_eq!(
        loaded_sample(&s, &panel),
        Some(PathBuf::from("audio/audio.wav"))
    );
}

#[test]
fn a_sample_that_has_gone_shows_as_missing() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("kick.wav");
    write_tone(&file);
    let mut s = state();
    let panel = add_sampler(&mut s);
    s.load_sample(&panel, &file).unwrap();
    let sampler = |s: &AppState| {
        let mut v = panel.view(s.doc.project()).unwrap().sampler.unwrap();
        v.look_for_sample(s.doc.bundle());
        v
    };
    assert!(!sampler(&s).missing);
    assert_eq!(s.status, None, "the sampler read it: {:?}", s.status);

    std::fs::remove_file(&file).unwrap();
    assert!(sampler(&s).missing);
}

/// Issue #268: a sampler's file is listed, relinked and collected like a
/// clip's.
#[test]
fn a_sampler_file_is_relinked_and_collected() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("kick.wav");
    write_tone(&file);
    let mut s = state();
    let panel = add_sampler(&mut s);
    // Unsaved: the sampler names the file where it is.
    s.load_sample(&panel, &file).unwrap();
    assert_eq!(loaded_sample(&s, &panel).as_deref(), Some(file.as_path()));

    let moved = dir.path().join("moved/kick.wav");
    std::fs::create_dir_all(moved.parent().unwrap()).unwrap();
    std::fs::rename(&file, &moved).unwrap();
    let missing = s.missing_files();
    assert_eq!(missing.len(), 1);
    assert_eq!((missing[0].clips.len(), missing[0].devices.len()), (0, 1));

    assert_eq!(s.relink(&file, &moved).unwrap(), 1);
    assert_eq!(loaded_sample(&s, &panel).as_deref(), Some(moved.as_path()));
    assert!(s.missing_files().is_empty());

    s.save_as(&dir.path().join("Song")).unwrap();
    assert_eq!(s.external_file_count(), 1);
    assert_eq!(s.collect_files().unwrap(), 1);
    assert_eq!(
        loaded_sample(&s, &panel),
        Some(PathBuf::from("audio/kick.wav"))
    );
    assert_eq!(s.external_file_count(), 0);
    s.doc.undo().unwrap();
    assert_eq!(loaded_sample(&s, &panel).as_deref(), Some(moved.as_path()));
}

/// The thread's own state, as a front end has it: nothing exists until the
/// first `with`, which starts audio at the settings `start_audio_at` gave.
#[test]
fn the_shared_state_starts_audio_at_the_saved_settings_on_first_use() {
    // On its own thread, so on a state no other test has made.
    std::thread::spawn(|| {
        assert_eq!(with_existing(|_| ()), None, "nothing made it yet");
        assert!(!exists(), "and asking did not make it");
        start_audio_at(|| {
            Some(AudioConfig {
                buffer_size: 512,
                ..AudioConfig::default()
            })
        });
        let (backend, config) = with(|s| (s.engine.backend_kind(), s.engine.audio_config()));
        // An audio server keeps its own buffer size.
        if backend != crate::engine::BackendKind::Jack {
            assert_eq!(config.buffer_size, 512);
        }
        assert_eq!(with_existing(|_| ()), Some(()));
    })
    .join()
    .unwrap();
}

#[test]
#[should_panic(expected = "already started audio")]
fn saved_settings_named_after_audio_started_are_refused() {
    std::thread::spawn(|| {
        with(|_| ());
        start_audio_at(|| None);
    })
    .join()
    .map_err(std::panic::resume_unwind)
    .ok();
}

#[test]
fn the_shown_name_falls_back_to_the_bundles() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = state();
    assert_eq!(s.shown_name(), "");
    s.save_as(&dir.path().join("Song")).unwrap();
    assert_eq!(s.shown_name(), "Song");
}

#[test]
fn asking_about_unsaved_work_ends_a_take_first() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = state();
    let track = arm_audio_track(&mut s);
    s.save_as(&dir.path().join("Song")).unwrap();
    assert!(!s.has_unsaved_work());

    // Playback alone is no work to lose, and goes on.
    s.engine.play();
    let revision = s.view_revision;
    assert!(!s.has_unsaved_work());
    assert!(s.engine.is_playing());
    assert_eq!(s.view_revision, revision);
    s.engine.stop();

    record_a_moment(&mut s);
    let revision = s.view_revision;
    assert!(s.has_unsaved_work());
    assert!(!s.is_recording() && !s.engine.is_playing());
    assert_eq!(clips(&s, track), 1);
    assert!(s.view_revision > revision, "the views show the take");

    // Asked again, nothing more happens.
    let revision = s.view_revision;
    assert!(s.has_unsaved_work());
    assert_eq!(s.view_revision, revision);
}

#[test]
fn loading_another_sample_keeps_the_first_and_either_can_be_chosen() {
    use daw_devices::devices::sampler::SAMPLE;
    let dir = tempfile::tempdir().unwrap();
    let data = daw_media::AudioData {
        sample_rate: 48_000,
        channels: vec![vec![0.5; 480]],
    };
    let (kick, snare) = (dir.path().join("kick.wav"), dir.path().join("snare.wav"));
    for f in [&kick, &snare] {
        daw_media::write_wav(f, &data, daw_media::WavFormat::Float32).unwrap();
    }
    let mut s = state();
    let panel = add_sampler(&mut s);
    let id = panel.device().unwrap();
    s.save_as(&dir.path().join("Song")).unwrap();
    s.load_sample(&panel, &kick).unwrap();
    s.load_sample(&panel, &snare).unwrap();

    let names = |s: &AppState| -> Vec<String> {
        s.sample_options(id).into_iter().map(|o| o.name).collect()
    };
    let chosen = |s: &AppState| {
        let (t, i) = s.doc.project().device_location(id).unwrap();
        s.doc.project().track(t).unwrap().devices[i]
            .params
            .get(&SAMPLE)
            .copied()
    };
    assert_eq!(names(&s), ["kick", "snare"]);
    assert_eq!(chosen(&s), Some(1.0));
    assert!(loaded_sample(&s, &panel).unwrap().ends_with("snare.wav"));

    // Another sampler in the project is offered both, and takes one
    // without copying it again.
    let other = add_sampler(&mut s);
    let other_id = other.device().unwrap();
    let offered = s.sample_options(other_id);
    assert_eq!(offered.len(), 2);
    s.choose_sample(other_id, &offered[1].source).unwrap();
    assert_eq!(loaded_sample(&s, &other), Some(offered[1].source.clone()));
    assert_eq!(s.doc.history().undo_label().as_deref(), Some("Load Sample"));
    s.doc.undo().unwrap();
    assert_eq!(loaded_sample(&s, &other), None, "one undo step");

    // Choosing one it lists only switches to it.
    s.choose_sample(id, &s.sample_options(id)[0].source)
        .unwrap();
    assert_eq!(chosen(&s), Some(0.0));
    assert_eq!(names(&s), ["kick", "snare"]);
}

#[test]
fn a_requested_save_writes_a_project_that_has_a_place() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = state();
    // Never saved: there is nowhere to write, so it stays modified.
    s.set_bpm(90.0).unwrap();
    s.save_on_request();
    assert!(s.doc.is_modified() && s.doc.bundle().is_none());

    s.save_as(&dir.path().join("Song")).unwrap();
    s.set_bpm(100.0).unwrap();
    s.save_on_request();
    assert!(!s.doc.is_modified());
}
