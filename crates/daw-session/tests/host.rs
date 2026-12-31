//! The audio host on the dummy backend: its MIDI inputs (a port per chosen
//! source, connected whenever the source is there) and how it reports audio
//! that stopped working.

use daw_backend::{DummyBackend, DummySystem, Pacing, PortDirection, PortKind};
use daw_session::host::{AudioHost, HostConfig, HostHealth, HostKind, PretendServer};

fn host() -> (AudioHost, daw_backend::DummySystem) {
    let dummy = DummyBackend::new(Pacing::RealTime);
    let system = dummy.system();
    system.add_port("keys:out", PortKind::Midi, PortDirection::Output, true);
    system.add_port("seq:out", PortKind::Midi, PortDirection::Output, false);
    let config = HostConfig {
        use_server: false,
        ..Default::default()
    };
    (
        AudioHost::with_backend(Box::new(dummy), &config).unwrap(),
        system,
    )
}

fn linked(system: &daw_backend::DummySystem, from: &str, to: &str) -> bool {
    system
        .connections()
        .iter()
        .any(|(a, b)| a == from && b == to)
}

#[test]
fn lists_midi_sources_of_other_clients() {
    let (host, _) = host();
    let names: Vec<_> = host
        .midi_sources()
        .into_iter()
        .map(|s| (s.name, s.is_physical))
        .collect();
    assert!(names.contains(&("keys:out".into(), true)), "{names:?}");
    assert!(names.contains(&("seq:out".into(), false)), "{names:?}");
    assert!(names.contains(&("system:midi_capture_1".into(), true)));
    assert!(names.iter().all(|(n, _)| !n.starts_with("Kadence:")));
}

#[test]
fn audio_is_connected_and_midi_only_where_chosen() {
    let (host, system) = host();
    assert!(linked(&system, "Kadence:audio_out_1", "system:playback_1"));
    assert!(linked(&system, "system:capture_2", "Kadence:audio_in_2"));
    // Nothing is chosen yet, so no MIDI source is connected anywhere.
    assert!(
        system
            .connections()
            .iter()
            .all(|(_, b)| !b.contains("midi")),
        "{:?}",
        system.connections()
    );
    drop(host);
}

#[test]
fn a_quiet_host_has_its_own_name_and_no_hardware_links() {
    let dummy = DummyBackend::new(Pacing::RealTime);
    let system = dummy.system();
    system.add_port("keys:out", PortKind::Midi, PortDirection::Output, true);
    let config = HostConfig {
        use_server: false,
        ..HostConfig::quiet("kadence-test")
    };
    let mut host = AudioHost::with_backend(Box::new(dummy), &config).unwrap();
    assert!(
        system.connections().is_empty(),
        "{:?}",
        system.connections()
    );
    // A chosen MIDI source is still connected: MIDI in makes no sound.
    assert!(host.set_midi_inputs(&["keys:out".into()]).is_empty());
    assert_eq!(
        system.connections(),
        [("keys:out".to_string(), "kadence-test:out".to_string())]
    );
    assert_eq!(host.config(), &config);
}

#[test]
fn a_chosen_source_gets_its_own_port_and_comes_back_after_unplugging() {
    let (mut host, system) = host();
    let failed = host.set_midi_inputs(&["keys:out".into(), "seq:out".into()]);
    assert!(failed.is_empty(), "{failed:?}");
    assert!(linked(&system, "keys:out", "Kadence:out"));
    assert!(linked(&system, "seq:out", "Kadence:seq out"));
    assert!(!linked(&system, "keys:out", "Kadence:midi_in"));
    let sources = host.session().midi_sources().clone();
    assert_eq!(sources.len(), 2);
    assert_ne!(sources["keys:out"], sources["seq:out"]);
    assert!(sources.values().all(|&i| i > 0), "source 0 is midi_in");
    assert!(host.session().wants_sync());

    // Unplugged: the port stays, so the track keeps its source.
    system.remove_port("keys:out");
    assert!(host.refresh_midi());
    assert_eq!(
        host.midi_inputs(),
        [("keys:out".into(), false), ("seq:out".into(), true)]
    );
    assert!(!host.refresh_midi(), "nothing changed since");
    // Plugged back in: connected again.
    system.add_port("keys:out", PortKind::Midi, PortDirection::Output, true);
    assert!(host.refresh_midi());
    assert!(linked(&system, "keys:out", "Kadence:out"));
    assert_eq!(host.session().midi_sources(), &sources);

    // Dropping a source drops its port.
    host.set_midi_inputs(&["seq:out".into()]);
    assert!(!linked(&system, "keys:out", "Kadence:out"));
    assert_eq!(host.backend().midi_inputs().len(), 1);
    assert_eq!(host.session().midi_sources().len(), 1);
}

