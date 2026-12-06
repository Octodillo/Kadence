//! Runs the `daw-clap-test-plugin` CLAP in a sandbox host process and checks that it processes
//! like an in-process plugin, and that killing or freezing the host leaves us running and able
//! to reload it.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use daw_core::event::{Event, EventKind, EventList};
use daw_core::node::{Node, ProcessContext, TransportState};
use daw_core::plugin::{
    PluginDescriptor, PluginError, PluginFormat, PluginFormatKind, PluginInstance,
};
use daw_plugin_host::{
    CrashReason, HostLauncher, LoadCancel, Realtime, SandboxConfig, SandboxFormat, SandboxStatus,
    SandboxedInstance,
};
use daw_test_support::no_alloc::assert_no_alloc;

daw_test_support::install_checker!();

const ID: &str = "org.daw.test.gain";
const GAIN: u32 = 1;
const LAST_NOTE: u32 = 2;
const SR: f64 = 48_000.0;
const MAX: u32 = 256;

/// Builds the test plugin in its own target directory and returns a `.clap` copy of it, made
/// once per test process.
fn test_plugin() -> PathBuf {
    static PATH: OnceLock<PathBuf> = OnceLock::new();
    PATH.get_or_init(|| {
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
        assert!(status.success(), "building the test plugin failed");
        let lib = target.join("debug").join("libdaw_clap_test_plugin.so");
        let clap = target.join(format!("daw-sandbox-test-{}.clap", std::process::id()));
        std::fs::copy(&lib, &clap).expect("copy the test plugin");
        clap
    })
    .clone()
}

fn config() -> SandboxConfig {
    let mut config = SandboxConfig::new(HostLauncher::new(
        env!("CARGO_BIN_EXE_daw-plugin-host"),
        Vec::<String>::new(),
    ));
    // CI machines are slow and the host is a debug build: be generous per cycle, except where
    // a test is about timing.
    config.process_timeout = Some(Duration::from_secs(5));
    config.rt_priority = None;
    config
}

fn format() -> SandboxFormat {
    SandboxFormat::new(PluginFormatKind::Clap, vec![], config())
}

fn descriptor() -> PluginDescriptor {
    let mut found = format()
        .scan(&test_plugin())
        .expect("the test plugin loads")
        .plugins;
    assert_eq!(found.len(), 1, "one plugin in the test bundle");
    found.remove(0)
}

fn instance_with(config: SandboxConfig) -> SandboxedInstance {
    SandboxedInstance::new(descriptor(), config, SR, MAX).expect("instantiate in the sandbox")
}

fn instance() -> SandboxedInstance {
    instance_with(config())
}

/// Runs one block of `frames` stereo frames with every input sample set to `level`.
fn run(
    plugin: &mut dyn PluginInstance,
    frames: usize,
    level: f32,
    events: &[Event],
) -> ([Vec<f32>; 2], Vec<Event>) {
    let input = vec![level; frames];
    let mut left = vec![f32::NAN; frames];
    let mut right = vec![f32::NAN; frames];
    let mut events_in = EventList::with_capacity(64);
    for e in events {
        events_in.push(*e).unwrap();
    }
    let mut events_out = EventList::with_capacity(64);
    let transport = TransportState {
        playing: true,
        bpm: 120.0,
        sample_rate: SR,
        ..TransportState::default()
    };
    {
        let audio_in = [&input[..], &input[..]];
        let mut audio_out = [&mut left[..], &mut right[..]];
        let mut ctx = ProcessContext {
            frames: u32::try_from(frames).unwrap(),
            transport: &transport,
            audio_in: &audio_in,
            audio_out: &mut audio_out,
            events_in: &events_in,
            events_out: &mut events_out,
        };
        plugin.process(&mut ctx);
    }
    let out = events_out.iter().copied().collect();
    ([left, right], out)
}

fn param(param: u32, value: f64, frame: u32) -> Event {
    Event {
        frame,
        kind: EventKind::ParamValue { param, value },
    }
}

fn signal(pid: u32, sig: libc::c_int) {
    // SAFETY: plain syscall on a process this test started.
    assert_eq!(unsafe { libc::kill(pid as libc::pid_t, sig) }, 0);
}

/// Whether every thread of `pid` is stopped (state `T` in `/proc`).
fn stopped(pid: u32) -> bool {
    let Ok(tasks) = std::fs::read_dir(format!("/proc/{pid}/task")) else {
        return false;
    };
    tasks.flatten().all(|t| {
        std::fs::read_to_string(t.path().join("stat")).is_ok_and(|stat| {
            stat.rsplit_once(") ")
                .is_some_and(|(_, rest)| rest.starts_with('T'))
        })
    })
}

