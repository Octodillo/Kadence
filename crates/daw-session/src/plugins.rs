//! Plugin devices.
//!
//! Each loaded plugin lives in a [`PluginHandle`] that the session keeps across graph builds,
//! not in a reused graph node: every build adds a fresh [`PluginHandle::node`] under the
//! device's key, so the plugin keeps its state while each graph picks up its current ports
//! and latency. [`Session::tick`](crate::Session::tick) pumps the handles about 60 times a
//! second and rebuilds when one asks for it.
//!
//! A [`PluginLoader`] instantiates plugins; [`SandboxLoader`] runs each one in its own host
//! process (see `daw-plugin-host`), so a plugin that crashes is reported and bypassed instead
//! of taking the application down. Without a loader, plugin devices are bypassed.
//!
//! Everything here runs on the thread that created the session, as the handles require,
//! but for the loads a loader asks to have run [in the background](PluginLoader::background):
//! those plugins are made on a worker thread, and one nobody waits for any more is freed
//! there.

use std::collections::{HashMap, VecDeque};
use std::sync::mpsc::{Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use daw_core::plugin::{ParamInfo, PluginDescriptor, PluginError, PluginFormatKind};
use daw_engine::PluginHandle;
use daw_model::{Device, DeviceId, DeviceSource, StateBlob};
use daw_plugin_host::{Realtime, SandboxConfig, SandboxFormat, SandboxMonitor};

use crate::{Warning, plugin_id};

/// A plugin fresh from a [`PluginLoader`].
pub struct LoadedPlugin {
    pub instance: Box<dyn daw_core::plugin::PluginInstance>,
    /// Reports whether a sandboxed plugin's host crashed, and reloads it.
    pub monitor: Option<SandboxMonitor>,
}

/// Why a [`PluginLoader`] could not load a plugin.
#[derive(Debug, thiserror::Error)]
pub enum LoadError {
    /// No plugin with this format and id is installed.
    #[error("not installed")]
    NotFound,
    /// The loader has not been told which plugins are installed yet (see
    /// [`PluginLoader::set_known`]), so it cannot say whether this one is.
    #[error("the installed plugins are not known yet")]
    NotKnownYet,
    #[error(transparent)]
    Failed(#[from] PluginError),
}

/// A load to run on another thread: the same as [`PluginLoader::load`] with the arguments it
/// was asked for.
pub type LoadJob = Box<dyn FnOnce() -> Result<LoadedPlugin, LoadError> + Send>;

/// Instantiates the plugins that devices name. Called on the session's thread, while a graph
/// is built, unless the loader [loads in the background](Self::background).
pub trait PluginLoader {
    fn load(
        &mut self,
        format: &PluginFormatKind,
        id: &str,
        sample_rate: f64,
        max_frames: u32,
    ) -> Result<LoadedPlugin, LoadError>;

    /// The same load as a job for another thread, for a loader that is meant to keep the
    /// session's thread free: the device is bypassed ([`PluginStatus::Loading`]) until the
    /// plugin arrives, and the next tick builds the graph again with it. `None` loads on the
    /// session's thread, as an export (which needs the plugin at once) does; so does a loader
    /// that can tell without loading that it will fail, since what it knows may change
    /// before a queued job runs.
    fn background(
        &self,
        _format: &PluginFormatKind,
        _id: &str,
        _sample_rate: f64,
        _max_frames: u32,
    ) -> Option<LoadJob> {
        None
    }

    /// The installed plugins, as a scan found them (the app's plugin catalog). Replaces what
    /// the loader knew. A loader that depends on being told answers
    /// [`LoadError::NotKnownYet`] until then.
    fn set_known(&mut self, _plugins: &[PluginDescriptor]) {}
}

/// Loads every plugin in its own sandbox host process.
///
/// The loader does not look for plugins itself: it loads the ones it has been told about, as
/// found by a [`PluginCatalog`](crate::catalog::PluginCatalog) scan, and reports any other as
/// not installed. So playback and an export find exactly the plugins the plugin browser lists,
/// in the user's folders too. Until it is told, it reports [`LoadError::NotKnownYet`]: the
/// first scan may still run when a project is opened.
pub struct SandboxLoader {
    config: SandboxConfig,
    /// `None` until a scan's result arrives.
    known: Option<Vec<PluginDescriptor>>,
    /// Loads on another thread (see [`PluginLoader::background`]).
    in_background: bool,
}

impl SandboxLoader {
    /// A loader that sandboxes with `config` and has not been told the installed plugins.
    pub fn new(config: SandboxConfig) -> Self {
        Self {
            config,
            known: None,
            in_background: false,
        }
    }

    /// Has plugins load on another thread, leaving the session's free while they do.
    pub fn in_background(mut self) -> Self {
        self.in_background = true;
        self
    }

    /// Starts out knowing `plugins`, for a loader made once the scan is over (an export's).
    pub fn with_known(mut self, plugins: Vec<PluginDescriptor>) -> Self {
        self.known = Some(plugins);
        self
    }

    /// The load of one plugin, in a sandbox host of its own, for whichever thread is to run
    /// it. The plugin is looked up here, so the job takes only its own descriptor along, and
    /// one that is not installed is known at once.
    fn job(
        &self,
        format: &PluginFormatKind,
        id: &str,
        sample_rate: f64,
        max_frames: u32,
    ) -> Result<LoadJob, LoadError> {
        let known = self.known.as_ref().ok_or(LoadError::NotKnownYet)?;
        let d = known
            .iter()
            .find(|d| d.is(format, id))
            .cloned()
            .ok_or(LoadError::NotFound)?;
        let config = self.config.clone();
        Ok(Box::new(move || {
            let sandbox = SandboxFormat::new(d.format.clone(), Vec::new(), config);
            let instance = sandbox.instantiate_sandboxed(&d, sample_rate, max_frames)?;
            Ok(LoadedPlugin {
                monitor: Some(instance.monitor()),
                instance: Box::new(instance),
            })
        }))
    }
}

impl PluginLoader for SandboxLoader {
    fn load(
        &mut self,
        format: &PluginFormatKind,
        id: &str,
        sample_rate: f64,
        max_frames: u32,
    ) -> Result<LoadedPlugin, LoadError> {
        self.job(format, id, sample_rate, max_frames)?()
    }

    fn background(
        &self,
        format: &PluginFormatKind,
        id: &str,
        sample_rate: f64,
        max_frames: u32,
    ) -> Option<LoadJob> {
        if !self.in_background {
            return None;
        }
        self.job(format, id, sample_rate, max_frames).ok()
    }

    fn set_known(&mut self, plugins: &[PluginDescriptor]) {
        self.known = Some(plugins.to_vec());
    }
}

/// How a plugin device is doing, for the UI.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PluginStatus {
    /// The plugin is loaded and plays.
    Running,
    /// Its sandbox host crashed or hung; the device is bypassed until
    /// [`Session::reload_plugin`](crate::Session::reload_plugin).
    Crashed,
    /// The plugin is not installed; the device is bypassed.
    Missing,
    /// The scan for installed plugins has not finished, so whether this one is installed is
    /// not known; the device is bypassed until
    /// [`Session::set_known_plugins`](crate::Session::set_known_plugins) loads it or finds it
    /// [`Missing`](Self::Missing).
    Waiting,
    /// The plugin would not load; the device is bypassed. The text is the plugin's or the
    /// format's own, in English.
    Failed(String),
    /// The session has no [`PluginLoader`]; the device is bypassed.
    NoLoader,
    /// The plugin is loading on another thread; the device is bypassed until it arrives.
    Loading,
}

/// The plugins a session has loaded, and how to load more. Moves from one session to the next
/// when audio restarts (see [`Session::take_plugins`](crate::Session::take_plugins)).
#[derive(Default)]
pub struct Plugins {
    pub(crate) loader: Option<Box<dyn PluginLoader>>,
    pub(crate) slots: HashMap<DeviceId, Slot>,
    /// Plugin states saved from an earlier session, to restore instead of the document's when
    /// the plugin is loaded again.
    carried: HashMap<DeviceId, KeptState>,
    /// States of plugins whose device was removed, in case an undo brings it back.
    removed: RemovedStates,
    /// What is said only once, when it happens, for the next sync that succeeds to report
    /// ahead of its own warnings: plugins that would not load
    /// ([`ensure`](Self::ensure)), or would not hand over their state when they were freed
    /// ([`detach`](Self::detach), [`retain`](Self::retain)). A sync the engine refuses has
    /// its error shown instead, so these wait.
    pub(crate) owed: Vec<Warning>,
    /// Editors that were open in an earlier session, by their window title, to open again
    /// when the plugin is loaded again.
    reopen: HashMap<DeviceId, String>,
    /// [`Warning::PluginsNotRealtime`] was given: it is about the system, not one plugin, so
    /// it is said once.
    realtime_warned: bool,
    /// The threads that run a loader's [background](PluginLoader::background) loads.
    workers: LoadWorkers,
}

/// A few threads that run [`LoadJob`]s, so that a project with many plugins starts a few
/// plugin hosts at a time and not all at once. They start with the first job and end when
/// the [`Plugins`] they belong to goes, each after the load it is busy with: a job nobody
/// waits for any more (its device went, the project closed, audio restarted) is not started.
#[derive(Default)]
struct LoadWorkers {
    jobs: Option<Sender<Task>>,
}

/// How many plugins load at once on the threads for [background](PluginLoader::background)
/// loads.
pub const LOADS_AT_ONCE: usize = 4;

/// A [`LoadJob`] with where its result goes.
type Task = Box<dyn FnOnce() + Send>;

/// What a load gave.
type Loaded = Result<LoadedPlugin, LoadError>;

/// The result of a load whose job ended without one: it panicked.
fn load_stopped() -> Loaded {
    Err(LoadError::Failed(PluginError::Load("stopped".into())))
}

impl LoadWorkers {
    /// Queues `job`; its result arrives at the receiver, and dropping the receiver calls a
    /// job off that has not started. Hands the job back when there is no thread to run it.
    fn run(&mut self, job: LoadJob) -> Result<LoadReceiver, LoadJob> {
        let Some(jobs) = self.started() else {
            return Err(job);
        };
        let (send, done) = std::sync::mpsc::sync_channel(1);
        // Tells the worker whether the receiver is still there, which a sender cannot ask.
        let wanted = Arc::new(());
        let still_wanted = Arc::downgrade(&wanted);
        let task: Task = Box::new(move || {
            if still_wanted.upgrade().is_none() {
                return;
            }
            let loaded = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job))
                .unwrap_or_else(|_| load_stopped());
            // Not wanted any more by now: the plugin is freed here.
            let _ = send.send(loaded);
        });
        // The workers hold the queue's other end for as long as they live, and no task
        // unwinds through one.
        jobs.send(task).expect("the load workers are waiting");
        Ok(LoadReceiver {
            done,
            _wanted: wanted,
        })
    }

    /// The queue the workers take from, starting them the first time. `None` when not one
    /// thread would start.
    fn started(&mut self) -> Option<&Sender<Task>> {
        if self.jobs.is_none() {
            let (jobs, queue) = std::sync::mpsc::channel::<Task>();
            let queue = Arc::new(Mutex::new(queue));
            let started = (0..LOADS_AT_ONCE)
                .filter(|_| {
                    let queue = queue.clone();
                    std::thread::Builder::new()
                        .name("plugin-load".into())
                        .spawn(move || {
                            // One worker waits at the queue at a time; the lock is free
                            // again before the task runs.
                            loop {
                                let task = queue.lock().unwrap_or_else(|e| e.into_inner()).recv();
                                match task {
                                    Ok(task) => task(),
                                    Err(_) => break,
                                }
                            }
                        })
                        .is_ok()
                })
                .count();
            if started == 0 {
                return None;
            }
            self.jobs = Some(jobs);
        }
        self.jobs.as_ref()
    }
}

