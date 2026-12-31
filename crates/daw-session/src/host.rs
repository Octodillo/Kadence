//! Runs a [`Session`] on a real audio backend.
//!
//! [`AudioHost`] opens JACK (on Plasma that is PipeWire through
//! `pipewire-jack`) and moves the session's processor into the backend's
//! callback. If no audio server answers, it falls back to the dummy backend
//! pacing itself in real time, so the app still runs (silently) and the
//! playhead still moves.
//!
//! MIDI: every source the user picks ([`AudioHost::set_midi_inputs`]) gets a
//! port of its own, so a track can listen to one device. The host connects
//! each source to its port whenever the source is there, which also covers
//! a device plugged back in, as long as [`AudioHost::refresh_midi`] is
//! called now and then; that also tries again for a source the server
//! would not give a port. Anything else can still be patched into the
//! general `midi_in` port, which every track listening to all inputs hears.

use std::collections::HashMap;
use std::rc::Rc;

use daw_backend::{
    AudioBackend, BackendConfig, BackendError, BackendHealth, DummyBackend, DummySystem,
    JackBackend, Latency, MAIN_MIDI_INPUT, MAIN_MIDI_OUTPUT, MAX_MIDI_INPUTS, MidiInputPort,
    Pacing, PortDirection, PortFilter, PortKind,
};
use daw_core::event::EventList;
use daw_core::time::TickTime;
use daw_engine::EngineConfig;

use crate::{Session, SessionConfig};

/// Largest block the engine processes at once; longer periods are split.
const MAX_FRAMES: u32 = 1024;

/// The audio server an [`AudioHost`] plays on when it can.
pub trait AudioServer {
    /// Whether the server seems to be there, judged without blocking:
    /// see [`daw_backend::server_listening`].
    fn listening(&self) -> bool;
    /// A backend that connects to the server when it is opened.
    fn backend(&self) -> Box<dyn AudioBackend>;
}

/// The JACK server: on Plasma, PipeWire through `pipewire-jack`.
pub struct JackServer;

impl AudioServer for JackServer {
    fn listening(&self) -> bool {
        daw_backend::server_listening()
    }

    fn backend(&self) -> Box<dyn AudioBackend> {
        Box::new(JackBackend::new())
    }
}

/// A pretend server around a [`DummySystem`], which tests shut down, bring
/// back and switch to another rate. Each start connects a new client to it.
pub struct PretendServer(pub DummySystem);

impl AudioServer for PretendServer {
    fn listening(&self) -> bool {
        self.0.is_up()
    }

    fn backend(&self) -> Box<dyn AudioBackend> {
        Box::new(self.0.backend(Pacing::RealTime))
    }
}

/// Which kind of backend is running.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum HostKind {
    /// An [`AudioServer`]'s: JACK, or a pretend one in tests.
    Jack,
    /// No audio server: a silent stand-in that keeps time.
    Silent,
}

/// What is wrong with the audio that is running, if anything. A lost server
/// and a crash last until [`AudioHost::restart`].
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum HostHealth {
    Ok,
    /// The audio server shut down or dropped us (`jackd` exited, PipeWire
    /// restarted). Nothing plays and the playhead stands still.
    ServerGone,
    /// The engine failed inside the audio callback, which is not called
    /// again: the output is silent and the playhead stands still.
    Crashed,
    /// The audio server switched to this rate, in Hz, while the engine
    /// still runs at the one it was built for, so everything plays at the
    /// wrong speed and pitch.
    RateChanged(u32),
}