fn wait_for(what: &str, timeout: Duration, mut done: impl FnMut() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < timeout, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn scanning_through_the_host_describes_the_plugin() {
    let d = descriptor();
    assert_eq!(d.format, PluginFormatKind::Clap);
    assert_eq!(d.id, ID);
    assert_eq!(d.ports, (2, 2));
    // A bundle that does not load says why.
    match format().scan(Path::new("/nonexistent.clap")) {
        Err(PluginError::Load(why)) => assert!(why.contains("/nonexistent.clap"), "{why}"),
        other => panic!("expected a load error, got {other:?}"),
    }
}

#[test]
fn reports_ports_params_and_latency_from_the_host() {
    let plugin = instance();
    let ports = plugin.ports();
    assert_eq!((ports.audio_in, ports.audio_out), (2, 2));
    assert!(ports.event_in && ports.event_out);
    assert_eq!(plugin.latency(), 32);
    let params = plugin.params();
    assert_eq!(params.len(), 2);
    let gain = params.iter().find(|p| p.id == GAIN).unwrap();
    assert_eq!((gain.min, gain.max, gain.default), (0.0, 2.0, 1.0));
    assert!(plugin.has_editor());
    assert_eq!(plugin.descriptor().id, ID);
    let monitor = plugin.monitor();
    assert_eq!(monitor.status(), SandboxStatus::Running);
    assert_ne!(monitor.pid(), std::process::id());
}

/// Pumps `plugin` until `done` holds, for what the host reports at its own pace.
fn pump_until(
    plugin: &mut SandboxedInstance,
    mut done: impl FnMut(&mut SandboxedInstance) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        plugin.on_main_thread();
        if done(plugin) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn opens_the_editor_in_the_host_and_hears_about_it() {
    let mut plugin = instance();
    assert!(!plugin.is_editor_open());
    plugin.set_editor_title("DAW Test Gain — Bass");
    plugin.open_editor().expect("open the editor");
    assert!(plugin.is_editor_open());
    // The test plugin marks its state dirty when its editor shows.
    pump_until(&mut plugin, |p| p.take_state_changed());
    assert!(plugin.is_editor_open(), "the host still has it open");
    // The user closes its window.
    plugin.load_state(b"DAWC").unwrap();
    pump_until(&mut plugin, |p| !p.is_editor_open());
    plugin.open_editor().expect("open the editor again");
    assert!(plugin.is_editor_open());
    plugin.close_editor();
    assert!(!plugin.is_editor_open());
}

#[test]
fn a_reload_opens_the_editor_again() {
    let mut plugin = instance();
    plugin.open_editor().unwrap();
    let pid = plugin.monitor().pid();
    plugin.reload().expect("reload");
    assert_ne!(plugin.monitor().pid(), pid);
    assert!(plugin.is_editor_open());
    // The new host's editor showed, which the test plugin reports as a change.
    pump_until(&mut plugin, |p| p.take_state_changed());
}

#[test]
fn processes_audio_and_sample_accurate_params() {
    let mut plugin = instance();
    let ([l, r], _) = run(&mut plugin, 200, 0.5, &[param(GAIN, 0.5, 100)]);
    assert!(l[..100].iter().all(|&s| s == 0.5), "{:?}", &l[..4]);
    assert!(l[100..].iter().all(|&s| s == 0.25));
    assert_eq!(l, r);
    assert_eq!(plugin.param_value(GAIN), 0.5);
}

#[test]
fn blocks_larger_than_max_frames_are_split() {
    let mut plugin = instance();
    // Frame 600 lands in the third 256-frame chunk.
    let ([l, _], _) = run(&mut plugin, 700, 1.0, &[param(GAIN, 0.5, 600)]);
    assert!(l[..600].iter().all(|&s| s == 1.0));
    assert!(l[600..].iter().all(|&s| s == 0.5));
}

#[test]
fn a_bigger_prepare_maps_a_bigger_block() {
    let mut plugin = instance();
    plugin.prepare(SR, 2048);
    let ([l, r], _) = run(&mut plugin, 2048, 0.25, &[param(GAIN, 2.0, 1500)]);
    assert!(l[..1500].iter().all(|&s| s == 0.25));
    assert!(l[1500..].iter().all(|&s| s == 0.5));
    assert_eq!(l, r);
    assert_eq!(plugin.monitor().status(), SandboxStatus::Running);
}

#[test]
fn note_events_and_output_params_come_back() {
    let mut plugin = instance();
    let on = Event {
        frame: 70,
        kind: EventKind::NoteOn {
            channel: 1,
            key: 64,
            velocity: 0.5,
            note_id: 7,
        },
    };
    let midi = Event {
        frame: 10,
        kind: EventKind::Midi([0xb0, 1, 99]),
    };
    let (_, out) = run(&mut plugin, 128, 0.0, &[midi, on]);
    assert!(out.contains(&midi), "{out:?}");
    assert!(out.contains(&on), "{out:?}");
    assert!(out.contains(&param(LAST_NOTE, 64.0, 70)), "{out:?}");
    assert_eq!(plugin.param_value(LAST_NOTE), 64.0);
}

#[test]
fn state_round_trips_between_sandboxes() {
    let mut a = instance();
    run(&mut a, 16, 0.0, &[param(GAIN, 0.25, 0)]);
    let state = a.save_state().unwrap();

    let mut b = instance();
    assert_eq!(b.param_value(GAIN), 1.0);
    b.load_state(&state).unwrap();
    assert_eq!(b.param_value(GAIN), 0.25);
    let ([l, _], _) = run(&mut b, 16, 1.0, &[]);
    assert!(l.iter().all(|&s| s == 0.25));

    assert!(b.load_state(b"garbage").is_err());
    // A plugin error is not a crash.
    assert_eq!(b.monitor().status(), SandboxStatus::Running);
}

#[test]
fn works_through_the_registry_as_a_trait_object() {
    let mut registry = daw_plugins::PluginRegistry::new();
    registry.register(Box::new(format()));
    let mut plugin = registry.instantiate(&descriptor(), SR, MAX).unwrap();
    let ([l, _], _) = run(plugin.as_mut(), 64, 0.5, &[]);
    assert!(l.iter().all(|&s| s == 0.5));
}

#[test]
fn process_does_not_allocate() {
    let mut plugin = instance();
    let frames = 600;
    let input = vec![0.5; frames];
    let mut left = vec![0.0; frames];
    let mut right = vec![0.0; frames];
    let mut events_in = EventList::with_capacity(8);
    events_in.push(param(GAIN, 0.5, 3)).unwrap();
    events_in
        .push(Event {
            frame: 300,
            kind: EventKind::NoteOn {
                channel: 0,
                key: 60,
                velocity: 1.0,
                note_id: -1,
            },
        })
        .unwrap();
    let mut events_out = EventList::with_capacity(8);
    let transport = TransportState::default();
    for _ in 0..3 {
        events_out.clear();
        let audio_in = [&input[..], &input[..]];
        let mut audio_out = [&mut left[..], &mut right[..]];
        let mut ctx = ProcessContext {
            frames: frames as u32,
            transport: &transport,
            audio_in: &audio_in,
            audio_out: &mut audio_out,
            events_in: &events_in,
            events_out: &mut events_out,
        };
        assert_no_alloc("process", || plugin.process(&mut ctx));
    }
    assert_eq!(left[0], 0.25);
    assert_eq!(left[599], 0.25);
    assert_no_alloc("reset", || plugin.reset());
    // The reset reaches the host on the next cycle.
    let ([l, _], _) = run(&mut plugin, 8, 1.0, &[]);
    assert!(l.iter().all(|&s| s == 0.5));
}

#[test]
fn killing_the_host_mid_playback_keeps_us_running_and_reload_restores_it() {
    let crashes = Arc::new(AtomicUsize::new(0));
    let mut config = config();
    {
        let crashes = crashes.clone();
        config.on_crash = Some(Arc::new(move |m| {
            assert!(m.is_crashed());
            // Never on the thread that drives the instance.
            assert_eq!(std::thread::current().name(), Some("plugin-crash-report"));
            crashes.fetch_add(1, Ordering::SeqCst);
        }));
    }
    let mut plugin = instance_with(config);
    let monitor = plugin.monitor();

    // A saved state, then a later change that only exists as an automation event.
    run(&mut plugin, 64, 0.0, &[param(GAIN, 0.25, 0)]);
    let state = plugin.save_state().unwrap();
    run(&mut plugin, 64, 0.0, &[param(GAIN, 0.5, 0)]);

    let old_pid = monitor.pid();
    signal(old_pid, libc::SIGKILL);
    wait_for("the crash to be noticed", Duration::from_secs(5), || {
        monitor.is_crashed()
    });
    assert!(matches!(
        monitor.status(),
        SandboxStatus::Crashed(CrashReason::Exited(_))
    ));
    assert_eq!(crashes.load(Ordering::SeqCst), 1);

    // Playback carries on, in silence, without waiting on the dead host.
    let start = Instant::now();
    for _ in 0..100 {
        let ([l, r], _) = run(&mut plugin, 256, 1.0, &[]);
        assert!(l.iter().chain(&r).all(|&s| s == 0.0));
    }
    assert!(start.elapsed() < Duration::from_secs(1));
    // Main-thread calls fail cleanly; saving keeps the last state.
    assert_eq!(plugin.save_state().unwrap(), state);
    assert!(plugin.open_editor().is_err());

    monitor.request_reload();
    plugin.on_main_thread();
    assert_eq!(monitor.status(), SandboxStatus::Running);
    assert_ne!(monitor.pid(), old_pid);
    assert_eq!(monitor.generation(), 2);
    assert_eq!(plugin.latency(), 32);

    // The saved state comes back, then the change made after it.
    let ([l, _], _) = run(&mut plugin, 32, 1.0, &[]);
    assert!(l.iter().all(|&s| s == 0.5), "{:?}", &l[..4]);
    assert_eq!(plugin.param_value(GAIN), 0.5);
    assert_eq!(crashes.load(Ordering::SeqCst), 1);
}

#[test]
fn a_frozen_host_costs_one_late_cycle_then_is_killed_as_hung() {
    let mut config = config();
    config.process_timeout = None; // one buffer's duration
    config.hang_timeout = Duration::from_millis(300);
    let mut plugin = instance_with(config);
    let monitor = plugin.monitor();
    // Warm up with the generous timeout path of a normal cycle.
    let ([l, _], _) = run(&mut plugin, 256, 1.0, &[]);
    assert!(l.iter().all(|&s| s == 1.0 || s == 0.0));

    signal(monitor.pid(), libc::SIGSTOP);
    // The stop is asynchronous; wait until every thread of the host is stopped.
    wait_for("the host to stop", Duration::from_secs(5), || {
        stopped(monitor.pid())
    });
    let start = Instant::now();
    let ([l, _], _) = run(&mut plugin, 256, 1.0, &[]);
    // 256 frames at 48 kHz is 5.3 ms; allow for scheduling.
    assert!(start.elapsed() < Duration::from_millis(100));
    assert!(l.iter().all(|&s| s == 0.0));
    assert!(monitor.late_cycles() >= 1);
    // While the host is still stuck on that cycle, later ones return at once.
    let start = Instant::now();
    run(&mut plugin, 256, 1.0, &[]);
    assert!(start.elapsed() < Duration::from_millis(50));

    wait_for("the hang to be noticed", Duration::from_secs(5), || {
        monitor.is_crashed()
    });
    assert_eq!(monitor.status(), SandboxStatus::Crashed(CrashReason::Hung));

    plugin.reload().unwrap();
    assert_eq!(monitor.status(), SandboxStatus::Running);
    let mut ok = false;
    for _ in 0..20 {
        let ([l, _], _) = run(&mut plugin, 256, 1.0, &[]);
        if l.iter().all(|&s| s == 1.0) {
            ok = true;
            break;
        }
    }
    assert!(ok, "the reloaded host processes again");
}

#[test]
fn a_missing_host_program_is_a_load_error() {
    let mut config = config();
    config.launcher = HostLauncher::new("/nonexistent/daw-plugin-host", Vec::<String>::new());
    let result = SandboxedInstance::new(descriptor(), config, SR, MAX);
    assert!(matches!(
        result,
        Err(daw_core::plugin::PluginError::Load(_))
    ));
}

/// A host that starts but never connects: loading with it waits out `load_timeout`.
fn silent_host() -> HostLauncher {
    HostLauncher::new("sh", ["-c", "sleep 60"])
}

#[test]
fn a_cancelled_load_ends_at_once_and_later_loads_are_refused() {
    let was_cancelled = |r: Result<SandboxedInstance, PluginError>| match r {
        Err(PluginError::Load(why)) => why.contains("cancelled"),
        _ => false,
    };
    let d = descriptor();
    let cancel = LoadCancel::default();
    let mut stuck = config();
    stuck.launcher = silent_host();
    stuck.cancel_load = Some(cancel.clone());
    assert_eq!(stuck.load_timeout, Duration::from_secs(30));

    let start = Instant::now();
    let canceller = std::thread::spawn({
        let cancel = cancel.clone();
        move || {
            std::thread::sleep(Duration::from_millis(300));
            cancel.cancel();
        }
    });
    let result = SandboxedInstance::new(d.clone(), stuck, SR, MAX);
    canceller.join().unwrap();
    assert!(start.elapsed() >= Duration::from_millis(300), "it waited");
    assert!(was_cancelled(result), "the load reports the cancel");
    assert!(
        start.elapsed() < Duration::from_secs(10),
        "the cancel did not wait for the load's time limit ({:?})",
        start.elapsed()
    );

    // Once cancelled, even a plugin that would load does not start.
    let mut working = config();
    working.cancel_load = Some(cancel);
    assert!(was_cancelled(SandboxedInstance::new(d, working, SR, MAX)));

    // A cancel nobody asked for changes nothing.
    let mut untouched = config();
    untouched.cancel_load = Some(LoadCancel::default());
    assert!(plays_at(&mut instance_with(untouched), 1.0));
}

/// The host is connected and inside the plugin, which takes its time over a state.
#[test]
fn a_cancel_ends_a_slow_state_load() {
    let cancel = LoadCancel::default();
    let mut config = config();
    config.cancel_load = Some(cancel.clone());
    let mut plugin = instance_with(config);
    let start = Instant::now();
    let canceller = std::thread::spawn({
        let cancel = cancel.clone();
        move || {
            std::thread::sleep(Duration::from_millis(300));
            cancel.cancel();
        }
    });
    // Twenty seconds to load, within the 30 s a load may take.
    let result = plugin.load_state(&command_state(b"DAWS", 20_000));
    canceller.join().unwrap();
    assert!(result.is_err(), "the load was given up on");
    assert!(
        start.elapsed() < Duration::from_secs(10),
        "the cancel did not wait for the plugin ({:?})",
        start.elapsed()
    );
    // Its host is gone; nothing waits for it again.
    let start = Instant::now();
    let _ = plugin.load_state(&gain_state(0.5));
    assert!(start.elapsed() < Duration::from_secs(5));
}

#[test]
fn a_plugin_that_fails_to_load_is_a_load_error_not_a_hang() {
    let mut d = descriptor();
    d.id = "org.daw.missing".into();
    let start = Instant::now();
    assert!(SandboxedInstance::new(d, config(), SR, MAX).is_err());
    assert!(start.elapsed() < Duration::from_secs(10));
}

#[test]
fn dropping_the_instance_stops_the_host() {
    let plugin = instance();
    let pid = plugin.monitor().pid();
    drop(plugin);
    // SAFETY: signal 0 only checks whether the process exists.
    let alive = unsafe { libc::kill(pid as libc::pid_t, 0) } == 0;
    assert!(!alive, "host {pid} still running");
}

#[test]
fn events_sent_while_the_host_is_busy_arrive_late_not_never() {
    let mut config = config();
    config.process_timeout = Some(Duration::from_millis(20));
    let mut plugin = instance_with(config);
    let monitor = plugin.monitor();
    run(&mut plugin, 64, 0.0, &[]);

    signal(monitor.pid(), libc::SIGSTOP);
    wait_for("the host to stop", Duration::from_secs(5), || {
        stopped(monitor.pid())
    });
    let off = Event {
        frame: 5,
        kind: EventKind::NoteOff {
            channel: 0,
            key: Some(60),
            velocity: 0.0,
            note_id: 3,
        },
    };
    let on = Event {
        frame: 9,
        kind: EventKind::NoteOn {
            channel: 0,
            key: 62,
            velocity: 1.0,
            note_id: 4,
        },
    };
    // The first cycle times out with the note-off posted; the second finds the host still
    // busy and carries the note-on.
    run(&mut plugin, 64, 0.0, &[off]);
    run(&mut plugin, 64, 0.0, &[on]);
    assert_eq!(monitor.late_cycles(), 2);
    signal(monitor.pid(), libc::SIGCONT);

    let mut seen = Vec::new();
    for _ in 0..50 {
        let (_, out) = run(&mut plugin, 64, 0.0, &[]);
        seen.extend(out);
        if seen.len() >= 2 {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let keys: Vec<_> = seen
        .iter()
        .filter_map(|e| match e.kind {
            EventKind::NoteOff { key: Some(key), .. } | EventKind::NoteOn { key, .. } => Some(key),
            _ => None,
        })
        .collect();
    assert!(keys.contains(&60), "the note-off came out: {seen:?}");
    assert!(keys.contains(&62), "the note-on came out: {seen:?}");
    assert_eq!(monitor.status(), SandboxStatus::Running);
}

#[test]
fn saving_right_after_a_reload_still_restores_the_changes_made_since_the_last_save() {
    let mut plugin = instance();
    run(&mut plugin, 16, 0.0, &[param(GAIN, 0.25, 0)]);
    plugin.save_state().unwrap();
    run(&mut plugin, 16, 0.0, &[param(GAIN, 0.5, 0)]);

    plugin.reload().unwrap();
    // Before any cycle has re-sent the change, so the plugin's state does not have it yet.
    plugin.save_state().unwrap();
    let ([l, _], _) = run(&mut plugin, 16, 1.0, &[]);
    assert!(l.iter().all(|&s| s == 0.5), "{:?}", &l[..4]);
    // The change is still not in a saved state, so another reload brings it back too.
    plugin.reload().unwrap();
    let ([l, _], _) = run(&mut plugin, 16, 1.0, &[]);
    assert!(l.iter().all(|&s| s == 0.5), "{:?}", &l[..4]);
}

#[test]
fn a_state_load_the_host_dies_in_is_kept_for_the_reload() {
    let mut a = instance();
    run(&mut a, 16, 0.0, &[param(GAIN, 0.25, 0)]);
    let state = a.save_state().unwrap();

    let mut b = instance();
    let monitor = b.monitor();
    let pid = monitor.pid();
    signal(pid, libc::SIGSTOP);
    wait_for("the host to stop", Duration::from_secs(5), || stopped(pid));
    // The host dies while the load is in flight.
    let killer = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(200));
        signal(pid, libc::SIGKILL);
    });
    let _ = b.load_state(&state);
    killer.join().unwrap();
    wait_for("the crash to be noticed", Duration::from_secs(5), || {
        monitor.is_crashed()
    });
    assert_eq!(b.save_state().unwrap(), state);

    b.reload().unwrap();
    let ([l, _], _) = run(&mut b, 16, 1.0, &[]);
    assert!(l.iter().all(|&s| s == 0.25), "{:?}", &l[..4]);
}

#[test]
fn a_reload_that_fails_calls_the_crash_hook() {
    let flag = std::env::temp_dir().join(format!("kadence-no-host-{}", std::process::id()));
    let _ = std::fs::remove_file(&flag);
    let crashes = Arc::new(AtomicUsize::new(0));
    let mut config = config();
    // A host that refuses to start once `flag` exists.
    config.launcher = HostLauncher::new(
        "/bin/sh",
        [
            "-c".into(),
            format!(
                "if [ -e \"$0\" ]; then exit 3; fi; exec '{}' \"$@\"",
                env!("CARGO_BIN_EXE_daw-plugin-host")
            ),
            flag.to_string_lossy().into_owned(),
        ],
    );
    {
        let crashes = crashes.clone();
        config.on_crash = Some(Arc::new(move |m| {
            assert!(m.is_crashed());
            assert_eq!(std::thread::current().name(), Some("plugin-crash-report"));
            crashes.fetch_add(1, Ordering::SeqCst);
        }));
    }
    let mut plugin = instance_with(config);
    let monitor = plugin.monitor();

    std::fs::write(&flag, b"").unwrap();
    monitor.request_reload();
    plugin.on_main_thread();
    wait_for("the crash hook", Duration::from_secs(5), || {
        crashes.load(Ordering::SeqCst) == 1
    });
    assert!(matches!(
        monitor.status(),
        SandboxStatus::Crashed(CrashReason::Lost(_))
    ));

    std::fs::remove_file(&flag).unwrap();
    plugin.reload().unwrap();
    assert_eq!(monitor.status(), SandboxStatus::Running);
    assert_eq!(crashes.load(Ordering::SeqCst), 1);
}

#[test]
fn names_taken_in_the_socket_directory_do_not_stop_plugins_loading() {
    // What another user could do in a shared /tmp: take the names we would use, in a way we
    // cannot remove.
    let dir = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|d| d.is_dir())
        .unwrap_or_else(std::env::temp_dir);
    let taken: Vec<_> = (0..64)
        .map(|n| dir.join(format!("kadence-plugin-{}-{n}", std::process::id())))
        .collect();
    for path in &taken {
        std::fs::write(path, b"").unwrap();
    }
    let result = SandboxedInstance::new(descriptor(), config(), SR, MAX);
    for path in &taken {
        let _ = std::fs::remove_file(path);
    }
    let mut plugin = result.expect("load despite the taken names");
    let ([l, _], _) = run(&mut plugin, 16, 1.0, &[]);
    assert!(l.iter().all(|&s| s == 1.0));
}