/// Where a queued load's result arrives. Dropped, it calls the load off if it has not
/// started.
pub(crate) struct LoadReceiver {
    done: Receiver<Loaded>,
    _wanted: Arc<()>,
}

/// A freed plugin's state, with the plugin it is of: a device that comes back naming another
/// plugin must not be given it.
type KeptState = (DeviceSource, Vec<u8>);

/// The states of plugins whose device was removed, oldest first, to restore when an undo
/// brings the device back.
///
/// The session cannot tell which removals can still be undone, so the states are kept up to
/// a total size instead; past it the oldest go, and a device that comes back after that
/// starts from the document's state. The newest is always kept, whatever its size.
struct RemovedStates {
    states: VecDeque<(DeviceId, KeptState)>,
    bytes: usize,
    limit: usize,
}

impl Default for RemovedStates {
    fn default() -> Self {
        Self::with_limit(Self::LIMIT)
    }
}

impl RemovedStates {
    /// Total size of the states kept, in bytes.
    const LIMIT: usize = 64 << 20;

    fn with_limit(limit: usize) -> Self {
        Self {
            states: VecDeque::new(),
            bytes: 0,
            limit,
        }
    }

    fn insert(&mut self, device: DeviceId, state: KeptState) {
        self.take(device);
        self.bytes += state.1.len();
        self.states.push_back((device, state));
        while self.bytes > self.limit && self.states.len() > 1 {
            let (_, (_, oldest)) = self.states.pop_front().expect("more than one");
            self.bytes -= oldest.len();
        }
    }