/// How to run audio. JACK servers decide the rate and period themselves,
/// so those two are requests.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostConfig {
    pub sample_rate: u32,
    pub buffer_size: u32,
    /// Try an audio server before falling back to silence.
    pub use_server: bool,
    /// Our client's name in patchbays, and the first part of our port
    /// names. PipeWire does not rename a second client with a name already
    /// taken, so runs that may meet the app (tests) need names of their own.
    pub client_name: String,
    /// Connect our audio ports to the system's physical inputs and outputs
    /// on start: the speakers and the microphone. Off, nothing is heard
    /// until someone patches us in.
    pub auto_connect: bool,
    /// Open a client only when the server seems to be there
    /// ([`AudioServer::listening`]); without it, run silent at once.
    /// Opening a client with no server can hang for good under
    /// pipewire-jack, so this is on unless the server's socket lives
    /// somewhere the probe does not look. Off, only the open is affected:
    /// [`AudioHost::server_appeared`] still needs the socket, so after the
    /// server goes away audio comes back when the user restarts it.
    pub require_socket: bool,
}

impl Default for HostConfig {
    fn default() -> Self {
        Self {
            sample_rate: 48_000,
            buffer_size: 256,
            use_server: true,
            client_name: daw_core::plugin::HOST_NAME.into(),
            auto_connect: true,
            require_socket: true,
        }
    }
}

impl HostConfig {
    /// The defaults under `client_name`, connected to no hardware: for
    /// tests and benchmarks, which run on the real server but must not be
    /// heard or pick up the microphone.
    pub fn quiet(client_name: impl Into<String>) -> Self {
        Self {
            client_name: client_name.into(),
            auto_connect: false,
            ..Self::default()
        }
    }
}

/// A MIDI source another client offers, as [`AudioHost::midi_sources`]
/// lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MidiSource {
    /// Full port name, `client:port`; what settings and tracks store.
    pub name: String,
    /// A hardware device rather than another program.
    pub is_physical: bool,
}

/// A source the user picked, and the port of ours it plays into.
#[derive(Clone, Debug)]
struct MidiLink {
    source: String,
    port: MidiInputPort,
    /// Connected as far as we know; cleared when the source goes away, so
    /// it is connected again when it comes back.
    connected: bool,
    /// The last attempt to connect was refused. Attempts repeat about once a
    /// second, so only the first refusal in a row is logged.
    refused: bool,
}

/// Where one of our audio outputs plays.
#[derive(Debug)]
enum Placed {
    /// On this playback port, where we connected it.
    At(String),
    /// Wherever the user moved it: no longer ours to move.
    ByUser,
}

/// A backend with a session running on it.
pub struct AudioHost {
    /// What [`restart`](Self::restart) tries first.
    server: Rc<dyn AudioServer>,
    backend: Box<dyn AudioBackend>,
    kind: HostKind,
    session: Session,
    config: HostConfig,
    last_error: Option<String>,
    /// Where each audio output plays, by our port's name, as
    /// [`follow_default_output`](Self::follow_default_output) last found
    /// or put it.
    outputs: Vec<(String, Placed)>,
    /// The MIDI sources the user picked, in order.
    midi_wanted: Vec<String>,
    midi: Vec<MidiLink>,
    /// Whether each MIDI source seen so far is hardware, so its port keeps
    /// the same name when it is made again while the source is unplugged
    /// (after a restart).
    midi_physical: HashMap<String, bool>,
}

/// Why [`AudioHost::start`] did not try the server: it found no socket.
fn no_server() -> BackendError {
    BackendError::Connect(
        "no audio server is running (found neither a PipeWire nor a JACK socket)".into(),
    )
}

/// Engine event source 0 is the general `midi_in` port; the port in backend
/// slot `i` is source `i + 1`.
fn engine_source(slot: usize) -> usize {
    slot + 1
}

impl AudioHost {
    /// Starts audio with `config` on the JACK server, falling back to a
    /// silent backend.
    pub fn start(config: HostConfig) -> Self {
        Self::start_on(Rc::new(JackServer), config)
    }