#[test]
fn a_source_that_is_not_there_yet_is_connected_when_it_appears() {
    let (mut host, system) = host();
    assert!(host.set_midi_inputs(&["pads:out".into()]).is_empty());
    assert_eq!(host.midi_inputs(), [("pads:out".into(), false)]);
    system.add_port("pads:out", PortKind::Midi, PortDirection::Output, true);
    assert!(host.refresh_midi());
    // Not there when its port was made, so it counts as a program.
    assert!(linked(&system, "pads:out", "Kadence:pads out"));
}

#[test]
fn a_source_replugged_between_polls_is_connected_again() {
    let (mut host, system) = host();
    assert!(host.set_midi_inputs(&["keys:out".into()]).is_empty());
    assert!(linked(&system, "keys:out", "Kadence:out"));
    // Gone and back before the next poll (a USB reset): the link is lost.
    system.remove_port("keys:out");
    system.add_port("keys:out", PortKind::Midi, PortDirection::Output, true);
    assert!(!linked(&system, "keys:out", "Kadence:out"));
    host.refresh_midi();
    assert!(linked(&system, "keys:out", "Kadence:out"));
}

#[test]
fn ports_for_programs_keep_the_client_name_and_stay_unique() {
    let (mut host, system) = host();
    system.add_port("synth:out", PortKind::Midi, PortDirection::Output, false);
    system.add_port("arp:out", PortKind::Midi, PortDirection::Output, false);
    // A second piece of hardware whose port part matches the first's.
    system.add_port("usb:out", PortKind::Midi, PortDirection::Output, true);
    let failed = host.set_midi_inputs(&[
        "synth:out".into(),
        "arp:out".into(),
        "keys:out".into(),
        "usb:out".into(),
    ]);
    assert!(failed.is_empty(), "{failed:?}");
    assert!(linked(&system, "synth:out", "Kadence:synth out"));
    assert!(linked(&system, "arp:out", "Kadence:arp out"));
    assert!(linked(&system, "keys:out", "Kadence:out"));
    assert!(linked(&system, "usb:out", "Kadence:out 2"));
    let mut names: Vec<_> = host
        .backend()
        .midi_inputs()
        .into_iter()
        .map(|p| p.name)
        .collect();
    names.sort();
    names.dedup();
    assert_eq!(names.len(), 4, "{names:?}");
}

#[test]
fn a_hardware_port_named_like_one_of_ours_gets_another_name() {
    let (mut host, system) = host();
    system.add_port(
        "box:audio_in_1",
        PortKind::Midi,
        PortDirection::Output,
        true,
    );
    system.add_port("box:midi_out", PortKind::Midi, PortDirection::Output, true);
    let failed = host.set_midi_inputs(&["box:audio_in_1".into(), "box:midi_out".into()]);
    assert!(failed.is_empty(), "{failed:?}");
    assert!(linked(&system, "box:audio_in_1", "Kadence:audio_in_1 2"));
    assert!(linked(&system, "box:midi_out", "Kadence:midi_out 2"));
}

#[test]
fn an_unplugged_device_keeps_its_port_name_when_picked_again() {
    let (mut host, system) = host();
    assert!(host.set_midi_inputs(&["keys:out".into()]).is_empty());
    assert!(linked(&system, "keys:out", "Kadence:out"));
    // Its port goes and is made again while the device is away (as after a
    // restart): it is still known to be hardware.
    host.set_midi_inputs(&[]);
    system.remove_port("keys:out");
    assert!(host.set_midi_inputs(&["keys:out".into()]).is_empty());
    system.add_port("keys:out", PortKind::Midi, PortDirection::Output, true);
    assert!(host.refresh_midi());
    assert!(linked(&system, "keys:out", "Kadence:out"));
}