    fn take(&mut self, device: DeviceId) -> Option<KeptState> {
        let i = self.states.iter().position(|(id, _)| *id == device)?;
        let (_, state) = self.states.remove(i)?;
        self.bytes -= state.1.len();
        Some(state)
    }

    fn clear(&mut self) {
        self.states.clear();
        self.bytes = 0;
    }
}

/// Whether a plugin holds the state it was last given.
///
/// Only a plugin that does has work of the user's to save. What a plugin holds in place of a
/// state it refused (its defaults, most likely) must not replace the document's state, which
/// another version of the plugin may still read.
pub(crate) enum Given {
    /// It took the state, or there was none to give. Its own state may go to the document.
    Taken,
    /// Not known: the plugin was busy, or its sandbox host was down or went down, so the
    /// state is only remembered for the reload. [`Session::tick`](crate::Session::tick)
    /// offers it again once the plugin runs.
    Pending(StateBlob),
    /// It refused the state. Over once it takes another, or reports a change made in its
    /// editor.
    Refused,
}

/// How long a [pending](Given::Pending) state waits before it is offered again.
const CONFIRM_EVERY: Duration = Duration::from_secs(1);

pub(crate) enum Slot {
    Live(Box<Live>),
    /// Tried and failed; not tried again until the device's source changes, the plugins are
    /// cleared or, unless there is no loader, a scan's result arrives.
    Failed {
        source: DeviceSource,
        status: PluginStatus,
    },
    /// Loading on another thread (see [`PluginLoader::background`]). The device is bypassed
    /// until [`Plugins::poll_loading`] finds it done.
    Loading(Box<Loading>),
}

