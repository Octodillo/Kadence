//! The shared-memory block one sandboxed plugin's audio and events go through, and the futex
//! that hands each audio cycle between the application and the host process.
//!
//! One cycle: the application writes inputs, events and transport while the state word is not
//! [`REQUEST`], stores [`REQUEST`] and wakes the host. The host processes, writes outputs and
//! events, stores [`DONE`] and wakes the application. Each side touches the buffers only while
//! the state word says it is that side's turn, and the state word is stored with `Release` and
//! loaded with `Acquire`, so the buffers need no other synchronisation.

use std::fs::{File, OpenOptions};
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::time::Duration;

use daw_core::event::{Event, EventKind};
use daw_core::node::{TransportLoop, TransportState};
use daw_core::time::{MusicalPosition, SampleTime};
use memmap2::MmapMut;

const MAGIC: u32 = u32::from_le_bytes(*b"KDSB");
const VERSION: u32 = 8;
/// Bytes reserved for [`Header`] at the start of the block.
const HEADER_BYTES: usize = 256;
/// `u64` words per event record.
const EVENT_WORDS: usize = 4;

/// Events each direction can carry per cycle; more are dropped.
pub const EVENT_CAPACITY: u32 = 1024;
/// The most audio channels a sandboxed plugin can have in each direction.
pub const MAX_CHANNELS: usize = 64;

/// State word values.
pub const IDLE: u32 = 0;
pub const REQUEST: u32 = 1;
pub const DONE: u32 = 2;

/// Header flag: call `Node::reset` before processing this cycle.
pub const FLAG_RESET: u32 = 1;

/// The start of the block. Every field is atomic because two processes share it; only `state`
/// orders the rest.
#[repr(C)]
pub struct Header {
    magic: AtomicU32,
    version: AtomicU32,
    audio_in: AtomicU32,
    audio_out: AtomicU32,
    max_frames: AtomicU32,
    event_capacity: AtomicU32,
    /// The futex word: [`IDLE`], [`REQUEST`] or [`DONE`].
    pub state: AtomicU32,
    pub frames: AtomicU32,
    pub flags: AtomicU32,
    pub playing: AtomicU32,
    pub events_in: AtomicU32,
    pub events_out: AtomicU32,
    /// Set by the host while its main thread is in a slow plugin call (state, editor). Audio
    /// cycles then output silence instead of waiting for it, and the supervisor does not count
    /// them as a hang. Not set while the audio thread runs the plugin's split half, which
    /// never waits for the main thread.
    pub main_busy: AtomicU32,
    /// Set by the host while its main thread holds the plugin for any reason (a call or the
    /// main-thread pump), but not while it only waits for the lock. Audio cycles wait for it as
    /// usual, but the supervisor gives a stalled cycle the call timeout rather than the hang
    /// timeout, so slow main-thread work in a healthy plugin is not mistaken for a hang. Not
    /// set while the audio thread runs a split half, except during a prepare, when it is
    /// stopped.
    pub main_in_plugin: AtomicU32,
    /// Set by the host when the plugin reported, through
    /// [`PluginInstance::take_layout_changed`], that it wants to be prepared again; taken by
    /// the application's main thread. Cleared by the host when it prepares the plugin.
    ///
    /// [`PluginInstance::take_layout_changed`]: daw_core::plugin::PluginInstance::take_layout_changed
    pub layout_changed: AtomicU32,
    /// Set by the host when the plugin reported, through
    /// [`PluginInstance::take_state_changed`], that its state changed; taken by the
    /// application's main thread.
    ///
    /// [`PluginInstance::take_state_changed`]: daw_core::plugin::PluginInstance::take_state_changed
    pub state_changed: AtomicU32,
    /// Nonzero while the plugin's editor is open, as the host last saw it: before it answers
    /// a call, and after each main-thread pump.
    pub editor_open: AtomicU32,
    /// How the host's audio thread is scheduled: a [`Realtime`](crate::Realtime) as its
    /// `u32`, written by the host each time it starts that thread.
    pub realtime: AtomicU32,
    /// Main-thread pumps the host has started plus those it has finished: odd while its main
    /// thread is in one, that is in the plugin's own main-thread callbacks. A plugin whose
    /// editor runs a modal dialog (a file chooser, say) stays in one until the user closes it.
    /// See [`Header::enter_pump`].
    pumps: AtomicU32,
    /// Time-signature numerator in the low byte, denominator in the next.
    time_sig: AtomicU32,
    /// Nonzero when a loop is set.
    looping: AtomicU32,
    position: AtomicU64,
    /// `f64` bits.
    bpm: AtomicU64,
    /// `f64` bits.
    sample_rate: AtomicU64,
    /// `f64` bits.
    beats: AtomicU64,
    bar: AtomicU64,
    /// `f64` bits.
    bar_start: AtomicU64,
    /// `f64` bits.
    bar_len: AtomicU64,
    loop_start: AtomicU64,
    loop_end: AtomicU64,
    /// `f64` bits.
    loop_start_beats: AtomicU64,
    /// `f64` bits.
    loop_end_beats: AtomicU64,
    /// Cycles the host has finished, for the supervisor to tell a hang.
    pub completed: AtomicU64,
    /// Which control requests the host has started, or the application has withdrawn; see
    /// [`started`] and [`withdrawn`].
    control: AtomicU64,
    /// When the current or last pump started, in [`monotonic_ns`].
    pump_started: AtomicU64,
}