/// A state the test plugin takes as a command with one argument (see its docs).
fn command_state(magic: &[u8; 4], arg: u32) -> Vec<u8> {
    let mut state = magic.to_vec();
    state.extend_from_slice(&arg.to_le_bytes());
    state
}

/// The test plugin's own state for `gain`.
fn gain_state(gain: f64) -> Vec<u8> {
    let mut state = b"DAWT".to_vec();
    state.extend_from_slice(&gain.to_le_bytes());
    state
}

/// Whether every sample of a block of input 1.0 came out at `gain`.
fn plays_at(plugin: &mut SandboxedInstance, gain: f32) -> bool {
    let ([l, r], _) = run(plugin, 64, 1.0, &[]);
    l.iter().chain(&r).all(|&s| s == gain)
}

/// The user opens a file dialog in the plugin's editor, which keeps the host's main thread
/// in the plugin until they close it, and takes longer over it than any call or cycle may
/// take. The plugin is busy, not hung: calls give up on it at once, it keeps playing, and
/// once the dialog closes it works as before.
#[test]
fn a_modal_dialog_in_the_editor_is_busy_not_a_crash() {
    let mut config = config();
    config.call_timeout = Duration::from_millis(500);
    config.hang_timeout = Duration::from_millis(300);
    let mut plugin = instance_with(config);
    let monitor = plugin.monitor();
    run(&mut plugin, 16, 0.0, &[param(GAIN, 0.5, 0)]);
    plugin.open_editor().unwrap();

    plugin.load_state(&command_state(b"DAWD", 4000)).unwrap();
    let opened = Instant::now();
    wait_for("the dialog to open", Duration::from_secs(5), || {
        matches!(plugin.save_state(), Err(PluginError::Busy(_)))
    });

    // While it is open, calls fail at once rather than hold the application up.
    let start = Instant::now();
    assert_eq!(plugin.param_value(GAIN), 0.5, "the last value set");
    assert!(matches!(
        plugin.load_state(&gain_state(1.0)),
        Err(PluginError::Busy(_))
    ));
    // A prepare that needs a bigger block waits for the host to be free.
    plugin.prepare(SR, MAX * 2);
    assert!(!plugin.take_layout_changed());
    assert!(
        start.elapsed() < Duration::from_millis(200),
        "{:?}",
        start.elapsed()
    );

    // The audio plays on, well past the hang and call timeouts.
    while opened.elapsed() < Duration::from_millis(1500) {
        assert!(plays_at(&mut plugin, 0.5));
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(monitor.status(), SandboxStatus::Running);

    wait_for("the dialog to close", Duration::from_secs(30), || {
        plugin.save_state().is_ok()
    });
    assert_eq!(monitor.status(), SandboxStatus::Running);
    assert!(plugin.is_editor_open());
    // The state load given up on did not happen behind our back.
    assert!(plays_at(&mut plugin, 0.5));
    // Now the engine is asked to prepare again, and that prepare reaches the host.
    plugin.on_main_thread();
    assert!(plugin.take_layout_changed(), "no new prepare asked for");
    plugin.prepare(SR, MAX * 2);
    let ([l, _], _) = run(&mut plugin, (MAX * 2) as usize, 1.0, &[]);
    assert!(l.iter().all(|&s| s == 0.5));
    plugin.load_state(&gain_state(0.25)).unwrap();
    assert!(plays_at(&mut plugin, 0.25));
}

/// Closing the editor while its dialog keeps the host busy is not forgotten: the host closes
/// it once the dialog is gone.
#[test]
fn an_editor_closed_during_its_modal_dialog_closes_once_the_host_is_free() {
    let mut config = config();
    config.call_timeout = Duration::from_millis(500);
    let mut plugin = instance_with(config);
    let monitor = plugin.monitor();
    plugin.open_editor().unwrap();
    plugin.load_state(&command_state(b"DAWD", 1500)).unwrap();
    // This call gives up in the dialog's pump, so the calls after it fail at once.
    wait_for("the dialog to open", Duration::from_secs(5), || {
        matches!(plugin.save_state(), Err(PluginError::Busy(_)))
    });
    plugin.close_editor();
    plugin.set_editor_title("Renamed");
    assert!(!plugin.is_editor_open());

    wait_for("the dialog to close", Duration::from_secs(30), || {
        plugin.on_main_thread();
        plugin.save_state().is_ok()
    });
    plugin.on_main_thread();
    // The host has closed the editor too: a main thread that sticks now is hung, not busy
    // with the user.
    plugin.load_state(&command_state(b"DAWD", 20_000)).unwrap();
    std::thread::sleep(Duration::from_millis(500));
    assert!(plugin.open_editor().is_err());
    assert!(matches!(
        monitor.status(),
        SandboxStatus::Crashed(CrashReason::Lost(_))
    ));
}

/// Without its editor open, a plugin that keeps the host's main thread is hung: the next
/// call times out and the host is killed, so a reload can bring it back.
#[test]
fn a_stuck_main_thread_without_the_editor_is_still_lost() {
    let mut config = config();
    config.call_timeout = Duration::from_millis(500);
    let mut plugin = instance_with(config);
    let monitor = plugin.monitor();
    plugin.load_state(&command_state(b"DAWD", 20_000)).unwrap();
    // Let the host get into the callback, which it does at its next pump (every 16 ms).
    std::thread::sleep(Duration::from_millis(500));
    assert!(plugin.open_editor().is_err());
    assert!(matches!(
        monitor.status(),
        SandboxStatus::Crashed(CrashReason::Lost(_))
    ));
    plugin.reload().unwrap();
    assert!(plays_at(&mut plugin, 1.0));
}

/// While the application's main thread waits on a slow call in the host, a split instance's
/// audio half keeps playing every block, there and in the host.
#[test]
fn a_split_sandbox_plays_through_a_slow_main_thread_call() {
    let mut plugin = instance();
    run(&mut plugin, 16, 0.0, &[param(GAIN, 0.25, 0)]);
    let mut half = plugin.split().expect("sandboxes split");
    assert!(plugin.split().is_none(), "split twice");

    let loading = std::sync::atomic::AtomicBool::new(true);
    let blocks = std::thread::scope(|s| {
        let audio = s.spawn(|| {
            let mut blocks = Vec::new();
            while loading.load(Ordering::Acquire) {
                let input = [1.0f32; 64];
                let (mut left, mut right) = ([f32::NAN; 64], [f32::NAN; 64]);
                let events_in = EventList::with_capacity(4);
                let mut events_out = EventList::with_capacity(64);
                let transport = TransportState::default();
                let audio_in = [&input[..], &input[..]];
                let mut audio_out = [&mut left[..], &mut right[..]];
                half.process(&mut ProcessContext {
                    frames: 64,
                    transport: &transport,
                    audio_in: &audio_in,
                    audio_out: &mut audio_out,
                    events_in: &events_in,
                    events_out: &mut events_out,
                });
                blocks.push(left[0]);
                // Roughly real time, so the host's own cycles are not all that runs.
                std::thread::sleep(Duration::from_millis(1));
            }
            blocks
        });
        plugin
            .load_state(&command_state(b"DAWS", 300))
            .expect("the slow load");
        loading.store(false, Ordering::Release);
        audio.join().unwrap()
    });
    assert!(blocks.len() > 20, "only {} blocks ran", blocks.len());
    assert!(
        blocks.iter().all(|&s| s == 0.25),
        "a block went silent during the load: {blocks:?}"
    );
    assert_eq!(plugin.monitor().late_cycles(), 0);

    plugin.join(half);
    let ([l, _], _) = run(&mut plugin, 16, 1.0, &[]);
    assert!(l.iter().all(|&s| s == 0.25), "{:?}", &l[..4]);
    plugin.prepare(SR, MAX * 2);
    let ([l, _], _) = run(&mut plugin, 16, 1.0, &[]);
    assert!(
        l.iter().all(|&s| s == 0.25),
        "after a prepare: {:?}",
        &l[..4]
    );
}

/// A reload with the half out restores the state before the new host plays, so no block
/// comes out at the plugin's defaults.
#[test]
fn a_split_sandbox_reloads_without_playing_its_defaults() {
    let mut plugin = instance();
    run(&mut plugin, 16, 0.0, &[param(GAIN, 0.25, 0)]);
    plugin.save_state().unwrap();
    let mut half = plugin.split().unwrap();
    let reloading = std::sync::atomic::AtomicBool::new(true);
    let blocks = std::thread::scope(|s| {
        let audio = s.spawn(|| {
            let mut blocks = Vec::new();
            // A few blocks that start after the reload is done.
            let mut after = 0;
            while after < 5 {
                let done = !reloading.load(Ordering::Acquire);
                after += usize::from(done);
                let input = [1.0f32; 64];
                let (mut left, mut right) = ([f32::NAN; 64], [f32::NAN; 64]);
                let events_in = EventList::with_capacity(4);
                let mut events_out = EventList::with_capacity(64);
                let transport = TransportState::default();
                let audio_in = [&input[..], &input[..]];
                let mut audio_out = [&mut left[..], &mut right[..]];
                half.process(&mut ProcessContext {
                    frames: 64,
                    transport: &transport,
                    audio_in: &audio_in,
                    audio_out: &mut audio_out,
                    events_in: &events_in,
                    events_out: &mut events_out,
                });
                blocks.push((done, left[0]));
                std::thread::sleep(Duration::from_millis(1));
            }
            blocks
        });
        plugin.reload().expect("reload");
        reloading.store(false, Ordering::Release);
        audio.join().unwrap()
    });
    assert!(
        blocks.iter().all(|&(_, s)| s == 0.0 || s == 0.25),
        "a block played something else: {blocks:?}"
    );
    assert!(
        blocks.iter().filter(|b| b.0).all(|&(_, s)| s == 0.25),
        "a block after the reload did not play the restored gain: {blocks:?}"
    );
    plugin.join(half);
}

/// Pumps the main thread until the instance reports a layout change, or `timeout` passes.
fn layout_changed_within(plugin: &mut SandboxedInstance, timeout: Duration) -> bool {
    let start = Instant::now();
    while start.elapsed() < timeout {
        plugin.on_main_thread();
        if plugin.take_layout_changed() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    false
}

/// A plugin in the host that asks for a restart reaches the application as a layout change,
/// and a prepare with unchanged settings still prepares it again.
#[test]
fn layout_changes_in_the_host_reach_the_application() {
    let mut plugin = instance();
    assert!(!layout_changed_within(
        &mut plugin,
        Duration::from_millis(200)
    ));

    plugin.load_state(&command_state(b"DAWR", 48)).unwrap();
    assert!(layout_changed_within(&mut plugin, Duration::from_secs(5)));
    assert_eq!(
        plugin.latency(),
        32,
        "changed before the engine prepared again"
    );

    plugin.prepare(SR, MAX);
    assert_eq!(plugin.latency(), 48);
    assert_eq!(plugin.ports().audio_out, 2);
    // Reported once: the prepare was the restart the plugin asked for.
    assert!(!layout_changed_within(
        &mut plugin,
        Duration::from_millis(300)
    ));
    let (out, _) = run(&mut plugin, 64, 0.5, &[]);
    assert!(out[0].iter().all(|x| x.is_finite()));
}

/// A prepare with unchanged settings still reaches the plugin when the host has reported a
/// change that `on_main_thread` has not picked up yet.
#[test]
fn a_prepare_answers_a_change_not_yet_picked_up() {
    let mut plugin = instance();
    plugin.load_state(&command_state(b"DAWL", 64)).unwrap();
    // The host publishes the flag after answering; give it a moment.
    std::thread::sleep(Duration::from_millis(100));
    plugin.prepare(SR, MAX);
    assert_eq!(plugin.latency(), 64);
}

/// mda Delay's metadata, using the installed binary, with its Output port
/// declared under lv2:sampleRate, so its range is a fraction of the rate.
/// None when mda-lv2 is not installed (CI requires it).
fn sample_rate_lv2_bundle() -> Option<tempfile::TempDir> {
    let dirs = daw_plugins::default_registry().search_paths(&PluginFormatKind::Lv2);
    assert!(!dirs.is_empty(), "daw-plugins was built without LV2");
    let binary = daw_test_support::lv2::find_bundles(dirs, &["mda.lv2"])?.join("mda.lv2/Delay.so");
    assert!(binary.is_file(), "{} is missing", binary.display());
    let control = |i: u32, symbol: &str, range: &str| {
        format!(
            "[ a lv2:InputPort , lv2:ControlPort ; lv2:index {i} ; lv2:symbol \"{symbol}\" ; \
             lv2:name \"{symbol}\" ; {range} ]"
        )
    };
    let plain = "lv2:default 0.5 ; lv2:minimum 0.0 ; lv2:maximum 1.0";
    let audio = |i: u32, dir: &str, symbol: &str| {
        format!(
            "[ a lv2:{dir}Port , lv2:AudioPort ; lv2:index {i} ; lv2:symbol \"{symbol}\" ; \
             lv2:name \"{symbol}\" ]"
        )
    };
    let ports = [
        control(0, "l_delay", plain),
        control(1, "r_delay", plain),
        control(2, "feedback", plain),
        control(3, "fb_tone", plain),
        control(4, "fx_mix", plain),
        control(
            5,
            "output",
            "lv2:portProperty lv2:sampleRate ; lv2:default 0.1 ; lv2:minimum 0.0 ; lv2:maximum 0.45",
        ),
        audio(6, "Input", "left_in"),
        audio(7, "Input", "right_in"),
        audio(8, "Output", "left_out"),
        audio(9, "Output", "right_out"),
    ];
    let ttl = format!(
        "@prefix doap: <http://usefulinc.com/ns/doap#> .\n\
         @prefix lv2: <http://lv2plug.in/ns/lv2core#> .\n\
         <http://drobilla.net/plugins/mda/Delay> a lv2:Plugin ; doap:name \"MDA Delay\" ;\n\
         lv2:binary <file://{}> ;\n lv2:port {} .\n",
        binary.display(),
        ports.join(" , ")
    );
    let bundle = tempfile::tempdir().unwrap();
    std::fs::write(bundle.path().join("manifest.ttl"), ttl).unwrap();
    Some(bundle)
}

/// A new sample rate re-instantiates an LV2 plugin, whose parameter ranges may
/// scale with the rate: the sandbox reports the new ranges.
#[test]
fn a_new_rate_refreshes_parameter_ranges() {
    let Some(bundle) = sample_rate_lv2_bundle() else {
        return;
    };
    let format = SandboxFormat::new(PluginFormatKind::Lv2, vec![], config());
    let d = format
        .scan(bundle.path())
        .expect("scan")
        .plugins
        .into_iter()
        .find(|d| d.id == "http://drobilla.net/plugins/mda/Delay")
        .expect("scanned");
    let mut plugin = SandboxedInstance::new(d, config(), SR, MAX).expect("instantiate");
    let output = |p: &SandboxedInstance| p.params().into_iter().find(|i| i.id == 5).unwrap();
    assert!((output(&plugin).max - 0.45 * SR).abs() < 0.01);
    plugin.prepare(2.0 * SR, MAX);
    let info = output(&plugin);
    assert!((info.max - 0.45 * 2.0 * SR).abs() < 0.01, "{info:?}");
}

/// Whether the host's plugin-audio thread has a real-time policy, as the kernel tells it.
fn audio_thread_is_realtime(pid: u32) -> bool {
    let tasks = std::fs::read_dir(format!("/proc/{pid}/task")).expect("the host runs");
    let audio = tasks
        .filter_map(Result::ok)
        .find(|t| {
            std::fs::read_to_string(t.path().join("comm")).is_ok_and(|n| n.trim() == "plugin-audio")
        })
        .expect("the host has its audio thread");
    let thread: libc::pid_t = audio.file_name().to_str().unwrap().parse().unwrap();
    // SAFETY: plain syscall wrapper.
    let policy = unsafe { libc::sched_getscheduler(thread) };
    assert!(policy >= 0, "the thread's policy can be read");
    // The kernel gives FIFO; a broker may give round-robin.
    [libc::SCHED_FIFO, libc::SCHED_RR].contains(&(policy & !libc::SCHED_RESET_ON_FORK))
}

/// Pumps the instance until its host has an answer about its audio thread.
fn scheduling(plugin: &mut SandboxedInstance) -> Realtime {
    let monitor = plugin.monitor();
    wait_for("an answer about real-time", Duration::from_secs(20), || {
        plugin.on_main_thread();
        monitor.realtime() != Realtime::Pending
    });
    monitor.realtime()
}

#[test]
fn the_monitor_tells_how_the_hosts_audio_thread_is_scheduled() {
    let mut plain = instance();
    assert_eq!(scheduling(&mut plain), Realtime::Off);
    assert!(!audio_thread_is_realtime(plain.monitor().pid()));

    // Whether this machine grants it differs (a container may give it directly, a desktop
    // through one of its brokers, a build machine not at all), but what the monitor says is
    // what the kernel says.
    let mut config = config();
    config.rt_priority = Some(1);
    let mut wanted = instance_with(config);
    let pid = wanted.monitor().pid();
    let answer = scheduling(&mut wanted);
    assert_ne!(answer, Realtime::Off);
    assert_eq!(answer.is_granted(), audio_thread_is_realtime(pid));

    // A prepare starts the thread anew, and it is asked for again.
    wanted.prepare(SR, MAX * 2);
    let answer = scheduling(&mut wanted);
    assert_ne!(answer, Realtime::Off);
    assert_eq!(answer.is_granted(), audio_thread_is_realtime(pid));
    // The plugin still plays.
    let (out, _) = run(&mut wanted, 64, 0.5, &[]);
    assert!(out[0].iter().all(|s| s.is_finite()));
}
