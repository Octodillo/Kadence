//! Audio and MIDI I/O for the DAW.
//!
//! An [`AudioBackend`] opens ports on some audio system and calls one process
//! callback per audio period with a [`BackendCycle`]. Two backends ship here:
//!
//! - [`JackBackend`] talks to a JACK server. On a Plasma desktop that server is
//!   PipeWire through its `libjack` replacement (`pipewire-jack`), so this is
//!   also our PipeWire backend. `libjack` is loaded at run time, so building
//!   needs no JACK headers.
//! - [`DummyBackend`] drives the callback from an ordinary thread, either at
//!   real-time pace or as fast as possible. Tests use it.
//!
//! The callback runs on the real-time thread. It must not allocate, lock, log
//! or do I/O. When the binary installs [`RtAllocCounter`] as
//! its global allocator, allocations in a cycle show up in
//! [`BackendStats::rt_alloc_violations`].

mod alloc;
mod connect;
mod cycle;
mod dummy;
mod jack_backend;
mod link_log;
mod listening;
mod stats;

pub use alloc::RtAllocCounter;
pub use connect::{MAIN_MIDI_INPUT, MAIN_MIDI_OUTPUT, connect_physical, default_outputs};
pub use cycle::BackendCycle;
pub(crate) use cycle::{MidiInputs, MidiInputsControl, midi_inputs};
pub use dummy::{DummyBackend, DummySystem, MidiInjector, MidiTap, Pacing};
pub use jack_backend::JackBackend;
pub use listening::server_listening;
pub use stats::{BackendHealth, BackendStats};

/// Most MIDI input ports [`AudioBackend::add_midi_input`] adds at once.
pub const MAX_MIDI_INPUTS: usize = 32;

/// A MIDI input port made by [`AudioBackend::add_midi_input`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MidiInputPort {
    /// Its events are in [`BackendCycle::midi_inputs`]`[slot]`.
    pub slot: usize,
    /// Full name, `client:port`, as passed to [`AudioBackend::connect`].
    pub name: String,
}

/// The process callback a backend calls once per audio period.
pub type ProcessCallback = Box<dyn FnMut(&mut BackendCycle) + Send>;

/// What to open: how many ports, and what the audio system should run at.
#[derive(Clone, Debug)]
pub struct BackendConfig {
    /// Client name shown in patchbays (qpwgraph, Helvum, Carla).
    pub client_name: String,
    pub audio_inputs: u16,
    pub audio_outputs: u16,
    pub midi_input: bool,
    pub midi_output: bool,
    /// Requested sample rate. JACK and PipeWire pick the rate themselves; a
    /// backend that cannot honour this reports the real rate from
    /// [`AudioBackend::sample_rate`]. The dummy backend uses it as given.
    pub sample_rate: Option<u32>,
    /// Requested period size in frames. JACK asks the server for it; the
    /// server may refuse or change it later. Callbacks must read
    /// [`BackendCycle::frames`] every cycle, never assume a fixed size.
    pub buffer_size: Option<u32>,
    /// Capacity of the MIDI in and MIDI out event lists, per cycle. Events
    /// beyond it are dropped and counted in [`BackendStats::midi_dropped`].
    pub midi_capacity: usize,
}

impl Default for BackendConfig {
    fn default() -> Self {
        Self {
            client_name: "daw".into(),
            audio_inputs: 2,
            audio_outputs: 2,
            midi_input: true,
            midi_output: false,
            sample_rate: None,
            buffer_size: None,
            midi_capacity: 1024,
        }
    }
}

/// The kind of data a port carries.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum PortKind {
    Audio,
    Midi,
}

/// Direction from the port's own point of view: an `Output` port produces
/// data (a capture device, or our own outputs), an `Input` port consumes it.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum PortDirection {
    Input,
    Output,
}

/// A port on the audio system, as listed by [`AudioBackend::list_ports`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PortInfo {
    /// Full name, `client:port`, as passed to [`AudioBackend::connect`].
    pub name: String,
    pub kind: PortKind,
    pub direction: PortDirection,
    /// A hardware port (sound card, MIDI device) rather than another app.
    pub is_physical: bool,
    /// One of the ports this backend registered.
    pub is_ours: bool,
}