const _: () = assert!(size_of::<Header>() <= HEADER_BYTES);

impl Header {
    /// Called by the host's main thread as it goes into the plugin's main-thread callbacks.
    pub fn enter_pump(&self) {
        self.enter_pump_at(monotonic_ns());
    }

    fn enter_pump_at(&self, started: u64) {
        self.pump_started.store(started, Ordering::SeqCst);
        self.pumps.fetch_add(1, Ordering::SeqCst);
    }

    /// A pump that has gone on for long, for tests.
    #[cfg(test)]
    pub fn enter_pump_long_ago(&self) {
        self.enter_pump_at(0);
    }

    /// Called by the host's main thread as it comes out of the plugin's callbacks.
    pub fn leave_pump(&self) {
        self.pumps.fetch_add(1, Ordering::SeqCst);
    }

    /// The pump the host's main thread is in, if any.
    pub fn in_pump(&self) -> Option<Pump> {
        let id = self.pumps.load(Ordering::SeqCst);
        if id.is_multiple_of(2) {
            return None;
        }
        let started = self.pump_started.load(Ordering::SeqCst);
        // Read across a new pump's start, `started` may be an older pump's: count it as new.
        let age = if self.pumps.load(Ordering::SeqCst) == id {
            Duration::from_nanos(monotonic_ns().saturating_sub(started))
        } else {
            Duration::ZERO
        };
        Some(Pump { id, age })
    }

    /// The pump the host's main thread is in while the plugin's editor is open: there, it may
    /// be busy with whatever the user does in the plugin's own window, for as long as that
    /// takes.
    pub fn pumping_editor(&self) -> Option<Pump> {
        self.in_pump()
            .filter(|_| self.editor_open.load(Ordering::Acquire) != 0)
    }

    /// The pump, by id, the host's main thread has been in with the editor open for
    /// [`EDITOR_BUSY_AFTER`]: it waits on the user (a modal dialog, say) rather than doing a
    /// plugin's usual few milliseconds of work.
    pub fn waiting_on_user(&self) -> Option<u32> {
        self.pumping_editor()
            .filter(|p| p.age >= EDITOR_BUSY_AFTER)
            .map(|p| p.id)
    }

    /// Called by the host before it runs control request `n` (numbered from 1 in the order
    /// sent). Returns false if the application withdrew the request first, so the host must
    /// answer it without running it. Whichever of this and [`withdraw_request`] comes first
    /// wins.
    ///
    /// [`withdraw_request`]: Self::withdraw_request
    pub fn start_request(&self, n: u64) -> bool {
        self.control.fetch_max(started(n), Ordering::SeqCst) != withdrawn(n)
    }