    /// Starts audio with `config` on `server`, falling back to a silent
    /// backend. Restarts go to `server` too.
    pub fn start_on(server: Rc<dyn AudioServer>, config: HostConfig) -> Self {
        let mut last_error = None;
        if config.use_server {
            let opened = if config.require_socket && !server.listening() {
                Err(no_server())
            } else {
                Self::open(server.clone(), server.backend(), HostKind::Jack, &config)
            };
            match opened {
                Ok(host) => return host,
                Err(e) => last_error = Some(e.to_string()),
            }
        }
        let mut host = Self::open(
            server,
            Box::new(DummyBackend::new(Pacing::RealTime)),
            HostKind::Silent,
            &config,
        )
        .expect("the dummy backend always opens");
        host.last_error = last_error;
        host
    }

    /// Runs on `backend` (a [`DummyBackend`] in tests). It counts as
    /// [`HostKind::Silent`], and [`restart`](Self::restart) replaces it with
    /// the usual choice, on the JACK server.
    pub fn with_backend(
        backend: Box<dyn AudioBackend>,
        config: &HostConfig,
    ) -> Result<Self, BackendError> {
        Self::open(Rc::new(JackServer), backend, HostKind::Silent, config)
    }

    fn open(
        server: Rc<dyn AudioServer>,
        mut backend: Box<dyn AudioBackend>,
        kind: HostKind,
        config: &HostConfig,
    ) -> Result<Self, BackendError> {
        backend.open(BackendConfig {
            client_name: config.client_name.clone(),
            audio_inputs: 2,
            audio_outputs: 2,
            midi_input: true,
            midi_output: false,
            sample_rate: Some(config.sample_rate),
            buffer_size: Some(config.buffer_size),
            midi_capacity: 1024,
        })?;
        let rate = backend.sample_rate();
        let (session, mut processor) = Session::new(SessionConfig {
            engine: EngineConfig {
                sample_rate: rate,
                max_frames: MAX_FRAMES,
                event_sources: 1 + MAX_MIDI_INPUTS,
                ..Default::default()
            },
            inputs: 2,
            outputs: 2,
        });
        // Backend MIDI arrives with frame offsets inside the period, which is
        // what the processor wants too.
        backend.start(Box::new(move |cycle| {
            // Source 0, then the port in each slot (see `engine_source`).
            let mut sources: [&EventList; 1 + MAX_MIDI_INPUTS] =
                [cycle.midi_in; 1 + MAX_MIDI_INPUTS];
            for (to, list) in sources[1..].iter_mut().zip(cycle.midi_inputs) {
                *to = list;
            }
            processor.process_sources(
                cycle.frames as usize,
                cycle.audio_in,
                cycle.audio_out,
                &sources,
            );
        }))?;
        let mut outputs = Vec::new();
        if config.auto_connect {
            // Audio only: MIDI sources get ports of their own, not all the
            // main input.
            daw_backend::connect_physical(backend.as_mut(), false);
            // Only what did get connected: the rest is tried again.
            outputs = daw_backend::default_outputs(backend.as_ref())
                .into_iter()
                .filter(|(ours, to)| backend.is_connected(ours, to))
                .map(|(ours, to)| (ours, Placed::At(to)))
                .collect();
        }
        Ok(Self {
            server,
            backend,
            kind,
            session,
            config: config.clone(),
            last_error: None,
            outputs,
            midi_wanted: Vec::new(),
            midi: Vec::new(),
            midi_physical: HashMap::new(),
        })
    }

    /// Whether the audio still does its job; see [`HostHealth`]. Cheap
    /// enough to ask every second or so.
    pub fn health(&self) -> HostHealth {
        match self.backend.health() {
            BackendHealth::ServerGone => HostHealth::ServerGone,
            BackendHealth::CallbackPanicked => HostHealth::Crashed,
            BackendHealth::Ok => {
                let rate = self.backend.sample_rate().round() as u32;
                if rate == self.sample_rate() {
                    HostHealth::Ok
                } else {
                    HostHealth::RateChanged(rate)
                }
            }
        }
    }