/// PipeWire refuses a port's name for a moment after a port of that name
/// was removed; the source must not stay without a port for that.
#[test]
fn a_source_refused_a_port_gets_one_at_a_later_refresh() {
    let (mut host, system) = host();
    system.refuse_midi_inputs(2);
    let failed = host.set_midi_inputs(&["keys:out".into(), "seq:out".into()]);
    let failed: Vec<_> = failed.into_iter().map(|(source, _)| source).collect();
    assert_eq!(failed, ["keys:out", "seq:out"]);
    assert!(host.midi_inputs().is_empty());
    assert!(!host.session().wants_sync());

    assert!(host.refresh_midi(), "the sources got their ports");
    assert_eq!(
        host.midi_inputs(),
        [("keys:out".into(), true), ("seq:out".into(), true)]
    );
    assert!(linked(&system, "keys:out", "Kadence:out"));
    assert!(linked(&system, "seq:out", "Kadence:seq out"));
    assert_eq!(host.session().midi_sources().len(), 2);
    assert!(host.session().wants_sync(), "tracks can hear them now");
    assert!(!host.refresh_midi(), "nothing changed since");

    // A source that is not there now gets its port all the same, to be
    // connected when it comes.
    system.refuse_midi_inputs(1);
    assert_eq!(host.set_midi_inputs(&["pads:out".into()]).len(), 1);
    assert!(host.refresh_midi());
    assert_eq!(host.midi_inputs(), [("pads:out".into(), false)]);
}