    /// Called by the application to give up on control request `n`, its latest. Returns
    /// whether the host has not started it, and now never will; it still answers it.
    pub fn withdraw_request(&self, n: u64) -> bool {
        self.control.fetch_max(withdrawn(n), Ordering::SeqCst) < withdrawn(n)
    }

    /// Whether the host has started control request `n`, the application's latest.
    pub fn request_started(&self, n: u64) -> bool {
        self.control.load(Ordering::SeqCst) >= started(n)
    }

    /// Stores the transport for the next cycle. Ordered by `state`.
    pub fn write_transport(&self, t: &TransportState) {
        let m = &t.music;
        self.playing.store(u32::from(t.playing), Ordering::Relaxed);
        self.position.store(t.position.0 as u64, Ordering::Relaxed);
        self.bpm.store(t.bpm.to_bits(), Ordering::Relaxed);
        self.sample_rate
            .store(t.sample_rate.to_bits(), Ordering::Relaxed);
        self.beats.store(m.beats.to_bits(), Ordering::Relaxed);
        self.bar.store(m.bar as u64, Ordering::Relaxed);
        self.bar_start
            .store(m.bar_start.to_bits(), Ordering::Relaxed);
        self.bar_len.store(m.bar_len.to_bits(), Ordering::Relaxed);
        self.time_sig.store(
            u32::from(m.numerator) | u32::from(m.denominator) << 8,
            Ordering::Relaxed,
        );
        self.looping
            .store(u32::from(t.looping.is_some()), Ordering::Relaxed);
        if let Some(l) = &t.looping {
            self.loop_start.store(l.start.0 as u64, Ordering::Relaxed);
            self.loop_end.store(l.end.0 as u64, Ordering::Relaxed);
            self.loop_start_beats
                .store(l.start_beats.to_bits(), Ordering::Relaxed);
            self.loop_end_beats
                .store(l.end_beats.to_bits(), Ordering::Relaxed);
        }
    }

    /// The transport [`write_transport`](Self::write_transport) stored.
    pub fn read_transport(&self) -> TransportState {
        let f = |w: &AtomicU64| f64::from_bits(w.load(Ordering::Relaxed));
        let sig = self.time_sig.load(Ordering::Relaxed);
        TransportState {
            playing: self.playing.load(Ordering::Relaxed) != 0,
            position: SampleTime(self.position.load(Ordering::Relaxed) as i64),
            bpm: f(&self.bpm),
            sample_rate: f(&self.sample_rate),
            music: MusicalPosition {
                beats: f(&self.beats),
                bar: self.bar.load(Ordering::Relaxed) as i64,
                bar_start: f(&self.bar_start),
                bar_len: f(&self.bar_len),
                numerator: sig as u8,
                denominator: (sig >> 8) as u8,
            },
            looping: (self.looping.load(Ordering::Relaxed) != 0).then(|| TransportLoop {
                start: SampleTime(self.loop_start.load(Ordering::Relaxed) as i64),
                end: SampleTime(self.loop_end.load(Ordering::Relaxed) as i64),
                start_beats: f(&self.loop_start_beats),
                end_beats: f(&self.loop_end_beats),
            }),
            // Only the metronome uses it; plugins see a stopped transport.
            count_in: None,
        }
    }
}

/// How long the host's main thread can be in one pump with the plugin's editor open before it
/// counts as waiting on the user. Pumps of a plugin that is not take a few milliseconds.
pub const EDITOR_BUSY_AFTER: Duration = Duration::from_millis(250);

/// One main-thread pump: which ([`Header::pumps`] while in it), and how long it has lasted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pump {
    pub id: u32,
    pub age: Duration,
}

/// `CLOCK_MONOTONIC` in nanoseconds, the same in both processes. Real-time safe.
fn monotonic_ns() -> u64 {
    let mut ts = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: writes the current time into `ts`.
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut ts) };
    ts.tv_sec as u64 * 1_000_000_000 + ts.tv_nsec as u64
}