    /// Whether this host runs silent for want of an audio server and one
    /// seems to be there now, so a [`restart`](Self::restart) would bring
    /// sound back. Only asks [`AudioServer::listening`], which never
    /// blocks; the restart tells whether the server really takes a client.
    pub fn server_appeared(&self) -> bool {
        self.kind == HostKind::Silent && self.config.use_server && self.server.listening()
    }

    /// Keeps our audio outputs on the default playback device: moves them
    /// when the default changes, as when headphones are plugged in, and
    /// connects them again when the device they played on went away or came
    /// back. An output found connected somewhere we did not put it is the
    /// user's from then on and stays as they left it. One connected to
    /// nothing is not told apart from one whose device dropped out for a
    /// moment, so it is connected again. Does nothing without
    /// [`auto_connect`](HostConfig::auto_connect). Call now and then (a
    /// second is fine).
    pub fn follow_default_output(&mut self) {
        if !self.config.auto_connect {
            return;
        }
        let inputs = PortFilter {
            kind: Some(PortKind::Audio),
            direction: Some(PortDirection::Input),
            physical_only: false,
        };
        let inputs = self.backend.list_ports(&inputs).unwrap_or_default();
        for (ours, to) in daw_backend::default_outputs(self.backend.as_ref()) {
            let i = self.outputs.iter().position(|(o, _)| *o == ours);
            let placed = i.map(|i| &self.outputs[i].1);
            if matches!(placed, Some(Placed::ByUser)) {
                continue;
            }
            // Where it plays now, whoever connected it.
            let linked = |port: &str| self.backend.is_connected(&ours, port);
            let links: Vec<&str> = inputs
                .iter()
                .map(|p| p.name.as_str())
                .filter(|p| linked(p))
                .collect();
            let old = match placed {
                Some(Placed::At(at)) if links.contains(&at.as_str()) => Some(at.clone()),
                _ => None,
            };
            let now = if old.is_none() && !links.is_empty() && !links.contains(&to.as_str()) {
                Placed::ByUser
            } else {
                // Connected before it is disconnected, so a refusal leaves
                // the sound where it was, to be tried again next time.
                if !links.contains(&to.as_str())
                    && let Err(e) = self.backend.connect(&ours, &to)
                {
                    log::debug!("moving {ours} to {to}: {e}");
                    continue;
                }
                if let Some(old) = old.filter(|old| *old != to)
                    && let Err(e) = self.backend.disconnect(&ours, &old)
                {
                    log::debug!("moving {ours} off {old}: {e}");
                }
                Placed::At(to)
            };
            match i {
                Some(i) => self.outputs[i].1 = now,
                None => self.outputs.push((ours, now)),
            }
        }
    }

    /// Gives each source in `sources` (full port names, see
    /// [`midi_sources`](Self::midi_sources)) a MIDI input port of its own
    /// and connects it when it is there; drops the ports of sources no
    /// longer listed. Kept across [`restart`](Self::restart). Returns the
    /// sources that could not get a port, with why.
    pub fn set_midi_inputs(&mut self, sources: &[String]) -> Vec<(String, BackendError)> {
        let mut wanted: Vec<String> = Vec::new();
        for s in sources {
            if !wanted.contains(s) {
                wanted.push(s.clone());
            }
        }
        self.midi_wanted = wanted;
        let mut i = 0;
        while i < self.midi.len() {
            if self.midi_wanted.contains(&self.midi[i].source) {
                i += 1;
                continue;
            }
            let link = self.midi.remove(i);
            if let Err(e) = self.backend.remove_midi_input(link.port.slot) {
                log::warn!("could not remove the MIDI input for {}: {e}", link.source);
            }
        }
        let failed = self.link_wanted();
        self.connect_midi();
        self.publish_midi_sources();
        failed
    }

