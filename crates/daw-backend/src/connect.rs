//! Connecting our ports to the hardware, the same way on every backend.

use crate::{AudioBackend, PortDirection, PortFilter, PortInfo, PortKind};

/// The port part of the main MIDI input's name
/// ([`BackendConfig::midi_input`](crate::BackendConfig::midi_input)).
pub const MAIN_MIDI_INPUT: &str = "midi_in";
/// The port part of the MIDI output's name
/// ([`BackendConfig::midi_output`](crate::BackendConfig::midi_output)).
pub const MAIN_MIDI_OUTPUT: &str = "midi_out";

/// The ports of one kind and direction: ours, or the hardware's.
fn list(
    backend: &dyn AudioBackend,
    kind: PortKind,
    direction: PortDirection,
    ours: bool,
) -> Vec<PortInfo> {
    let filter = PortFilter {
        kind: Some(kind),
        direction: Some(direction),
        physical_only: !ours,
    };
    backend
        .list_ports(&filter)
        .unwrap_or_default()
        .into_iter()
        .filter(|p| p.is_ours == ours)
        .collect()
}

/// Which playback port each of our audio outputs belongs on, as (ours,
/// theirs) full names: in order, onto the ports of the first playback device
/// the server lists. PipeWire lists the default device first, so this
/// changes when the default does. Only that device's ports are used: an
/// output it has no port for goes onto its last one, so a mono headset
/// plays both sides and none of the sound is left on another device.
pub fn default_outputs(backend: &dyn AudioBackend) -> Vec<(String, String)> {
    let ours = list(backend, PortKind::Audio, PortDirection::Output, true);
    let theirs = list(backend, PortKind::Audio, PortDirection::Input, false);
    let Some(first) = theirs.first() else {
        return Vec::new();
    };
    let device = device_of(&first.name).to_owned();
    let device: Vec<PortInfo> = theirs
        .into_iter()
        .take_while(|p| device_of(&p.name) == device)
        .collect();
    ours.into_iter()
        .enumerate()
        .map(|(i, ours)| (ours.name, device[i.min(device.len() - 1)].name.clone()))
        .collect()
}

/// The device (the client) part of a port's full name.
fn device_of(port: &str) -> &str {
    port.split_once(':').map_or(port, |(device, _)| device)
}

/// Connects our ports to the system's physical ones: our audio outputs to the
/// playback ports and the capture ports to our audio inputs, each in order,
/// so the speakers and the microphone. With `midi`, also every hardware MIDI
/// source to our main MIDI input.
///
/// Call it once after [`open`](AudioBackend::open), before or after
/// [`start`](AudioBackend::start); a backend keeps the links over a stop and
/// start, so calling it again would bring back what the user has unplugged
/// since. Pairs that are already connected (a session manager may link us
/// first) or cannot be are skipped.
///
/// Our ports pair up in the order the backend lists them, which is the order
/// they were registered in: `audio_out_1` first.
pub fn connect_physical(backend: &mut dyn AudioBackend, midi: bool) {
    use PortDirection::{Input, Output};
    use PortKind::{Audio, Midi};
    let list = |kind, direction, ours| list(&*backend, kind, direction, ours);
    let mut pairs: Vec<(String, String)> = default_outputs(&*backend);
    pairs.extend(
        list(Audio, Output, false)
            .into_iter()
            .zip(list(Audio, Input, true))
            .map(|(a, b)| (a.name, b.name)),
    );
    if midi {
        // The main input alone: a port from `add_midi_input` is the
        // caller's to connect, whatever it is called.
        let added = backend.midi_inputs();
        let main = list(Midi, Input, true).into_iter().find(|p| {
            p.name.split_once(':').map(|(_, port)| port) == Some(MAIN_MIDI_INPUT)
                && !added.iter().any(|a| a.name == p.name)
        });
        if let Some(main) = main {
            pairs.extend(
                list(Midi, Output, false)
                    .into_iter()
                    .map(|source| (source.name, main.name.clone())),
            );
        }
    }
    for (from, to) in pairs {
        if let Err(e) = backend.connect(&from, &to) {
            log::debug!("auto-connect {from} -> {to}: {e}");
        }
    }
}
