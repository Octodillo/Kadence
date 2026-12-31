//! Plays projects with a plugin device: the `daw-clap-test-plugin` CLAP, a gain whose state is
//! its gain, loaded in a sandbox host through the session's plugin loader.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use daw_core::event::EventList;
use daw_core::node::{Node, PortLayout, ProcessContext};
use daw_core::plugin::{
    ParamInfo, PluginDescriptor, PluginError, PluginFormatKind, PluginInstance,
};
use daw_core::time::{PPQ, SampleTime, TickTime};
use daw_engine::{EngineConfig, EngineProcessor};
use daw_media::{AudioData, WavFormat, write_wav};
use daw_model::commands::{
    AddClip, AddDevice, AddLane, DeviceField, RemoveDevice, RemoveTrack, SetDevice, SetParam,
};
use daw_model::{
    AutomationLane, AutomationPoint, AutomationTarget, Clip, Device, DeviceId, DeviceSource,
    Document, Project, Track, TrackId, TrackKind,
};
use daw_plugin_host::{HostLauncher, Realtime, SandboxConfig};
use daw_session::catalog::{Filter, PluginCatalog, PluginKind};
use daw_session::{
    LoadedPlugin, PluginLoader, PluginStatus, SandboxLoader, Session, SessionConfig, Warning,
};
use daw_test_support::no_alloc::assert_no_alloc;

daw_test_support::install_checker!();

const RATE: f64 = 48_000.0;
const BLOCK: usize = 256;
const ID: &str = "org.daw.test.gain";
const GAIN: u32 = 1;
const LEVEL: f32 = 0.5;

/// Builds the test plugin and the sandbox host in their own target directory (shared with the
/// sandbox's tests) and returns a folder holding the plugin, and the host binary.
fn binaries() -> &'static (PathBuf, PathBuf) {
    static PATHS: OnceLock<(PathBuf, PathBuf)> = OnceLock::new();
    PATHS.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let target = root.join("target").join("clap-test-plugin");
        let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
        // The same build as every other test that uses this target directory: a
        // different package set unifies features differently and rebuilds the
        // plugin while another test process is copying or loading it.
        let status = Command::new(cargo)
            .args([
                "build",
                "--quiet",
                "--package",
                "daw-clap-test-plugin",
                "--package",
                "daw-plugin-host",
                "--bin",
                "daw-plugin-host",
                "--lib",
                "--target-dir",
            ])
            .arg(&target)
            .current_dir(&root)
            .status()
            .expect("run cargo");
        assert!(status.success(), "building the test plugin and host failed");
        let dir = target.join(format!("session-plugins-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let lib = target.join("debug").join("libdaw_clap_test_plugin.so");
        std::fs::copy(&lib, dir.join("test-gain.clap")).expect("copy the test plugin");
        (dir, target.join("debug").join("daw-plugin-host"))
    })
}

/// What a scan of the test plugin's folder finds, as a catalog would hand it to a loader.
fn known_plugins() -> Vec<PluginDescriptor> {
    static KNOWN: OnceLock<Vec<PluginDescriptor>> = OnceLock::new();
    KNOWN
        .get_or_init(|| {
            let (plugins, host) = binaries();
            HostLauncher::new(host, Vec::<String>::new())
                .scanner()
                .scan(&PluginFormatKind::Clap, &plugins.join("test-gain.clap"))
                .expect("the test plugin scans")
                .plugins
        })
        .clone()
}

/// A loader that knows only the test plugin, set up as an export's.
fn export_loader() -> SandboxLoader {
    loader_with(daw_session::export::offline_sandbox)
}

/// A loader that knows only the test plugin.
fn loader() -> SandboxLoader {
    loader_with(|c| c)
}

fn loader_with(adjust: impl FnOnce(SandboxConfig) -> SandboxConfig) -> SandboxLoader {
    blind_loader_with(adjust).with_known(known_plugins())
}

/// A loader that has been told of no plugins, as before the app's first scan ends.
fn blind_loader_with(adjust: impl FnOnce(SandboxConfig) -> SandboxConfig) -> SandboxLoader {
    let (_, host) = binaries();
    let mut config = SandboxConfig::new(HostLauncher::new(host, Vec::<String>::new()));
    // CI machines are slow and the host is a debug build.
    config.process_timeout = Some(Duration::from_secs(5));
    config.rt_priority = None;
    SandboxLoader::new(adjust(config))
}

/// A catalog that scans only `extra` (as the user's added folders), with the sandbox host as
/// its scanner, caching in `cache`.
fn catalog(extra: Vec<PathBuf>, cache: PathBuf) -> PluginCatalog {
    let (_, host) = binaries();
    let scanner = HostLauncher::new(host, Vec::<String>::new()).scanner();
    let mut catalog = PluginCatalog::new(scanner)
        .with_cache_file(cache)
        .with_folders(PluginFormatKind::Clap, vec![])
        .with_folders(PluginFormatKind::Lv2, vec![])
        .with_folders(PluginFormatKind::Vst3, vec![]);
    catalog.set_extra_folders(extra);
    catalog
}

