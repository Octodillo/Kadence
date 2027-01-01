//! The application state a front end shows: the open document, the audio
//! engine and the two painted views of it, the arrange view and the piano
//! roll.
//!
//! It lives in a thread-local on the GUI thread. A front end's objects
//! (the Plasma app's bridge objects) run there and reach the state through
//! [`with`]. Nothing here is a toolkit's type.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use daw_arrange::{Arrange, Env, TimelineView};
use daw_core::plugin::PluginError;
use daw_core::time::{SegmentTempoMap, TickTime};
use daw_devices::SampleBuffer;
use daw_media::{AudioFileInfo, Decoder};
use daw_midi::player::Preview;
use daw_model::bundle::Target;
use daw_model::{Bundle, DeviceId, Document, FormatError, Project, TrackId};
use daw_pianoroll::PianoRoll;
use daw_plugins::Scanner;
use daw_session::BuiltinStateFiles;
use daw_session::catalog::PluginCatalog;

use crate::engine::{AudioConfig, EngineHandle, default_engine};
use crate::message::{Context, Fields, Message};
use crate::recovery::{self, Candidate, DirLock, Scratch, TempFolder};
use crate::settings::{self, GeneralSettings, MemoryStore, MidiSettings, SettingsStore};

pub struct AppState {
    pub doc: Document,
    pub engine: Box<dyn EngineHandle>,
    pub arrange: Arrange,
    /// The piano roll on the Edit page.
    pub piano: PianoRoll,
    /// The song positions at the left edge of the arrange view and of the
    /// piano roll, in ticks, as [`share_position`](Self::share_position)
    /// left them.
    left_edges: (f64, f64),
    /// The instruments the instrument menus offer.
    pub instruments: crate::instrument::InstrumentChoices,
    /// The MIDI take in progress.
    pub recording: Option<crate::recording::Recording>,
    /// The export to a file in progress (see `crate::export`).
    pub export: Option<daw_session::export::ExportJob>,
    /// The audio takes in progress.
    pub audio_recording: Option<crate::recording::AudioRecording>,
    /// Automation lane modes and device parameter names.
    pub lanes: crate::lanes::Lanes,
    /// The mixer and its touch-write takes (the Mix page's faders and the
    /// controls of the rows under a track record into it).
    pub mixer: crate::session_mixer::SessionMixer,
    /// The document revision the engine last played.
    synced: Option<u64>,
    /// Bumped whenever anything a view shows changed: the document, the
    /// selection, the zoom. QML watches it.
    pub view_revision: u64,
    /// The last error or warning, for the status line.
    pub status: Option<Fields>,
    /// The document revision whose autosave failed and when it was last
    /// tried, so the timer reports it once and retries only now and then.
    autosave_failed: Option<(u64, Instant)>,
    /// The settings that are not about audio or MIDI, as in effect: see
    /// [`AppState::change_general`].
    pub(crate) general: GeneralSettings,
    /// Where the playback now running started, or where the user moved the
    /// playhead since. Only means something while playing: a stop takes
    /// it, and whatever is left of a play that never started is ignored.
    pub(crate) play_from: Option<TickTime>,
    /// Tempo map for the view when no session runs.
    fallback_tempo: SegmentTempoMap,
    /// Counts documents opened, so views can tell a new document from an
    /// edit (document revisions start over).
    pub doc_serial: u64,
    /// Whether each file outside the bundle opened as audio when it was
    /// last tried, so counting them doesn't open every file on every edit.
    /// Emptied with each new document.
    opens_as_audio: std::collections::HashMap<PathBuf, bool>,
    /// Plugin devices that reported a state change, and when they last did.
    /// The change is recorded once the plugin has been quiet a moment, so a
    /// knob turned in its editor is one undo step.
    plugin_changes: std::collections::HashMap<daw_model::DeviceId, Instant>,
    /// How plugin editor windows are titled: `%1` is the device, `%2` the
    /// track. Set from QML in the user's language.
    pub editor_title_format: String,
    /// The master track's name, for editor titles, in the user's language.
    pub master_name: String,
    /// Bumped when plugins' own values may have changed without the
    /// document saying so (an editor closed), so the rows read them again
    /// (see `AppState::reread_plugin_values`). A recorded state changes
    /// the document, which they notice on their own.
    pub plugin_values_epoch: u64,
    /// Which MIDI sources get ports of their own.
    pub midi: MidiSettings,
    /// The note the piano roll is sounding, and on which track's player.
    auditioning: Option<(TrackId, Preview)>,
    /// When the last autosave was tried.
    last_autosave: Option<Instant>,
    /// The MIDI inputs last asked of the engine.
    midi_tried: Option<Vec<String>>,
    /// The metronome and count-in.
    pub(crate) click: crate::settings::ClickSettings,
    /// The document revision right after the last tempo change and when it
    /// was made, so the next one in a row merges into it.
    pub(crate) tempo_edit: Option<(u64, Instant)>,
    /// The taps of the transport bar's tap tempo.
    pub(crate) taps: crate::transport::TapTempo,
    /// Where the recent list is kept: in memory until [`AppState::start_session`]
    /// hands over the real config, so tests never touch it.
    settings: Box<dyn SettingsStore>,
    /// Recently used bundles, newest first.
    pub recent: Vec<PathBuf>,
    /// Where a never-saved project autosaves; `None` until the session
    /// starts, or if the folder could not be made.
    scratch: Option<Scratch>,
    /// Stands in for `scratch` as the unsaved project's folder while there
    /// is none.
    unsaved_fallback: TempFolder,
    /// The folder every Kadence's scratch folder is in, once the session
    /// started with one.
    scratch_base: Option<PathBuf>,
    /// The (`doc_serial`, revision) last written to `scratch`.
    scratch_saved: Option<(u64, u64)>,
    /// What Copy or Cut took last (see `clipboard.rs`).
    pub(crate) clipboard: Option<crate::clipboard::Held>,
    /// The note editor's view settings as the project's bundle holds them
    /// (see `note_views.rs`); `None` where that is not known.
    pub(crate) note_views_saved: Option<daw_model::ViewSettings>,
    /// Held on the open bundle so other Kadence windows know it is in use.
    bundle_lock: Option<DirLock>,
    /// Unsaved work earlier sessions left, newest first, to offer.
    pub recovery: Vec<Candidate>,
    /// Set by [`AppState::shutdown`]: autosave no more, so a last timer
    /// tick can't bring back what the user chose to discard.
    shut_down: bool,
    /// The installed plugins: what the plugin browser lists, and what
    /// playback and exports load. Scanned in the background from
    /// [`AppState::start_plugin_scan`].
    pub plugins: PluginCatalog,
    /// The catalog list revision last handed to the session.
    pub known_plugins: Option<u64>,
}