/// Polls until `host` reports `health`, as the app's timer would.
fn wait_for_health(host: &AudioHost, health: HostHealth) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while host.health() != health {
        assert!(
            std::time::Instant::now() < deadline,
            "health stayed {:?}",
            host.health()
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

#[test]
fn a_lost_server_shows_in_health_until_the_restart() {
    let (mut host, system) = host();
    assert_eq!(host.health(), HostHealth::Ok);
    system.shut_down();
    wait_for_health(&host, HostHealth::ServerGone);
    // No server to go back to in this test: the restart ends up silent,
    // but on a backend that runs.
    let config = host.config().clone();
    host.restart(config);
    assert_eq!(host.kind(), HostKind::Silent);
    assert_eq!(host.health(), HostHealth::Ok);
    assert!(!host.server_appeared(), "this host does not want a server");
}

#[test]
fn a_panic_in_the_callback_shows_in_health() {
    let (host, system) = host();
    system.panic_callback();
    wait_for_health(&host, HostHealth::Crashed);
}

#[test]
fn a_server_rate_change_is_reported_while_the_engine_keeps_its_rate() {
    let (host, system) = host();
    assert_eq!(host.sample_rate(), 48_000);
    system.change_sample_rate(44_100);
    wait_for_health(&host, HostHealth::RateChanged(44_100));
    // The engine still runs at the rate it was built for, and says so.
    assert_eq!(host.sample_rate(), 48_000);
    assert_eq!(host.session().sample_rate(), 48_000.0);
}

/// Restarts go back to the server the host started on: here a pretend one
/// that goes away and comes back.
#[test]
fn restarts_follow_the_server_as_it_goes_and_comes_back() {
    let system = DummyBackend::new(Pacing::RealTime).system();
    let server = std::rc::Rc::new(PretendServer(system.clone()));
    let mut host = AudioHost::start_on(server, HostConfig::quiet("restart-test"));
    assert_eq!(host.kind(), HostKind::Jack);
    assert!(!host.server_appeared(), "it is on the server already");

    system.shut_down();
    wait_for_health(&host, HostHealth::ServerGone);
    host.restart(host.config().clone());
    assert_eq!(host.kind(), HostKind::Silent);
    assert!(host.last_error().is_some());
    assert!(!host.server_appeared());

    system.restore();
    assert!(host.server_appeared());
    system.run_at(44_100);
    host.restart(host.config().clone());
    assert_eq!(host.kind(), HostKind::Jack);
    assert_eq!(host.sample_rate(), 44_100, "the server's rate");
    assert_eq!(host.health(), HostHealth::Ok);
}

/// Headphones are plugged in and become the default device, whose ports
/// PipeWire lists first.
fn headphones_become_default(system: &DummySystem) {
    for port in ["headphones:playback_1", "headphones:playback_2"] {
        system.add_port(port, PortKind::Audio, PortDirection::Input, true);
    }
    system.prefer("headphones");
}

#[test]
fn audio_follows_the_default_output() {
    let (mut host, system) = host();
    headphones_become_default(&system);
    host.follow_default_output();
    for n in [1, 2] {
        let out = format!("Kadence:audio_out_{n}");
        assert!(linked(&system, &out, &format!("headphones:playback_{n}")));
        assert!(!linked(&system, &out, &format!("system:playback_{n}")));
    }
}

#[test]
fn audio_follows_when_the_device_it_plays_on_goes_away() {
    let (mut host, system) = host();
    headphones_become_default(&system);
    host.follow_default_output();
    system.remove_port("headphones:playback_1");
    system.remove_port("headphones:playback_2");
    host.follow_default_output();
    assert!(linked(&system, "Kadence:audio_out_1", "system:playback_1"));
    assert!(linked(&system, "Kadence:audio_out_2", "system:playback_2"));
}

#[test]
fn an_output_the_user_rewired_stays_put() {
    let (mut host, system) = host();
    system.add_port("rec:in", PortKind::Audio, PortDirection::Input, false);
    system.rewire("Kadence:audio_out_1", "system:playback_1", "rec:in");
    headphones_become_default(&system);
    host.follow_default_output();
    assert!(linked(&system, "Kadence:audio_out_1", "rec:in"));
    assert!(!linked(
        &system,
        "Kadence:audio_out_1",
        "headphones:playback_1"
    ));
    assert!(linked(
        &system,
        "Kadence:audio_out_2",
        "headphones:playback_2"
    ));
}

#[test]
fn an_output_the_user_moved_stays_theirs_when_its_old_device_goes() {
    let (mut host, system) = host();
    system.add_port("rec:in", PortKind::Audio, PortDirection::Input, false);
    system.rewire("Kadence:audio_out_1", "system:playback_1", "rec:in");
    // Seen before anything else changes.
    host.follow_default_output();
    headphones_become_default(&system);
    system.remove_port("system:playback_1");
    host.follow_default_output();
    assert!(linked(&system, "Kadence:audio_out_1", "rec:in"));
    assert!(!linked(
        &system,
        "Kadence:audio_out_1",
        "headphones:playback_1"
    ));
}

/// The only playback device is unplugged and plugged back in: its ports
/// come back under their names, without their connections.
#[test]
fn the_only_device_coming_back_gets_the_sound_again() {
    let (mut host, system) = host();
    host.follow_default_output();
    let ports = ["system:playback_1", "system:playback_2"];
    for port in ports {
        system.remove_port(port);
    }
    host.follow_default_output();
    host.follow_default_output();
    for port in ports {
        system.add_port(port, PortKind::Audio, PortDirection::Input, true);
    }
    host.follow_default_output();
    assert!(linked(&system, "Kadence:audio_out_1", "system:playback_1"));
    assert!(linked(&system, "Kadence:audio_out_2", "system:playback_2"));
}

/// As above between two looks (the audio server restarted, the machine
/// slept): all there is to see is a device with nothing connected to it.
#[test]
fn a_device_that_dropped_out_between_two_looks_gets_the_sound_again() {
    let (mut host, system) = host();
    headphones_become_default(&system);
    host.follow_default_output();
    for port in ["headphones:playback_1", "headphones:playback_2"] {
        system.remove_port(port);
    }
    headphones_become_default(&system);
    host.follow_default_output();
    assert!(linked(
        &system,
        "Kadence:audio_out_1",
        "headphones:playback_1"
    ));
    assert!(linked(
        &system,
        "Kadence:audio_out_2",
        "headphones:playback_2"
    ));
}

#[test]
fn a_mono_default_device_plays_both_sides_and_no_other_device_does() {
    let (mut host, system) = host();
    system.add_port(
        "headset:playback_MONO",
        PortKind::Audio,
        PortDirection::Input,
        true,
    );
    system.prefer("headset");
    host.follow_default_output();
    for n in [1, 2] {
        let out = format!("Kadence:audio_out_{n}");
        assert!(linked(&system, &out, "headset:playback_MONO"));
        assert!(!linked(&system, &out, &format!("system:playback_{n}")));
    }
}

#[test]
fn a_host_that_connects_nothing_follows_nothing() {
    let dummy = DummyBackend::new(Pacing::RealTime);
    let system = dummy.system();
    let config = HostConfig {
        use_server: false,
        ..HostConfig::quiet("Kadence")
    };
    let mut host = AudioHost::with_backend(Box::new(dummy), &config).unwrap();
    headphones_become_default(&system);
    host.follow_default_output();
    assert!(system.connections().is_empty());
}