/// A plugin on its way from another thread, with what the device was when it was asked for.
pub(crate) struct Loading {
    want: Wanted,
    sample_rate: f64,
    max_frames: u32,
    done: LoadReceiver,
}

/// What a load is for: the device, as it was when the plugin was asked for.
struct Wanted {
    id: DeviceId,
    name: String,
    source: DeviceSource,
    state: Option<StateBlob>,
}

pub(crate) struct Live {
    pub source: DeviceSource,
    pub name: String,
    pub handle: PluginHandle,
    pub monitor: Option<SandboxMonitor>,
    /// The sandbox host is down; the graph has a bypass in the plugin's place.
    pub crashed: bool,
    /// The document's state for the device as of the last sync: what the plugin was last
    /// given, or what was saved from it. Whether it has it is in [`given`](Self::given).
    pub state: Option<StateBlob>,
    pub given: Given,
    /// When a [pending](Given::Pending) state is next offered.
    pub confirm_at: Instant,
    /// Drop the plugin's next report of a state change: it refused a state since, and the
    /// report may be from before or about that.
    pub ignore_report: bool,
    /// The state last handed out for the document to store; when the
    /// document comes back with it, the plugin needn't load it.
    pub saved: Option<StateBlob>,
    /// Created since the last build: its parameters have not been sent yet.
    pub fresh: bool,
    pub params: Vec<ParamInfo>,
    /// Whether the plugin's editor was open at the last tick.
    pub editor_open: bool,
    /// The editor's window title, once it has been opened.
    pub editor_title: Option<String>,
}