/// `path` with symlinks resolved, so two spellings of one folder compare
/// equal; as it is if that fails.
fn canonical(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

/// The app's plugin catalog: scanned by this executable (which answers
/// `--scan`; see [`run_plugin_child`](crate::run_plugin_child)), with the
/// results cached between runs. It is the only thing that looks for
/// plugins: playback and exports load what it lists.
///
/// A state made in a unit test has no scanner and no cache: the test
/// binary does not answer `--scan`, so a test that starts a scan would
/// record every plugin installed on the machine as crashed, in the cache
/// the real app reads.
fn plugin_catalog() -> PluginCatalog {
    if cfg!(test) {
        return PluginCatalog::new(Scanner::unavailable("a unit test"));
    }
    let catalog = PluginCatalog::new(Scanner::current_exe());
    match plugin_cache_file() {
        Some(file) => catalog.with_cache_file(file),
        None => catalog,
    }
}

/// Where the plugin catalog keeps its scan results between runs.
fn plugin_cache_file() -> Option<PathBuf> {
    crate::paths::cache_dir().map(|dir| dir.join("plugins.json"))
}

/// Opens the settings saved by earlier runs.
type OpenSettings = Box<dyn FnOnce() -> Box<dyn SettingsStore>>;

thread_local! {
    static STATE: RefCell<Option<AppState>> = const { RefCell::new(None) };
    static SAVED: RefCell<Option<OpenSettings>> = const { RefCell::new(None) };
}

/// Tells [`with`] where the saved settings are, so the state it creates
/// starts audio at the saved ones and then takes the
/// [MIDI, general and click settings](AppState::load_settings). A front end calls this on
/// the GUI thread before anything uses the state; `open` runs once, when
/// the state is created (by then the front end's settings can be read).
/// Without it audio starts at what the engine picks and every setting is
/// at its default.
///
/// # Panics
///
/// If this thread's state exists already: audio has started, and the
/// saved settings would be ignored without a word.
pub fn start_at_settings(open: impl FnOnce() -> Box<dyn SettingsStore> + 'static) {
    assert!(!exists(), "the state has already started audio");
    SAVED.set(Some(Box::new(open)));
}

/// Whether this thread's state has been created.
fn exists() -> bool {
    STATE.with(|s| s.borrow().is_some())
}

/// Runs `f` with the application state, creating it on first use. Must not
/// be called again from inside `f`.
pub fn with<R>(f: impl FnOnce(&mut AppState) -> R) -> R {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        let state = s.get_or_insert_with(|| {
            let saved = SAVED.take().map(|open| open());
            let audio = saved.as_deref().and_then(settings::load_audio_config);
            let mut state = AppState::new(audio.as_ref());
            if let Some(saved) = saved {
                state.load_settings(saved.as_ref());
            }
            state
        });
        f(state)
    })
}

/// Runs `f` with the application state if it has been created, as [`with`]
/// does. For leaving: a program that never showed anything has no state to
/// tidy up, and should not start audio to find that out.
pub fn with_existing<R>(f: impl FnOnce(&mut AppState) -> R) -> Option<R> {
    exists().then(|| with(f))
}

/// Whether `file` is audio this program can read. Collect Files copies
/// nothing else: a project from someone else can name any file as a clip's
/// source.
fn opens_as_audio(file: &Path) -> bool {
    Decoder::open(file).is_ok()
}

/// What the user calls a device: its name, or for an unnamed one its plugin
/// or kind.
fn device_label(d: &daw_model::Device) -> String {
    match (&d.source, d.name.is_empty()) {
        (_, false) => d.name.clone(),
        (daw_model::DeviceSource::Plugin { id, .. }, true) => id.clone(),
        (daw_model::DeviceSource::Builtin { kind }, true) => kind.clone(),
    }
}

/// One of the state's two painted views of the document, the arrange view
/// and the piano roll, for [`AppState::with_view`].
pub trait View {
    /// This view, of the two the state holds.
    fn of<'a>(arrange: &'a mut Arrange, piano: &'a mut PianoRoll) -> &'a mut Self;
}

impl View for Arrange {
    fn of<'a>(arrange: &'a mut Arrange, _: &'a mut PianoRoll) -> &'a mut Self {
        arrange
    }
}

impl View for PianoRoll {
    fn of<'a>(_: &'a mut Arrange, piano: &'a mut PianoRoll) -> &'a mut Self {
        piano
    }
}

impl AppState {
    /// Audio starts at the `saved` settings, which the audio control then
    /// applies without another restart.
    fn new(saved: Option<&AudioConfig>) -> Self {
        Self::with_engine(default_engine(saved))
    }

    pub(crate) fn with_engine(engine: Box<dyn EngineHandle>) -> Self {
        let lanes = crate::lanes::Lanes::default();
        let mut arrange = Arrange::new();
        arrange.params = Some(lanes.params.clone());
        let mut piano = PianoRoll::new();
        piano.params = Some(lanes.params.clone());
        piano.unsung = crate::instrument::cannot_sing;
        let mut s = Self {
            doc: Document::new(Project::default()),
            engine,
            arrange,
            piano,
            left_edges: (0.0, 0.0),
            instruments: crate::instrument::InstrumentChoices::builtin(),
            recording: None,
            export: None,
            audio_recording: None,
            lanes,
            mixer: Default::default(),
            synced: None,
            view_revision: 0,
            status: None,
            autosave_failed: None,
            general: GeneralSettings::default(),
            play_from: None,
            fallback_tempo: SegmentTempoMap::default(),
            doc_serial: 0,
            opens_as_audio: std::collections::HashMap::new(),
            plugin_changes: std::collections::HashMap::new(),
            plugin_values_epoch: 0,
            editor_title_format: "%1 — %2".into(),
            master_name: "Master".into(),
            midi: MidiSettings::default(),
            auditioning: None,
            last_autosave: None,
            midi_tried: None,
            click: Default::default(),
            tempo_edit: None,
            taps: Default::default(),
            settings: Box::new(MemoryStore::default()),
            recent: Vec::new(),
            scratch: None,
            unsaved_fallback: TempFolder::new(),
            scratch_base: None,
            scratch_saved: None,
            clipboard: None,
            note_views_saved: None,
            bundle_lock: None,
            recovery: Vec::new(),
            shut_down: false,
            plugins: plugin_catalog(),
            known_plugins: None,
        };
        s.sync();
        s
    }

    /// Hands the document to the engine if it changed since last time.
    pub fn sync(&mut self) {
        let revision = self.doc.revision();
        if self.synced == Some(revision) {
            return;
        }
        let root = self.media_root();
        let snapshot = self.doc.snapshot();
        if let Some(session) = self.engine.session_mut() {
            session.set_root(Some(root));
            if let Err(e) = session.sync(&snapshot) {
                self.status = Some(Message::Playback(e).fields());
            } else if let Some(w) = session.warnings().first() {
                self.status = Some(Message::Warning(w.clone()).fields());
            }
        }
        self.synced = Some(revision);
        // Plugins load as the session takes the document: from here the
        // lanes know their parameters.
        self.refresh_lane_params();
        // The timeline's rows follow the document, also when it changed
        // somewhere else (undo, a recorded take, the piano roll).
        self.arrange.relayout(self.doc.project());
        self.prune_lane_modes();
        self.apply_click();
        self.view_revision += 1;
        self.retitle_editors();
    }

    /// The title of a plugin device's editor window: the device and its
    /// track.
    pub fn editor_title(&self, device: daw_model::DeviceId) -> Option<String> {
        let project = self.doc.project();
        let master = project.master.id;
        let (track, d) = project
            .all_tracks()
            .find_map(|t| t.devices.iter().find(|d| d.id == device).map(|d| (t, d)))?;
        let device_name = device_label(d);
        let track_name = if track.id == master && track.name.is_empty() {
            self.master_name.clone()
        } else {
            track.name.clone()
        };
        Some(
            self.editor_title_format
                .replacen("%1", &device_name, 1)
                .replacen("%2", &track_name, 1),
        )
    }

    /// Opens a plugin device's own editor window. Returns false, and says
    /// why in the status line, if it would not open.
    pub fn open_plugin_editor(&mut self, device: daw_model::DeviceId) -> bool {
        self.sync();
        let Some(title) = self.editor_title(device) else {
            return false;
        };
        let opened = match self.engine.session_mut() {
            Some(session) => {
                // What the editor starts from, so undoing its first change
                // goes back here.
                let baseline = session.plugin_state(device);
                session
                    .open_plugin_editor(device, &title)
                    .map(|()| baseline)
            }
            None => Err(PluginError::Editor("audio is not running".into())),
        };
        match opened {
            Ok(baseline) => {
                if let Some(Ok(state)) = baseline
                    && self.doc.store_plugin_state(device, Some(state)).is_ok()
                {
                    self.sync();
                }
                self.touch();
                true
            }
            Err(e) => {
                let device = self.device_name(device);
                self.report(Message::Warning(daw_session::Warning::editor_failed(
                    device, &e,
                )));
                false
            }
        }
    }