/// [`Header::control`] holds the highest of these marks set so far. The application sends a
/// request only once it has the answer to the one before, withdrawn or not, so only request
/// `n` can be marked while it is outstanding: the mark a start finds tells whether its request
/// was withdrawn, and the mark a withdrawal finds whether its request started.
fn started(n: u64) -> u64 {
    2 * n + 1
}

fn withdrawn(n: u64) -> u64 {
    2 * n
}

/// The sizes a block is made for.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Layout {
    pub audio_in: u32,
    pub audio_out: u32,
    pub max_frames: u32,
    pub event_capacity: u32,
}

impl Layout {
    fn channel_bytes(&self) -> usize {
        self.max_frames as usize * size_of::<f32>()
    }

    fn audio_in_offset(&self) -> usize {
        HEADER_BYTES
    }

    fn audio_out_offset(&self) -> usize {
        self.audio_in_offset() + self.audio_in as usize * self.channel_bytes()
    }

    fn events_in_offset(&self) -> usize {
        (self.audio_out_offset() + self.audio_out as usize * self.channel_bytes())
            .next_multiple_of(8)
    }

    fn events_out_offset(&self) -> usize {
        self.events_in_offset() + self.event_bytes()
    }

    fn event_bytes(&self) -> usize {
        self.event_capacity as usize * EVENT_WORDS * size_of::<u64>()
    }

    pub fn size(&self) -> usize {
        self.events_out_offset() + self.event_bytes()
    }
}

/// A mapped block. Both processes map the same file.
pub struct Shm {
    // Keeps the mapping alive; all access goes through `ptr`.
    _map: MmapMut,
    ptr: *mut u8,
    layout: Layout,
}

// SAFETY: the block is plain shared memory. Header fields are atomics; the buffers are only
// touched by the side whose turn the state word says it is (see the module docs).
unsafe impl Send for Shm {}
// SAFETY: as above.
unsafe impl Sync for Shm {}

/// Gives `file` `size` bytes of real storage. Growing it with `set_len` alone would leave a
/// hole, and the first write to a page of a full `/dev/shm` would then kill the process with
/// SIGBUS, on the audio thread at that; this way a full one is an error here instead.
fn allocate(file: &File, size: usize) -> io::Result<()> {
    let size = libc::off_t::try_from(size).map_err(io::Error::other)?;
    loop {
        // SAFETY: plain syscall on a file descriptor we own.
        match unsafe { libc::posix_fallocate(file.as_raw_fd(), 0, size) } {
            0 => return Ok(()),
            libc::EINTR => {}
            // Returned, not left in `errno`.
            e => return Err(io::Error::from_raw_os_error(e)),
        }
    }
}