impl Plugins {
    pub(crate) fn set_loader(&mut self, loader: Option<Box<dyn PluginLoader>>) {
        self.loader = loader;
        // Devices that failed for want of a loader may load now.
        self.slots.retain(|_, s| matches!(s, Slot::Live(_)));
    }

    /// The loaded plugin of `d`, loading it first if needed. `None` means bypass it; a
    /// warning ([`owed`](Self::owed)) says why, the first time.
    pub(crate) fn ensure(
        &mut self,
        d: &Device,
        sample_rate: f64,
        max_frames: u32,
    ) -> Option<&mut Live> {
        let DeviceSource::Plugin { format, id } = &d.source else {
            return None;
        };
        let stale = match self.slots.get(&d.id) {
            Some(Slot::Live(l)) => l.source != d.source,
            Some(Slot::Failed { source, .. }) => *source != d.source,
            Some(Slot::Loading(l)) => l.want.source != d.source,
            None => true,
        };
        if stale {
            let mut said = Vec::new();
            let slot = self.load(d, format, id, sample_rate, max_frames, &mut said);
            self.owed.append(&mut said);
            self.slots.insert(d.id, slot);
        }
        match self.slots.get_mut(&d.id) {
            Some(Slot::Live(l)) if !l.crashed => {
                l.name.clone_from(&d.name);
                Some(l)
            }
            _ => None,
        }
    }

    fn load(
        &mut self,
        d: &Device,
        format: &PluginFormatKind,
        id: &str,
        sample_rate: f64,
        max_frames: u32,
        warnings: &mut Vec<Warning>,
    ) -> Slot {
        let Some(loader) = &mut self.loader else {
            warnings.push(Warning::PluginNotLoaded {
                device: d.name.clone(),
                plugin: id.to_owned(),
            });
            return Slot::Failed {
                source: d.source.clone(),
                status: PluginStatus::NoLoader,
            };
        };
        let want = Wanted {
            id: d.id,
            name: d.name.clone(),
            source: d.source.clone(),
            state: d.state.clone(),
        };
        let loaded = match loader.background(format, id, sample_rate, max_frames) {
            Some(job) => match self.workers.run(job) {
                Ok(done) => {
                    return Slot::Loading(Box::new(Loading {
                        want,
                        sample_rate,
                        max_frames,
                        done,
                    }));
                }
                // No thread to load on: on this one, then.
                Err(job) => job(),
            },
            None => loader.load(format, id, sample_rate, max_frames),
        };
        self.finish(&want, loaded, sample_rate, max_frames, warnings)
    }

    /// Takes what a load found: a failure, or the plugin made ready for its device.
    fn finish(
        &mut self,
        d: &Wanted,
        loaded: Result<LoadedPlugin, LoadError>,
        sample_rate: f64,
        max_frames: u32,
        warnings: &mut Vec<Warning>,
    ) -> Slot {
        let plugin = || plugin_id(&d.source);
        let failed = |status| Slot::Failed {
            source: d.source.clone(),
            status,
        };
        let loaded = match loaded {
            Ok(l) => l,
            Err(LoadError::NotFound) => {
                warnings.push(Warning::PluginMissing {
                    device: d.name.clone(),
                    plugin: plugin(),
                });
                return failed(PluginStatus::Missing);
            }
            // Not worth a warning: the scan is on its way, and its result tries again.
            Err(LoadError::NotKnownYet) => return failed(PluginStatus::Waiting),
            Err(LoadError::Failed(e)) => {
                warnings.push(Warning::PluginLoadFailed {
                    device: d.name.clone(),
                    plugin: plugin(),
                    detail: e.to_string(),
                });
                return failed(PluginStatus::Failed(e.to_string()));
            }
        };
        let LoadedPlugin { instance, monitor } = loaded;
        let mut live = Live {
            source: d.source.clone(),
            name: d.name.clone(),
            handle: PluginHandle::new(instance, sample_rate, max_frames),
            monitor,
            crashed: false,
            state: d.state.clone(),
            given: Given::Taken,
            confirm_at: Instant::now(),
            ignore_report: false,
            saved: None,
            fresh: true,
            params: Vec::new(),
            editor_open: false,
            editor_title: None,
        };
        // State from a session this one replaced, or from before the device was removed, is
        // newer than the document's.
        let kept = self.carried.remove(&d.id).or(self.removed.take(d.id));
        let kept = kept.filter(|(source, _)| *source == d.source);
        let mut restored = false;
        if let Some((_, state)) = kept {
            match live.give(StateBlob(state.into())) {
                Ok(()) => restored = true,
                // What the user changed since the document's state is lost; that state is
                // still to try.
                Err(e) => warnings.push(Warning::PluginStateNotSaved {
                    device: live.label(),
                    detail: e.to_string(),
                }),
            }
        }
        if !restored
            && let Some(state) = &d.state
            && let Err(e) = live.give(state.clone())
        {
            warnings.push(Warning::DeviceStateRejected {
                device: live.label(),
                detail: e.to_string(),
            });
        }
        live.params = live.handle.with(|p| p.params());
        // An editor that was open before audio restarted.
        if let Some(title) = self.reopen.remove(&d.id) {
            let opened = live.handle.with(|p| {
                p.set_editor_title(&title);
                p.open_editor()
            });
            match opened {
                Ok(()) => live.editor_open = true,
                Err(e) => warnings.push(Warning::editor_failed(d.name.clone(), &e)),
            }
            live.editor_title = Some(title);
        }
        Slot::Live(Box::new(live))
    }