/// Which ports [`AudioBackend::list_ports`] returns. `None` matches all.
#[derive(Clone, Debug, Default)]
pub struct PortFilter {
    pub kind: Option<PortKind>,
    pub direction: Option<PortDirection>,
    pub physical_only: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum BackendError {
    #[error("the backend is not open")]
    NotOpen,
    #[error("the backend is already open")]
    AlreadyOpen,
    #[error("the backend is already running")]
    AlreadyRunning,
    #[error("could not reach the audio server: {0}")]
    Connect(String),
    #[error("could not register port {0}")]
    Port(String),
    #[error("could not connect {from} to {to}: {reason}")]
    Connection {
        from: String,
        to: String,
        reason: String,
    },
    #[error("invalid configuration: {0}")]
    Config(String),
    #[error("{0}")]
    Other(String),
}

/// An audio and MIDI I/O system.
///
/// Lifecycle: [`open`](Self::open) registers ports, [`start`](Self::start)
/// begins calling the process callback, [`stop`](Self::stop) ends it and
/// drops the callback on the calling thread. `stop` then `start` again is
/// allowed, and keeps the connections made while open, including ones made
/// before the first `start`. Dropping a backend stops and closes it.
pub trait AudioBackend: Send {
    /// A short human-readable name, for settings pages ("JACK", "Dummy").
    fn name(&self) -> &'static str;

    fn open(&mut self, cfg: BackendConfig) -> Result<(), BackendError>;

    /// Begins calling `cb` once per period.
    ///
    /// If the audio system refuses to start (JACK: activation fails), the
    /// backend is left closed and must be [`open`](Self::open)ed again. In
    /// that case `cb` may never be dropped, because the JACK library can
    /// still hold it, so don't rely on its drop to signal anything.
    fn start(&mut self, cb: ProcessCallback) -> Result<(), BackendError>;

    /// Ends the callback and keeps the backend open.
    ///
    /// If the audio system fails to stop (JACK: deactivation fails, as it
    /// can once the server is gone), the backend is left closed, as after
    /// [`close`](Self::close), and the error says so. A callback that
    /// panicked is no such failure: [`health`](Self::health) reports it.
    fn stop(&mut self) -> Result<(), BackendError>;

    /// Stop if running, then unregister ports and disconnect from the server.
    /// The backend is closed afterwards even when this returns an error,
    /// which then only tells what went wrong on the way.
    fn close(&mut self) -> Result<(), BackendError>;

    fn is_running(&self) -> bool;

    /// Current sample rate in Hz. `0.0` before [`open`](Self::open).
    fn sample_rate(&self) -> f64;

    /// Current maximum period size in frames. It can change while running
    /// (PipeWire changes its quantum when other apps ask for lower latency).
    /// `0` before [`open`](Self::open).
    fn buffer_size(&self) -> u32;

    fn list_ports(&self, filter: &PortFilter) -> Result<Vec<PortInfo>, BackendError>;

    /// Connect an output port to an input port, both by full name.
    fn connect(&mut self, from: &str, to: &str) -> Result<(), BackendError>;

    fn disconnect(&mut self, from: &str, to: &str) -> Result<(), BackendError>;

    /// Whether the output port `from` is connected to the input port `to`,
    /// both by full name. `false` when either is not there.
    fn is_connected(&self, from: &str, to: &str) -> bool;

    /// Counters shared with the real-time thread. Cheap; safe to poll from a
    /// UI timer.
    fn stats(&self) -> BackendStats;

    /// Whether the backend still works, since the last
    /// [`open`](Self::open): the two failures a running backend cannot
    /// report any other way, because they happen on the audio system's
    /// threads. Poll it from a UI timer; it only reads flags those threads
    /// set, and never waits for them.
    ///
    /// The backend does not recover by itself. After
    /// [`ServerGone`](BackendHealth::ServerGone), [`close`](Self::close) it
    /// and open one again; after
    /// [`CallbackPanicked`](BackendHealth::CallbackPanicked),
    /// [`stop`](Self::stop) and [`start`](Self::start) clear it. A server
    /// that changes its sample rate is not a failure: compare
    /// [`sample_rate`](Self::sample_rate) with the rate you built for.
    fn health(&self) -> BackendHealth;