    /// Gives every wanted source that has no port one. Returns the sources
    /// that could not get one, with why.
    fn link_wanted(&mut self) -> Vec<(String, BackendError)> {
        let mut failed = Vec::new();
        for source in self.midi_wanted.clone() {
            if self.midi.iter().any(|l| l.source == source) {
                continue;
            }
            match self.add_midi_link(&source) {
                Ok(link) => self.midi.push(link),
                Err(e) => failed.push((source, e)),
            }
        }
        failed
    }

    /// A port for `source`, named after it and unique among ours.
    fn add_midi_link(&mut self, source: &str) -> Result<MidiLink, BackendError> {
        for s in self.midi_sources() {
            self.midi_physical.insert(s.name, s.is_physical);
        }
        // A source never seen counts as a program.
        let physical = self.midi_physical.get(source).copied().unwrap_or(false);
        let base = midi_port_base(source, physical);
        // Every port of ours, not only the MIDI inputs: a hardware source
        // named like `x:audio_in_1` must not take an audio port's name.
        let all = PortFilter {
            kind: None,
            direction: None,
            physical_only: false,
        };
        let taken: Vec<String> = self
            .backend
            .list_ports(&all)
            .unwrap_or_default()
            .into_iter()
            .filter(|p| p.is_ours)
            .map(|p| {
                p.name
                    .split_once(':')
                    .map_or(p.name.clone(), |(_, n)| n.to_owned())
            })
            .collect();
        let mut name = base.clone();
        let mut n = 2;
        while taken.contains(&name) || name == MAIN_MIDI_INPUT || name == MAIN_MIDI_OUTPUT {
            name = format!("{base} {n}");
            n += 1;
        }
        let port = self.backend.add_midi_input(&name)?;
        Ok(MidiLink {
            source: source.to_owned(),
            port,
            connected: false,
            refused: false,
        })
    }

    /// Connects every picked source that is there and not connected yet,
    /// and tries again to give a port to the picked sources that could not
    /// get one: a server can refuse a port for a moment (PipeWire does,
    /// with the name of a port just removed). Call now and then (a second
    /// is fine) so devices plugged back in are heard again. Returns whether
    /// a source came or went, or got its port.
    pub fn refresh_midi(&mut self) -> bool {
        let ports = self.midi.len();
        self.link_wanted();
        let linked = self.midi.len() > ports;
        if linked {
            self.publish_midi_sources();
        }
        // Not `||`: the sources are connected either way.
        self.connect_midi() | linked
    }

    /// Connects every source with a port that is there and not connected
    /// yet. Returns whether a source came or went.
    fn connect_midi(&mut self) -> bool {
        self.backend.collect_removed();
        let present: Vec<String> = self.midi_sources().into_iter().map(|s| s.name).collect();
        let mut changed = false;
        for link in &mut self.midi {
            let here = present.contains(&link.source);
            if !here {
                changed |= link.connected;
                link.connected = false;
                link.refused = false;
                continue;
            }
            // Connect even when we think it is: the source may have gone
            // and come back between two polls (a USB reset), which drops
            // the link without us seeing it. "Already connected" is fine.
            let was = link.connected;
            match self.backend.connect(&link.source, &link.port.name) {
                Ok(()) => {}
                // Made already (by a session manager, or before a restart).
                Err(BackendError::Connection { reason, .. }) if reason.contains("already") => {}
                Err(e) => {
                    if !std::mem::replace(&mut link.refused, true) {
                        log::warn!(
                            "could not connect {} to {}: {e}",
                            link.source,
                            link.port.name
                        );
                    }
                    continue;
                }
            }
            link.refused = false;
            link.connected = true;
            changed |= !was;
        }
        changed
    }

    /// The MIDI sources other clients offer now: hardware and programs.
    pub fn midi_sources(&self) -> Vec<MidiSource> {
        let filter = PortFilter {
            kind: Some(PortKind::Midi),
            direction: Some(PortDirection::Output),
            physical_only: false,
        };
        self.backend
            .list_ports(&filter)
            .unwrap_or_default()
            .into_iter()
            .filter(|p| !p.is_ours)
            .map(|p| MidiSource {
                name: p.name,
                is_physical: p.is_physical,
            })
            .collect()
    }