    /// Whether the project has changes that are not saved: edits, or a
    /// plugin's own changes not yet recorded as one.
    pub fn is_modified(&self) -> bool {
        self.doc.is_modified() || self.has_pending_plugin_changes()
    }

    /// Whether closing or replacing the project now would lose something,
    /// for a front end to ask about first. A take in progress is unsaved
    /// work the project doesn't show yet, so this ends it: it becomes an
    /// edit like any other, or nothing if nothing was recorded.
    pub fn has_unsaved_work(&mut self) -> bool {
        if self.is_recording() {
            self.edit(Self::stop_transport);
        }
        self.is_modified()
    }

    /// The name a window title shows: the project's own, else the
    /// bundle's. Empty for a new project that was never saved; the front
    /// end words that one.
    pub fn shown_name(&self) -> String {
        let name = &self.doc.project().name;
        if !name.is_empty() {
            return name.clone();
        }
        self.doc
            .bundle()
            .map(|b| b.name().to_owned())
            .unwrap_or_default()
    }

    /// Every device in the project, track by track.
    fn devices(&self) -> impl Iterator<Item = &daw_model::Device> {
        self.doc
            .project()
            .all_tracks()
            .flat_map(|t| t.devices.iter())
    }

    /// The track whose id reads `id`, as views name tracks; the master is
    /// one of them.
    pub fn track_by_id(&self, id: &str) -> Option<daw_model::TrackId> {
        let mut tracks = self.doc.project().all_tracks();
        tracks.find(|t| t.id.to_string() == id).map(|t| t.id)
    }

    /// The device whose id reads `id`, as views name devices.
    pub fn device_by_id(&self, id: &str) -> Option<daw_model::DeviceId> {
        self.devices()
            .find(|d| d.id.to_string() == id)
            .map(|d| d.id)
    }