impl Shm {
    /// Creates a new block file in `dir` and maps it. The caller removes the file once the host
    /// has mapped it too.
    pub fn create(dir: &Path, layout: Layout) -> io::Result<(Self, PathBuf)> {
        if layout.audio_in as usize > MAX_CHANNELS || layout.audio_out as usize > MAX_CHANNELS {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("plugins with more than {MAX_CHANNELS} channels cannot be sandboxed"),
            ));
        }
        let (file, path) = create_unique(dir)?;
        let result = (|| {
            allocate(&file, layout.size())?;
            let shm = Self::map(&file, layout)?;
            let h = shm.header();
            h.audio_in.store(layout.audio_in, Ordering::Relaxed);
            h.audio_out.store(layout.audio_out, Ordering::Relaxed);
            h.max_frames.store(layout.max_frames, Ordering::Relaxed);
            h.event_capacity
                .store(layout.event_capacity, Ordering::Relaxed);
            h.version.store(VERSION, Ordering::Relaxed);
            h.state.store(IDLE, Ordering::Relaxed);
            h.magic.store(MAGIC, Ordering::Release);
            Ok(shm)
        })();
        match result {
            Ok(shm) => Ok((shm, path)),
            Err(e) => {
                let _ = std::fs::remove_file(&path);
                Err(e)
            }
        }
    }

    /// Maps a block another process created, checking that it is one.
    pub fn open(path: &Path) -> io::Result<Self> {
        let file = OpenOptions::new().read(true).write(true).open(path)?;
        let len = file.metadata()?.len() as usize;
        let bad = |what: &str| io::Error::new(io::ErrorKind::InvalidData, what.to_string());
        if len < HEADER_BYTES {
            return Err(bad("shared memory block too small"));
        }
        // Map the header alone first to read the layout.
        let probe = Self::map(
            &file,
            Layout {
                audio_in: 0,
                audio_out: 0,
                max_frames: 0,
                event_capacity: 0,
            },
        )?;
        let h = probe.header();
        if h.magic.load(Ordering::Acquire) != MAGIC || h.version.load(Ordering::Relaxed) != VERSION
        {
            return Err(bad("not a plugin sandbox block of this version"));
        }
        let layout = Layout {
            audio_in: h.audio_in.load(Ordering::Relaxed),
            audio_out: h.audio_out.load(Ordering::Relaxed),
            max_frames: h.max_frames.load(Ordering::Relaxed),
            event_capacity: h.event_capacity.load(Ordering::Relaxed),
        };
        if layout.audio_in as usize > MAX_CHANNELS
            || layout.audio_out as usize > MAX_CHANNELS
            || layout.size() > len
        {
            return Err(bad("shared memory block layout does not fit"));
        }
        drop(probe);
        Self::map(&file, layout)
    }

    fn map(file: &File, layout: Layout) -> io::Result<Self> {
        let size = layout.size();
        // SAFETY: the file is ours and only ever mapped by the two processes of one sandbox,
        // which access it as the module docs describe.
        // Populated, so the audio thread's first touch of a page is not a fault.
        let mut map = unsafe {
            memmap2::MmapOptions::new()
                .len(size)
                .populate()
                .map_mut(file)?
        };
        let ptr = map.as_mut_ptr();
        Ok(Self {
            _map: map,
            ptr,
            layout,
        })
    }

    pub fn layout(&self) -> Layout {
        self.layout
    }

    pub fn header(&self) -> &Header {
        // SAFETY: the mapping is page aligned and at least HEADER_BYTES long, and Header is all
        // atomics, valid for any bit pattern.
        unsafe { &*self.ptr.cast::<Header>() }
    }

    /// Input channel `ch`, `frames` long.
    ///
    /// # Safety
    /// The caller must own the buffers (see the module docs), must not hold another reference
    /// to the same channel, and `ch < audio_in`, `frames <= max_frames`.
    #[allow(clippy::mut_from_ref)]
    pub unsafe fn audio_in(&self, ch: usize, frames: usize) -> &mut [f32] {
        debug_assert!(ch < self.layout.audio_in as usize);
        debug_assert!(frames <= self.layout.max_frames as usize);
        let offset = self.layout.audio_in_offset() + ch * self.layout.channel_bytes();
        // SAFETY: in bounds by the layout, f32-aligned, and exclusive per the caller's promise.
        unsafe { std::slice::from_raw_parts_mut(self.ptr.add(offset).cast(), frames) }
    }

    /// Output channel `ch`, `frames` long.
    ///
    /// # Safety
    /// As for [`Shm::audio_in`], with `ch < audio_out`.
    #[allow(clippy::mut_from_ref)]
    pub unsafe fn audio_out(&self, ch: usize, frames: usize) -> &mut [f32] {
        debug_assert!(ch < self.layout.audio_out as usize);
        debug_assert!(frames <= self.layout.max_frames as usize);
        let offset = self.layout.audio_out_offset() + ch * self.layout.channel_bytes();
        // SAFETY: as in `audio_in`.
        unsafe { std::slice::from_raw_parts_mut(self.ptr.add(offset).cast(), frames) }
    }

    /// The input event records.
    ///
    /// # Safety
    /// The caller must own the buffers and not hold another reference to them.
    #[allow(clippy::mut_from_ref)]
    pub unsafe fn events_in(&self) -> &mut [u64] {
        // SAFETY: in bounds, 8-aligned, exclusive per the caller's promise.
        unsafe { self.events(self.layout.events_in_offset()) }
    }

    /// The output event records.
    ///
    /// # Safety
    /// As for [`Shm::events_in`].
    #[allow(clippy::mut_from_ref)]
    pub unsafe fn events_out(&self) -> &mut [u64] {
        // SAFETY: as above.
        unsafe { self.events(self.layout.events_out_offset()) }
    }

    #[allow(clippy::mut_from_ref)]
    unsafe fn events(&self, offset: usize) -> &mut [u64] {
        let words = self.layout.event_capacity as usize * EVENT_WORDS;
        // SAFETY: the callers' promises; the offset is 8-aligned by the layout.
        unsafe { std::slice::from_raw_parts_mut(self.ptr.add(offset).cast(), words) }
    }
}