    /// The sources given ports by [`set_midi_inputs`](Self::set_midi_inputs),
    /// each with whether it is connected now.
    pub fn midi_inputs(&self) -> Vec<(String, bool)> {
        self.midi
            .iter()
            .map(|l| (l.source.clone(), l.connected))
            .collect()
    }

    fn publish_midi_sources(&mut self) {
        let map: HashMap<String, usize> = self
            .midi
            .iter()
            .map(|l| (l.source.clone(), engine_source(l.port.slot)))
            .collect();
        self.session.set_midi_sources(map);
    }

    /// Restarts audio with a new configuration. The session is recreated at
    /// the new rate, so sync it again afterwards; the play position is kept.
    pub fn restart(&mut self, config: HostConfig) {
        let position = self.session.position();
        let looped = self.session.loop_range();
        let playing = self.session.is_playing();
        let tempo = self.session.tempo().clone();
        let midi = std::mem::take(&mut self.midi_wanted);
        let physical = std::mem::take(&mut self.midi_physical);
        // Saved while the old engine still plays them; restored at the new rate.
        let plugins = self.session.take_plugins();
        let _ = self.backend.close();
        *self = Self::start_on(self.server.clone(), config);
        self.midi_physical = physical;
        self.session.set_plugins(plugins);
        self.set_midi_inputs(&midi);
        // Positions are in ticks: map them with the project's tempo, not the
        // fresh session's default, so the playhead stays on the same bar.
        // The next sync applies the tempo to the engine.
        self.session.tempo = tempo;
        let _ = self.session.set_loop(looped);
        let _ = self.session.locate(position);
        if playing {
            let _ = self.session.play();
        }
    }

    pub fn session(&self) -> &Session {
        &self.session
    }

    pub fn session_mut(&mut self) -> &mut Session {
        &mut self.session
    }

    pub fn kind(&self) -> HostKind {
        self.kind
    }

    pub fn config(&self) -> &HostConfig {
        &self.config
    }

    /// Why the audio server could not be used, when running silent.
    pub fn last_error(&self) -> Option<&str> {
        self.last_error.as_deref()
    }

    /// The rate the engine runs at: the backend's when it was opened. A
    /// server that changes its rate later shows in [`health`](Self::health).
    pub fn sample_rate(&self) -> u32 {
        self.session.sample_rate().round() as u32
    }

    pub fn buffer_size(&self) -> u32 {
        self.backend.buffer_size()
    }

    /// The backend's input and output latency as it reports it now.
    pub fn latency(&self) -> Latency {
        self.backend.latency()
    }

    /// Cycles the backend missed (xruns) since it started.
    pub fn xruns(&self) -> u64 {
        self.backend.stats().xruns
    }

    pub fn backend(&self) -> &dyn AudioBackend {
        self.backend.as_ref()
    }

    pub fn position(&self) -> TickTime {
        self.session.position()
    }
}

impl Drop for AudioHost {
    fn drop(&mut self) {
        // Stop the callback (and drop the processor) before the session.
        let _ = self.backend.close();
    }
}

/// The name for our port that listens to `source`. Hardware ports name
/// the device in the port part, and their client is a bridge shared by
/// every device (`system`, `Midi-Bridge`, `a2j`), so only the port part is
/// kept. A program's port part is often generic (`out`, `midi_out`), so its
/// client name is kept in front: `seq:out` becomes `seq out`.
fn midi_port_base(source: &str, physical: bool) -> String {
    let name = match source.split_once(':') {
        Some((_, port)) if physical => port.to_owned(),
        Some((client, port)) => format!("{client} {port}"),
        None => source.to_owned(),
    };
    daw_backend::port_short_name(&name)
}