    /// The devices that are plugins.
    pub(crate) fn plugin_devices(&self) -> impl Iterator<Item = daw_model::DeviceId> + '_ {
        self.devices()
            .filter(|d| matches!(d.source, daw_model::DeviceSource::Plugin { .. }))
            .map(|d| d.id)
    }

    fn device_name(&self, device: daw_model::DeviceId) -> String {
        self.devices()
            .find(|d| d.id == device)
            .map(device_label)
            .unwrap_or_default()
    }

    /// Closes a plugin device's editor window; its last changes are
    /// recorded on the next ticks.
    pub fn close_plugin_editor(&mut self, device: daw_model::DeviceId) {
        if let Some(session) = self.engine.session_mut() {
            session.close_plugin_editor(device);
        }
        self.touch();
    }

    /// Whether a plugin device's editor window is open.
    pub fn plugin_editor_open(&self, device: daw_model::DeviceId) -> bool {
        self.engine
            .session()
            .is_some_and(|s| s.plugin_editor_open(device))
    }

    /// Whether a plugin device has an editor window of its own.
    pub fn plugin_has_editor(&self, device: daw_model::DeviceId) -> bool {
        self.engine
            .session()
            .is_some_and(|s| s.plugin_has_editor(device))
    }

    /// Keeps open editor windows titled after their device and track, which
    /// may have been renamed.
    pub fn retitle_editors(&mut self) {
        let Some(session) = self.engine.session() else {
            return;
        };
        let open: Vec<daw_model::DeviceId> = self
            .plugin_devices()
            .filter(|&id| session.plugin_editor_open(id))
            .collect();
        for id in open {
            if let Some(title) = self.editor_title(id)
                && let Some(session) = self.engine.session_mut()
            {
                session.set_plugin_editor_title(id, &title);
            }
        }
    }

    /// Records the state of plugins that reported a change and have been
    /// quiet since, one "Change Plugin State" step each.
    fn record_plugin_changes(&mut self, reported: Vec<daw_model::DeviceId>) {
        const QUIET: Duration = Duration::from_millis(300);
        let now = Instant::now();
        let none_pending = self.plugin_changes.is_empty();
        for device in reported {
            self.plugin_changes.insert(device, now);
        }
        // Unsaved from the first report on, not only once it is recorded.
        if none_pending && !self.plugin_changes.is_empty() {
            self.touch();
        }
        if self.plugin_changes.is_empty() {
            return;
        }
        let mut due: Vec<daw_model::DeviceId> = self
            .plugin_changes
            .iter()
            .filter(|&(_, &at)| now.duration_since(at) >= QUIET)
            .map(|(&d, _)| d)
            .collect();
        due.sort_by_key(|d| d.0);
        for device in due {
            self.plugin_changes.remove(&device);
            self.record_plugin_state(device);
        }
    }

    /// Records every plugin change reported and not recorded yet, without
    /// waiting for the plugin to go quiet: before an undo, redo or other edit
    /// would put it in the wrong place in the history, and before saving.
    pub fn flush_plugin_changes(&mut self) {
        let mut due: Vec<daw_model::DeviceId> =
            self.plugin_changes.drain().map(|(d, _)| d).collect();
        due.sort_by_key(|d| d.0);
        for device in due {
            self.record_plugin_state(device);
        }
    }

    /// A plugin reported a change that is not an undo step yet: unsaved,
    /// like any other edit.
    pub fn has_pending_plugin_changes(&self) -> bool {
        !self.plugin_changes.is_empty()
    }

    /// Records a plugin device's state, if it changed, as an undo step.
    fn record_plugin_state(&mut self, device: daw_model::DeviceId) {
        // The plugin's state is compared with the document's as the engine
        // last had it.
        self.sync();
        let Some(session) = self.engine.session_mut() else {
            return;
        };
        match session.plugin_state(device) {
            None => {}
            Some(Ok(state)) => {
                // Its own step, not merged into an earlier change of the
                // same plugin.
                self.doc.seal();
                let result = self.doc.execute(daw_model::commands::SetDevice {
                    id: device,
                    field: daw_model::commands::DeviceField::State(Some(state)),
                });
                self.doc.seal();
                match result {
                    // So the next report compares against this state.
                    Ok(_) => self.sync(),
                    // Removed since it reported: nothing to keep the state for.
                    Err(daw_model::ModelError::DeviceNotFound(_)) => {}
                    Err(e) => self.report(e.into()),
                }
            }
            Some(Err(detail)) => {
                let device = self.device_name(device);
                self.report(Message::Warning(
                    daw_session::Warning::PluginStateNotSaved { device, detail },
                ));
            }
        }
    }

    /// Writes an autosave if the document changed. A failure is reported
    /// once per revision and retried quietly every few seconds, in case it
    /// was passing (a full disk that was cleared).
    pub fn autosave(&mut self) {
        if self.shut_down {
            return;
        }
        let Some(every) = self.general.autosave_every() else {
            return;
        };
        if self.last_autosave.is_some_and(|at| at.elapsed() < every) {
            return;
        }
        if self.doc.bundle().is_none() {
            self.autosave_scratch();
            return;
        }
        if self.autosave_retry_waits() {
            return;
        }
        let result = self.doc.autosave();
        self.autosave_tried(result);
    }

    /// Lets the next timer tick autosave, however recent the last one was.
    pub(crate) fn autosave_soon(&mut self) {
        self.last_autosave = None;
    }

    /// Whether the autosave of this revision failed a moment ago and should
    /// not be tried again yet.
    fn autosave_retry_waits(&self) -> bool {
        const RETRY: Duration = Duration::from_secs(10);
        matches!(self.autosave_failed,
            Some((revision, at)) if revision == self.doc.revision() && at.elapsed() < RETRY)
    }

    /// Takes note of how an autosave went; `Ok(true)` when it wrote one.
    fn autosave_tried(&mut self, result: Result<bool, FormatError>) {
        let revision = self.doc.revision();
        match result {
            Ok(wrote) => {
                self.autosave_failed = None;
                // The next one waits a whole interval after this one.
                if wrote {
                    self.last_autosave = Some(Instant::now());
                }
            }
            Err(e) => {
                let failed_here = matches!(self.autosave_failed, Some((r, _)) if r == revision);
                self.autosave_failed = Some((revision, Instant::now()));
                if !failed_here {
                    self.report(Message::File(Context::Autosave, e));
                }
            }
        }
    }

    /// Gives the MIDI sources the settings use ports of their own, and
    /// connects any that came back. Returns whether anything the MIDI
    /// settings show changed.
    pub fn refresh_midi(&mut self) -> bool {
        let mut changed = self.engine.refresh_midi();
        let present: Vec<(String, bool)> = self
            .engine
            .midi_sources()
            .into_iter()
            .map(|s| (s.name, s.is_physical))
            .collect();
        let current: Vec<String> = self.engine.midi_inputs().into_iter().map(|i| i.0).collect();
        let listened: Vec<String> = self
            .doc
            .project()
            .tracks
            .iter()
            .filter_map(|t| t.midi_input.device.clone())
            .collect();
        let wanted = self.midi.wanted(&present, &current, &listened);
        // A source that can't get a port stays wanted. Ask only when what
        // is wanted changes: the engine's own `refresh_midi` keeps trying
        // for the sources it was last asked for. That is also why a change
        // is passed on even when it leaves the ports as they are (a source
        // without a port turned off): the engine must stop trying for it.
        let asked = self.midi_tried.as_ref();
        if asked != Some(&wanted) && (asked.is_some() || wanted != current) {
            self.engine.set_midi_inputs(&wanted);
            self.midi_tried = Some(wanted);
            changed = true;
        }
        // A source got or lost its port: the session wants a rebuild.
        if self
            .engine
            .session()
            .is_some_and(|session| session.wants_sync())
        {
            self.resync();
        }
        changed
    }

    /// [`AppState::autosave`] for a project with no bundle: into the scratch
    /// folder, removed again when the project is back to unmodified.
    fn autosave_scratch(&mut self) {
        let Some(scratch) = &self.scratch else {
            return;
        };
        let at = (self.doc_serial, self.doc.revision());
        if self.scratch_saved == Some(at) || self.autosave_retry_waits() {
            return;
        }
        let result = if self.doc.is_modified() {
            scratch.write(self.doc.project())
        } else {
            scratch.discard().map_err(|e| daw_model::FormatError::Io {
                path: scratch.file(),
                source: e,
            })
        };
        if result.is_ok() {
            self.scratch_saved = Some(at);
        }
        // Writing or removing: either way the folder is as it should be.
        self.autosave_tried(result.map(|()| true));
    }

    /// Hands over the user's config and the scratch folder, and lists the
    /// unsaved work earlier sessions left behind in `recovery`. Until this
    /// is called (as in tests and the self test) nothing is remembered or
    /// autosaved outside a bundle.
    pub fn start_session(&mut self, store: Box<dyn SettingsStore>, recovery_base: Option<&Path>) {
        self.settings = store;
        self.recent = settings::load_recent(self.settings.as_ref());
        // Look before making our own folder, so it is not offered.
        self.recovery = recovery::find(recovery_base, &self.recent);
        let stand_in = self.unsaved_root().to_path_buf();
        self.scratch = recovery_base.and_then(|b| Scratch::create(b).ok());
        self.scratch_base = recovery_base.map(Path::to_path_buf);
        self.scratch_saved = None;
        // An unsaved project's audio is looked for in the scratch folder
        // now: what was recorded before there was one comes along.
        if self.scratch.is_some() && recovery::bring_audio(&stand_in, self.unsaved_root()).is_ok() {
            self.rehome_clipboard(&stand_in);
            let _ = std::fs::remove_dir_all(recovery::audio_dir(&stand_in));
        }
        self.resync();
    }

    /// What a front end starts once its window is up: the session (see
    /// [`start_session`](Self::start_session)) and then the scan for
    /// plugins, in the folders `store` adds to the usual ones.
    pub fn start(&mut self, store: Box<dyn SettingsStore>, recovery_base: Option<&Path>) {
        self.start_session(store, recovery_base);
        let extra = settings::load_plugin_folders(self.settings.as_ref());
        self.start_plugin_scan(extra);
    }

    /// Opens unsaved work `index` in place of the current project. It stays
    /// on offer if that fails, to try again, unless another Kadence has
    /// taken it meanwhile.
    pub fn recover_offered(&mut self, index: usize) -> Result<(), Message> {
        let Some(candidate) = self.recovery.get(index).cloned() else {
            return Ok(());
        };
        let result = match &candidate.bundle {
            Some(root) => self.recover(root),
            None => self.recover_untitled(&candidate),
        };
        self.settle_offer(&candidate, result)
    }

    /// Deletes unsaved work `index`. It stays on offer if that fails, unless
    /// another Kadence has recovered it since it was offered here: then it
    /// is that one's to keep.
    pub fn discard_offered(&mut self, index: usize) -> Result<(), Message> {
        let Some(candidate) = self.recovery.get(index).cloned() else {
            return Ok(());
        };
        let result = match candidate.in_use() {
            Some(dir) => Err(Message::AlreadyOpen(dir)),
            None => candidate.discard().map_err(|e| {
                Message::File(
                    Context::Recover,
                    FormatError::Io {
                        path: candidate.autosave.clone(),
                        source: e,
                    },
                )
            }),
        };
        self.settle_offer(&candidate, result)
    }

    /// Takes `candidate` off the offer once it is dealt with: recovered or
    /// discarded here, open in another Kadence, or gone since (another
    /// Kadence recovered it and saved or dropped it).
    fn settle_offer(
        &mut self,
        candidate: &Candidate,
        result: Result<(), Message>,
    ) -> Result<(), Message> {
        if matches!(result, Ok(()) | Err(Message::AlreadyOpen(_))) || candidate.is_gone() {
            self.recovery.retain(|c| c != candidate);
            self.touch();
        }
        result
    }

    /// At a clean exit, after the user saved or chose to discard: drop the
    /// autosave so the next start doesn't offer it, and the scratch folder.
    pub fn shutdown(&mut self) {
        self.shut_down = true;
        self.keep_note_views();
        self.discard_autosave();
        self.bundle_lock = None;
        if let Some(s) = self.scratch.take() {
            s.remove();
        }
    }

    /// Deletes the open document's autosave: the user chose to drop its
    /// unsaved changes, or it has none.
    fn discard_autosave(&mut self) {
        match self.doc.bundle() {
            Some(b) if self.doc.is_modified() => {
                let _ = b.discard_autosave();
            }
            // Back at the saved state, by undo: the timer may not have come
            // round to removing the autosave of the edits taken back, which
            // would be offered as unsaved work.
            Some(_) => {
                let _ = self.doc.autosave();
            }
            None => {
                if let Some(s) = &self.scratch {
                    let _ = s.discard();
                }
            }
        }
        self.scratch_saved = None;
    }

    /// The folder a project with no bundle lives in until it is saved: the
    /// scratch folder, which holds its autosave and the audio recorded into
    /// it.
    fn unsaved_root(&self) -> &Path {
        self.scratch
            .as_ref()
            .map_or(self.unsaved_fallback.dir(), Scratch::dir)
    }

    /// The folder the project's relative audio paths are inside: its
    /// bundle, or for a project that was never saved the folder it lives in
    /// until then.
    pub fn media_root(&self) -> PathBuf {
        self.bundle_root()
            .unwrap_or_else(|| self.unsaved_root().to_path_buf())
    }

    /// Whether `file` is in the folder of a project that was never saved,
    /// this Kadence's or another's: it is gone once that project is saved
    /// or dropped, so nothing that is to last may name it there.
    pub(crate) fn is_unsaved_audio(&self, file: &Path) -> bool {
        // By the folder's real place too: links on the way to it (a home
        // folder kept elsewhere) are resolved in a path that was.
        let base = self.scratch_base.as_deref();
        let real = base.and_then(|base| base.canonicalize().ok());
        recovery::in_unsaved_folder(base, file)
            || recovery::in_unsaved_folder(real.as_deref(), file)
    }

    /// Deletes the audio recorded into a project that had no bundle, once
    /// it is saved (the bundle has it) or dropped. A clipboard that still
    /// names a file of it pastes nothing from then on.
    fn remove_unsaved_audio(&mut self) {
        let audio = recovery::audio_dir(self.unsaved_root());
        self.clipboard_loses(&audio);
        let _ = std::fs::remove_dir_all(audio);
    }

    /// Puts the open bundle first in the recent list.
    fn remember(&mut self) {
        if let Some(root) = self.bundle_root() {
            self.recent = settings::add_recent(self.settings.as_mut(), &root);
        }
    }

    pub fn forget_recent(&mut self, bundle: &Path) {
        self.recent = settings::remove_recent(self.settings.as_mut(), bundle);
        self.touch();
    }

    /// Locks the open bundle, letting go of the one before.
    fn relock(&mut self) {
        let root = self.bundle_root().map(|r| canonical(&r));
        if self.bundle_lock.as_ref().map(|l| l.dir()) == root.as_deref() {
            return;
        }
        self.bundle_lock = None;
        self.bundle_lock = root.and_then(|r| DirLock::try_lock(&r).ok().flatten());
    }

    /// The bundle at `path` (its folder or project file), if another Kadence
    /// has it open.
    fn open_elsewhere(&self, path: &Path) -> Option<PathBuf> {
        let root = daw_model::Bundle::open(path).ok()?.root().to_path_buf();
        let ours = self
            .bundle_lock
            .as_ref()
            .is_some_and(|l| l.dir() == canonical(&root));
        (!ours && recovery::is_locked(&root)).then_some(root)
    }

    /// One beat of the UI clock, about 30 times a second: runs the engine,
    /// the touch-write takes and the plugin scan, sends the session an
    /// update a full queue of the session refused, picks up drawn peaks, routes
    /// live MIDI, follows the playhead, polls a take and autosaves. The
    /// front end refreshes what it shows afterwards.
    pub fn tick(&mut self) {
        self.tick_engine();
        self.tick_mixer();
        self.tick_plugins();
        // An update a full queue (a note player's, a singing device's)
        // refused; the queue has drained.
        if self
            .engine
            .session()
            .is_some_and(|session| session.wants_sync())
        {
            self.resync();
        }
        if self.arrange.peaks.poll() {
            self.touch();
        }
        // Live MIDI goes where recording would, while nothing is armed.
        let focus = crate::recording::input_focus(self);
        if let Some(session) = self.engine.session_mut() {
            session.set_input_focus(focus);
        }
        if self.engine.is_playing() && self.general.follow_playhead {
            let at = self.playhead();
            if self.follow_in_views(at) {
                self.touch();
            }
        }
        if self.is_recording() {
            self.poll_recording();
            if !self.is_recording() {
                self.sync();
                self.touch();
            }
        }
        self.autosave();
    }

    /// Records the touch-write takes in progress at the playhead, and
    /// ends them when playback stops. Called with [`tick_engine`](Self::tick_engine).
    pub fn tick_mixer(&mut self) {
        if !self.mixer.recording() {
            return;
        }
        self.mixer.write_lanes.clone_from(&self.lanes.write);
        let r = self.mixer.tick(&mut self.doc, self.engine.session_mut());
        self.sync();
        if let Err(e) = r {
            self.report(e);
        }
    }

    /// Runs the plugins' main-thread work and frees what the audio thread
    /// is done with. Called on the UI clock's beat, about 30 times a
    /// second.
    pub fn tick_engine(&mut self) {
        let Some(session) = self.engine.session_mut() else {
            return;
        };
        let report = session.tick();
        if report.plugins_loaded {
            // Their parameters are known now, for the lanes and the device
            // panel to list, and the plugin no longer shows as loading.
            self.refresh_lane_params();
            self.arrange.relayout(self.doc.project());
            self.touch();
        }
        // A plugin that says its state changed may hold other values.
        if !report.state_changed.is_empty() {
            self.plugin_values_moved();
        }
        self.record_plugin_changes(report.state_changed);
        // A device's heading shows a crash, a plugin back from a reload,
        // and (told by a warning) one that does not run in real time.
        if report.plugin_status_changed || !report.warnings.is_empty() {
            self.touch();
        }
        // One that is back holds what it was loaded with.
        if report.plugin_status_changed {
            self.plugin_values_moved();
        }
        self.reread_plugin_values();
        if let Some(w) = report.warnings.into_iter().next() {
            self.report(Message::Warning(w));
        }
        if let Some(e) = report.error {
            // Retried on later ticks; shown once.
            let fields = Message::Playback(e).fields();
            if self.status.as_ref() != Some(&fields) {
                self.status = Some(fields);
                self.touch();
            }
        }
    }

    /// [`start_plugin_scan`](Self::start_plugin_scan) with the extra
    /// folders saved in `store`.
    pub fn start_plugin_scan_saved(&mut self, store: &dyn SettingsStore) {
        self.start_plugin_scan(settings::load_plugin_folders(store));
    }

    /// Starts looking for the installed plugins, in the formats' folders
    /// and the user's `extra` ones, unless that has started before. The app
    /// calls this as it starts: until the scan ends, plugin devices wait
    /// bypassed and a project that uses plugins is not exported. Not part of
    /// [`start_session`](Self::start_session), so tests scan no plugins
    /// unless they mean to.
    pub fn start_plugin_scan(&mut self, extra: Vec<PathBuf>) {
        if self.plugins.has_scanned() || self.plugins.is_scanning() {
            return;
        }
        self.plugins.set_extra_folders(extra);
        self.plugins.scan(false);
    }

    /// Whether any device in the project is a plugin.
    pub(crate) fn uses_plugins(&self) -> bool {
        self.plugin_devices().next().is_some()
    }

    /// Picks up a finished plugin scan and tells the session's loader what
    /// it found, so devices whose plugin was waited for load now. Returns
    /// true when the catalog changed.
    pub fn tick_plugins(&mut self) -> bool {
        if !self.plugins.poll() {
            return false;
        }
        let list = self.plugins.list_revision();
        if self.known_plugins == Some(list) || !self.plugins.has_scanned() {
            return true;
        }
        self.known_plugins = Some(list);
        crate::instrument::set_plugin_effects(self.plugins.plugins());
        // Which plugins are instruments may have changed with the list, and
        // with it which group a plugin's rows are in.
        self.lanes.params.changed();
        self.instruments.clear_plugins();
        for choice in crate::instrument::plugin_choices(self.plugins.plugins()) {
            self.instruments.push(choice);
        }
        if let Some(session) = self.engine.session_mut() {
            session.set_known_plugins(self.plugins.plugins());
            // Plugins that did not load are tried again; those still missing
            // say so again.
            if self
                .status
                .as_ref()
                .is_some_and(|f| f.reason == crate::message::Reason::PluginMissing)
            {
                self.status = None;
            }
        }
        self.resync();
        true
    }

    /// Stores each plugin's current state in the document, so saving keeps
    /// it. Not an undo step: the plugin changed, not the project, so undo
    /// must not throw a plugin's own changes away.
    pub fn store_plugin_states(&mut self) {
        // Reported changes become undo steps; only the rest is stored quietly.
        self.flush_plugin_changes();
        let Some(session) = self.engine.session_mut() else {
            return;
        };
        let states = session.plugin_states();
        let mut stored = false;
        for s in states {
            match s.state {
                // The device was synced moments ago; if it is gone anyway, there is nothing
                // to keep its state for.
                Ok(state) => stored |= self.doc.store_plugin_state(s.device, Some(state)).is_ok(),
                Err(detail) => {
                    let device = self.device_name(s.device);
                    self.report(Message::Warning(
                        daw_session::Warning::PluginStateNotSaved { device, detail },
                    ));
                }
            }
        }
        if stored {
            self.sync();
        }
    }

    /// Forces a full resync, after the engine was restarted.
    pub fn resync(&mut self) {
        self.synced = None;
        self.sync();
    }

    /// Shows `message` in the status line.
    pub fn report(&mut self, message: Message) {
        self.status = Some(message.fields());
        self.touch();
    }

    /// Something visible changed.
    pub fn touch(&mut self) {
        self.view_revision += 1;
    }

    /// Runs `f`, an edit the user made outside the timeline, and marks the
    /// views stale.
    pub fn edit(&mut self, f: impl FnOnce(&mut Self)) {
        // A button may still be held on the timeline.
        self.end_drag();
        // A change made in a plugin's editor comes before this edit.
        self.flush_plugin_changes();
        f(self);
        self.sync();
        self.touch();
    }

    pub fn bundle_root(&self) -> Option<PathBuf> {
        self.doc.bundle().map(|b| b.root().to_path_buf())
    }

    pub fn playhead(&self) -> TickTime {
        self.engine.session().map_or(TickTime(0), |s| s.playhead())
    }

    pub fn loop_range(&self) -> Option<(TickTime, TickTime)> {
        self.engine.session().and_then(|s| s.loop_range())
    }

    pub fn sample_rate(&self) -> f64 {
        self.engine.session().map_or(48_000.0, |s| s.sample_rate())
    }

    /// Ends the drags in progress in the arrange view and the piano roll
    /// before an edit from elsewhere (undo, a menu), so a drag doesn't merge
    /// with it or touch what it removed.
    pub fn end_drag(&mut self) {
        self.arrange.end_drag(&mut self.doc);
        self.piano.end_drag(&mut self.doc);
    }

    /// Calls `f` with a view (whichever `V` is: the arrange view or the
    /// piano roll), the document, and what the views need to know about
    /// playback and the open bundle.
    pub fn with_view<V: View, R>(&mut self, f: impl FnOnce(&mut V, &mut Document, &Env) -> R) -> R {
        let root = self.media_root();
        let session = self.engine.session();
        let env = Env {
            tempo: session.map_or(&self.fallback_tempo, |s| s.tempo()),
            sample_rate: session.map_or(48_000.0, |s| s.sample_rate()),
            root: Some(&root),
            playhead: session.map_or(TickTime(0), |s| s.playhead()),
            loop_range: session.and_then(|s| s.loop_range()),
        };
        let view = V::of(&mut self.arrange, &mut self.piano);
        f(view, &mut self.doc, &env)
    }

    /// Brings the piano roll in line with the document and the selected
    /// track (see [`PianoRoll::sync`]). Call before reading what it shows.
    pub fn sync_piano(&mut self) {
        let selected = self.arrange.selected_track;
        self.piano.sync(self.doc.project(), selected);
    }

    /// Brings the note editor up to date before it is shown or painted,
    /// once its size is set. In this order: it follows the project and
    /// the selected track ([`sync_piano`](Self::sync_piano)), then fits
    /// notes that were opened before it had a size (to the instruments
    /// that show after the sync), and only then
    /// [shares its place](Self::share_position) in the song with the
    /// arrangement, which so comes along to where the fit put it.
    pub fn prepare_notes_view(&mut self) {
        self.sync_piano();
        self.piano.fit_if_pending(self.doc.project());
        self.share_position();
    }

    /// Keeps the arrange view and the piano roll at the same place in the
    /// song: whichever of them moved since the last call takes the other
    /// along, so that both have the same song position at their left edge.
    /// Each keeps its own zoom. Call before drawing either.
    pub fn share_position(&mut self) {
        let moved = |now: f64, seen: f64| (now - seen).abs() > 1e-6;
        let (arrange, piano) = Self::left_edges_of(&self.arrange.view, &self.piano.view);
        if moved(arrange, self.left_edges.0) {
            self.piano.view.scroll_x = arrange * self.piano.view.px_per_tick();
        } else if moved(piano, self.left_edges.1) {
            self.arrange.view.scroll_x = piano * self.arrange.view.px_per_tick();
        }
        self.left_edges = Self::left_edges_of(&self.arrange.view, &self.piano.view);
    }

    /// The song positions, in ticks, at the left edges of the two views.
    fn left_edges_of(arrange: &TimelineView, piano: &TimelineView) -> (f64, f64) {
        let left = |view: &TimelineView| view.scroll_x / view.px_per_tick();
        (left(arrange), left(piano))
    }

    /// Keeps the playhead, at `at`, in the arrange view and in the piano
    /// roll, while playing and when a key moved it. Each turns its own
    /// pages: they differ in width and zoom, so one view's page is not the
    /// other's. Neither moves while the pointer is held down in one of
    /// them. Returns whether a view moved.
    pub(crate) fn follow_in_views(&mut self, at: TickTime) -> bool {
        if self.arrange.dragging() || self.piano.dragging() {
            return false;
        }
        // What the user scrolled since the last frame is shared first; a
        // turned page is not, or the views would turn each other's.
        self.share_position();
        let (arrange, piano) = (self.arrange.follow(at), self.piano.follow(at));
        self.left_edges = Self::left_edges_of(&self.arrange.view, &self.piano.view);
        arrange || piano
    }

    /// Puts the arrange view and the piano roll at the start of the song.
    pub(crate) fn scroll_views_to_start(&mut self) {
        self.arrange.view.scroll_x = 0.0;
        self.piano.view.scroll_x = 0.0;
        self.left_edges = Self::left_edges_of(&self.arrange.view, &self.piano.view);
    }

    /// Plays the note the piano roll is auditioning, if any, through the
    /// instrument that owns it (its MIDI player, so the track's instrument and
    /// effects), ending the one played before. Call after piano roll input.
    pub fn sync_audition(&mut self) {
        let project = self.doc.project();
        let want = self
            .piano
            .audition()
            .filter(|_| self.general.preview_notes)
            .and_then(|a| Some((self.piano.audition_track(project)?, a)));
        if want == self.auditioning {
            return;
        }
        let Some(session) = self.engine.session_mut() else {
            self.auditioning = None;
            return;
        };
        if let Some((track, _)) = self.auditioning
            && want.is_none_or(|(t, _)| t != track)
            && let Some(player) = session.midi_player(track)
        {
            player.preview(None);
        }
        if let Some((track, note)) = want
            && let Some(player) = session.midi_player(track)
        {
            player.preview(Some(note));
        }
        self.auditioning = want;
    }

    /// Applies what an arrange view gesture asked for.
    pub fn apply(&mut self, out: daw_arrange::Outcome) {
        if let Some((track, at)) = out.open_notes {
            // The roll follows the selected track, so select it too.
            self.arrange.selected_track = Some(track);
            self.piano.open(self.doc.project(), track, at);
        }
        if let Some(t) = out.locate {
            self.locate(t);
        }
        if let Some(range) = out.set_loop
            && let Some(s) = self.engine.session_mut()
        {
            let _ = s.set_loop(range);
        }
        if let Some(e) = out.error {
            self.report(Message::Edit(e));
        }
        if out.document {
            self.sync();
        }
        if out.view || out.locate.is_some() || out.set_loop.is_some() {
            self.touch();
        }
    }

    // -----------------------------------------------------------------------
    // Files

    pub fn new_document(&mut self) {
        self.replace_document(Document::new(Project::default()));
    }

    /// Opens a bundle. Fails with [`FormatError::AutosavePending`] when it
    /// holds unsaved changes from an earlier session: ask, then call
    /// [`AppState::recover`] or [`AppState::open_discarding_autosave`].
    pub fn open(&mut self, path: &Path) -> Result<(), Message> {
        self.open_with(path, true, |p| Document::open(p))
    }

    pub fn open_discarding_autosave(&mut self, path: &Path) -> Result<(), Message> {
        self.open_with(path, true, |p| Document::open_discarding_autosave(p))
    }

    /// Opens a bundle from its autosave.
    pub fn recover(&mut self, path: &Path) -> Result<(), Message> {
        self.open_with(path, false, |p| Document::recover(p))
    }

    /// Opens a bundle with `open`. With `reopen_drops_changes`, reopening
    /// the open project first drops its autosave: the user chose to discard
    /// its changes, so they are not unsaved work to offer back.
    fn open_with(
        &mut self,
        path: &Path,
        reopen_drops_changes: bool,
        open: fn(&Path) -> Result<Document, FormatError>,
    ) -> Result<(), Message> {
        if let Some(root) = self.open_elsewhere(path) {
            return Err(Message::AlreadyOpen(root));
        }
        let same = daw_model::Bundle::open(path).is_ok_and(|b| {
            self.doc
                .bundle()
                .is_some_and(|o| canonical(o.root()) == canonical(b.root()))
        });
        // Loads the saved version first, so a failed open keeps the autosave.
        let open: fn(&Path) -> Result<Document, FormatError> =
            if same && reopen_drops_changes && self.doc.is_modified() {
                |p: &Path| Document::open_discarding_autosave(p)
            } else {
                open
            };
        let doc = open(path).map_err(|e| Message::File(Context::Open, e))?;
        self.replace_document(doc);
        self.remember();
        Ok(())
    }

    /// Recovers a project that was never saved from the autosave a crashed
    /// Kadence left in its scratch folder, and takes that folder over: the
    /// audio recorded into the project is in there, and the work stays in
    /// one place that goes away when it is saved or discarded.
    pub fn recover_untitled(&mut self, candidate: &Candidate) -> Result<(), Message> {
        let dir = candidate.autosave.parent().unwrap_or(Path::new(""));
        // Before reading: not ours to take while another Kadence holds it,
        // whatever it has done with the autosave since.
        let adopted = match Scratch::adopt(dir) {
            Ok(Some(adopted)) => adopted,
            Ok(None) => return Err(Message::AlreadyOpen(dir.to_path_buf())),
            Err(e) => {
                let failed = FormatError::Io {
                    path: dir.to_path_buf(),
                    source: e,
                };
                return Err(Message::File(Context::Recover, failed));
            }
        };
        let project = daw_model::bundle::read_project(&candidate.autosave)
            .map_err(|e| Message::File(Context::Recover, e))?;
        self.replace_document(Document::recovered(project));
        if let Some(own) = self.scratch.replace(adopted) {
            own.remove();
        }
        self.scratch_saved = None;
        // The project's audio is looked for in the adopted folder now.
        self.resync();
        self.autosave_scratch();
        Ok(())
    }

    /// Saves to the project's bundle, with each plugin's current state. A
    /// take in progress goes on and is an unsaved change once it stops.
    pub fn save(&mut self) -> Result<(), FormatError> {
        self.store_plugin_states();
        self.doc.save()?;
        self.save_note_views();
        Ok(())
    }

    /// Saves into a new bundle at `path`, its directory or the project file
    /// to go in it (see [`Document::save_as`]). A take in progress ends
    /// first and is saved with the rest: its files belong with the project
    /// it was started in. The audio recorded so far comes along, so the
    /// bundle holds what the project plays.
    pub fn save_as(&mut self, path: &Path) -> Result<(), FormatError> {
        self.stop_recording();
        self.store_plugin_states();
        let was_untitled = self.doc.bundle().is_none();
        let old_root = self.media_root();
        // A bundle's audio is copied by the document; an unsaved project's
        // is brought in from the folder it lived in. A project file that is
        // already there is left for the document to refuse.
        let brought = match Bundle::target(path)? {
            Target::New(dir) if was_untitled => {
                // Refuses a folder that already holds a project before
                // anything is put into it.
                Bundle::create(&dir)?;
                Some((recovery::bring_audio(self.unsaved_root(), &dir)?, dir))
            }
            _ => None,
        };
        if let Err(e) = self.doc.save_as_with(path, &BuiltinStateFiles) {
            if let Some((files, dir)) = &brought {
                recovery::take_back_audio(files, dir);
            }
            return Err(e);
        }
        self.relock();
        self.remember();
        self.write_note_views();
        // Relative audio paths are inside the new bundle now.
        self.resync();
        self.rehome_clipboard(&old_root);
        if was_untitled {
            self.remove_unsaved_audio();
            if let Some(s) = &self.scratch {
                let _ = s.discard();
            }
        }
        self.scratch_saved = None;
        Ok(())
    }

    /// Replaces the open document. The old one's unsaved changes are
    /// dropped, with their autosave and any take still being recorded:
    /// callers end the take and ask the user first.
    pub fn replace_document(&mut self, doc: Document) {
        // A take belongs to the document it was recorded for, and so does
        // the audio recorded while it had no bundle.
        self.discard_recording();
        self.discard_autosave();
        self.remove_unsaved_audio();
        self.keep_note_views();
        self.play_from = None;
        if let Some(s) = self.engine.session_mut() {
            let _ = s.stop();
            let _ = s.locate(TickTime(0));
            let _ = s.set_loop(None);
            // The new document's plugins start from its own saved state, even where it
            // has the same devices (reopening a project).
            s.clear_plugins();
            // And its audio files are looked at afresh: one that could not be read last
            // time, or was replaced since, may be there now.
            s.reload_media();
        }
        self.doc = doc;
        self.autosave_failed = None;
        // Changes of the old document's plugins, whose editors closed with them.
        self.plugin_changes.clear();
        self.doc_serial += 1;
        self.opens_as_audio.clear();
        self.arrange.selection.clear();
        self.arrange.clear_time_range();
        self.arrange.hovered = None;
        self.arrange.lanes.clear_selection();
        self.arrange.expanded.clear();
        self.arrange.open.clear();
        self.arrange.relayout(self.doc.project());
        self.arrange.selected_track = None;
        self.scroll_views_to_start();
        self.arrange.scroll_y = 0.0;
        self.scratch_saved = None;
        self.relock();
        self.load_note_views();
        self.resync();
    }

    /// The audio files clips and samplers play that are not on disk.
    pub fn missing_files(&self) -> Vec<daw_model::files::AudioFile> {
        let root = self.media_root();
        let mut files = daw_model::files::audio_files(
            self.doc.project(),
            self.doc.bundle(),
            &BuiltinStateFiles,
        );
        for f in &mut files {
            // Left relative when there is no bundle to resolve it against.
            if f.path.is_relative() {
                f.path = root.join(&f.path);
            }
        }
        files.retain(|f| !f.exists());
        files
    }

    /// How many files clips and samplers play from outside the bundle,
    /// which Collect Files would copy in: those that open as audio. 0
    /// without a bundle.
    pub fn external_file_count(&mut self) -> usize {
        let Some(bundle) = self.doc.bundle() else {
            return 0;
        };
        let seen = &mut self.opens_as_audio;
        daw_model::files::external_audio(self.doc.project(), bundle, &BuiltinStateFiles)
            .into_iter()
            .filter(|f| {
                *seen
                    .entry(f.path.clone())
                    .or_insert_with(|| opens_as_audio(&f.path))
            })
            .count()
    }

    /// Points the clips and samplers playing the missing file `source` at
    /// `file`, and
    /// any other missing file found next to it by name. Returns how many
    /// files were relinked.
    pub fn relink(&mut self, source: &Path, file: &Path) -> Result<usize, Message> {
        use daw_model::files;
        let bundle = self.doc.bundle();
        let missing = self.missing_files();
        let mut changes = vec![(source.to_path_buf(), files::source_for(file, bundle))];
        if let Some(folder) = file.parent() {
            let others: Vec<_> = missing.into_iter().filter(|f| f.source != source).collect();
            changes.extend(
                files::find_in_folder(&others, folder)
                    .into_iter()
                    .map(|(from, to)| (from, files::source_for(&to, bundle))),
            );
        }
        let Some(cmd) = files::relink(
            self.doc.project(),
            &BuiltinStateFiles,
            &changes,
            "Relink Audio",
        ) else {
            return Ok(0);
        };
        self.doc.execute(cmd)?;
        self.doc.seal();
        // The sync reports what is still missing, not what was.
        self.status = None;
        self.sync();
        Ok(changes.len())
    }

    /// Copies every file clips and samplers play from outside the bundle
    /// into it, if it opens as audio. Returns how many files were copied.
    pub fn collect_files(&mut self) -> Result<usize, Message> {
        let bundle = self
            .doc
            .bundle()
            .ok_or(Message::File(Context::Collect, FormatError::NoBundle))?;
        let Some(collected) = daw_model::files::collect_files(
            self.doc.project(),
            bundle,
            &BuiltinStateFiles,
            opens_as_audio,
        )
        .map_err(|e| Message::File(Context::Collect, e))?
        else {
            return Ok(0);
        };
        let n = collected.copies.len();
        if let Err(e) = self.doc.execute(collected.command) {
            daw_model::files::remove_copies(&collected.copies);
            return Err(e.into());
        }
        self.doc.seal();
        self.sync();
        Ok(n)
    }

    /// [`import_audio`](Self::import_audio) for a file the user picked or
    /// dropped: one that cannot be imported says why in the status line.
    /// Returns whether it was imported.
    pub fn import_audio_or_report(
        &mut self,
        file: &Path,
        track: Option<daw_model::TrackId>,
        at: TickTime,
    ) -> bool {
        let imported = self.import_audio(file, track, at);
        imported.map_err(|m| self.report(m)).is_ok()
    }

    /// Adds `file` as a clip, copying it into the project bundle first when
    /// there is one.
    pub fn import_audio(
        &mut self,
        file: &Path,
        track: Option<daw_model::TrackId>,
        at: TickTime,
    ) -> Result<(), Message> {
        let info = probe_audio(file)?;
        let frames = info
            .frames
            .ok_or_else(|| Message::ImportLength(file.to_path_buf()))?;
        let stored = self.store_audio(file)?;
        let r = self.with_view(|a: &mut Arrange, doc, env| {
            a.import_audio(doc, env, &stored.path, frames, info.sample_rate, track, at)
        });
        r.map_err(|e| {
            stored.remove_copy();
            Message::ImportEdit(file.to_path_buf(), e)
        })?;
        self.sync();
        Ok(())
    }

    /// Gives the sampler `device` the audio file `file`, in place of one
    /// of its samples or as another one on its list (`slot`), as one undo
    /// step. The file is brought into the project as
    /// [`import_audio`](Self::import_audio) brings in a clip's file.
    /// Nothing happens when nothing takes the file (see
    /// [`sampler::takes`](crate::sampler::takes)).
    pub fn load_sample(
        &mut self,
        device: DeviceId,
        file: &Path,
        slot: crate::sampler::Slot,
    ) -> Result<(), Message> {
        // Before the file is decoded and copied in.
        if !crate::sampler::takes(self.doc.project(), device, slot, file)? {
            return Ok(());
        }
        // Decoded whole, as the sampler holds it: a header that opens says
        // nothing true of the rest of the file, nor of how long it is.
        let decoded = SampleBuffer::load(file)
            .map(Arc::new)
            .map_err(|e| Message::ImportDecode(file.to_path_buf(), e))?;
        let stored = self.store_audio(file)?;
        let r = match stored.source.to_str() {
            Some(_) => crate::sampler::load(&mut self.doc, device, &stored.source, slot),
            // Saved state names the file as text.
            None => Err(Message::ImportName(file.to_path_buf())),
        };
        if r.is_err() {
            stored.remove_copy();
        } else if let Some(session) = self.engine.session_mut() {
            // The sampler's node takes this buffer instead of decoding
            // the file a second time.
            session.hold_sample(stored.path, &decoded);
        }
        self.sync();
        r
    }

    /// Takes the sample at place `at` off the list of the sampler
    /// `device` (see [`sampler::remove`](crate::sampler::remove)).
    pub fn remove_sample(&mut self, device: DeviceId, at: usize) {
        if let Err(e) = crate::sampler::remove(&mut self.doc, device, at) {
            self.report(e);
        }
        self.sync();
    }

    /// Brings an audio file the user picked into the project: a copy in the
    /// bundle's audio folder when there is a bundle, else the file where it
    /// is. Check it with [`probe_audio`] first, so a file that can't be
    /// played isn't copied.
    pub fn store_audio(&self, file: &Path) -> Result<StoredAudio, Message> {
        match self.doc.bundle() {
            Some(_) => self
                .copy_audio_in(file)
                .map_err(|e| Message::ImportCopy(file.to_path_buf(), e)),
            None => Ok(StoredAudio {
                path: file.to_path_buf(),
                source: file.to_path_buf(),
            }),
        }
    }

    /// Copies the audio file `file` into the project's own audio folder:
    /// its bundle's, or the one in the folder it lives in until it is
    /// saved, which the first save brings along.
    pub(crate) fn copy_audio_in(&self, file: &Path) -> Result<StoredAudio, FormatError> {
        let dir = match self.doc.bundle() {
            Some(b) => b.audio_dir_for_writing()?,
            None => {
                let dir = recovery::audio_dir(self.unsaved_root());
                std::fs::create_dir_all(&dir).map_err(FormatError::io(&dir))?;
                dir
            }
        };
        let source = daw_model::bundle::copy_audio_into(&dir, file)?;
        Ok(StoredAudio {
            path: self.media_root().join(&source),
            source,
        })
    }
}

/// An audio file the project holds, from [`AppState::store_audio`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredAudio {
    /// Where it is on disk.
    pub path: PathBuf,
    /// As the model stores it: relative to the bundle root for a copy in
    /// the bundle, else the same as `path`.
    pub source: PathBuf,
}

impl StoredAudio {
    /// Takes the copy made in the bundle away again, when the edit it was
    /// made for did not happen. A file left where it is stays.
    pub fn remove_copy(&self) {
        if self.path != self.source {
            daw_model::files::remove_copies(std::slice::from_ref(&self.path));
        }
    }
}

/// Opens `file` as audio, so a file that can't be played is refused before
/// it is added, and returns what the file says about itself.
pub fn probe_audio(file: &Path) -> Result<AudioFileInfo, Message> {
    open_as_audio(file).map_err(|e| Message::ImportDecode(file.to_path_buf(), e))
}

/// What `file` says about itself when opened as audio.
pub(crate) fn open_as_audio(file: &Path) -> Result<AudioFileInfo, daw_media::MediaError> {
    Decoder::open(file).map(|d| d.info().clone())
}

#[cfg(test)]
pub(crate) mod tests;
#[cfg(test)]
mod view_tests;