/// Polls `catalog` as the app's timer would until its scan ends.
fn finish_scan(catalog: &mut PluginCatalog) {
    let start = Instant::now();
    while catalog.is_scanning() {
        catalog.poll();
        assert!(
            start.elapsed() < Duration::from_secs(60),
            "the scan did not finish"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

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

fn gain_plugin() -> Device {
    Device::new(
        "Gain",
        DeviceSource::Plugin {
            format: PluginFormatKind::Clap,
            id: ID.into(),
        },
    )
}

/// The test plugin's state for `gain`.
fn gain_state(gain: f64) -> Vec<u8> {
    let mut s = b"DAWT".to_vec();
    s.extend_from_slice(&gain.to_le_bytes());
    s
}

struct Rig {
    doc: Document,
    session: Session,
    proc: EngineProcessor,
    track: TrackId,
    device: DeviceId,
    dir: tempfile::TempDir,
    /// What ticks reported.
    news: Vec<Warning>,
    /// Devices ticks reported a state change of.
    changed: Vec<DeviceId>,
    /// Ticks that said a plugin's status changed.
    status_changes: usize,
}

impl Rig {
    /// An audio track playing a constant `LEVEL` through the test plugin.
    fn new() -> Self {
        Self::loading_with(Box::new(loader()))
    }

    /// Like [`new`](Self::new), loading the plugin with `loader`.
    fn loading_with(loader: Box<dyn PluginLoader>) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("dc.wav");
        let data = AudioData {
            sample_rate: RATE as u32,
            channels: vec![vec![LEVEL; 10 * RATE as usize]],
        };
        write_wav(&path, &data, WavFormat::Float32).unwrap();

        let mut doc = Document::new(Project::new("test"));
        let track = Track::new(TrackKind::Audio, "Audio 1");
        let id = track.id;
        let clip = Clip::new("dc", TickTime(0), TickTime(16 * PPQ), path, SampleTime(0));
        let device = gain_plugin();
        let device_id = device.id;
        doc.execute(daw_model::commands::AddTrack::new(0, track))
            .unwrap();
        doc.execute(AddClip::new(id, clip)).unwrap();
        doc.execute(AddDevice {
            track: id,
            index: 0,
            device,
        })
        .unwrap();
        Self::with_loader(doc, id, device_id, dir, loader)
    }

    fn with_doc(doc: Document, track: TrackId, device: DeviceId, dir: tempfile::TempDir) -> Self {
        Self::with_loader(doc, track, device, dir, Box::new(loader()))
    }

    fn with_loader(
        doc: Document,
        track: TrackId,
        device: DeviceId,
        dir: tempfile::TempDir,
        loader: Box<dyn PluginLoader>,
    ) -> Self {
        let (mut session, proc) = Session::new(config());
        session.media_mut().set_memory_limit(60.0);
        session.set_plugin_loader(Some(loader));
        let mut rig = Self {
            doc,
            session,
            proc,
            track,
            device,
            dir,
            news: Vec::new(),
            changed: Vec::new(),
            status_changes: 0,
        };
        rig.sync();
        rig.session.play().unwrap();
        rig
    }

    fn sync(&mut self) {
        let snap = self.doc.snapshot();
        self.session.sync(&snap).unwrap();
    }

    /// Runs `frames` samples, ticking the session as the app's timer would, and returns the
    /// left channel.
    fn run(&mut self, frames: usize) -> Vec<f32> {
        let mut out = Vec::with_capacity(frames);
        let mut l = vec![0.0; BLOCK];
        let mut r = vec![0.0; BLOCK];
        let events = EventList::with_capacity(0);
        while out.len() < frames {
            let n = BLOCK.min(frames - out.len());
            let mut outs: [&mut [f32]; 2] = [&mut l[..n], &mut r[..n]];
            assert_no_alloc("process", || self.proc.process(n, &[], &mut outs, &events));
            out.extend_from_slice(&l[..n]);
            let report = self.session.tick();
            assert!(report.error.is_none(), "{:?}", report.error);
            self.news.extend(report.warnings);
            self.changed.extend(report.state_changed);
            self.status_changes += usize::from(report.plugin_status_changed);
        }
        out
    }

    /// Runs until a tick reports a state change of the device.
    fn reports_change(&mut self) {
        let start = Instant::now();
        self.changed.clear();
        while !self.changed.contains(&self.device) {
            assert!(
                start.elapsed() < Duration::from_secs(20),
                "no change reported"
            );
            self.run(BLOCK);
        }
        self.changed.clear();
    }

    /// Records the plugin's state as an undo step, as the app does when a change is reported.
    fn record_state(&mut self) {
        let state = self
            .session
            .plugin_state(self.device)
            .expect("a changed state");
        self.doc.seal();
        self.doc
            .execute(SetDevice {
                id: self.device,
                field: DeviceField::State(Some(state.unwrap())),
            })
            .unwrap();
        self.doc.seal();
        self.sync();
    }

    /// Runs until the output settles at `level` (the plugin and graph swaps take a few
    /// blocks), failing after a few seconds of audio.
    fn settles_at(&mut self, level: f32) {
        let start = Instant::now();
        loop {
            let out = self.run(BLOCK * 4);
            let tail = &out[out.len() - BLOCK..];
            if tail.iter().all(|&s| (s - level).abs() < 1e-5) {
                return;
            }
            assert!(
                start.elapsed() < Duration::from_secs(20),
                "output stayed at {} instead of {level}",
                tail[BLOCK - 1]
            );
        }
    }

    /// Moves the plugins to a new session, as the audio host does when audio restarts.
    fn restart_audio(&mut self) {
        let plugins = self.session.take_plugins();
        let (mut session, proc) = Session::new(config());
        session.media_mut().set_memory_limit(60.0);
        session.set_plugins(plugins);
        self.session = session;
        self.proc = proc;
        self.sync();
        self.session.play().unwrap();
    }

    /// Runs until the plugin's host, which asks for real-time priority, has an answer. Until
    /// a tick has heard from the host, the session knows of no question (`Off`).
    fn realtime_answer(&mut self) -> Realtime {
        let start = Instant::now();
        loop {
            self.run(BLOCK);
            let answer = self.session.plugin_realtime(self.device).unwrap();
            if !matches!(answer, Realtime::Off | Realtime::Pending) {
                return answer;
            }
            assert!(start.elapsed() < Duration::from_secs(20), "no answer");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn said_not_realtime(&self) -> usize {
        self.news
            .iter()
            .filter(|w| **w == Warning::PluginsNotRealtime)
            .count()
    }

    /// Kills the plugin's sandbox host and runs until the session notices.
    fn crash(&mut self) {
        let monitor = self.session.plugin_monitor(self.device).unwrap();
        // SAFETY: plain syscall on a process this test started.
        assert_eq!(
            unsafe { libc::kill(monitor.pid() as libc::pid_t, libc::SIGKILL) },
            0
        );
        let start = Instant::now();
        while self.status() != Some(PluginStatus::Crashed) {
            assert!(start.elapsed() < Duration::from_secs(20), "crash unnoticed");
            self.run(BLOCK);
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Reloads the crashed plugin and runs until it is back.
    fn reload(&mut self) {
        assert!(self.session.reload_plugin(self.device));
        let start = Instant::now();
        while self.status() != Some(PluginStatus::Running) {
            assert!(start.elapsed() < Duration::from_secs(20), "no reload");
            self.run(BLOCK);
        }
    }

    /// Runs audio and ticks, as the app does, until `done` says so, within a generous time.
    fn run_until(&mut self, done: impl Fn(&Self) -> bool) {
        let start = Instant::now();
        while !done(self) {
            assert!(start.elapsed() < Duration::from_secs(60), "{:?}", self.news);
            self.run(BLOCK);
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn status(&self) -> Option<PluginStatus> {
        self.session.plugin_status(self.device)
    }

    /// Stores the plugins' states in the document, as the app does before saving.
    fn store_states(&mut self) -> usize {
        let states = self.session.plugin_states();
        let n = states.len();
        for s in states {
            self.doc
                .store_plugin_state(s.device, Some(s.state.unwrap()))
                .unwrap();
        }
        if n > 0 {
            self.sync();
        }
        n
    }
}

#[test]
fn a_plugin_device_loads_plays_and_takes_params() {
    let mut rig = Rig::new();
    assert_eq!(rig.status(), Some(PluginStatus::Running));
    assert!(
        rig.session.warnings().is_empty(),
        "{:?}",
        rig.session.warnings()
    );
    let params = rig.session.plugin_params(rig.device).unwrap();
    assert!(params.iter().any(|p| p.id == GAIN && p.name == "Gain"));
    rig.settles_at(LEVEL);

    let swaps = rig.session.controller().graphs_swapped();
    rig.doc
        .execute(SetParam {
            device: rig.device,
            param: GAIN,
            value: Some(0.5),
        })
        .unwrap();
    rig.sync();
    rig.settles_at(LEVEL * 0.5);
    assert_eq!(
        rig.session.controller().graphs_swapped(),
        swaps,
        "a param edit doesn't rebuild"
    );
    let value = rig.session.with_plugin(rig.device, |p| p.param_value(GAIN));
    assert_eq!(value, Some(0.5));
}

/// Ticks as the app's timer would until the plugin has loaded, within a generous time.
fn wait_until_running(rig: &mut Rig) {
    let mut loaded = false;
    let start = Instant::now();
    while rig.status() != Some(PluginStatus::Running) {
        assert!(
            start.elapsed() < Duration::from_secs(60),
            "the plugin did not arrive: {:?}",
            rig.status()
        );
        loaded |= rig.session.tick().plugins_loaded;
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(loaded, "the tick that took the plugin said so");
}

#[test]
fn a_plugin_loaded_in_the_background_joins_when_it_arrives() {
    let mut rig = Rig::loading_with(Box::new(loader().in_background()));
    // The sync did not wait for it: the device is bypassed meanwhile.
    assert_eq!(rig.status(), Some(PluginStatus::Loading));
    assert!(rig.session.plugin_params(rig.device).is_none());
    wait_until_running(&mut rig);
    let params = rig.session.plugin_params(rig.device).unwrap();
    assert!(params.iter().any(|p| p.id == GAIN && p.name == "Gain"));
    rig.settles_at(LEVEL);
    assert!(
        rig.session.warnings().is_empty(),
        "{:?}",
        rig.session.warnings()
    );
}

/// Holds background loads at a gate, and counts them, so a test decides when a plugin
/// arrives.
#[derive(Default)]
struct Gate {
    /// (the gate is open, loads that reached it, loads that are over)
    state: Mutex<(bool, usize, usize)>,
    moved: Condvar,
}

impl Gate {
    fn open(&self) {
        self.state.lock().unwrap().0 = true;
        self.moved.notify_all();
    }

    /// Waits until `enough` says so of (loads that reached the gate, loads that are over).
    fn wait_for(&self, enough: impl Fn(usize, usize) -> bool) {
        let state = self.state.lock().unwrap();
        let (state, timeout) = self
            .moved
            .wait_timeout_while(state, Duration::from_secs(60), |s| !enough(s.1, s.2))
            .unwrap();
        assert!(!timeout.timed_out(), "{:?}", *state);
    }

    fn reached(&self) -> usize {
        self.state.lock().unwrap().1
    }
}

/// A background loader whose loads wait at a [`Gate`].
struct GatedLoader(SandboxLoader, Arc<Gate>);

impl PluginLoader for GatedLoader {
    fn load(
        &mut self,
        format: &PluginFormatKind,
        id: &str,
        sample_rate: f64,
        max_frames: u32,
    ) -> Result<LoadedPlugin, daw_session::LoadError> {
        self.0.load(format, id, sample_rate, max_frames)
    }

    fn background(
        &self,
        format: &PluginFormatKind,
        id: &str,
        sample_rate: f64,
        max_frames: u32,
    ) -> Option<daw_session::LoadJob> {
        let (job, gate) = (
            self.0.background(format, id, sample_rate, max_frames)?,
            self.1.clone(),
        );
        Some(Box::new(move || {
            let mut state = gate.state.lock().unwrap();
            state.1 += 1;
            gate.moved.notify_all();
            drop(gate.moved.wait_while(state, |s| !s.0).unwrap());
            let loaded = job();
            gate.state.lock().unwrap().2 += 1;
            gate.moved.notify_all();
            loaded
        }))
    }
}

fn gated_rig() -> (Rig, Arc<Gate>) {
    let gate = Arc::new(Gate::default());
    let loader = GatedLoader(loader().in_background(), gate.clone());
    let rig = Rig::loading_with(Box::new(loader));
    (rig, gate)
}

#[test]
fn a_device_removed_while_its_plugin_loads_does_not_get_it() {
    let (mut rig, gate) = gated_rig();
    assert_eq!(rig.status(), Some(PluginStatus::Loading));
    // Under way, so it is not called off.
    gate.wait_for(|reached, _| reached == 1);
    rig.doc.execute(RemoveDevice::new(rig.device)).unwrap();
    rig.sync();
    assert_eq!(rig.status(), None, "the session waits for it no longer");
    gate.open();
    gate.wait_for(|_, over| over == 1);
    assert!(!rig.session.tick().plugins_loaded);
    assert_eq!(rig.status(), None);
    assert!(
        rig.session.warnings().is_empty(),
        "{:?}",
        rig.session.warnings()
    );
}

/// A project with many plugins starts a few hosts at a time.
#[test]
fn only_a_few_plugins_load_at_once() {
    let (mut rig, gate) = gated_rig();
    let more = daw_session::LOADS_AT_ONCE + 2;
    for index in 1..more {
        rig.doc
            .execute(AddDevice {
                track: rig.track,
                index,
                device: gain_plugin(),
            })
            .unwrap();
    }
    rig.sync();
    gate.wait_for(|reached, _| reached == daw_session::LOADS_AT_ONCE);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(gate.reached(), daw_session::LOADS_AT_ONCE);
    gate.open();
    let devices: Vec<_> = rig
        .doc
        .project()
        .track(rig.track)
        .unwrap()
        .devices
        .iter()
        .map(|d| d.id)
        .collect();
    assert_eq!(devices.len(), more);
    rig.run_until(|rig| {
        let running = |d: &DeviceId| rig.session.plugin_status(*d) == Some(PluginStatus::Running);
        devices.iter().all(running)
    });
}

/// Loads still in the queue when nobody waits for them are not started: a project closed
/// while its plugins load does not hold up the next one's.
#[test]
fn a_queued_load_that_is_no_longer_wanted_is_not_started() {
    let (mut rig, gate) = gated_rig();
    for index in 1..daw_session::LOADS_AT_ONCE + 2 {
        rig.doc
            .execute(AddDevice {
                track: rig.track,
                index,
                device: gain_plugin(),
            })
            .unwrap();
    }
    rig.sync();
    gate.wait_for(|reached, _| reached == daw_session::LOADS_AT_ONCE);
    rig.doc.execute(RemoveTrack::new(rig.track)).unwrap();
    rig.sync();
    gate.open();
    gate.wait_for(|_, over| over == daw_session::LOADS_AT_ONCE);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(gate.reached(), daw_session::LOADS_AT_ONCE);
}

/// Audio restarts while a plugin loads: the new session asks again and gets it.
#[test]
fn a_plugin_still_loading_when_audio_restarts_loads_for_the_new_session() {
    let (mut rig, gate) = gated_rig();
    rig.restart_audio();
    assert_eq!(rig.status(), Some(PluginStatus::Loading));
    gate.open();
    wait_until_running(&mut rig);
    rig.settles_at(LEVEL);
    assert!(rig.news.is_empty(), "{:?}", rig.news);
}

/// The scan's result arrives while the plugin is asked for: it loads all the same.
#[test]
fn a_background_loader_told_of_the_plugins_later_loads_them() {
    let mut rig = Rig::loading_with(Box::new(blind_loader_with(|c| c).in_background()));
    assert_eq!(rig.status(), Some(PluginStatus::Waiting));
    rig.session.set_known_plugins(&known_plugins());
    rig.sync();
    wait_until_running(&mut rig);
}

/// A scan that ends while a plugin loads may have found it somewhere else: it is loaded
/// again from what is known now.
#[test]
fn a_scan_that_ends_during_a_load_starts_the_load_again() {
    let (mut rig, gate) = gated_rig();
    gate.wait_for(|reached, _| reached == 1);
    rig.session.set_known_plugins(&known_plugins());
    rig.sync();
    gate.open();
    gate.wait_for(|reached, _| reached == 2);
    wait_until_running(&mut rig);
}

/// What a sync found in the rest of the project is not said again when a plugin arrives.
#[test]
fn a_plugin_that_arrives_does_not_repeat_the_projects_other_warnings() {
    let (mut rig, gate) = gated_rig();
    let missing = rig.dir.path().join("gone.wav");
    let clip = Clip::new("gone", TickTime(0), TickTime(PPQ), missing, SampleTime(0));
    rig.doc.execute(AddClip::new(rig.track, clip)).unwrap();
    rig.sync();
    assert_eq!(rig.session.warnings().len(), 1, "the missing file");
    gate.open();
    rig.run_until(|rig| rig.status() == Some(PluginStatus::Running));
    assert!(rig.news.is_empty(), "{:?}", rig.news);
}

/// A background loader whose loads panic while the switch is on.
struct PanickingLoader(SandboxLoader, Arc<AtomicBool>);

impl PluginLoader for PanickingLoader {
    fn load(
        &mut self,
        format: &PluginFormatKind,
        id: &str,
        sample_rate: f64,
        max_frames: u32,
    ) -> Result<LoadedPlugin, daw_session::LoadError> {
        self.0.load(format, id, sample_rate, max_frames)
    }

    fn background(
        &self,
        format: &PluginFormatKind,
        id: &str,
        sample_rate: f64,
        max_frames: u32,
    ) -> Option<daw_session::LoadJob> {
        let (job, panics) = (
            self.0.background(format, id, sample_rate, max_frames)?,
            self.1.clone(),
        );
        Some(Box::new(move || {
            assert!(!panics.load(Ordering::Relaxed), "the test's loader panics");
            job()
        }))
    }
}

/// A background load that fails is reported by the tick that finds out, and the threads
/// are there for the next load whatever a load did.
#[test]
fn a_background_load_that_fails_is_reported_and_others_still_load() {
    let panics = Arc::new(AtomicBool::new(true));
    let loader = PanickingLoader(loader().in_background(), panics.clone());
    let mut rig = Rig::loading_with(Box::new(loader));
    for index in 1..2 * daw_session::LOADS_AT_ONCE {
        rig.doc
            .execute(AddDevice {
                track: rig.track,
                index,
                device: gain_plugin(),
            })
            .unwrap();
    }
    rig.sync();
    let failed = |rig: &Rig| {
        let failed = |d: &Device| {
            matches!(
                rig.session.plugin_status(d.id),
                Some(PluginStatus::Failed(_))
            )
        };
        rig.doc
            .project()
            .track(rig.track)
            .unwrap()
            .devices
            .iter()
            .all(failed)
    };
    rig.run_until(failed);
    let reports = rig
        .news
        .iter()
        .filter(|w| matches!(w, Warning::PluginLoadFailed { .. }))
        .count();
    assert_eq!(reports, 2 * daw_session::LOADS_AT_ONCE, "{:?}", rig.news);

    panics.store(false, Ordering::Relaxed);
    // Failed loads are tried again when a scan ends.
    rig.session.set_known_plugins(&known_plugins());
    rig.sync();
    wait_until_running(&mut rig);
}

#[test]
fn plugin_params_follow_automation() {
    let mut rig = Rig::new();
    let mut lane = AutomationLane::new(AutomationTarget::DeviceParam {
        device: rig.device,
        param: GAIN,
    });
    lane.points.push(AutomationPoint {
        tick: TickTime(0),
        value: 0.25,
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
    rig.sync();
    rig.settles_at(LEVEL * 0.25);

    // Overwritten by hand for a while (touch write), then playing again: the
    // value from before the lane is still what it goes back to.
    let key = Session::device_key(rig.device);
    rig.session.set_suspended_lanes([id].into());
    rig.session.set_live_param(key, GAIN, Some(0.6)).unwrap();
    rig.sync();
    rig.settles_at(LEVEL * 0.6);
    rig.session.set_live_param(key, GAIN, None).unwrap();
    rig.session.set_suspended_lanes(Default::default());
    rig.sync();
    rig.settles_at(LEVEL * 0.25);

    // Without the lane, the plugin goes back to the value it had before.
    rig.doc
        .execute(daw_model::commands::RemoveLane::new(id))
        .unwrap();
    rig.sync();
    rig.settles_at(LEVEL);
    let value = rig.session.with_plugin(rig.device, |p| p.param_value(GAIN));
    assert_eq!(value, Some(1.0));
}

#[test]
fn plugin_state_saves_and_reloads_identically() {
    let mut rig = Rig::new();
    // Change the plugin behind the document's back, as its own editor would.
    let set = rig
        .session
        .with_plugin(rig.device, |p| p.load_state(&gain_state(0.75)));
    set.unwrap().unwrap();
    rig.settles_at(LEVEL * 0.75);
    let undo_steps = rig.doc.history().undo_len();
    assert_eq!(rig.store_states(), 1);
    assert_eq!(
        rig.doc.history().undo_len(),
        undo_steps,
        "the plugin's own change is no undo step"
    );

    assert_eq!(
        rig.store_states(),
        0,
        "stored states count as the document's"
    );
    let saved = rig.session.with_plugin(rig.device, |p| p.save_state());
    let saved = saved.unwrap().unwrap();

    let bundle = rig.dir.path().join("song");
    rig.doc.save_as(&bundle).unwrap();
    let doc = Document::open(&bundle).unwrap();
    let (track, device) = (rig.track, rig.device);
    let mut again = Rig::with_doc(doc, track, device, tempfile::tempdir().unwrap());
    drop(rig);
    assert_eq!(again.status(), Some(PluginStatus::Running));
    again.settles_at(LEVEL * 0.75);
    let reloaded = again.session.with_plugin(device, |p| p.save_state());
    assert_eq!(reloaded.unwrap().unwrap(), saved);
    assert_eq!(again.store_states(), 0);

    // Undoing the stored state puts the old one back into the plugin.
    let mut rig = again;
    rig.doc
        .execute(SetDevice {
            id: device,
            field: DeviceField::State(Some(gain_state(0.25).into())),
        })
        .unwrap();
    rig.sync();
    rig.settles_at(LEVEL * 0.25);
    rig.doc.undo().unwrap();
    rig.sync();
    rig.settles_at(LEVEL * 0.75);
}

#[test]
fn plugins_carry_over_to_a_new_session() {
    let mut rig = Rig::new();
    let set = rig
        .session
        .with_plugin(rig.device, |p| p.load_state(&gain_state(1.5)));
    set.unwrap().unwrap();
    rig.settles_at(LEVEL * 1.5);
    rig.restart_audio();
    assert_eq!(rig.status(), Some(PluginStatus::Running));
    rig.settles_at(LEVEL * 1.5);
}

/// A state the test plugin refuses: not its magic.
fn foreign_state() -> Vec<u8> {
    b"another version's state".to_vec()
}

fn is_rejection(w: &Warning) -> bool {
    matches!(w, Warning::DeviceStateRejected { device, .. } if device == "Gain")
}

/// A project whose plugin state the installed plugin refuses (another version's, say) keeps
/// that state through saves, exports and audio restarts: the plugin's defaults are not the
/// user's work.
#[test]
fn a_state_the_plugin_refuses_stays_in_the_document() {
    let rig = Rig::new();
    let (mut doc, track, device) = (rig.doc, rig.track, rig.device);
    doc.store_plugin_state(device, Some(foreign_state().into()))
        .unwrap();
    let mut rig = Rig::with_doc(doc, track, device, rig.dir);
    let state = |rig: &Rig| {
        let mut devices = rig.doc.project().all_tracks().flat_map(|t| &t.devices);
        devices.find(|d| d.id == device).unwrap().state.clone()
    };
    assert!(rig.session.warnings().iter().any(is_rejection));
    assert_eq!(rig.status(), Some(PluginStatus::Running));
    rig.settles_at(LEVEL);
    assert_eq!(rig.store_states(), 0, "nothing to store on save");
    assert!(rig.session.plugin_state(device).is_none(), "nor as an edit");

    // Audio restarts: the document's state is tried again, not the plugin's defaults.
    rig.restart_audio();
    assert!(rig.session.warnings().iter().any(is_rejection));
    assert_eq!(rig.store_states(), 0);
    assert_eq!(state(&rig), Some(foreign_state().into()));

    // Removed and brought back by undo: the same.
    rig.doc.execute(RemoveDevice::new(device)).unwrap();
    rig.sync();
    rig.doc.undo().unwrap();
    rig.sync();
    assert!(rig.session.warnings().iter().any(is_rejection));
    assert_eq!(rig.store_states(), 0);
    assert_eq!(state(&rig), Some(foreign_state().into()));

    // A change made in the plugin's editor is the user's, and is recorded as an edit. (Not
    // one reported in the tick after the refusal, which may be of the refused load.)
    rig.run(BLOCK);
    rig.session.open_plugin_editor(device, "Gain").unwrap();
    rig.reports_change();
    rig.record_state();
    assert_ne!(state(&rig), Some(foreign_state().into()));
    // Undoing it goes back to the refused state, which again stays.
    rig.doc.undo().unwrap();
    rig.sync();
    assert!(rig.session.warnings().iter().any(is_rejection));
    assert_eq!(rig.store_states(), 0);
    assert_eq!(state(&rig), Some(foreign_state().into()));

    // A state it takes ends that.
    rig.doc
        .execute(SetDevice {
            id: device,
            field: DeviceField::State(Some(gain_state(0.5).into())),
        })
        .unwrap();
    rig.sync();
    assert!(rig.session.warnings().is_empty());
    rig.settles_at(LEVEL * 0.5);
    let set = rig
        .session
        .with_plugin(device, |p| p.load_state(&gain_state(0.75)));
    set.unwrap().unwrap();
    assert_eq!(rig.store_states(), 1);
}

/// The test plugin, unable to save its state while the flag is set.
struct NoSave {
    inner: Box<dyn PluginInstance>,
    fail: Arc<AtomicBool>,
}

impl Node for NoSave {
    fn ports(&self) -> PortLayout {
        self.inner.ports()
    }
    fn prepare(&mut self, sample_rate: f64, max_frames: u32) {
        self.inner.prepare(sample_rate, max_frames);
    }
    fn process(&mut self, ctx: &mut ProcessContext) {
        self.inner.process(ctx);
    }
    fn latency(&self) -> u32 {
        self.inner.latency()
    }
    fn reset(&mut self) {
        self.inner.reset();
    }
}

impl PluginInstance for NoSave {
    fn descriptor(&self) -> &PluginDescriptor {
        self.inner.descriptor()
    }
    fn params(&self) -> Vec<ParamInfo> {
        self.inner.params()
    }
    fn param_value(&self, id: u32) -> f64 {
        self.inner.param_value(id)
    }
    fn save_state(&mut self) -> Result<Vec<u8>, PluginError> {
        if self.fail.load(Ordering::Relaxed) {
            return Err(PluginError::State("no".into()));
        }
        self.inner.save_state()
    }
    fn load_state(&mut self, data: &[u8]) -> Result<(), PluginError> {
        self.inner.load_state(data)
    }
    fn has_editor(&self) -> bool {
        false
    }
    fn open_editor(&mut self) -> Result<(), PluginError> {
        Err(PluginError::Editor("none".into()))
    }
    fn close_editor(&mut self) {}
    fn on_main_thread(&mut self) {
        self.inner.on_main_thread();
    }
}

struct NoSaveLoader(SandboxLoader, Arc<AtomicBool>);

impl PluginLoader for NoSaveLoader {
    fn load(
        &mut self,
        format: &PluginFormatKind,
        id: &str,
        sample_rate: f64,
        max_frames: u32,
    ) -> Result<LoadedPlugin, daw_session::LoadError> {
        let loaded = self.0.load(format, id, sample_rate, max_frames)?;
        Ok(LoadedPlugin {
            instance: Box::new(NoSave {
                inner: loaded.instance,
                fail: self.1.clone(),
            }),
            monitor: loaded.monitor,
        })
    }
}

/// A plugin that will not hand over its state when audio restarts or its device is removed
/// comes back from the document's state: the user is told what was lost.
#[test]
fn a_state_lost_to_a_restart_or_removal_is_reported() {
    let fail = Arc::new(AtomicBool::new(false));
    let rig = Rig::new();
    let (doc, track, device) = (rig.doc, rig.track, rig.device);
    let loader = NoSaveLoader(loader(), fail.clone());
    let mut rig = Rig::with_loader(doc, track, device, rig.dir, Box::new(loader));
    let set = rig
        .session
        .with_plugin(device, |p| p.load_state(&gain_state(0.75)));
    set.unwrap().unwrap();
    rig.settles_at(LEVEL * 0.75);
    let not_saved = [Warning::PluginStateNotSaved {
        device: "Gain".into(),
        detail: "state: no".into(),
    }];

    fail.store(true, Ordering::Relaxed);
    rig.restart_audio();
    assert_eq!(rig.session.warnings(), &not_saved);
    rig.settles_at(LEVEL);
    rig.sync();
    assert!(rig.session.warnings().is_empty(), "said once");

    let set = rig
        .session
        .with_plugin(device, |p| p.load_state(&gain_state(0.75)));
    set.unwrap().unwrap();
    rig.settles_at(LEVEL * 0.75);
    rig.doc.execute(RemoveDevice::new(device)).unwrap();
    rig.sync();
    assert_eq!(rig.session.warnings(), &not_saved);
    fail.store(false, Ordering::Relaxed);
    rig.doc.undo().unwrap();
    rig.sync();
    assert!(rig.session.warnings().is_empty());
    // Back from the document's state, as the warning said.
    rig.settles_at(LEVEL);
}

#[test]
fn a_crashed_plugin_is_reported_bypassed_and_reloaded() {
    let mut rig = Rig::new();
    rig.doc
        .execute(SetParam {
            device: rig.device,
            param: GAIN,
            value: Some(0.5),
        })
        .unwrap();
    rig.sync();
    rig.settles_at(LEVEL * 0.5);

    rig.crash();
    assert!(
        rig.news
            .iter()
            .any(|w| matches!(w, Warning::PluginCrashed { device, plugin } if device == "Gain" && plugin == ID)),
        "{:?}",
        rig.news
    );
    // Bypassed: the signal goes through untouched.
    rig.settles_at(LEVEL);
    assert_eq!(rig.session.with_plugin(rig.device, |_| ()), None);

    rig.reload();
    rig.settles_at(LEVEL * 0.5);
}

/// Hosts that ask for real-time priority and cannot get it: no `CAP_SYS_NICE`, no
/// `RLIMIT_RTPRIO`, and no D-Bus to reach RealtimeKit or the portal through. Whatever this
/// machine would grant.
fn refused_real_time(mut config: SandboxConfig) -> SandboxConfig {
    let (_, host) = binaries();
    let nowhere = "unix:path=/nonexistent/kadence-test-bus";
    let mut args: Vec<OsString> = vec![
        format!("DBUS_SYSTEM_BUS_ADDRESS={nowhere}").into(),
        format!("DBUS_SESSION_BUS_ADDRESS={nowhere}").into(),
        "prlimit".into(),
        "--rtprio=0:0".into(),
        "--".into(),
    ];
    // SAFETY: plain syscall wrapper.
    if unsafe { libc::geteuid() } == 0 {
        // Root may raise priorities whatever its limit says, unless it gives that up.
        args.extend([
            "setpriv".into(),
            "--bounding-set=-sys_nice".into(),
            "--".into(),
        ]);
    }
    args.push(host.into());
    config.launcher = HostLauncher::new("env", args);
    config.rt_priority = Some(1);
    config
}

/// A host refused real-time priority, with no other host granted it, is said once: it is
/// about the system, not one plugin, so the next session does not say it again.
#[test]
fn a_host_refused_real_time_priority_is_reported_once() {
    let mut rig = Rig::loading_with(Box::new(loader_with(refused_real_time)));
    assert_eq!(rig.realtime_answer(), Realtime::Refused);
    assert_eq!(rig.said_not_realtime(), 1);

    rig.restart_audio();
    assert_eq!(rig.realtime_answer(), Realtime::Refused);
    rig.run(BLOCK * 8);
    assert_eq!(rig.said_not_realtime(), 1);
}

/// A plugin that does not ask for real-time priority is not refused it.
#[test]
fn a_host_that_does_not_ask_for_real_time_priority_says_nothing() {
    let mut rig = Rig::new();
    rig.settles_at(LEVEL);
    assert_eq!(rig.session.plugin_realtime(rig.device), Some(Realtime::Off));
    assert_eq!(rig.said_not_realtime(), 0);
}

/// A crashed plugin's sandbox remembers the state it last saved or loaded; an audio restart
/// carries that over like a running plugin's.
#[test]
fn a_crashed_plugins_state_carries_over_to_a_new_session() {
    let mut rig = Rig::new();
    let set = rig
        .session
        .with_plugin(rig.device, |p| p.load_state(&gain_state(0.75)));
    set.unwrap().unwrap();
    rig.settles_at(LEVEL * 0.75);
    rig.crash();
    rig.restart_audio();
    assert!(rig.session.warnings().is_empty());
    rig.settles_at(LEVEL * 0.75);
    assert_eq!(rig.store_states(), 1, "newer than the document's");
}

/// A state the document gets while the plugin's host is down is only remembered for the
/// reload. If the reloaded plugin then refuses it, that is found out and the state stays.
#[test]
fn a_state_refused_after_a_reload_stays_in_the_document() {
    let mut rig = Rig::new();
    rig.crash();
    rig.doc
        .execute(SetDevice {
            id: rig.device,
            field: DeviceField::State(Some(foreign_state().into())),
        })
        .unwrap();
    rig.sync();
    assert!(rig.session.warnings().is_empty(), "not known yet");
    rig.reload();
    rig.news.clear();
    let start = Instant::now();
    while !rig.news.iter().any(is_rejection) {
        assert!(start.elapsed() < Duration::from_secs(20), "{:?}", rig.news);
        rig.run(BLOCK);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(rig.store_states(), 0);
    let mut devices = rig.doc.project().all_tracks().flat_map(|t| &t.devices);
    let device = devices.find(|d| d.id == rig.device).unwrap();
    assert_eq!(device.state, Some(foreign_state().into()));
}

#[test]
fn a_missing_plugin_is_reported_and_bypassed() {
    let mut rig = Rig::new();
    let mut missing = gain_plugin();
    missing.name = "Lost".into();
    missing.source = DeviceSource::Plugin {
        format: PluginFormatKind::Clap,
        id: "org.example.nowhere".into(),
    };
    let lost = missing.id;
    rig.doc
        .execute(AddDevice {
            track: rig.track,
            index: 1,
            device: missing,
        })
        .unwrap();
    rig.sync();
    assert_eq!(
        rig.session.warnings(),
        &[Warning::PluginMissing {
            device: "Lost".into(),
            plugin: "org.example.nowhere".into()
        }]
    );
    assert_eq!(rig.session.plugin_status(lost), Some(PluginStatus::Missing));
    // The gain before it still plays; the missing one passes its signal on.
    rig.settles_at(LEVEL);
    // Not tried again on every sync.
    rig.doc
        .execute(SetParam {
            device: rig.device,
            param: GAIN,
            value: Some(0.5),
        })
        .unwrap();
    rig.sync();
    assert!(rig.session.warnings().is_empty());
    rig.settles_at(LEVEL * 0.5);
}

#[test]
fn without_a_loader_plugins_are_bypassed() {
    let mut rig = Rig::new();
    rig.session.set_plugin_loader(None);
    // Loaded plugins stay; a new device can't load.
    let mut other = gain_plugin();
    other.name = "Other".into();
    let other_id = other.id;
    rig.doc
        .execute(AddDevice {
            track: rig.track,
            index: 1,
            device: other,
        })
        .unwrap();
    rig.sync();
    assert_eq!(
        rig.session.plugin_status(other_id),
        Some(PluginStatus::NoLoader)
    );
    assert!(matches!(
        rig.session.warnings(),
        [Warning::PluginNotLoaded { .. }]
    ));
    rig.settles_at(LEVEL);
}

#[test]
fn the_catalog_scans_added_folders_in_the_background() {
    let (plugins, _) = binaries();
    let dir = tempfile::tempdir().unwrap();
    let cache = dir.path().join("cache").join("plugins.json");
    let mut catalog = catalog(vec![plugins.clone()], cache.clone());
    assert!(!catalog.has_scanned() && catalog.progress().is_none());

    let revision = catalog.revision();
    catalog.scan(false);
    assert!(catalog.is_scanning() && catalog.progress().is_some());
    // Asked again while it runs: queued, not started twice.
    catalog.scan(false);
    finish_scan(&mut catalog);
    assert!(catalog.has_scanned());
    assert!(catalog.revision() > revision);
    assert!(catalog.failed().is_empty(), "{:?}", catalog.failed());
    let found = catalog
        .find(&PluginFormatKind::Clap, ID)
        .expect("the test plugin is listed");
    assert!(!found.is_instrument);
    assert!(found.path.starts_with(plugins));
    assert!(cache.is_file(), "results are cached");

    let effects = Filter {
        text: "gain".into(),
        kind: Some(PluginKind::Effect),
        ..Default::default()
    };
    assert_eq!(catalog.filtered(&effects).count(), 1);
    let instruments = Filter {
        kind: Some(PluginKind::Instrument),
        ..Default::default()
    };
    assert_eq!(catalog.filtered(&instruments).count(), 0);

    // The same plugins again: the list counts as unchanged.
    let list = catalog.list_revision();
    catalog.scan(false);
    finish_scan(&mut catalog);
    assert_eq!(catalog.list_revision(), list);

    // Without the folder the plugin is gone, even though the cache still has it.
    catalog.set_extra_folders(vec![]);
    catalog.scan(true);
    finish_scan(&mut catalog);
    assert!(catalog.plugins().is_empty());
    assert_ne!(catalog.list_revision(), list);
}

/// Adds a second test-gain device to the rig's track.
fn add_second_gain(rig: &mut Rig) -> DeviceId {
    let mut second = gain_plugin();
    second.name = "Second".into();
    let id = second.id;
    rig.doc
        .execute(AddDevice {
            track: rig.track,
            index: 1,
            device: second,
        })
        .unwrap();
    id
}

#[test]
fn a_plugin_waits_for_the_first_scan_and_loads_when_it_is_found() {
    let mut rig = Rig::new();
    // A loader looks nowhere by itself. Until a scan's result arrives it cannot say that a
    // plugin is missing, so the device waits and nothing is reported.
    rig.session
        .set_plugin_loader(Some(Box::new(blind_loader_with(|c| c))));
    let second = add_second_gain(&mut rig);
    rig.sync();
    assert_eq!(
        rig.session.plugin_status(second),
        Some(PluginStatus::Waiting)
    );
    assert!(rig.session.warnings().is_empty());

    // A scan that did not find it: now it is known to be missing.
    rig.session.set_known_plugins(&[]);
    rig.sync();
    assert_eq!(
        rig.session.plugin_status(second),
        Some(PluginStatus::Missing)
    );
    assert!(matches!(
        rig.session.warnings(),
        [Warning::PluginMissing { .. }, ..]
    ));

    let (plugins, _) = binaries();
    let dir = tempfile::tempdir().unwrap();
    let mut catalog = catalog(vec![plugins.clone()], dir.path().join("plugins.json"));
    catalog.scan(false);
    finish_scan(&mut catalog);
    rig.session.set_known_plugins(catalog.plugins());
    rig.sync();
    assert_eq!(
        rig.session.plugin_status(second),
        Some(PluginStatus::Running)
    );
    // Two gains of 1 in a row.
    rig.settles_at(LEVEL);
}

#[test]
fn a_plugin_that_failed_to_load_is_tried_again_when_a_scan_finds_it_elsewhere() {
    let mut rig = Rig::new();
    // The scan's list is from before the bundle moved.
    let mut stale = known_plugins();
    for d in &mut stale {
        d.path = "/gone/test-gain.clap".into();
    }
    rig.session.set_known_plugins(&stale);
    let second = add_second_gain(&mut rig);
    rig.sync();
    assert!(matches!(
        rig.session.plugin_status(second),
        Some(PluginStatus::Failed(_))
    ));

    rig.session.set_known_plugins(&known_plugins());
    rig.sync();
    assert_eq!(
        rig.session.plugin_status(second),
        Some(PluginStatus::Running)
    );
    rig.settles_at(LEVEL);
}

#[test]
fn document_params_apply_on_top_of_a_loaded_state() {
    let mut rig = Rig::new();
    rig.doc
        .execute(SetParam {
            device: rig.device,
            param: GAIN,
            value: Some(1.5),
        })
        .unwrap();
    rig.sync();
    rig.settles_at(LEVEL * 1.5);
    // A state edit sets the plugin's gain, then the document's param goes on top again,
    // as when the project loads.
    rig.doc
        .execute(SetDevice {
            id: rig.device,
            field: DeviceField::State(Some(gain_state(0.25).into())),
        })
        .unwrap();
    rig.sync();
    rig.settles_at(LEVEL * 1.5);
    rig.doc
        .execute(SetParam {
            device: rig.device,
            param: GAIN,
            value: Some(0.5),
        })
        .unwrap();
    rig.sync();
    rig.settles_at(LEVEL * 0.5);
}

#[test]
fn undoing_a_device_removal_brings_its_plugin_back_as_it_was() {
    let mut rig = Rig::new();
    let set = rig
        .session
        .with_plugin(rig.device, |p| p.load_state(&gain_state(0.75)));
    set.unwrap().unwrap();
    rig.settles_at(LEVEL * 0.75);
    rig.doc.execute(RemoveDevice::new(rig.device)).unwrap();
    rig.sync();
    rig.settles_at(LEVEL);
    assert_eq!(rig.status(), None);
    rig.doc.undo().unwrap();
    rig.sync();
    rig.settles_at(LEVEL * 0.75);
}

#[test]
fn an_editor_change_becomes_an_undo_step() {
    let mut rig = Rig::new();
    assert!(rig.session.plugin_has_editor(rig.device));
    assert!(!rig.session.plugin_editor_open(rig.device));
    rig.session
        .open_plugin_editor(rig.device, "Gain — Audio 1")
        .expect("open the editor");
    assert!(rig.session.plugin_editor_open(rig.device));
    // Opening an open editor again changes nothing.
    rig.session
        .open_plugin_editor(rig.device, "Gain — Audio 1")
        .unwrap();
    // The test plugin says its state changed when its editor shows.
    rig.reports_change();
    rig.record_state();
    assert_eq!(
        rig.session.plugin_state(rig.device).map(|s| s.is_ok()),
        None
    );

    // The user turns the gain down in the editor. (A load is no report of the plugin's own;
    // showing the test plugin's editor again is.)
    let set = rig
        .session
        .with_plugin(rig.device, |p| p.load_state(&gain_state(0.5)));
    set.unwrap().unwrap();
    rig.settles_at(LEVEL * 0.5);
    rig.session.open_plugin_editor(rig.device, "Gain").unwrap();
    rig.reports_change();
    let steps = rig.doc.history().undo_len();
    rig.record_state();
    assert_eq!(rig.doc.history().undo_len(), steps + 1);
    // The plugin is not handed its own state back.
    rig.settles_at(LEVEL * 0.5);
    assert_eq!(
        rig.session.plugin_state(rig.device).map(|s| s.is_ok()),
        None
    );

    // Undo puts the plugin back to where the editor started.
    rig.doc.undo().unwrap();
    rig.sync();
    rig.settles_at(LEVEL);
    rig.doc.redo().unwrap();
    rig.sync();
    rig.settles_at(LEVEL * 0.5);
}

#[test]
fn closing_the_editor_is_no_change() {
    let mut rig = Rig::new();
    rig.session.open_plugin_editor(rig.device, "Gain").unwrap();
    rig.reports_change();
    // The host sets a parameter while the editor is open, then the user closes it.
    rig.doc
        .execute(SetParam {
            device: rig.device,
            param: GAIN,
            value: Some(0.5),
        })
        .unwrap();
    rig.sync();
    rig.settles_at(LEVEL * 0.5);
    let closed = rig
        .session
        .with_plugin(rig.device, |p| p.load_state(b"DAWC"));
    closed.unwrap().unwrap();
    // The sandbox host notices at its own pace.
    let start = Instant::now();
    while rig.session.plugin_editor_open(rig.device) {
        assert!(start.elapsed() < Duration::from_secs(20), "close unnoticed");
        rig.run(BLOCK);
        std::thread::sleep(Duration::from_millis(5));
    }
    rig.run(BLOCK * 8);
    assert!(rig.changed.is_empty(), "{:?}", rig.changed);
}

#[test]
fn an_open_editor_opens_again_after_audio_restarts() {
    let mut rig = Rig::new();
    rig.session
        .open_plugin_editor(rig.device, "Gain — Audio 1")
        .unwrap();
    let plugins = rig.session.take_plugins();
    let (mut session, proc) = Session::new(config());
    session.media_mut().set_memory_limit(60.0);
    session.set_plugins(plugins);
    rig.session = session;
    rig.proc = proc;
    rig.sync();
    rig.session.play().unwrap();
    assert_eq!(rig.status(), Some(PluginStatus::Running));
    assert!(rig.session.plugin_editor_open(rig.device));
}

#[test]
fn removing_the_device_closes_its_editor() {
    let mut rig = Rig::new();
    rig.session.open_plugin_editor(rig.device, "Gain").unwrap();
    rig.doc.execute(RemoveDevice::new(rig.device)).unwrap();
    rig.sync();
    assert!(!rig.session.plugin_editor_open(rig.device));
    assert!(!rig.session.plugin_has_editor(rig.device));
    // Undo brings the device back with its editor closed.
    rig.doc.undo().unwrap();
    rig.sync();
    rig.settles_at(LEVEL);
    assert!(!rig.session.plugin_editor_open(rig.device));
    assert!(rig.session.open_plugin_editor(rig.device, "Gain").is_ok());
}

#[test]
fn a_crashed_plugin_has_no_editor_to_open() {
    let mut rig = Rig::new();
    rig.session.open_plugin_editor(rig.device, "Gain").unwrap();
    let pid = rig.session.plugin_monitor(rig.device).unwrap().pid();
    // SAFETY: plain syscall on a process this test started.
    assert_eq!(unsafe { libc::kill(pid as libc::pid_t, libc::SIGKILL) }, 0);
    let start = Instant::now();
    // The tick that finds the crash says the status changed, and so does
    // the one that finds the plugin back: an app showing the status reads
    // it again then.
    while rig.status() != Some(PluginStatus::Crashed) {
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "crash not noticed"
        );
        rig.run(BLOCK);
    }
    assert_eq!(rig.status_changes, 1, "the crash is told once");
    assert!(!rig.session.plugin_editor_open(rig.device));
    assert!(rig.session.open_plugin_editor(rig.device, "Gain").is_err());
    // A reload opens the editor again.
    assert!(rig.session.reload_plugin(rig.device));
    while rig.status() != Some(PluginStatus::Running) {
        assert!(start.elapsed() < Duration::from_secs(20), "not reloaded");
        rig.run(BLOCK);
    }
    assert_eq!(rig.status_changes, 2, "and so is the reload");
    assert!(rig.session.plugin_editor_open(rig.device));
}

/// Renders bar 1 of `rig`'s project offline, loading plugins with `loader`.
fn export_bar(
    rig: &mut Rig,
    loader: Option<Box<dyn daw_session::PluginLoader>>,
) -> (Vec<f32>, Vec<Warning>) {
    let mut out = Vec::new();
    let warnings = try_export(rig, loader, 4 * PPQ, |planes| {
        out.extend_from_slice(planes[0]);
    })
    .unwrap();
    (out, warnings)
}

fn try_export(
    rig: &mut Rig,
    loader: Option<Box<dyn daw_session::PluginLoader>>,
    ticks: i64,
    mut sink: impl FnMut(&[&[f32]]),
) -> Result<Vec<Warning>, daw_session::export::ExportError> {
    use daw_session::export::{Progress, RenderSettings, render};
    render(
        &rig.doc.snapshot(),
        Some(rig.dir.path().to_path_buf()),
        loader,
        &RenderSettings {
            start: TickTime(0),
            end: TickTime(ticks),
            tail_seconds: 0.0,
            sample_rate: RATE as u32,
        },
        &Progress::default(),
        |planes| {
            sink(planes);
            Ok(())
        },
    )
}

/// Loads through a [`SandboxLoader`], keeping each sandbox host's pid.
struct PidLoader(SandboxLoader, std::sync::Arc<std::sync::Mutex<Vec<u32>>>);

impl daw_session::PluginLoader for PidLoader {
    fn load(
        &mut self,
        format: &PluginFormatKind,
        id: &str,
        sample_rate: f64,
        max_frames: u32,
    ) -> Result<daw_session::LoadedPlugin, daw_session::LoadError> {
        let loaded = self.0.load(format, id, sample_rate, max_frames)?;
        if let Some(m) = &loaded.monitor {
            self.1.lock().unwrap().push(m.pid());
        }
        Ok(loaded)
    }
}

#[test]
fn exports_play_plugins_with_their_stored_state() {
    let mut rig = Rig::new();
    rig.doc
        .store_plugin_state(rig.device, Some(gain_state(0.5).into()))
        .unwrap();

    let (out, warnings) = export_bar(&mut rig, Some(Box::new(export_loader())));
    assert!(warnings.is_empty(), "{warnings:?}");
    // Two seconds at 120 bpm through the plugin at its stored gain. The plugin
    // reports 32 samples of latency but doesn't delay, so the export, which
    // compensates for it, starts 32 samples into the clip's 64-sample fade-in
    // and ends with 32 samples of silence.
    let latency = 32; // daw_clap_test_plugin::LATENCY
    assert_eq!(out.len(), 2 * RATE as usize);
    let body = &out[latency..out.len() - latency];
    let worst = body
        .iter()
        .fold(0.0f32, |m, s| m.max((s - LEVEL * 0.5).abs()));
    assert!(
        worst < 1e-5,
        "export strays {worst} from the plugin's output"
    );
    assert!(out[out.len() - latency..].iter().all(|&s| s == 0.0));

    // Without a loader the device is bypassed, and the export says so.
    let (out, warnings) = export_bar(&mut rig, None);
    assert!(
        matches!(warnings.as_slice(), [Warning::PluginNotLoaded { .. }]),
        "{warnings:?}"
    );
    // Past the clip's fade-in, the clip as it is.
    assert!(out[64..].iter().all(|s| (s - LEVEL).abs() < 1e-5));
}

#[test]
fn a_plugin_crashing_mid_export_fails_it() {
    use daw_session::export::ExportError;
    let mut rig = Rig::new();
    let pids = std::sync::Arc::default();
    let loader = PidLoader(export_loader(), std::sync::Arc::clone(&pids));
    let mut blocks = 0;
    let result = try_export(&mut rig, Some(Box::new(loader)), 16 * PPQ, |_| {
        blocks += 1;
        if blocks == 1 {
            let pid = pids.lock().unwrap()[0];
            // SAFETY: plain syscall on a process this test started.
            assert_eq!(unsafe { libc::kill(pid as libc::pid_t, libc::SIGKILL) }, 0);
            std::thread::sleep(Duration::from_millis(200));
        }
    });
    // Never a file quietly missing the plugin.
    assert!(
        matches!(
            result,
            Err(ExportError::PluginCrashed(ref d)) if d == "Gain"
        ) || matches!(result, Err(ExportError::PluginTooSlow(_))),
        "{result:?}"
    );
}

/// A step lane holding the test plugin's gain at `value`, added to the rig.
fn gain_lane(rig: &mut Rig, value: f64) -> daw_model::LaneId {
    let mut lane = AutomationLane::new(AutomationTarget::DeviceParam {
        device: rig.device,
        param: GAIN,
    });
    lane.points.push(AutomationPoint {
        tick: TickTime(0),
        value,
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
    rig.sync();
    id
}

fn remove_lane(rig: &mut Rig, id: daw_model::LaneId) {
    rig.doc
        .execute(daw_model::commands::RemoveLane::new(id))
        .unwrap();
    rig.sync();
}

#[test]
fn a_removed_lane_goes_back_after_a_save_moves_the_project() {
    let mut rig = Rig::new();
    let id = gain_lane(&mut rig, 0.25);
    rig.settles_at(LEVEL * 0.25);
    // Saving a new project moves its root, which rebuilds everything.
    let saved = rig.dir.path().join("saved");
    std::fs::create_dir_all(&saved).unwrap();
    rig.session.set_root(Some(saved));
    rig.sync();
    rig.settles_at(LEVEL * 0.25);
    remove_lane(&mut rig, id);
    rig.settles_at(LEVEL);
}

#[test]
fn a_lane_written_by_hand_goes_back_to_the_value_before_the_take() {
    let mut rig = Rig::new();
    // A take with no lane yet holds the gain while the knob moves...
    let key = Session::device_key(rig.device);
    rig.session.set_live_param(key, GAIN, Some(0.4)).unwrap();
    rig.session.set_live_param(key, GAIN, Some(0.6)).unwrap();
    rig.settles_at(LEVEL * 0.6);
    // ...and ends as a lane in the document.
    rig.session.set_live_param(key, GAIN, None).unwrap();
    let id = gain_lane(&mut rig, 0.25);
    rig.settles_at(LEVEL * 0.25);
    remove_lane(&mut rig, id);
    rig.settles_at(LEVEL);
}

#[test]
fn a_state_loaded_under_a_lane_is_what_removing_it_goes_back_to() {
    let mut rig = Rig::new();
    let id = gain_lane(&mut rig, 0.25);
    rig.settles_at(LEVEL * 0.25);
    // A preset loaded while the lane plays (or an undone state change).
    rig.doc
        .execute(SetDevice {
            id: rig.device,
            field: DeviceField::State(Some(gain_state(0.75).into())),
        })
        .unwrap();
    rig.sync();
    rig.settles_at(LEVEL * 0.25);
    remove_lane(&mut rig, id);
    rig.settles_at(LEVEL * 0.75);
}