    /// Takes the plugins that finished loading on another thread. Whether any did, so the
    /// graph is built again with them.
    pub(crate) fn poll_loading(&mut self) -> bool {
        let mut ready = Vec::new();
        for (&id, slot) in &self.slots {
            let Slot::Loading(l) = slot else {
                continue;
            };
            match l.done.done.try_recv() {
                Ok(result) => ready.push((id, Some(result))),
                Err(TryRecvError::Empty) => {}
                // The thread ended without an answer: it panicked.
                Err(TryRecvError::Disconnected) => ready.push((id, None)),
            }
        }
        let any = !ready.is_empty();
        for (id, result) in ready {
            let Some(Slot::Loading(l)) = self.slots.remove(&id) else {
                continue;
            };
            let result = result.unwrap_or_else(load_stopped);
            let mut said = Vec::new();
            let slot = self.finish(&l.want, result, l.sample_rate, l.max_frames, &mut said);
            self.owed.append(&mut said);
            self.slots.insert(id, slot);
        }
        any
    }

    /// Hands the loader the plugins a scan found. Devices whose plugin did not load are tried
    /// again on the next build: the scan may have found a plugin that was missing or waited
    /// for, or a new place for one whose bundle had moved.
    pub(crate) fn set_known(&mut self, plugins: &[PluginDescriptor]) {
        let Some(loader) = &mut self.loader else {
            return;
        };
        loader.set_known(plugins);
        // A load on its way was looked up in the old list, where the plugin may have been
        // somewhere else: it starts again too.
        self.slots.retain(|_, s| matches!(s, Slot::Live(_)));
    }

    pub(crate) fn live(&self, device: DeviceId) -> Option<&Live> {
        match self.slots.get(&device)? {
            Slot::Live(l) => Some(l),
            Slot::Failed { .. } | Slot::Loading(_) => None,
        }
    }

    pub(crate) fn live_mut(&mut self, device: DeviceId) -> Option<&mut Live> {
        match self.slots.get_mut(&device)? {
            Slot::Live(l) => Some(l),
            Slot::Failed { .. } | Slot::Loading(_) => None,
        }
    }

    pub(crate) fn status(&self, device: DeviceId) -> Option<PluginStatus> {
        Some(match self.slots.get(&device)? {
            Slot::Live(l) if l.crashed => PluginStatus::Crashed,
            Slot::Live(_) => PluginStatus::Running,
            Slot::Failed { status, .. } => status.clone(),
            Slot::Loading(_) => PluginStatus::Loading,
        })
    }

    /// Frees the plugins of devices that are gone, keeping their states in case an undo
    /// brings the device back.
    pub(crate) fn retain(&mut self, keep: impl Fn(DeviceId) -> bool) {
        let gone: Vec<DeviceId> = self.slots.keys().copied().filter(|&id| !keep(id)).collect();
        for id in gone {
            if let Some(Slot::Live(l)) = self.slots.remove(&id) {
                // The device is gone, so is its window.
                if !l.crashed {
                    l.handle.with(|p| p.close_editor());
                }
                if let Some(state) = l.state_to_keep(&mut self.owed) {
                    self.removed.insert(id, state);
                }
            }
        }
    }