fn create_unique(dir: &Path) -> io::Result<(File, PathBuf)> {
    use std::sync::atomic::AtomicUsize;
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    loop {
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.subsec_nanos());
        let path = dir.join(format!(
            "kadence-plugin-{}-{n}-{nanos:08x}.shm",
            std::process::id()
        ));
        match OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)
        {
            Ok(file) => return Ok((file, path)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
}

/// Where blocks are created: `/dev/shm` if it exists, so they never touch a disk.
pub fn shm_dir() -> PathBuf {
    let dev_shm = Path::new("/dev/shm");
    if dev_shm.is_dir() {
        dev_shm.to_path_buf()
    } else {
        std::env::temp_dir()
    }
}

/// Sleeps while `word` is `expected`, for at most `timeout`. Returns early on a wake, a
/// signal or a spurious wake-up, so callers loop. Real-time safe.
pub fn futex_wait(word: &AtomicU32, expected: u32, timeout: Duration) {
    let ts = libc::timespec {
        tv_sec: timeout.as_secs().min(i64::MAX as u64) as libc::time_t,
        tv_nsec: libc::c_long::from(timeout.subsec_nanos() as i32),
    };
    // SAFETY: FUTEX_WAIT reads the aligned u32 behind the pointer, which stays valid for the
    // call. Not FUTEX_PRIVATE: the word is shared between processes.
    unsafe {
        libc::syscall(
            libc::SYS_futex,
            word.as_ptr(),
            libc::FUTEX_WAIT,
            expected,
            &raw const ts,
            std::ptr::null::<u32>(),
            0u32,
        );
    }
}

/// Wakes every waiter on `word`. Real-time safe.
pub fn futex_wake(word: &AtomicU32) {
    // SAFETY: FUTEX_WAKE only uses the address as a key.
    unsafe {
        libc::syscall(
            libc::SYS_futex,
            word.as_ptr(),
            libc::FUTEX_WAKE,
            i32::MAX,
            std::ptr::null::<libc::timespec>(),
            std::ptr::null::<u32>(),
            0u32,
        );
    }
}

/// Writes `e` into one record of `EVENT_WORDS` words.
pub fn encode_event(e: &Event, out: &mut [u64]) {
    let (tag, a, b, c) = match e.kind {
        EventKind::NoteOn {
            channel,
            key,
            velocity,
            note_id,
        } => (
            1u64,
            u64::from(channel) | u64::from(key) << 8,
            u64::from(velocity.to_bits()),
            u64::from(note_id as u32),
        ),
        EventKind::NoteOff {
            channel,
            key,
            velocity,
            note_id,
        } => (
            2,
            // Bit 16 marks a wildcard key.
            u64::from(channel) | key.map_or(1 << 16, |k| u64::from(k) << 8),
            u64::from(velocity.to_bits()),
            u64::from(note_id as u32),
        ),
        EventKind::Midi([s, d1, d2]) => (
            3,
            u64::from(s) | u64::from(d1) << 8 | u64::from(d2) << 16,
            0,
            0,
        ),
        EventKind::ParamValue { param, value } => (4, u64::from(param), value.to_bits(), 0),
        // Not for plugins: tag 0 is a record the reader skips.
        EventKind::NoteAhead { .. } => (0, 0, 0, 0),
    };
    out[0] = u64::from(e.frame) | tag << 32;
    out[1] = a;
    out[2] = b;
    out[3] = c;
}

/// Reads one record written by [`encode_event`]; `None` for an unknown tag.
pub fn decode_event(w: &[u64]) -> Option<Event> {
    let frame = w[0] as u32;
    let byte = |v: u64, i: u32| (v >> (8 * i)) as u8;
    let kind = match w[0] >> 32 {
        1 => EventKind::NoteOn {
            channel: byte(w[1], 0),
            key: byte(w[1], 1),
            velocity: f32::from_bits(w[2] as u32),
            note_id: w[3] as u32 as i32,
        },
        2 => EventKind::NoteOff {
            channel: byte(w[1], 0),
            key: (w[1] & 1 << 16 == 0).then(|| byte(w[1], 1)),
            velocity: f32::from_bits(w[2] as u32),
            note_id: w[3] as u32 as i32,
        },
        3 => EventKind::Midi([byte(w[1], 0), byte(w[1], 1), byte(w[1], 2)]),
        4 => EventKind::ParamValue {
            param: w[1] as u32,
            value: f64::from_bits(w[2]),
        },
        _ => return None,
    };
    Some(Event { frame, kind })
}

/// Event record `i` of a record slice.
pub fn record(words: &mut [u64], i: usize) -> &mut [u64] {
    &mut words[i * EVENT_WORDS..(i + 1) * EVENT_WORDS]
}

#[cfg(test)]
impl Shm {
    /// A small block without audio channels whose file is gone already, for tests.
    pub(crate) fn scratch() -> std::sync::Arc<Self> {
        let layout = Layout {
            audio_in: 0,
            audio_out: 0,
            max_frames: 64,
            event_capacity: 16,
        };
        let (shm, path) = Shm::create(&std::env::temp_dir(), layout).unwrap();
        std::fs::remove_file(path).unwrap();
        std::sync::Arc::new(shm)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_block_has_its_storage_allocated() {
        use std::os::unix::fs::MetadataExt;
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout {
            audio_in: 2,
            audio_out: 2,
            max_frames: 4096,
            event_capacity: EVENT_CAPACITY,
        };
        let (_shm, path) = Shm::create(dir.path(), layout).unwrap();
        let meta = std::fs::metadata(&path).unwrap();
        assert_eq!(meta.len(), layout.size() as u64);
        // No holes that a full disk could fail to fill later.
        assert!(
            meta.blocks() * 512 >= meta.len(),
            "{} blocks",
            meta.blocks()
        );
    }

    #[test]
    fn transport_round_trips() {
        // Zeroed memory is what a fresh mapping holds.
        // SAFETY: every field is an atomic integer, for which zero is valid.
        let h: Header = unsafe { std::mem::zeroed() };
        let mut tempo = daw_core::time::SegmentTempoMap::new(97.5);
        tempo.set_tempo(daw_core::time::TickTime(960), 133.0, true);
        let timeline = daw_core::time::Timeline::new(tempo, daw_core::time::Meter::constant(7, 16));
        for pos in [-100_000, 0, 123_457, 9_000_000] {
            let mut t = TransportState::at(&timeline, true, SampleTime(pos), 44_100.0);
            if pos > 0 {
                t.looping = Some(TransportLoop::at(
                    &timeline,
                    SampleTime(-pos),
                    SampleTime(pos * 2),
                    44_100.0,
                ));
            }
            h.write_transport(&t);
            let back = h.read_transport();
            assert_eq!(back.playing, t.playing);
            assert_eq!(back.position, t.position);
            assert_eq!(back.bpm.to_bits(), t.bpm.to_bits());
            assert_eq!(back.sample_rate.to_bits(), t.sample_rate.to_bits());
            assert_eq!(back.music, t.music);
            assert_eq!(back.looping, t.looping);
        }
    }

    #[test]
    fn events_round_trip() {
        let events = [
            Event {
                frame: 7,
                kind: EventKind::NoteOn {
                    channel: 15,
                    key: 127,
                    velocity: 0.75,
                    note_id: -1,
                },
            },
            Event {
                frame: u32::MAX,
                kind: EventKind::NoteOff {
                    channel: 0,
                    key: Some(60),
                    velocity: 0.0,
                    note_id: 123_456,
                },
            },
            Event {
                frame: 1,
                kind: EventKind::NoteOff {
                    channel: 15,
                    key: None,
                    velocity: 0.5,
                    note_id: 9,
                },
            },
            Event {
                frame: 2,
                kind: EventKind::NoteOff {
                    channel: 3,
                    key: Some(0),
                    velocity: 0.5,
                    note_id: -1,
                },
            },
            Event {
                frame: 0,
                kind: EventKind::Midi([0xb0, 7, 100]),
            },
            Event {
                frame: 3,
                kind: EventKind::ParamValue {
                    param: u32::MAX,
                    value: -1234.5e-7,
                },
            },
        ];
        let mut words = [0u64; EVENT_WORDS];
        for e in events {
            encode_event(&e, &mut words);
            assert_eq!(decode_event(&words), Some(e));
        }
        words[0] = 9 << 32;
        assert_eq!(decode_event(&words), None);
        // A note that is still to come is not for plugins: it reads as nothing.
        let ahead = Event {
            frame: 5,
            kind: EventKind::NoteAhead {
                channel: 0,
                key: 60,
                velocity: 1.0,
                note_id: 3,
                starts_in: 100,
                length: 1000,
                uid: 9,
            },
        };
        encode_event(&ahead, &mut words);
        assert_eq!(decode_event(&words), None);
    }

    #[test]
    fn a_control_request_runs_or_is_withdrawn_never_both() {
        let shm = Shm::scratch();
        let h = shm.header();
        // Started first: too late to withdraw.
        assert!(h.start_request(1));
        assert!(!h.withdraw_request(1));
        // Withdrawn first: the host answers without running it.
        assert!(h.withdraw_request(2));
        assert!(!h.start_request(2));
        // One left to wait, then a later one withdrawn: the first still runs.
        assert!(!h.request_started(3));
        assert!(h.withdraw_request(4));
        assert!(h.start_request(3));
        assert!(!h.start_request(4));
        assert!(h.start_request(5));
    }

    #[test]
    fn a_block_opens_with_its_layout_and_shares_memory() {
        let layout = Layout {
            audio_in: 2,
            audio_out: 3,
            max_frames: 100,
            event_capacity: 16,
        };
        let (a, path) = Shm::create(&std::env::temp_dir(), layout).unwrap();
        let b = Shm::open(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert_eq!(b.layout(), layout);

        // SAFETY: single-threaded test; no other references to these buffers.
        unsafe {
            a.audio_in(1, 100)[99] = 0.5;
            a.audio_out(2, 100)[0] = -0.25;
            a.events_out()[16 * EVENT_WORDS - 1] = 42;
            assert_eq!(b.audio_in(1, 100)[99], 0.5);
            assert_eq!(b.audio_out(2, 100)[0], -0.25);
            assert_eq!(b.events_out()[16 * EVENT_WORDS - 1], 42);
        }
        a.header().state.store(DONE, Ordering::Release);
        assert_eq!(b.header().state.load(Ordering::Acquire), DONE);
    }

    #[test]
    fn opening_something_else_fails() {
        let path = std::env::temp_dir().join(format!("not-shm-{}", std::process::id()));
        std::fs::write(&path, [0u8; 4096]).unwrap();
        assert!(Shm::open(&path).is_err());
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn too_many_channels_are_refused() {
        let layout = Layout {
            audio_in: MAX_CHANNELS as u32 + 1,
            audio_out: 2,
            max_frames: 64,
            event_capacity: 16,
        };
        assert!(Shm::create(&std::env::temp_dir(), layout).is_err());
    }
}