    /// Registers another MIDI input port, `name` on this client, while open
    /// or running, so MIDI from different sources stays apart. Its events
    /// arrive in [`BackendCycle::midi_inputs`] from a cycle soon after. The
    /// port lasts until [`remove_midi_input`](Self::remove_midi_input) or
    /// [`close`](Self::close), across `stop` and `start`.
    fn add_midi_input(&mut self, name: &str) -> Result<MidiInputPort, BackendError>;

    /// Unregisters a port made by [`add_midi_input`](Self::add_midi_input).
    /// Its slot may be given to a later port.
    fn remove_midi_input(&mut self, slot: usize) -> Result<(), BackendError>;

    /// The ports made by [`add_midi_input`](Self::add_midi_input) that are
    /// still there.
    fn midi_inputs(&self) -> Vec<MidiInputPort>;

    /// Finishes removals the audio thread has caught up with since
    /// [`remove_midi_input`](Self::remove_midi_input), such as
    /// unregistering ports. Call it now and then (the host does on every
    /// MIDI refresh).
    fn collect_removed(&mut self) {}

    /// How late our ports are against the hardware, as the audio system
    /// reports it now. Recording uses it to line takes up with what the
    /// player heard. Zero when the backend doesn't know.
    fn latency(&self) -> Latency {
        Latency::default()
    }
}

/// Port latency in frames.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct Latency {
    /// From the sound reaching the hardware input to it arriving in our
    /// input ports.
    pub input: u32,
    /// From our output ports to the sound leaving the hardware output.
    pub output: u32,
}

impl Latency {
    /// The round trip: input plus output.
    pub fn total(&self) -> u32 {
        self.input.saturating_add(self.output)
    }
}

/// The short name for a port made from `name`: JACK separates client and
/// port with `:`, so that becomes `-`, and the length is capped in bytes,
/// well inside JACK's 256-byte full name, with room for a number after it.
pub fn port_short_name(name: &str) -> String {
    const MAX_BYTES: usize = 64;
    let mut cleaned = String::new();
    for c in name
        .chars()
        .map(|c| if c == ':' || c.is_control() { '-' } else { c })
    {
        if cleaned.len() + c.len_utf8() > MAX_BYTES {
            break;
        }
        cleaned.push(c);
    }
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        MAIN_MIDI_INPUT.into()
    } else {
        trimmed.to_owned()
    }
}

/// Runs one cycle body under the allocation guard, and counts any allocation
/// it catches in [`BackendStats::rt_alloc_violations`]. It only counts:
/// printing from the real-time thread would cost more than the allocation it
/// reports. Without [`RtAllocCounter`] installed nothing is ever caught, and
/// the guard costs two thread-local reads a cycle.
#[inline]
pub(crate) fn rt_guard<R>(shared: &stats::SharedStats, f: impl FnOnce() -> R) -> R {
    let before = alloc::violations();
    let r = alloc::forbid(f);
    let caught = alloc::violations().wrapping_sub(before);
    if caught > 0 {
        shared
            .rt_alloc_violations
            .fetch_add(caught, std::sync::atomic::Ordering::Relaxed);
    }
    r
}

#[cfg(test)]
mod tests {
    use super::port_short_name;

    #[test]
    fn short_names_are_capped_in_bytes_on_a_char_boundary() {
        assert_eq!(port_short_name("seq out"), "seq out");
        assert_eq!(port_short_name("a:b"), "a-b");
        assert_eq!(port_short_name("  "), crate::MAIN_MIDI_INPUT);
        let wide = "🎹".repeat(40);
        let short = port_short_name(&wide);
        assert!(short.len() <= 64, "{} bytes", short.len());
        assert_eq!(short, "🎹".repeat(16));
    }
}