    /// Frees every plugin, keeping the loader.
    pub(crate) fn clear(&mut self) {
        self.slots.clear();
        self.carried.clear();
        self.removed.clear();
        self.reopen.clear();
        self.owed.clear();
    }

    /// Whether [`Warning::PluginsNotRealtime`] is to be said now: the running hosts' answers
    /// show the system grants none of them real-time priority, and it has not been said yet.
    pub(crate) fn says_not_realtime(&mut self) -> bool {
        if self.realtime_warned {
            return false;
        }
        let answers = self.slots.values().filter_map(|s| match s {
            Slot::Live(l) if !l.crashed => Some(l.monitor.as_ref()?.realtime()),
            _ => None,
        });
        self.realtime_warned = system_refuses_realtime(answers);
        self.realtime_warned
    }

    /// Frees the plugins, keeping the state of each that has one of its own (see
    /// [`Live::state_to_keep`]) for the next session to restore.
    pub(crate) fn detach(&mut self) -> Plugins {
        let mut carried = std::mem::take(&mut self.carried);
        let mut reopen = std::mem::take(&mut self.reopen);
        let mut owed = std::mem::take(&mut self.owed);
        for (id, slot) in self.slots.drain() {
            let Slot::Live(l) = slot else {
                continue;
            };
            if let Some(state) = l.state_to_keep(&mut owed) {
                carried.insert(id, state);
            }
            if !l.crashed
                && l.handle.with(|p| p.is_editor_open())
                && let Some(title) = l.editor_title.clone()
            {
                reopen.insert(id, title);
            }
        }
        Plugins {
            loader: self.loader.take(),
            slots: HashMap::new(),
            carried,
            removed: std::mem::take(&mut self.removed),
            reopen,
            owed,
            realtime_warned: self.realtime_warned,
            workers: std::mem::take(&mut self.workers),
        }
    }
}

/// A plugin's state that differs from the document's, from
/// [`Session::plugin_states`](crate::Session::plugin_states).
#[derive(Clone, Debug)]
pub struct PluginState {
    pub device: DeviceId,
    /// The new state, or why the plugin would not save it (in English).
    pub state: Result<StateBlob, String>,
}

impl Live {
    /// What messages call the device: its name, or for an unnamed one its plugin.
    pub(crate) fn label(&self) -> String {
        if self.name.is_empty() {
            crate::plugin_id(&self.source)
        } else {
            self.name.clone()
        }
    }

    fn host_down(&self) -> bool {
        self.crashed || self.monitor.as_ref().is_some_and(|m| m.is_crashed())
    }

    /// Loads `state` into the plugin and records in [`given`](Self::given) whether it has
    /// it. The error is the plugin's refusal; a plugin that could not be asked (busy, or its
    /// host down) is offered the state again by [`Session::tick`](crate::Session::tick).
    pub(crate) fn give(&mut self, state: StateBlob) -> Result<(), PluginError> {
        let loaded = self.handle.with(|p| p.load_state(&state.0));
        // A sandbox whose host is down only remembers the state for its reload, and so does
        // one whose host died of the load.
        let unasked = self.host_down() || matches!(loaded, Err(PluginError::Busy(_)));
        if unasked {
            self.given = Given::Pending(state);
            self.confirm_at = Instant::now() + CONFIRM_EVERY;
            return Ok(());
        }
        match loaded {
            Ok(()) => {
                self.given = Given::Taken;
                Ok(())
            }
            Err(e) => {
                self.given = Given::Refused;
                // A report from before the load, or of what the plugin did in refusing it,
                // is not the user's doing.
                self.handle.with(|p| p.take_state_changed());
                self.ignore_report = true;
                Err(e)
            }
        }
    }

    /// The pending state, when it is time to offer it again.
    pub(crate) fn due(&self) -> Option<StateBlob> {
        match &self.given {
            Given::Pending(state) if !self.host_down() && Instant::now() >= self.confirm_at => {
                Some(state.clone())
            }
            _ => None,
        }
    }

    /// The host went down: what it remembers (the state last saved or loaded) is what the
    /// reload restores, if the plugin still takes it. Offered again after the reload, to
    /// know.
    pub(crate) fn host_lost(&mut self) {
        if matches!(self.given, Given::Taken)
            && let Ok(state) = self.handle.with(|p| p.save_state())
        {
            self.given = Given::Pending(StateBlob(state.into()));
        }
    }

    /// The plugin's state, if it differs from the document's. Nothing while the plugin does
    /// not hold the state it was given (see [`Given`]): what it has then is not the user's.
    pub(crate) fn changed_state(&self) -> Option<Result<StateBlob, String>> {
        if self.crashed || !matches!(self.given, Given::Taken) {
            return None;
        }
        match self.handle.with(|p| p.save_state()) {
            Ok(s) if self.state.as_ref().is_some_and(|d| *d.0 == *s) => None,
            Ok(s) => Some(Ok(StateBlob(Arc::from(s)))),
            Err(e) => Some(Err(e.to_string())),
        }
    }

    /// The state to restore this plugin from once it is freed, if it has one worth more than
    /// the document's. A running plugin that would not save its state goes to `warnings`:
    /// what the user changed in it since the document's state is lost.
    fn state_to_keep(&self, warnings: &mut Vec<Warning>) -> Option<KeptState> {
        let state = match &self.given {
            // What it holds is not the state it was given: the document's is tried again.
            Given::Refused => return None,
            Given::Pending(state) => state.0.to_vec(),
            // A sandbox whose crash went unnoticed so far answers with the state it last
            // saved or loaded, if any.
            Given::Taken => match self.handle.with(|p| p.save_state()) {
                Ok(state) => state,
                Err(_) if self.host_down() => return None,
                Err(e) => {
                    warnings.push(Warning::PluginStateNotSaved {
                        device: self.label(),
                        detail: e.to_string(),
                    });
                    return None;
                }
            },
        };
        Some((self.source.clone(), state))
    }
}

/// Whether the hosts' answers show that the system grants plugins no real-time priority: one
/// was refused and none got it. A refusal while others got it is RealtimeKit rationing its
/// grants (per user, and per 20 s), which hosts that ask later may still get past.
fn system_refuses_realtime(answers: impl IntoIterator<Item = Realtime>) -> bool {
    let (mut refused, mut granted) = (false, false);
    for answer in answers {
        refused |= answer == Realtime::Refused;
        granted |= answer.is_granted();
    }
    refused && !granted
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kept(len: usize) -> KeptState {
        let source = DeviceSource::Builtin { kind: "x".into() };
        (source, vec![0; len])
    }

    #[test]
    fn only_a_refusal_with_no_grant_means_the_system_refuses_real_time() {
        use Realtime::*;
        assert!(system_refuses_realtime([Refused]));
        assert!(system_refuses_realtime([Off, Refused, Pending]));
        // RealtimeKit ran out of grants for the rest, or no host has an answer yet.
        assert!(!system_refuses_realtime([Brokered, Refused]));
        assert!(!system_refuses_realtime([Refused, Direct]));
        assert!(!system_refuses_realtime([Pending, Off]));
        assert!(!system_refuses_realtime([]));
    }

    #[test]
    fn removed_states_drop_the_oldest_past_the_limit() {
        let ids: Vec<DeviceId> = (0..4).map(|_| DeviceId::new()).collect();
        let mut removed = RemovedStates::with_limit(10);
        removed.insert(ids[0], kept(4));
        removed.insert(ids[1], kept(4));
        removed.insert(ids[2], kept(4));
        assert!(removed.take(ids[0]).is_none(), "the oldest went");
        assert_eq!(removed.bytes, 8);
        // Removed again: one state, the newer one.
        removed.insert(ids[1], kept(6));
        assert_eq!((removed.states.len(), removed.bytes), (2, 10));
        // One state over the limit pushes the rest out and stays itself.
        removed.insert(ids[3], kept(11));
        assert_eq!(removed.take(ids[3]).map(|s| s.1.len()), Some(11));
        assert_eq!((removed.states.len(), removed.bytes), (0, 0));
    }
}
