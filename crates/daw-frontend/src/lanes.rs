//! Automation lanes as the track headers show them, without Qt.
//!
//! The arrange view (`daw_arrange`) draws and edits the lanes' points; this
//! names lanes and their targets for the headers, adds and removes lanes and
//! keeps each lane's mode: off (the control keeps its own value), read (the
//! lane plays) or write (it plays, and moving its control during playback
//! records over it, as with the mixer's Write Automation switch). The
//! control is the same wherever it is moved: on the Mix page, in the device
//! panel or in the lane's header, which goes through the same mixer. A
//! control is addressed by its target, so it works with or without a lane.
//!
//! [`LaneParams`] is what the lanes know about device parameters (their
//! names, ranges and tapers), for built-in devices and loaded plugins
//! alike, so a lane's row and its header control move along one scale.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, PoisonError, RwLock};
use std::time::Instant;

use daw_arrange::automation::{lane_scale, static_value};
use daw_arrange::rows::{Group, LaneRow};
use daw_arrange::{LaneScale, ParamCatalog};
use daw_core::event::ParamId;
use daw_model::{
    AutomationTarget, Device, DeviceId, DeviceSource, LaneId, Project, Track, TrackId, TrackKind,
};

use crate::device_params::{BuiltinParams, MAX_PLUGIN_READS, PLUGIN_REREAD, ParamDesc};
use crate::message::Message;
use crate::mixer::{Control, StripId};
use crate::session_mixer::{CONTROL_DEFAULT, ParamStart, strip_id};
use crate::state::AppState;

/// What a row under a track is, as its header words it: a control (which
/// is also what a lane automates) or the heading of a group of them.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum LaneKind {
    Volume,
    Pan,
    Send,
    DeviceParam,
    Instrument,
    Effects,
    Sends,
    Device,
    More,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum LaneMode {
    Off,
    Read,
    Write,
}

/// A row's or target's name in parts: the kind, the send's target track
/// or the device, and the parameter.
#[derive(Clone, Debug, PartialEq)]
pub struct TargetName {
    pub kind: LaneKind,
    /// The bus a send goes to, or the device's name.
    pub detail: String,
    /// The parameter's name (device parameters only).
    pub param: String,
}

/// The device parameters the automation lanes know: every built-in
/// device's, and each loaded plugin's as it described them when it loaded
/// ([`LaneParams::set_plugins`]). The timeline and the piano roll ask it
/// for a lane's scale ([`ParamCatalog`]), and the headers for its name and
/// unit.
///
/// A plugin that is not loaded (missing, or no audio engine) is unknown
/// here, and so is a parameter whose range a lane can't be drawn along
/// (not finite, or empty). Their lanes show the parameter's number on a
/// plain 0 to 1 scale, read-only on the timeline
/// ([`LaneFrame::editable`](daw_arrange::LaneFrame::editable)), and their
/// header control is locked ([`LaneControl::editable`]): a value set along
/// a guessed scale would be wrong once the plugin is back.
#[derive(Debug, Default)]
pub struct LaneParams {
    builtin: BuiltinParams,
    /// Behind a lock only because the views hold the catalog as a shared
    /// `Send + Sync` object; it is written on the thread that reads it.
    plugins: RwLock<HashMap<DeviceId, PluginLanes>>,
    /// Counts the changes to `plugins` (see [`ParamCatalog::revision`]).
    revision: AtomicU64,
}

/// One loaded plugin, as the lanes know it.
#[derive(Debug, Default)]
struct PluginLanes {
    /// How many parameters the plugin described, and those among them a
    /// lane can show.
    described: usize,
    params: HashMap<ParamId, ParamDesc>,
    /// Those the plugin lets a host automate, in its own order.
    automatable: Vec<ParamId>,
    /// All it described that a lane can show, in its own order: the
    /// rows list these, and only the automatable ones take a lane.
    listed: Vec<ParamId>,
    /// The plugin's own values for parameters the document doesn't store,
    /// where they were read ([`LaneParams::set_value`]).
    values: HashMap<ParamId, f64>,
}

impl PluginLanes {
    fn new(infos: &[daw_core::plugin::ParamInfo]) -> Self {
        let params: HashMap<ParamId, ParamDesc> = infos
            .iter()
            .map(ParamDesc::from_info)
            .filter(ParamDesc::has_range)
            .map(|p| (p.id, p))
            .collect();
        let automatable = Self::shown_of(infos, &params, true);
        let listed = Self::shown_of(infos, &params, false);
        Self {
            described: infos.len(),
            params,
            automatable,
            listed,
            values: HashMap::new(),
        }
    }

    /// The parameters of `infos` a lane can show (those in `params`), in
    /// the plugin's order, each once: all of them, or only those a host
    /// may automate.
    fn shown_of(
        infos: &[daw_core::plugin::ParamInfo],
        params: &HashMap<ParamId, ParamDesc>,
        only_automatable: bool,
    ) -> Vec<ParamId> {
        let mut seen = HashSet::new();
        infos
            .iter()
            .filter(|i| i.automatable || !only_automatable)
            .filter(|i| params.contains_key(&i.id) && seen.insert(i.id))
            .map(|i| i.id)
            .collect()
    }

    /// Whether this is still what `infos` describes. A plugin's parameters
    /// stay as they are while it is loaded (and there may be thousands), so
    /// they are described again only when they differ.
    fn describes(&self, infos: &[daw_core::plugin::ParamInfo]) -> bool {
        self.described == infos.len()
            && infos.iter().all(|i| match self.params.get(&i.id) {
                Some(p) => p.describes(i),
                // Left out for its range: still left out?
                None => !(i.min.is_finite() && i.max.is_finite() && i.min != i.max),
            })
            // In the same order: the rows list them so.
            && self.automatable == Self::shown_of(infos, &self.params, true)
            && self.listed == Self::shown_of(infos, &self.params, false)
    }
}

impl LaneParams {
    /// Runs `f` on one parameter of a loaded plugin.
    fn with_plugin<R>(
        &self,
        device: &Device,
        param: ParamId,
        f: impl FnOnce(&ParamDesc, Option<f64>) -> R,
    ) -> Option<R> {
        if matches!(device.source, DeviceSource::Builtin { .. }) {
            return None;
        }
        let plugins = self.plugins.read().unwrap_or_else(PoisonError::into_inner);
        let plugin = plugins.get(&device.id)?;
        Some(f(
            plugin.params.get(&param)?,
            plugin.values.get(&param).copied(),
        ))
    }

    /// One parameter of `device`, if it is known.
    pub fn param(&self, device: &Device, param: ParamId) -> Option<ParamDesc> {
        self.builtin
            .param(device, param)
            .or_else(|| self.with_plugin(device, param, |p, _| p.clone()))
    }

    /// The name of a parameter, for headers.
    pub fn name(&self, device: &Device, param: ParamId) -> Option<String> {
        match self.builtin.name(device, param) {
            Some(name) => Some(name.to_owned()),
            None => self.with_plugin(device, param, |p, _| p.name.clone()),
        }
    }

    /// Takes the parameters of the loaded plugins among `devices`:
    /// `describe` gives a loaded plugin's, as the session does. Plugins no
    /// longer among them are forgotten, with their values.
    pub fn set_plugins<'a>(
        &self,
        devices: impl Iterator<Item = &'a Device>,
        describe: impl Fn(DeviceId) -> Option<&'a [daw_core::plugin::ParamInfo]>,
    ) {
        let mut plugins = self.plugins.write().unwrap_or_else(PoisonError::into_inner);
        let mut known = std::mem::take(&mut *plugins);
        let mut changed = false;
        for device in devices {
            let Some(infos) = describe(device.id) else {
                continue;
            };
            let plugin = match known.remove(&device.id).filter(|p| p.describes(infos)) {
                Some(p) => p,
                None => {
                    changed = true;
                    PluginLanes::new(infos)
                }
            };
            plugins.insert(device.id, plugin);
        }
        if changed || !known.is_empty() {
            self.changed();
        }
    }

    /// Says that what `automatable` answers may have changed for some
    /// device, so rows made from it are made again.
    pub fn changed(&self) {
        self.revision.fetch_add(1, Ordering::Relaxed);
    }

    /// Notes the value a loaded plugin itself holds for a parameter the
    /// document doesn't store: what its lane rests at.
    pub fn set_value(&self, device: DeviceId, param: ParamId, value: f64) {
        let mut plugins = self.plugins.write().unwrap_or_else(PoisonError::into_inner);
        if let Some(p) = plugins.get_mut(&device)
            && value.is_finite()
        {
            p.values.insert(param, value);
        }
    }
}

impl ParamCatalog for LaneParams {
    /// A built-in device's, or those a loaded plugin lets a host automate
    /// (and that have a range), in the plugin's order. An unloaded
    /// plugin's are unknown: none.
    fn automatable(&self, device: &Device) -> Vec<ParamId> {
        if matches!(device.source, DeviceSource::Builtin { .. }) {
            return self.builtin.automatable(device);
        }
        let plugins = self.plugins.read().unwrap_or_else(PoisonError::into_inner);
        plugins
            .get(&device.id)
            .map_or_else(Vec::new, |p| p.automatable.clone())
    }

    fn listed(&self, device: &Device) -> Vec<ParamId> {
        if matches!(device.source, DeviceSource::Builtin { .. }) {
            return self.builtin.listed(device);
        }
        let plugins = self.plugins.read().unwrap_or_else(PoisonError::into_inner);
        plugins
            .get(&device.id)
            .map_or_else(Vec::new, |p| p.listed.clone())
    }

    fn can_automate(&self, device: &Device, param: ParamId) -> bool {
        if matches!(device.source, DeviceSource::Builtin { .. }) {
            return self.builtin.can_automate(device, param);
        }
        let plugins = self.plugins.read().unwrap_or_else(PoisonError::into_inner);
        // Unknown ones keep a lane they have: there is no telling yet.
        plugins
            .get(&device.id)
            .is_none_or(|p| p.automatable.contains(&param))
    }

    fn revision(&self) -> u64 {
        self.revision.load(Ordering::Relaxed)
    }

    fn is_instrument(&self, device: &Device) -> bool {
        self.builtin.is_instrument(device)
    }

    fn scale(&self, device: &Device, param: ParamId) -> Option<LaneScale> {
        self.builtin
            .scale(device, param)
            .or_else(|| self.with_plugin(device, param, |p, _| p.scale()))
    }

    /// A plugin's own value where it was read, else the default.
    fn default_value(&self, device: &Device, param: ParamId) -> Option<f64> {
        self.builtin
            .default_value(device, param)
            .or_else(|| self.with_plugin(device, param, |p, value| value.unwrap_or(p.default)))
    }
}

/// Names `target` on `track`.
pub fn target_name(
    project: &Project,
    params: &LaneParams,
    track: &Track,
    target: AutomationTarget,
) -> TargetName {
    let (kind, detail, param) = match target {
        AutomationTarget::Volume => (LaneKind::Volume, String::new(), String::new()),
        AutomationTarget::Pan => (LaneKind::Pan, String::new(), String::new()),
        AutomationTarget::SendLevel { send } => {
            let to = track
                .sends
                .iter()
                .find(|s| s.id == send)
                .and_then(|s| project.track(s.target))
                .map(|t| t.name.clone())
                .unwrap_or_default();
            (LaneKind::Send, to, String::new())
        }
        AutomationTarget::DeviceParam { device, param } => {
            let d = track.devices.iter().find(|d| d.id == device);
            let name = d.map(|d| d.name.clone()).unwrap_or_default();
            let p = d
                .and_then(|d| params.name(d, param))
                .unwrap_or_else(|| param.to_string());
            (LaneKind::DeviceParam, name, p)
        }
    };
    TargetName {
        kind,
        detail,
        param,
    }
}

/// Names the group `group` of `track`.
pub fn group_name(track: &Track, group: Group) -> TargetName {
    let (kind, detail) = match group {
        Group::Instrument => (LaneKind::Instrument, String::new()),
        Group::Effects => (LaneKind::Effects, String::new()),
        Group::Sends => (LaneKind::Sends, String::new()),
        Group::More(_) => (LaneKind::More, String::new()),
        Group::Device(id) => {
            let name = track.devices.iter().find(|d| d.id == id);
            (
                LaneKind::Device,
                name.map(|d| d.name.clone()).unwrap_or_default(),
            )
        }
    };
    TargetName {
        kind,
        detail,
        param: String::new(),
    }
}

/// A lane's control as its header shows it: what the target is set to,
/// or what the lane plays at the playhead.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct LaneControl {
    /// Along the lane's scale, 0 (bottom) to 1 (top), as the timeline
    /// draws it.
    pub norm: f64,
    /// In the target's own unit: dB, pan position or plain value.
    pub value: f64,
    /// The lane is on and has points, so it sets the value as it plays and
    /// the control follows it.
    pub following: bool,
    /// Moving the control during playback records over the lane (it is in
    /// write mode, or the mixer writes automation), as the mixer's
    /// controls do.
    pub writes: bool,
    /// The control can be moved from the header: not a parameter nothing
    /// describes (see [`LaneParams`]).
    pub editable: bool,
    /// Which of its choices an option parameter is at, counted from 0;
    /// `None` for every other control.
    pub choice: Option<usize>,
    /// The header may move it now: it is `editable`, and no lane that
    /// plays decides it (unless moving it writes over that lane).
    pub movable: bool,
    /// What the control is set to when nothing set it, in the unit of
    /// `value`: 0 dB, pan centre or a parameter's own default. `None` for
    /// a parameter nothing describes.
    pub default: Option<f64>,
    /// The header offers to put it back to `default`: it has no lane (a
    /// lane's row offers to remove the lane there), it can be moved, and
    /// it is not at its default already.
    pub resets: bool,
}

/// The lane modes and parameter names the app keeps beside the document.
#[derive(Default)]
pub struct Lanes {
    /// Lanes in write mode. Not saved with the project: writing is armed
    /// for this session only, like a record button.
    pub write: HashSet<LaneId>,
    pub params: Arc<LaneParams>,
    /// When the plugins' own values were last read, all that were asked
    /// for, and which those were at the latest read.
    values_read: Option<Instant>,
    values_asked: HashSet<(DeviceId, ParamId)>,
    /// The plugins may hold other values than those read: a read of them
    /// all is due.
    values_stale: bool,
    /// `AppState::plugin_values_epoch` when it was last looked at.
    values_epoch: u64,
}

impl Lanes {
    /// The plugins' own values were read less than `PLUGIN_REREAD` ago.
    fn read_lately(&self) -> bool {
        self.values_read
            .is_some_and(|at| at.elapsed() < PLUGIN_REREAD)
    }
}

/// Whether `t` has the control `target` to show and move. The master has
/// no pan, though the model lets a lane name any track's.
fn has_control(t: &Track, target: AutomationTarget) -> bool {
    t.has_target(target) && !(t.kind == TrackKind::Master && target == AutomationTarget::Pan)
}

impl AppState {
    /// Brings what the lanes know of plugin parameters up to date with the
    /// session: which plugins are loaded, and the values they hold
    /// ([`Self::read_plugin_values`]). After the document changed or a
    /// plugin loaded.
    pub(crate) fn refresh_lane_params(&mut self) {
        let session = self.engine.session();
        let project = self.doc.project();
        self.lanes.params.set_plugins(
            project.all_tracks().flat_map(|t| t.devices.iter()),
            |device| session?.plugin_params(device),
        );
        self.lanes.values_stale = true;
        self.read_plugin_values();
    }

    /// Says that the plugins may hold other values than those last read:
    /// one came back from a crash or a reload.
    pub(crate) fn plugin_values_moved(&mut self) {
        self.lanes.values_stale = true;
    }

    /// Reads again what [`read_plugin_values`](Self::read_plugin_values)
    /// left for later, once it is due: on the engine's tick. Also when a
    /// plugin's window was closed or a plugin is being reloaded
    /// (`plugin_values_epoch`), which no change to the document tells.
    pub(crate) fn reread_plugin_values(&mut self) {
        let epoch = self.plugin_values_epoch;
        if std::mem::replace(&mut self.lanes.values_epoch, epoch) != epoch {
            self.lanes.values_stale = true;
        }
        if self.lanes.values_stale && !self.lanes.read_lately() {
            self.read_plugin_values();
            self.touch();
        }
    }

    /// Reads the values the plugins themselves hold (from a saved state, a
    /// preset, a knob in their own window) for the parameters that show
    /// one and that the document stores no value for
    /// ([`Self::asked_params`]): a control shows such a value, and a lane
    /// rests at it.
    ///
    /// Each value is a round trip to the plugin's sandbox that this
    /// thread waits for. So values that were read before are read again
    /// only when they may have moved (the document changed, a plugin
    /// loaded or came back, a plugin's window closed) and at most every
    /// `PLUGIN_REREAD`: a read that comes too soon is left to
    /// [`reread_plugin_values`](Self::reread_plugin_values). A parameter
    /// asked for the first time (its rows just came into sight) is read
    /// at once, alone.
    pub(crate) fn read_plugin_values(&mut self) {
        let asked = self.asked_params();
        let all = self.lanes.values_stale && !self.lanes.read_lately();
        for (device, params) in &asked {
            let known = &self.lanes.values_asked;
            let new = |p: &&ParamId| all || !known.contains(&(*device, **p));
            let params: Vec<ParamId> = params.iter().filter(new).copied().collect();
            if !params.is_empty() {
                self.read_values_of(*device, &params);
            }
        }
        if all {
            self.lanes.values_read = Some(Instant::now());
            self.lanes.values_stale = false;
        }
        self.lanes.values_asked = asked
            .into_iter()
            .flat_map(|(device, params)| params.into_iter().map(move |p| (device, p)))
            .collect();
    }

    /// The plugin parameters that show a value and that the document
    /// stores none for, by device: those with a lane, all of them, then
    /// those with a row under their track while the track shows its rows,
    /// in the rows' order and at most [`MAX_PLUGIN_READS`] of a device (a
    /// plugin may list thousands under its More heading).
    fn asked_params(&self) -> Vec<(DeviceId, Vec<ParamId>)> {
        let mut out = Vec::new();
        for t in self.doc.project().all_tracks() {
            let rows = match self.arrange.expanded.contains(&t.id) {
                true => self.arrange.rows_of(t),
                false => Vec::new(),
            };
            let of = |target: AutomationTarget, device: &Device| match target {
                AutomationTarget::DeviceParam { device: d, param }
                    if d == device.id && !device.params.contains_key(&param) =>
                {
                    Some(param)
                }
                _ => None,
            };
            let plugins = t.devices.iter();
            for device in plugins.filter(|d| matches!(d.source, DeviceSource::Plugin { .. })) {
                let lanes = t.automation.iter().filter_map(|l| of(l.target, device));
                let mut params: Vec<ParamId> = lanes.collect();
                let rows = rows.iter().filter_map(|r| of(r.target()?, device));
                for param in rows.take(MAX_PLUGIN_READS) {
                    if !params.contains(&param) {
                        params.push(param);
                    }
                }
                if !params.is_empty() {
                    out.push((device.id, params));
                }
            }
        }
        out
    }

    /// Notes the values a loaded plugin holds for `params` now, in one
    /// visit to the plugin.
    fn read_values_of(&self, device: DeviceId, params: &[ParamId]) {
        let values = self.engine.session().and_then(|s| {
            s.with_plugin(device, |p| {
                let read = params.iter().map(|&id| (id, p.param_value(id)));
                read.collect::<Vec<_>>()
            })
        });
        for (param, value) in values.unwrap_or_default() {
            self.lanes.params.set_value(device, param, value);
        }
    }

    /// The track `id`, the master included.
    fn track(&self, id: TrackId) -> Option<&Arc<Track>> {
        self.doc.project().track(id)
    }

    fn lane_id(&self, track: TrackId, lane: i32) -> Option<LaneId> {
        let t = self.track(track)?;
        Some(t.automation.get(usize::try_from(lane).ok()?)?.id)
    }

    // -----------------------------------------------------------------------
    // Rows under a track (see `daw_arrange::rows`). The track is named by
    // its ID, so the master has them too, and a row's place by number.

    /// The rows track `track` shows under it when expanded, as the
    /// timeline lays them out.
    pub fn rows_under(&self, track: TrackId) -> Vec<LaneRow> {
        self.track(track)
            .map_or_else(Vec::new, |t| self.arrange.rows_of(t))
    }

    fn row_at(&self, track: TrackId, row: i32) -> Option<LaneRow> {
        let row = usize::try_from(row).ok()?;
        self.rows_under(track).get(row).copied()
    }

    /// The control row `row` of the track is for; `None` for a group.
    pub fn row_target(&self, track: TrackId, row: i32) -> Option<AutomationTarget> {
        self.row_at(track, row)?.target()
    }

    /// The index among the track's lanes of the lane in row `row`.
    pub fn row_lane(&self, track: TrackId, row: i32) -> Option<usize> {
        let t = self.track(track)?;
        let id = self.row_at(track, row)?.lane?;
        t.automation.iter().position(|l| l.id == id)
    }

    /// Opens or closes the group that row `row` of the track is the
    /// heading of.
    pub fn set_row_open(&mut self, track: TrackId, row: i32, on: bool) {
        let Some(id) = self.track(track).map(|t| t.id) else {
            return;
        };
        let Some(group) = self.row_at(track, row).and_then(|r| r.group()) else {
            return;
        };
        self.set_group_open(id, group, on);
    }

    /// Opens or closes the group `group` of the rows of track `track`.
    pub(crate) fn set_group_open(&mut self, track: TrackId, group: Group, on: bool) {
        let project = self.doc.project().clone();
        let out = self.arrange.set_group_open(&project, track, group, on);
        self.apply(out);
        // A plugin's parameters that came into sight show what it holds.
        self.read_plugin_values();
    }

    /// Gives the lane of row `row` a row under the notes of the note
    /// editor, or keeps it out; it plays either way. Kept with the
    /// project's view settings, so it is no undo step and no unsaved
    /// change. A lane that an edit removes and Undo brings back is kept
    /// out as it was. Nothing for a row without a lane, or of a track
    /// that holds no notes: its lanes are never under any.
    pub fn set_row_shown(&mut self, track: TrackId, row: i32, shown: bool) {
        let holds_notes = self.track(track).is_some_and(|t| t.kind.takes_notes());
        let lane = self.row_at(track, row).and_then(|r| r.lane);
        let Some(lane) = lane.filter(|_| holds_notes) else {
            return;
        };
        self.piano.set_lane_shown(self.doc.project(), lane, shown);
        self.touch();
    }

    /// Sets the mode of row `row`'s lane. Arming a control that has no
    /// lane for writing gives it one, to record into.
    pub fn set_row_mode(&mut self, track: TrackId, row: i32, mode: LaneMode) {
        let Some(target) = self.row_target(track, row) else {
            return;
        };
        let Some(t) = self.track(track).map(|t| t.id) else {
            return;
        };
        if self.row_lane(track, row).is_none() && mode == LaneMode::Write {
            let out = self.arrange.add_lane(&mut self.doc, t, target);
            self.apply(out);
        }
        // By target: the row stays where it is, but its lane is new.
        let lane = self
            .track(track)
            .and_then(|t| t.automation.iter().position(|l| l.target == target));
        if let Some(l) = lane {
            self.set_lane_mode(track, l as i32, mode);
        }
    }

    /// Sets the control in row `row` back to its default, as one undo
    /// step, heard and written into automation as a move of the control
    /// is. Nothing for a row that does not offer it
    /// ([`LaneControl::resets`]).
    pub fn reset_row(&mut self, track: TrackId, row: i32) {
        if let Some(target) = self.row_target(track, row) {
            self.reset_control(track, target);
        }
    }

    /// Sets the control behind `target` back to its default (see
    /// [`reset_row`](Self::reset_row)).
    pub fn reset_control(&mut self, track: TrackId, target: AutomationTarget) {
        if !self.target_control(track, target).is_some_and(|c| c.resets) {
            return;
        }
        match target {
            // The mixer's own reset, which also takes back the edits of a
            // double-click's clicks.
            AutomationTarget::Volume
            | AutomationTarget::Pan
            | AutomationTarget::SendLevel { .. } => {
                self.run_control(track, target, |s, id, control, _| {
                    let session = s.engine.session_mut();
                    s.mixer.reset(&mut s.doc, session, id, control)
                });
            }
            AutomationTarget::DeviceParam { .. } => {
                if let Some(default) = self.target_default(track, target) {
                    self.set_control_value(track, target, default);
                }
            }
        }
    }

    /// Sets the control in row `row` to `value`, in its own unit, as one
    /// undo step (see `set_control_value`).
    pub fn set_row_value(&mut self, track: TrackId, row: i32, value: f64) {
        if let Some(target) = self.row_target(track, row) {
            self.set_control_value(track, target, value);
        }
    }

    // -----------------------------------------------------------------------
    // Controls by target. A control is there whether or not a lane
    // automates it, so these take the target and look for its lane.

    /// `target` on track `track` as it is now: what it is set to, or what
    /// its lane plays at the playhead. `None` if the track has no such
    /// control.
    pub fn target_control(&self, track: TrackId, target: AutomationTarget) -> Option<LaneControl> {
        let t = self.track(track)?.as_ref();
        if !has_control(t, target) {
            return None;
        }
        let lane = t.lane_for(target);
        let scale = lane_scale(self.arrange.params.as_ref(), t, target);
        let following = lane.is_some_and(|l| l.enabled && !l.points.is_empty());
        let value = lane
            .filter(|_| following)
            .and_then(|l| scale.lane_value(l, self.playhead()))
            .unwrap_or_else(|| static_value(self.arrange.params.as_ref(), t, target));
        let writes = self.mixer.write()
            || lane.is_some_and(|l| l.enabled && self.lanes.write.contains(&l.id));
        let editable = self.mixer_control(track, target).is_some();
        let movable = editable && (!following || writes);
        let default = self.target_default(track, target);
        Some(LaneControl {
            norm: scale.to_norm(value),
            value,
            following,
            writes,
            editable,
            choice: self
                .target_param(track, target)
                .and_then(|p| p.choice_at(value)),
            movable,
            default,
            resets: lane.is_none() && movable && default.is_some_and(|d| d != value),
        })
    }

    /// What the control behind `target` is set to when nothing set it (see
    /// [`LaneControl::default`]).
    fn target_default(&self, track: TrackId, target: AutomationTarget) -> Option<f64> {
        match target {
            AutomationTarget::Volume
            | AutomationTarget::Pan
            | AutomationTarget::SendLevel { .. } => Some(CONTROL_DEFAULT),
            AutomationTarget::DeviceParam { .. } => self.target_param(track, target)?.reset_value(),
        }
    }

    /// Sets the option parameter behind `target` to its choice `choice`,
    /// counted from 0, as one undo step. Nothing happens for another kind
    /// of control or a choice it does not have.
    pub fn choose_option(&mut self, track: TrackId, target: AutomationTarget, choice: usize) {
        let Some(norm) = self
            .target_param(track, target)
            .and_then(|p| p.choice_position(choice))
        else {
            return;
        };
        self.begin_control(track, target);
        self.set_control(track, target, norm);
        self.end_control(track, target);
    }

    /// The mixer control behind `target`: its strip and control, and for a
    /// device parameter, its description. `None` for a parameter nothing
    /// describes: there is no scale to move it along.
    fn mixer_control(
        &self,
        track: TrackId,
        target: AutomationTarget,
    ) -> Option<(StripId, Control, Option<ParamDesc>)> {
        let t = self.track(track)?;
        if !has_control(t, target) {
            return None;
        }
        let control = match target {
            AutomationTarget::Volume => Control::Volume,
            AutomationTarget::Pan => Control::Pan,
            AutomationTarget::SendLevel { send } => {
                if t.sends.iter().all(|s| s.id != send) {
                    return None;
                }
                Control::Send(send)
            }
            AutomationTarget::DeviceParam { device, param } => Control::Param { device, param },
        };
        let param = self.target_param(track, target);
        if matches!(control, Control::Param { .. }) && param.is_none() {
            return None;
        }
        Some((strip_id(t.id), control, param))
    }

    /// Runs a change to a control as the mixer runs its own: after pending
    /// edits elsewhere, with the lanes' write modes, then plays it.
    fn run_control(
        &mut self,
        track: TrackId,
        target: AutomationTarget,
        f: impl FnOnce(&mut Self, StripId, Control, Option<ParamDesc>) -> Result<(), Message>,
    ) {
        let Some((id, control, param)) = self.mixer_control(track, target) else {
            return;
        };
        self.end_drag();
        self.flush_plugin_changes();
        self.mixer.write_lanes.clone_from(&self.lanes.write);
        let r = f(self, id, control, param);
        self.sync();
        if let Err(e) = r {
            self.report(e);
        }
    }

    /// The user grabbed a control: a new undo step, and during playback
    /// with writing armed, a take, as grabbing the same control on the Mix
    /// page would start.
    pub fn begin_control(&mut self, track: TrackId, target: AutomationTarget) {
        // A take starts from what the plugin holds now.
        if let AutomationTarget::DeviceParam { device, param } = target {
            self.read_values_of(device, &[param]);
        }
        let static_value = self
            .track(track)
            .map(|t| static_value(self.arrange.params.as_ref(), t, target));
        self.run_control(track, target, |s, id, control, param| {
            s.doc.seal();
            let session = s.engine.session_mut();
            match param {
                None => s.mixer.touch(&mut s.doc, session, id, control, true),
                Some(p) if p.records() => {
                    let start = ParamStart {
                        value: static_value.unwrap_or(p.default),
                        tolerance: p.tolerance(),
                    };
                    s.mixer.touch_param(&mut s.doc, session, id, control, start)
                }
                Some(_) => Ok(()),
            }
        });
    }

    /// Moves a control to height `norm` on its scale (the one its lane is
    /// drawn on). Like the mixer's controls, it records while a take runs and otherwise sets
    /// the static value; a control whose lane plays its points ignores it
    /// unless the lane writes. Moves until
    /// [`end_control`](Self::end_control) are one undo step.
    pub fn set_control(&mut self, track: TrackId, target: AutomationTarget, norm: f64) {
        if !norm.is_finite() {
            return;
        }
        let Some(c) = self.target_control(track, target) else {
            return;
        };
        if c.following && !c.writes {
            return;
        }
        let Some(scale) = self
            .track(track)
            .map(|t| lane_scale(self.arrange.params.as_ref(), t, target))
        else {
            return;
        };
        self.run_control(track, target, |s, id, control, param| {
            let value = param.map_or_else(|| scale.from_norm(norm), |p| p.from_normalized(norm));
            let session = s.engine.session_mut();
            s.mixer.set(&mut s.doc, session, id, control, value)
        });
    }

    /// Sets the control behind `target` to `value`, in its own unit, as
    /// one undo step: what a switch, a spin box or a reset does, where a
    /// slider's drag is a step from press to release. The value is set as
    /// given, not through the control's position (a logarithmic scale
    /// would miss it by a rounding error); one off the scale goes to its
    /// nearest end. Nothing happens, and no undo step is made, when the
    /// header may not move the control or it is at `value` already.
    pub fn set_control_value(&mut self, track: TrackId, target: AutomationTarget, value: f64) {
        let Some(c) = self.target_control(track, target) else {
            return;
        };
        if !value.is_finite() || !c.movable {
            return;
        }
        let Some(scale) = self
            .track(track)
            .map(|t| lane_scale(self.arrange.params.as_ref(), t, target))
        else {
            return;
        };
        let value = self
            .target_param(track, target)
            .map_or_else(|| scale.clamp(value), |p| p.sanitize(value));
        if value == c.value {
            return;
        }
        self.begin_control(track, target);
        self.run_control(track, target, |s, id, control, _| {
            let session = s.engine.session_mut();
            s.mixer.set(&mut s.doc, session, id, control, value)
        });
        self.end_control(track, target);
    }

    /// The user let go of a control: ends its take and the undo step.
    pub fn end_control(&mut self, track: TrackId, target: AutomationTarget) {
        self.run_control(track, target, |s, id, control, _| {
            let session = s.engine.session_mut();
            s.mixer.touch(&mut s.doc, session, id, control, false)
        });
    }

    /// How a device parameter is described (its unit, control and
    /// choices); `None` for other targets and unknown devices.
    pub fn target_param(&self, track: TrackId, target: AutomationTarget) -> Option<ParamDesc> {
        let AutomationTarget::DeviceParam { device, param } = target else {
            return None;
        };
        let t = self.track(track)?;
        let d = t.devices.iter().find(|d| d.id == device)?;
        self.lanes.params.param(d, param)
    }

    // -----------------------------------------------------------------------
    // Lanes

    /// The mode of the track's lane at place `lane` among its lanes; Read
    /// for no such lane.
    pub fn lane_mode(&self, track: TrackId, lane: i32) -> LaneMode {
        let Some(t) = self.track(track) else {
            return LaneMode::Read;
        };
        let Some(l) = usize::try_from(lane).ok().and_then(|i| t.automation.get(i)) else {
            return LaneMode::Read;
        };
        if !l.enabled {
            LaneMode::Off
        } else if self.lanes.write.contains(&l.id) {
            LaneMode::Write
        } else {
            LaneMode::Read
        }
    }

    /// Sets a lane's mode. Off and on are an undoable edit; write is not
    /// part of the document.
    pub fn set_lane_mode(&mut self, track: TrackId, lane: i32, mode: LaneMode) {
        let Some(id) = self.lane_id(track, lane) else {
            return;
        };
        if mode == LaneMode::Write {
            self.lanes.write.insert(id);
        } else {
            self.lanes.write.remove(&id);
        }
        let out = self
            .arrange
            .set_lane_enabled(&mut self.doc, id, mode != LaneMode::Off);
        self.apply(out);
        self.touch();
    }

    /// Removes the track's lane at place `lane` among its lanes, points
    /// and all, as one undo step.
    pub fn remove_lane(&mut self, track: TrackId, lane: i32) {
        let Some(id) = self.lane_id(track, lane) else {
            return;
        };
        self.lanes.write.remove(&id);
        let out = self.arrange.remove_lane(&mut self.doc, id);
        self.apply(out);
    }

    /// Shows or hides the rows under the track: in the timeline for a
    /// track of the list, and for the master, which has no row there,
    /// where a view lists it ([`master_row`](Self::master_row)).
    pub fn set_lanes_expanded(&mut self, track: TrackId, on: bool) {
        let Some(id) = self.track(track).map(|t| t.id) else {
            return;
        };
        let project = self.doc.project().clone();
        let out = self.arrange.set_expanded(&project, id, on);
        self.apply(out);
        self.read_plugin_values();
    }

    /// Forgets write mode for lanes that are gone.
    pub(crate) fn prune_lane_modes(&mut self) {
        let p = self.doc.project();
        self.lanes.write.retain(|&l| p.lane_location(l).is_some());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use daw_model::commands::AddDevice;
    use daw_model::{Document, TrackKind};

    fn eq_device() -> Device {
        Device::new(
            "EQ",
            DeviceSource::Builtin {
                kind: "daw.eq".into(),
            },
        )
    }

    #[test]
    fn builtin_params_have_ranges_and_names() {
        let p = BuiltinParams;
        let d = eq_device();
        let ids = p.automatable(&d);
        assert!(!ids.is_empty());
        for id in ids {
            let s = p.scale(&d, id).expect("range");
            match s {
                LaneScale::Range { min, max, .. } => assert!(max > min),
                LaneScale::Db { .. } => panic!("device params are plain"),
            }
            assert!(p.name(&d, id).is_some());
            assert!(p.default_value(&d, id).is_some());
        }
        let unknown = Device::new(
            "?",
            DeviceSource::Builtin {
                kind: "nope".into(),
            },
        );
        assert!(p.automatable(&unknown).is_empty());
    }

    /// Every built-in parameter's slider and lane run along its taper:
    /// halfway is the geometric mean on a log taper, the midpoint
    /// otherwise, and discrete parameters land on whole numbers.
    #[test]
    fn every_builtin_param_maps_along_its_taper() {
        use daw_devices::{ParamKind, Taper};
        let p = BuiltinParams;
        for entry in daw_devices::devices() {
            let d = Device::new(
                entry.info.name,
                DeviceSource::Builtin {
                    kind: entry.info.id.into(),
                },
            );
            for spec in entry.params {
                // Its range is the sampler's list of samples, not the spec's.
                if daw_session::is_sampler(&d) && spec.id == daw_devices::devices::sampler::SAMPLE {
                    continue;
                }
                let desc = p.param(&d, spec.id).expect("described");
                let half = desc.from_normalized(0.5);
                let expected =
                    if spec.taper == Taper::Log && matches!(spec.kind, ParamKind::Continuous) {
                        (spec.min * spec.max).sqrt()
                    } else if matches!(spec.kind, ParamKind::Continuous) {
                        (spec.min + spec.max) / 2.0
                    } else {
                        ((spec.min + spec.max) / 2.0).round()
                    };
                assert!(
                    (half - expected).abs() < 1e-9 * expected.abs().max(1.0),
                    "{} {}",
                    entry.info.id,
                    spec.name
                );
                assert!((desc.from_normalized(0.0) - spec.min).abs() < 1e-9);
                assert!(
                    (desc.from_normalized(1.0) - spec.max).abs() < 1e-9 * spec.max.abs().max(1.0)
                );
                assert!(
                    (desc.to_normalized(half) - 0.5).abs() < 1e-9
                        || !matches!(spec.kind, ParamKind::Continuous)
                );
                // The lanes' catalog uses the same scale.
                assert_eq!(p.scale(&d, spec.id), Some(desc.scale()));
            }
        }
    }

    /// A plugin of some parameters that holds values of its own for them,
    /// as one does after loading its saved state, and counts the values
    /// read from it.
    struct Holding {
        descriptor: daw_core::plugin::PluginDescriptor,
        shared: Arc<Held>,
    }

    /// What a [`Holding`] plugin holds, shared with its test.
    #[derive(Default)]
    struct Held {
        /// How many parameters it has, numbered from 0.
        count: u32,
        /// The values that are not [`HELD`].
        moved: std::sync::Mutex<HashMap<u32, f64>>,
        reads: std::sync::atomic::AtomicUsize,
    }

    /// What a [`Holding`] plugin holds for a parameter nothing moved; its
    /// parameters' default is 1.
    const HELD: f64 = 0.25;

    impl Held {
        fn of(count: u32) -> Arc<Self> {
            Arc::new(Self {
                count,
                ..Default::default()
            })
        }

        fn reads(&self) -> usize {
            self.reads.load(Ordering::Relaxed)
        }

        fn hold(&self, param: u32, value: f64) {
            self.moved.lock().unwrap().insert(param, value);
        }
    }

    impl daw_core::node::Node for Holding {
        fn ports(&self) -> daw_core::node::PortLayout {
            daw_core::node::PortLayout {
                audio_in: 2,
                audio_out: 2,
                ..Default::default()
            }
        }
        fn prepare(&mut self, _sample_rate: f64, _max_frames: u32) {}
        fn process(&mut self, _ctx: &mut daw_core::node::ProcessContext) {}
    }

    impl daw_core::plugin::PluginInstance for Holding {
        fn descriptor(&self) -> &daw_core::plugin::PluginDescriptor {
            &self.descriptor
        }
        fn params(&self) -> Vec<daw_core::plugin::ParamInfo> {
            let param = |id: u32| daw_core::plugin::ParamInfo {
                id,
                name: format!("P{id}"),
                min: 0.0,
                max: 1.0,
                default: 1.0,
                automatable: true,
                steps: None,
            };
            (0..self.shared.count).map(param).collect()
        }
        fn param_value(&self, id: u32) -> f64 {
            self.shared.reads.fetch_add(1, Ordering::Relaxed);
            let moved = self.shared.moved.lock().unwrap();
            moved.get(&id).copied().unwrap_or(HELD)
        }
        fn save_state(&mut self) -> Result<Vec<u8>, daw_core::plugin::PluginError> {
            Ok(Vec::new())
        }
        fn load_state(&mut self, _data: &[u8]) -> Result<(), daw_core::plugin::PluginError> {
            Ok(())
        }
        fn has_editor(&self) -> bool {
            false
        }
        fn open_editor(&mut self) -> Result<(), daw_core::plugin::PluginError> {
            Err(daw_core::plugin::PluginError::Editor("none".into()))
        }
        fn close_editor(&mut self) {}
    }

    struct HoldingLoader(Arc<Held>);

    impl daw_session::PluginLoader for HoldingLoader {
        fn load(
            &mut self,
            format: &daw_core::plugin::PluginFormatKind,
            id: &str,
            _sample_rate: f64,
            _max_frames: u32,
        ) -> Result<daw_session::LoadedPlugin, daw_session::LoadError> {
            let descriptor = daw_core::plugin::PluginDescriptor {
                format: format.clone(),
                id: id.into(),
                name: id.into(),
                vendor: String::new(),
                path: Default::default(),
                is_instrument: false,
                ports: (2, 2),
            };
            Ok(daw_session::LoadedPlugin {
                instance: Box::new(Holding {
                    descriptor,
                    shared: self.0.clone(),
                }),
                monitor: None,
            })
        }
    }

    /// An audio track with a [`Holding`] plugin of `count` parameters as
    /// its one effect, loaded: the state, the track, the plugin and what
    /// it holds.
    fn state_with_plugin(count: u32) -> (AppState, TrackId, DeviceId, Arc<Held>) {
        let held = Held::of(count);
        let mut s = AppState::with_engine(Box::new(crate::engine::StubEngine::default()));
        let session = s.engine.session_mut().expect("the stub has a session");
        session.set_plugin_loader(Some(Box::new(HoldingLoader(held.clone()))));
        s.add_track(crate::tracks::TrackKind::Audio, "Voice".into());
        let track = s.listed(0);
        assert!(s.mixer.add_plugin_insert(
            &mut s.doc,
            track.0.as_u128(),
            daw_core::plugin::PluginFormatKind::Clap,
            "com.example.holding",
            "Holding",
        ));
        s.doc.seal();
        s.sync();
        let plugin = s.doc.project().tracks[0].devices[0].id;
        let status = s.engine.session().and_then(|e| e.plugin_status(plugin));
        assert_eq!(status, Some(daw_session::PluginStatus::Running));
        // The read that adding it left for later: of nothing, so far.
        tick_after_read(&mut s, false);
        (s, track, plugin, held)
    }

    /// Opens the rows of `track` down to those under the first heading
    /// of each of `headings`, outermost first.
    fn open_rows(s: &mut AppState, track: TrackId, headings: &[LaneKind]) {
        s.set_lanes_expanded(track, true);
        for heading in headings {
            let rows = s.header_rows(track);
            let at = rows.iter().position(|r| r.name.kind == *heading).unwrap();
            s.set_row_open(track, at as i32, true);
        }
    }

    /// Lets the engine tick as if the last read of all the plugins'
    /// values were long ago, or `soon` after it.
    fn tick_after_read(s: &mut AppState, soon: bool) {
        let now = Instant::now();
        s.lanes.values_read = match soon {
            // Never long enough ago, however slow the test runs.
            true => Some(now + PLUGIN_REREAD),
            false => now.checked_sub(PLUGIN_REREAD),
        };
        s.tick_engine();
    }

    #[test]
    fn a_plugins_rows_show_the_values_the_plugin_holds() {
        let (mut s, track, plugin, held) = state_with_plugin(2);
        let target = |param| AutomationTarget::DeviceParam {
            device: plugin,
            param,
        };
        let shown = |s: &AppState, param| s.target_control(track, target(param)).unwrap().value;
        assert_eq!(shown(&s, 0), 1.0, "the default while nothing shows it");
        assert_eq!(held.reads(), 0, "and the plugin is left alone");

        // Open the track's rows down to the plugin's parameters: they
        // are read at once, however lately the others were.
        s.lanes.values_read = Some(Instant::now() + PLUGIN_REREAD);
        open_rows(&mut s, track, &[LaneKind::Effects, LaneKind::Device]);
        assert_eq!((shown(&s, 0), shown(&s, 1)), (HELD, HELD));
        assert_eq!(held.reads(), 2);
        let control = s.target_control(track, target(0)).unwrap();
        assert_eq!(
            control.default,
            Some(1.0),
            "Reset still goes to the default"
        );
        assert!(control.resets);
        let stored = |s: &AppState| s.doc.project().tracks[0].devices[0].params.len();
        assert_eq!(stored(&s), 0, "showing a value stores nothing");

        // Nothing says the plugin moved: it is not asked again.
        held.hold(1, 0.75);
        s.read_plugin_values();
        tick_after_read(&mut s, false);
        assert_eq!((held.reads(), shown(&s, 1)), (2, HELD));
        // Its window was closed, or it is being reloaded.
        let seen = s.view_revision;
        s.plugin_values_epoch += 1;
        tick_after_read(&mut s, true);
        assert_eq!(held.reads(), 2, "too soon after the last read");
        tick_after_read(&mut s, false);
        assert_eq!((held.reads(), shown(&s, 1)), (4, 0.75));
        assert_ne!(s.view_revision, seen, "the rows are drawn again");
        tick_after_read(&mut s, false);
        assert_eq!(held.reads(), 4, "once");
        // It came back from a crash.
        held.hold(1, 0.5);
        s.plugin_values_moved();
        tick_after_read(&mut s, false);
        assert_eq!((held.reads(), shown(&s, 1)), (6, 0.5));

        // A value set from its row is the project's from then on, and is
        // not asked of the plugin again. The edit may have moved the
        // others (so may an undo, or a state the plugin's window stored).
        s.lanes.values_read = Some(Instant::now() + PLUGIN_REREAD);
        s.set_control_value(track, target(0), 0.6);
        assert_eq!((shown(&s, 0), stored(&s)), (0.6, 1));
        assert_eq!(s.asked_params(), [(plugin, vec![1])]);
        // (Grabbing a control reads its own value, for a take to start at.)
        assert_eq!(held.reads(), 7, "the others are left for later");
        tick_after_read(&mut s, false);
        assert_eq!(held.reads(), 8);
        // After Undo the row shows what the plugin holds again.
        held.hold(0, 0.6);
        s.undo();
        s.sync();
        assert_eq!((shown(&s, 0), stored(&s)), (0.6, 0));

        // While the track's rows are put away, its plugin is left alone,
        // whatever changes.
        s.set_lanes_expanded(track, false);
        assert!(s.asked_params().is_empty());
        let reads = held.reads();
        s.add_track(crate::tracks::TrackKind::Audio, "Other".into());
        tick_after_read(&mut s, false);
        assert_eq!(held.reads(), reads);
        // Shown again, they are as they were read, with no new read.
        s.set_lanes_expanded(track, true);
        assert_eq!(s.asked_params(), [(plugin, vec![0, 1])]);
    }

    #[test]
    fn a_lanes_value_is_read_however_many_rows_its_plugin_has() {
        let count = MAX_PLUGIN_READS as u32 + 44;
        let (mut s, track, plugin, held) = state_with_plugin(count);
        let last = AutomationTarget::DeviceParam {
            device: plugin,
            param: count - 1,
        };
        let lane = daw_model::AutomationLane::new(last);
        s.doc
            .execute(daw_model::commands::AddLane { track, lane })
            .unwrap();
        s.doc.seal();
        tick_after_read(&mut s, false);
        s.sync();
        // The lane's parameter is read while the track shows no rows.
        assert_eq!(s.asked_params(), [(plugin, vec![count - 1])]);
        assert_eq!(s.target_control(track, last).unwrap().value, HELD);
        let reads = held.reads();

        // With every row of the plugin open, the lane's comes first and
        // the rows' follow from the top, as many as are read of one
        // plugin.
        let all = [LaneKind::Effects, LaneKind::Device, LaneKind::More];
        open_rows(&mut s, track, &all);
        let asked = s.asked_params();
        let mut expected = vec![count - 1];
        expected.extend(0..MAX_PLUGIN_READS as u32);
        assert_eq!(asked, [(plugin, expected)]);
        assert_eq!(held.reads(), reads + MAX_PLUGIN_READS, "the new ones only");
        // The lane's still follows the plugin.
        held.hold(count - 1, 0.9);
        s.plugin_values_moved();
        tick_after_read(&mut s, false);
        assert_eq!(s.target_control(track, last).unwrap().value, 0.9);
    }

    /// A plugin's parameters have the plugin's own ranges: a lane for one
    /// is drawn and edited along that range, not from 0 to 1.
    #[test]
    fn a_loaded_plugins_params_have_their_own_ranges_and_names() {
        use daw_core::plugin::ParamInfo;
        let plugin = Device::new(
            "Filter",
            DeviceSource::Plugin {
                format: daw_core::plugin::PluginFormatKind::Clap,
                id: "com.example.filter".into(),
            },
        );
        let cutoff = ParamInfo {
            id: 7,
            name: "Cutoff".into(),
            min: 20.0,
            max: 20_000.0,
            default: 1_000.0,
            automatable: true,
            steps: None,
        };
        // One a host may not automate: known, but not listed as a row.
        let meter = ParamInfo {
            id: 8,
            name: "Meter".into(),
            automatable: false,
            ..cutoff.clone()
        };
        let infos = [meter, cutoff];
        let p = LaneParams::default();
        assert_eq!(p.scale(&plugin, 7), None, "unknown until it loads");
        assert!(p.automatable(&plugin).is_empty());

        let devices = [plugin.clone(), eq_device()];
        let loaded = |id| (id == plugin.id).then_some(&infos[..]);
        let before = p.revision();
        p.set_plugins(devices.iter(), loaded);
        assert_ne!(
            p.revision(),
            before,
            "rows made before it loaded are made again"
        );
        assert_eq!(p.automatable(&plugin), [7]);
        // Both get a row, in the plugin's order; only one takes a lane.
        assert_eq!(p.listed(&plugin), [8, 7]);
        assert!(p.can_automate(&plugin, 7));
        assert!(!p.can_automate(&plugin, 8));
        let loaded_at = p.revision();
        let scale = p.scale(&plugin, 7).expect("a range");
        assert_eq!(scale.from_norm(0.0), 20.0);
        assert_eq!(scale.from_norm(1.0), 20_000.0);
        assert_eq!(p.name(&plugin, 7).as_deref(), Some("Cutoff"));
        assert_eq!(p.default_value(&plugin, 7), Some(1_000.0));
        // What the plugin itself holds, once read, is where a lane rests;
        // it survives the next look at the session.
        p.set_value(plugin.id, 7, 5_000.0);
        p.set_value(plugin.id, 7, f64::NAN);
        p.set_plugins(devices.iter(), loaded);
        assert_eq!(p.revision(), loaded_at, "the same plugin, the same rows");
        assert_eq!(p.default_value(&plugin, 7), Some(5_000.0));
        assert_eq!(p.scale(&plugin, 9), None, "not one of its parameters");
        // Built-in devices are known as before.
        assert!(!p.automatable(&devices[1]).is_empty());

        // The lane's scale as the timeline asks for it.
        let mut track = Track::new(TrackKind::Audio, "A");
        track.devices.push(plugin.clone());
        let catalog: Arc<dyn ParamCatalog> = Arc::new(p);
        let target = AutomationTarget::DeviceParam {
            device: plugin.id,
            param: 7,
        };
        assert_eq!(lane_scale(Some(&catalog), &track, target), scale);
        assert_eq!(static_value(Some(&catalog), &track, target), 5_000.0);
    }

    #[test]
    fn an_unloaded_plugin_is_forgotten() {
        use daw_core::plugin::ParamInfo;
        let plugin = Device::new(
            "Filter",
            DeviceSource::Plugin {
                format: daw_core::plugin::PluginFormatKind::Clap,
                id: "com.example.filter".into(),
            },
        );
        let infos = [ParamInfo {
            id: 1,
            name: "Gain".into(),
            min: -24.0,
            max: 24.0,
            default: 0.0,
            automatable: true,
            steps: None,
        }];
        let p = LaneParams::default();
        p.set_plugins(std::iter::once(&plugin), |_| Some(&infos[..]));
        assert!(p.scale(&plugin, 1).is_some());
        assert_eq!(p.automatable(&plugin), [1]);
        let loaded = p.revision();
        // Removed from the project, or its plugin is gone.
        p.set_plugins(std::iter::once(&plugin), |_| None);
        assert_eq!(p.scale(&plugin, 1), None);
        assert!(p.automatable(&plugin).is_empty());
        let forgotten = p.revision();
        assert_ne!(forgotten, loaded, "its rows go");
        // Looking again with it still gone changes nothing.
        p.set_plugins(std::iter::once(&plugin), |_| None);
        assert_eq!(p.revision(), forgotten);
    }

    /// A plugin may describe any range: one given high end first is turned
    /// round, and one no value can be placed along is not known at all.
    #[test]
    fn plugin_ranges_are_ordered_and_unusable_ones_left_out() {
        use daw_core::plugin::ParamInfo;
        let plugin = Device::new(
            "Odd",
            DeviceSource::Plugin {
                format: daw_core::plugin::PluginFormatKind::Clap,
                id: "com.example.odd".into(),
            },
        );
        let info = |id, min, max| ParamInfo {
            id,
            name: format!("P{id}"),
            min,
            max,
            default: 0.0,
            automatable: true,
            steps: None,
        };
        let infos = [
            info(1, 1.0, -1.0),
            info(2, 0.5, 0.5),
            info(3, 0.0, f64::INFINITY),
            info(4, f64::NAN, 1.0),
        ];
        let p = LaneParams::default();
        p.set_plugins(std::iter::once(&plugin), |_| Some(&infos[..]));
        let scale = p.scale(&plugin, 1).expect("turned round");
        assert_eq!((scale.from_norm(0.0), scale.from_norm(1.0)), (-1.0, 1.0));
        for id in 2..=4 {
            assert_eq!(p.scale(&plugin, id), None, "{id}");
            assert_eq!(p.param(&plugin, id), None, "{id}");
        }
        // The same description again keeps what is known.
        p.set_value(plugin.id, 1, 0.25);
        p.set_plugins(std::iter::once(&plugin), |_| Some(&infos[..]));
        assert_eq!(p.default_value(&plugin, 1), Some(0.25));
        // A different one (the plugin was swapped or loaded anew) does not.
        let other = [info(1, 0.0, 10.0)];
        p.set_plugins(std::iter::once(&plugin), |_| Some(&other[..]));
        assert_eq!(p.default_value(&plugin, 1), Some(0.0));
        // A parameter named twice is one row; the same ones in another
        // order are listed in that order.
        let twice = [info(5, 0.0, 1.0), info(6, 0.0, 1.0), info(5, 0.0, 1.0)];
        p.set_plugins(std::iter::once(&plugin), |_| Some(&twice[..]));
        assert_eq!(p.automatable(&plugin), [5, 6]);
        let turned = [info(6, 0.0, 1.0), info(5, 0.0, 1.0), info(5, 0.0, 1.0)];
        p.set_plugins(std::iter::once(&plugin), |_| Some(&turned[..]));
        assert_eq!(p.automatable(&plugin), [6, 5]);
    }

    #[test]
    fn target_names_name_devices_and_params() {
        let mut doc = Document::new(Project::new("t"));
        let t = Track::new(TrackKind::Audio, "A");
        let id = t.id;
        doc.execute(daw_model::commands::AddTrack::new(0, t))
            .unwrap();
        let d = eq_device();
        doc.execute(AddDevice {
            track: id,
            index: 0,
            device: d,
        })
        .unwrap();
        let p = LaneParams::default();
        let track = doc.project().track(id).unwrap().clone();
        let last = AutomationTarget::DeviceParam {
            device: track.devices[0].id,
            param: *p.automatable(&track.devices[0]).last().unwrap(),
        };
        let n = target_name(doc.project(), &p, &track, last);
        assert_eq!(n.kind, LaneKind::DeviceParam);
        assert_eq!(n.detail, "EQ");
        assert!(!n.param.is_empty());
        let v = target_name(doc.project(), &p, &track, AutomationTarget::Volume);
        assert_eq!(v.kind, LaneKind::Volume);
    }

    /// A control answers by target whether or not a lane automates it, and
    /// not at all for something the track doesn't have.
    #[test]
    fn controls_work_without_a_lane() {
        use crate::engine::StubEngine;
        let mut s = AppState::with_engine(Box::new(StubEngine::default()));
        let mut t = Track::new(TrackKind::Audio, "A");
        let d = eq_device();
        // A slider's parameter; a switch would round the position.
        let param = BuiltinParams
            .automatable(&d)
            .into_iter()
            .find(|&p| BuiltinParams.param(&d, p).is_some_and(|p| p.records()))
            .unwrap();
        let eq = AutomationTarget::DeviceParam {
            device: d.id,
            param,
        };
        t.devices.push(d);
        s.doc
            .execute(daw_model::commands::AddTrack::new(0, t))
            .unwrap();
        assert!(s.doc.project().tracks[0].automation.is_empty());

        for target in [AutomationTarget::Volume, eq] {
            let before = s.target_control(s.listed(0), target).expect("a control");
            assert!(!before.following && !before.writes);
            let to = if before.norm < 0.5 { 0.75 } else { 0.25 };
            s.begin_control(s.listed(0), target);
            s.set_control(s.listed(0), target, to);
            s.end_control(s.listed(0), target);
            let after = s.target_control(s.listed(0), target).unwrap();
            assert!((after.norm - to).abs() < 1e-6, "{target:?}");
            // Moving a control makes no lane.
            assert!(s.doc.project().tracks[0].automation.is_empty());
        }
        assert_eq!(s.row_lane(s.listed(0), 0), None);

        // Not on the track: no control, and nothing moves.
        let gone = AutomationTarget::DeviceParam {
            device: Device::new(
                "x",
                DeviceSource::Builtin {
                    kind: "daw.eq".into(),
                },
            )
            .id,
            param,
        };
        assert!(s.target_control(s.listed(0), gone).is_none());
        assert!(
            s.target_control(TrackId::new(), AutomationTarget::Volume)
                .is_none()
        );
        let revision = s.doc.revision();
        s.set_control(s.listed(0), gone, 0.5);
        assert_eq!(s.doc.revision(), revision);
    }

    /// A drag of a parameter's control is one undo step, the next drag
    /// another, and what it sets stays inside the parameter's range.
    #[test]
    fn a_drag_of_a_parameter_is_one_undo_step_inside_its_range() {
        use daw_devices::devices::eq;
        let mut s = AppState::with_engine(Box::new(crate::engine::StubEngine::default()));
        let mut t = Track::new(TrackKind::Audio, "A");
        let d = eq_device();
        let on = |param| AutomationTarget::DeviceParam {
            device: d.id,
            param,
        };
        let (output, switch) = (on(eq::OUTPUT), on(eq::HP_ON));
        let desc = BuiltinParams.param(&d, eq::OUTPUT).unwrap();
        t.devices.push(d);
        s.doc
            .execute(daw_model::commands::AddTrack::new(0, t))
            .unwrap();
        s.doc.seal();
        let track = s.listed(0);
        let value = |s: &AppState, target| s.target_control(track, target).unwrap().value;
        let steps = s.doc.history().undo_len();

        s.begin_control(track, output);
        for db in [-1.0, -2.0, -3.0, -4.5] {
            s.set_control(track, output, desc.to_normalized(db));
        }
        s.end_control(track, output);
        assert!((value(&s, output) + 4.5).abs() < 1e-9);
        assert_eq!(s.doc.history().undo_len(), steps + 1);
        assert_eq!(
            s.doc.history().undo_label().as_deref(),
            Some("Change Parameter")
        );
        // A second drag of the same control is a step of its own, and
        // stops at the top of the range.
        s.begin_control(track, output);
        s.set_control(track, output, 0.5);
        s.set_control(track, output, 7.0);
        s.end_control(track, output);
        assert_eq!(value(&s, output), desc.max);
        s.undo();
        assert!((value(&s, output) + 4.5).abs() < 1e-9);
        s.undo();
        assert_eq!(value(&s, output), 0.0);
        assert_eq!(s.doc.history().undo_len(), steps);

        // A value typed in is a step by itself, and inside the range
        // too. A switch is on or off; no number is no change.
        s.set_control_value(track, output, 1e9);
        assert_eq!(value(&s, output), desc.max);
        assert_eq!(s.doc.history().undo_len(), steps + 1);
        s.set_control_value(track, switch, 0.7);
        assert_eq!(value(&s, switch), 1.0);
        let revision = s.doc.revision();
        s.set_control_value(track, output, f64::NAN);
        assert_eq!(s.doc.revision(), revision);
    }

    /// An option parameter is set by choice, in one undo step, and says
    /// which choice it is at.
    #[test]
    fn an_option_parameter_is_set_by_its_choice() {
        use crate::engine::StubEngine;
        let mut s = AppState::with_engine(Box::new(StubEngine::default()));
        let mut t = Track::new(TrackKind::Audio, "A");
        let d = Device::new(
            "Delay",
            DeviceSource::Builtin {
                kind: "daw.delay".into(),
            },
        );
        let (param, choices) = BuiltinParams
            .automatable(&d)
            .into_iter()
            .find_map(|p| {
                let n = BuiltinParams.param(&d, p)?.choices().len();
                (n > 2).then_some((p, n))
            })
            .expect("the delay's division");
        let division = AutomationTarget::DeviceParam {
            device: d.id,
            param,
        };
        t.devices.push(d);
        s.doc
            .execute(daw_model::commands::AddTrack::new(0, t))
            .unwrap();
        let chosen = |s: &AppState| s.target_control(s.listed(0), division).unwrap().choice;
        let first = chosen(&s).expect("an option");
        let other = (first + 1) % choices;
        let revision = s.doc.revision();
        s.choose_option(s.listed(0), division, other);
        assert_eq!(chosen(&s), Some(other));
        s.doc.undo().unwrap();
        s.sync();
        assert_eq!(chosen(&s), Some(first), "one undo step");
        // A choice it does not have, and a control that is no option.
        let revision_after = s.doc.revision();
        s.choose_option(s.listed(0), division, choices);
        s.choose_option(s.listed(0), AutomationTarget::Volume, 1);
        assert_eq!(s.doc.revision(), revision_after);
        assert_eq!(
            s.target_control(s.listed(0), AutomationTarget::Volume)
                .unwrap()
                .choice,
            None
        );
        assert!(revision_after > revision);

        // A lane that plays the option decides it, as it does a slider.
        let mut lane = daw_model::AutomationLane::new(division);
        lane.points = vec![daw_model::AutomationPoint::new(
            daw_core::time::TickTime(0),
            s.target_param(s.listed(0), division).unwrap().default,
        )];
        s.doc
            .execute(daw_model::commands::AddLane {
                track: s.doc.project().tracks[0].id,
                lane,
            })
            .unwrap();
        s.sync();
        let control = s.target_control(s.listed(0), division).unwrap();
        assert!(control.following && !control.writes);
        let revision = s.doc.revision();
        s.choose_option(s.listed(0), division, other);
        assert_eq!(s.doc.revision(), revision, "the lane has it");
    }

    /// The headers' view of the rows: names, folds, and a mode that makes
    /// the lane it needs.
    #[test]
    fn rows_are_named_fold_and_arm() {
        use crate::engine::StubEngine;
        let mut s = AppState::with_engine(Box::new(StubEngine::default()));
        let mut t = Track::new(TrackKind::Audio, "A");
        t.devices.push(eq_device());
        s.doc
            .execute(daw_model::commands::AddTrack::new(0, t))
            .unwrap();
        let kinds = |s: &AppState| -> Vec<LaneKind> {
            s.header_rows(s.listed(0))
                .iter()
                .map(|r| r.name.kind)
                .collect()
        };
        use LaneKind::{Device, DeviceParam, Effects, Pan, Sends, Volume};
        assert_eq!(kinds(&s), [Volume, Pan, Effects, Sends]);
        let effects = &s.header_rows(s.listed(0))[2];
        assert_eq!(
            (effects.depth, effects.open, effects.lane),
            (0, false, None)
        );

        // Opening Effects lists the EQ; opening the EQ lists its parameters
        // by their own names.
        s.set_row_open(s.listed(0), 2, true);
        assert_eq!(kinds(&s), [Volume, Pan, Effects, Device, Sends]);
        assert_eq!(s.header_rows(s.listed(0))[3].name.detail, "EQ");
        s.set_row_open(s.listed(0), 3, true);
        let rows = s.header_rows(s.listed(0));
        assert_eq!((rows[3].depth, rows[3].open), (1, true));
        let first = rows[4].clone();
        assert_eq!(first.name.kind, DeviceParam);
        assert!(first.name.detail.is_empty() && !first.name.param.is_empty());
        assert_eq!((first.depth, first.open), (2, false));
        assert!(first.param.is_some());
        // Opening a control does nothing.
        s.set_row_open(s.listed(0), 4, true);
        assert_eq!(s.header_rows(s.listed(0)).len(), rows.len());

        // Arming a control without a lane gives it one; closing the groups
        // then leaves that control in view, named with its device.
        assert_eq!(first.mode, LaneMode::Read);
        s.set_row_mode(s.listed(0), 4, LaneMode::Off);
        assert_eq!(s.header_rows(s.listed(0))[4].lane, None);
        s.set_row_mode(s.listed(0), 4, LaneMode::Write);
        let armed = &s.header_rows(s.listed(0))[4];
        assert_eq!((armed.lane, armed.mode), (Some(0), LaneMode::Write));
        s.set_row_open(s.listed(0), 2, false);
        assert_eq!(kinds(&s), [Volume, Pan, Effects, DeviceParam, Sends]);
        let kept = &s.header_rows(s.listed(0))[3];
        assert_eq!(
            (kept.name.detail.as_str(), &kept.name.param),
            ("EQ", &first.name.param)
        );
        assert_eq!(kept.mode, LaneMode::Write);
    }

    #[test]
    fn volume_and_pan_rows_reset_like_parameters() {
        let mut s = AppState::with_engine(Box::new(crate::engine::StubEngine::default()));
        s.add_track(crate::tracks::TrackKind::Audio, "A".into());
        s.set_lanes_expanded(s.listed(0), true);
        for row in [0, 1] {
            let target = s.row_target(s.listed(0), row).unwrap();
            s.begin_control(s.listed(0), target);
            s.set_control(s.listed(0), target, 0.2);
            s.end_control(s.listed(0), target);
        }
        let values = |s: &AppState| {
            let t = &s.doc.project().tracks[0];
            (t.volume_db, t.pan)
        };
        assert!(values(&s).0 < 0.0 && values(&s).1 < 0.0);

        // The header offers the reset only where there is something to
        // put back.
        let control = |s: &AppState, row| {
            s.target_control(s.listed(0), s.row_target(s.listed(0), row).unwrap())
                .unwrap()
        };
        assert!(control(&s, 0).resets && control(&s, 1).resets);
        assert_eq!(control(&s, 0).default, Some(0.0));

        s.reset_row(s.listed(0), 0);
        s.reset_row(s.listed(0), 1);
        assert_eq!(values(&s), (0.0, 0.0));
        assert!(!control(&s, 0).resets && !control(&s, 1).resets);
        s.doc.undo().unwrap();
        s.sync();
        assert!(values(&s).1 < 0.0, "each reset is one undo step");
        assert!(control(&s, 1).resets);

        // A control with a lane offers to remove the lane there, and one
        // its lane plays cannot be moved from the header at all.
        let pan = s.row_target(s.listed(0), 1).unwrap();
        let mut lane = daw_model::AutomationLane::new(pan);
        s.doc
            .execute(daw_model::commands::AddLane {
                track: s.doc.project().tracks[0].id,
                lane: lane.clone(),
            })
            .unwrap();
        s.sync();
        let c = s.target_control(s.listed(0), pan).unwrap();
        assert!(c.movable && !c.resets, "an empty lane: {c:?}");
        s.doc.undo().unwrap();
        lane.points = vec![daw_model::AutomationPoint::new(
            daw_core::time::TickTime(0),
            0.5,
        )];
        s.doc
            .execute(daw_model::commands::AddLane {
                track: s.doc.project().tracks[0].id,
                lane,
            })
            .unwrap();
        s.sync();
        let c = s.target_control(s.listed(0), pan).unwrap();
        assert!(
            c.following && !c.movable && !c.resets,
            "a playing lane: {c:?}"
        );
        let revision = s.doc.revision();
        s.reset_row(s.listed(0), 1);
        s.set_row_value(s.listed(0), 1, -1.0);
        assert_eq!(s.doc.revision(), revision, "the lane has it");
    }

    #[test]
    fn a_switch_and_a_whole_number_are_set_by_value_in_one_undo_step() {
        use crate::device_params::ParamControl;
        let mut s = AppState::with_engine(Box::new(crate::engine::StubEngine::default()));
        let mut t = Track::new(TrackKind::Instrument, "Keys");
        let mut found = Vec::new();
        for kind in [
            "daw.synth",
            "daw.sampler",
            "daw.delay",
            "daw.compressor",
            "daw.eq",
            "daw.reverb",
        ] {
            let d = Device::new(kind, DeviceSource::Builtin { kind: kind.into() });
            for p in BuiltinParams.listed(&d) {
                let Some(desc) = BuiltinParams.param(&d, p) else {
                    continue;
                };
                if matches!(desc.control, ParamControl::Toggle | ParamControl::Integer) {
                    let target = AutomationTarget::DeviceParam {
                        device: d.id,
                        param: p,
                    };
                    found.push((target, desc));
                }
            }
            t.devices.push(d);
        }
        s.doc
            .execute(daw_model::commands::AddTrack::new(0, t))
            .unwrap();
        s.sync();
        let kinds: HashSet<_> = found
            .iter()
            .map(|(_, d)| std::mem::discriminant(&d.control))
            .collect();
        assert_eq!(
            kinds.len(),
            2,
            "a switch and a whole number among the built-ins"
        );
        for (target, desc) in found {
            let value = |s: &AppState| s.target_control(s.listed(0), target).unwrap().value;
            let to = if value(&s) == desc.max {
                desc.min
            } else {
                desc.max
            };
            let steps = s.doc.history().undo_len();
            s.set_control_value(s.listed(0), target, to);
            assert_eq!(value(&s), to, "{}", desc.name);
            assert_eq!(s.doc.history().undo_len(), steps + 1, "{}", desc.name);
            // Off the scale: its nearest end, never past it.
            s.set_control_value(s.listed(0), target, desc.max + 100.0);
            assert_eq!(value(&s), desc.max, "{}", desc.name);
            s.set_control_value(s.listed(0), target, f64::NAN);
            assert_eq!(value(&s), desc.max, "{}", desc.name);
            // Where it is already: no undo step that undoes nothing.
            let steps = s.doc.history().undo_len();
            s.set_control_value(s.listed(0), target, desc.max);
            assert_eq!(s.doc.history().undo_len(), steps, "{}", desc.name);
        }
    }

    /// Every built-in parameter, moved away and reset from its row, is at
    /// its default to the last bit (a trip through a logarithmic slider's
    /// position would miss it), so the row shows nothing left to reset.
    #[test]
    fn a_reset_row_is_at_its_default_exactly() {
        let mut s = AppState::with_engine(Box::new(crate::engine::StubEngine::default()));
        let mut t = Track::new(TrackKind::Instrument, "Keys");
        let mut targets = Vec::new();
        for kind in ["daw.synth", "daw.delay", "daw.compressor", "daw.eq"] {
            let d = Device::new(kind, DeviceSource::Builtin { kind: kind.into() });
            for p in BuiltinParams.listed(&d) {
                let desc = BuiltinParams.param(&d, p).unwrap();
                let target = AutomationTarget::DeviceParam {
                    device: d.id,
                    param: p,
                };
                targets.push((target, desc));
            }
            t.devices.push(d);
        }
        s.doc
            .execute(daw_model::commands::AddTrack::new(0, t))
            .unwrap();
        s.sync();
        s.set_lanes_expanded(s.listed(0), true);
        let log = crate::device_params::ParamControl::Continuous { log: true };
        assert!(
            targets.iter().any(|(_, d)| d.control == log),
            "a logarithmic one"
        );
        for (target, desc) in targets {
            let control = |s: &AppState| s.target_control(s.listed(0), target).unwrap();
            assert!(!control(&s).resets, "{}: at its default", desc.name);
            let away = if desc.default == desc.max {
                desc.min
            } else {
                desc.max
            };
            s.set_control_value(s.listed(0), target, away);
            assert!(control(&s).resets, "{}", desc.name);
            let steps = s.doc.history().undo_len();
            s.reset_control(s.listed(0), target);
            let c = control(&s);
            assert_eq!(c.value, desc.default, "{}", desc.name);
            assert!(!c.resets, "{}", desc.name);
            assert_eq!(s.doc.history().undo_len(), steps + 1, "{}", desc.name);
            // Nothing left to reset: no further step.
            s.reset_control(s.listed(0), target);
            assert_eq!(s.doc.history().undo_len(), steps + 1, "{}", desc.name);
        }
    }

    /// A state whose master has an EQ, and no listed track.
    fn state_with_master_eq() -> (AppState, TrackId) {
        let mut s = AppState::with_engine(Box::new(crate::engine::StubEngine::default()));
        let master = s.doc.project().master.id;
        s.doc
            .execute(AddDevice {
                track: master,
                index: 0,
                device: eq_device(),
            })
            .unwrap();
        s.sync();
        (s, master)
    }

    /// The master is no track of the list, but its ID names it for rows
    /// and controls like any track's.
    #[test]
    fn the_master_has_rows_and_controls_by_its_id() {
        let (mut s, master) = state_with_master_eq();
        let kinds = |s: &AppState| -> Vec<LaneKind> {
            let rows = s.header_rows(master);
            rows.iter().map(|r| r.name.kind).collect()
        };
        // Its volume and effects: it has no pan row, instrument or sends.
        assert_eq!(kinds(&s), [LaneKind::Volume, LaneKind::Effects]);
        s.set_row_open(master, 1, true);
        s.set_row_open(master, 2, true);
        let rows = s.header_rows(master);
        assert_eq!(rows[2].name.detail, "EQ");
        assert!(rows[2].device.is_some());
        assert_eq!(rows[3].name.kind, LaneKind::DeviceParam);

        // The fader: a drag is one undo step, a value is set as given and
        // a reset puts 0 dB back.
        let volume = s.row_target(master, 0).unwrap();
        let level = |s: &AppState| s.doc.project().master.volume_db;
        let steps = s.doc.history().undo_len();
        s.begin_control(master, volume);
        s.set_control(master, volume, 0.25);
        s.set_control(master, volume, 0.5);
        s.end_control(master, volume);
        let dragged = s.target_control(master, volume).unwrap();
        assert_eq!((dragged.norm, level(&s)), (0.5, dragged.value));
        assert_eq!(s.doc.history().undo_len(), steps + 1);
        s.set_row_value(master, 0, -6.0);
        assert_eq!(level(&s), -6.0);
        s.reset_row(master, 0);
        assert_eq!(level(&s), 0.0);

        // A parameter of its effect.
        let param = s.row_target(master, 3).unwrap();
        let before = s.target_control(master, param).unwrap();
        assert!(before.movable);
        s.begin_control(master, param);
        s.set_control(master, param, if before.norm < 0.5 { 0.9 } else { 0.1 });
        s.end_control(master, param);
        assert_ne!(s.target_control(master, param).unwrap().value, before.value);
    }

    /// The Mix page can record the master's fader into a lane, so a row
    /// of the master can arm, switch off and remove one as well. The
    /// timeline has no row for the master to draw the lane in.
    #[test]
    fn a_row_of_the_master_arms_and_removes_its_lane() {
        let (mut s, master) = state_with_master_eq();
        let lanes = |s: &AppState| s.doc.project().master.automation.len();
        s.set_row_mode(master, 0, LaneMode::Off);
        assert_eq!(lanes(&s), 0, "only arming makes a lane");
        s.set_row_mode(master, 0, LaneMode::Write);
        assert_eq!(lanes(&s), 1);
        assert_eq!(s.row_lane(master, 0), Some(0));
        assert_eq!(s.lane_mode(master, 0), LaneMode::Write);
        assert_eq!(s.lane_rows(master).len(), 1);
        s.set_row_mode(master, 0, LaneMode::Off);
        assert_eq!(s.lane_mode(master, 0), LaneMode::Off);
        s.remove_lane(master, 0);
        assert_eq!(lanes(&s), 0);
        assert_eq!(s.lane_mode(master, 0), LaneMode::Read);
    }

    /// The master opens like a track, where a view lists it: the timeline
    /// has no row for it. Opening is no edit, and a new project starts
    /// with it closed.
    #[test]
    fn the_master_opens_where_a_view_lists_it() {
        let mut s = AppState::with_engine(Box::new(crate::engine::StubEngine::default()));
        s.add_track(crate::tracks::TrackKind::Audio, "A".into());
        s.add_track(crate::tracks::TrackKind::Bus, "Bus".into());
        s.add_track(crate::tracks::TrackKind::Instrument, "Keys".into());
        let master = s.doc.project().master.id;
        // The last strip, after the tracks and the bus.
        let closed = s.master_row();
        assert_eq!((closed.id, closed.strip), (master, Some(3)));
        assert!(!closed.expanded && closed.rows.is_empty());

        let steps = s.doc.history().undo_len();
        let dirty = s.doc.is_modified();
        let height = s.arrange.content_height(s.doc.project());
        let seen = s.view_revision;
        s.set_lanes_expanded(master, true);
        let open = s.master_row();
        assert!(open.expanded);
        assert_eq!(open.rows, s.header_rows(master));
        assert_eq!(open.rows[0].name.kind, LaneKind::Volume);
        assert_ne!(s.view_revision, seen, "views draw again");
        assert_eq!(s.arrange.content_height(s.doc.project()), height);
        assert_eq!(
            (s.doc.history().undo_len(), s.doc.is_modified()),
            (steps, dirty)
        );
        let seen = s.view_revision;
        s.set_lanes_expanded(master, true);
        assert_eq!(s.view_revision, seen, "nothing changed");

        s.replace_document(Document::new(Project::default()));
        assert!(!s.master_row().expanded);
    }

    /// The model lets a lane name any track's pan, but the master has no
    /// pan to show or move.
    #[test]
    fn the_master_has_no_pan_control() {
        let (mut s, master) = state_with_master_eq();
        assert!(s.target_control(master, AutomationTarget::Pan).is_none());
        let steps = s.doc.history().undo_len();
        s.begin_control(master, AutomationTarget::Pan);
        s.set_control(master, AutomationTarget::Pan, 0.9);
        s.end_control(master, AutomationTarget::Pan);
        s.set_control_value(master, AutomationTarget::Pan, 0.5);
        s.reset_control(master, AutomationTarget::Pan);
        assert_eq!(s.doc.history().undo_len(), steps);
        assert_eq!(s.doc.project().master.pan, 0.0);
    }

    /// An ID that names no track of the project (a track removed since
    /// the view was drawn) has no rows, and edits by it do nothing.
    #[test]
    fn a_track_that_is_gone_has_no_rows_and_takes_no_edits() {
        let (mut s, _) = state_with_master_eq();
        let gone = TrackId::new();
        let master = s.doc.project().master.id;
        assert_eq!(s.track_by_id(&master.to_string()), Some(master));
        assert_eq!(s.track_by_id(&gone.to_string()), None);
        assert_eq!(s.track_by_id("-1"), None);
        assert_eq!(s.header_rows(gone), Vec::new());
        assert_eq!(s.lane_rows(gone), Vec::new());
        assert!(s.rows_under(gone).is_empty());
        assert!(s.target_control(gone, AutomationTarget::Volume).is_none());
        assert_eq!(s.lane_mode(gone, 0), LaneMode::Read);
        let before = (s.doc.history().undo_len(), s.doc.project().clone());
        s.set_lanes_expanded(gone, true);
        s.set_row_open(gone, 0, true);
        s.set_row_mode(gone, 0, LaneMode::Write);
        s.set_row_value(gone, 0, -6.0);
        s.reset_row(gone, 0);
        s.begin_control(gone, AutomationTarget::Volume);
        s.set_control(gone, AutomationTarget::Volume, 0.2);
        s.end_control(gone, AutomationTarget::Volume);
        s.choose_option(gone, AutomationTarget::Volume, 1);
        s.set_lane_mode(gone, 0, LaneMode::Off);
        s.remove_lane(gone, 0);
        assert_eq!(s.doc.history().undo_len(), before.0);
        assert_eq!(*s.doc.project(), before.1);
        assert!(s.arrange.expanded.is_empty());
    }

    #[test]
    fn a_lanes_eye_takes_its_row_from_under_the_notes_and_is_saved() {
        let dir = tempfile::tempdir().unwrap();
        let song = dir.path().join("Song");
        let mut s = AppState::with_engine(Box::new(crate::engine::StubEngine::default()));
        s.add_track(crate::tracks::TrackKind::Instrument, "Keys".into());
        s.add_track(crate::tracks::TrackKind::Audio, "Voice".into());
        let (keys, voice) = (s.listed(0), s.listed(1));
        for track in [keys, voice] {
            s.set_lanes_expanded(track, true);
            s.set_row_mode(track, 0, LaneMode::Write);
        }
        let eye = |s: &AppState, track| s.header_rows(track)[0].shown;
        assert_eq!(eye(&s, keys), Some(true));
        assert_eq!(eye(&s, voice), None, "no notes, so no rows under them");
        assert_eq!(s.header_rows(keys)[1].shown, None, "no lane, no eye");
        s.piano
            .open(s.doc.project(), keys, daw_core::time::TickTime(0));
        assert_eq!((s.lane_rows(keys).len(), s.piano.lane_count()), (1, 1));

        let steps = s.doc.history().undo_len();
        let seen = s.view_revision;
        s.set_row_shown(keys, 0, false);
        assert_eq!(eye(&s, keys), Some(false));
        assert_eq!((s.lane_rows(keys).len(), s.piano.lane_count()), (0, 0));
        assert_ne!(s.view_revision, seen, "views draw again");
        assert_eq!(s.doc.history().undo_len(), steps, "no undo step");
        let lane = &s.doc.project().tracks[0].automation[0];
        let kept_out = lane.id;
        assert!(lane.enabled, "it still plays");
        // The Arrange page draws every lane beside its row.
        assert!(s.arrange.lane_frame(s.doc.project(), lane.id).is_some());
        // A row without a lane, and one that cannot show, have nothing to set.
        let before = s.piano.view_settings().clone();
        s.set_row_shown(keys, 1, false);
        s.set_row_shown(voice, 0, false);
        assert_eq!(*s.piano.view_settings(), before);
        let rows = s.header_rows(voice);
        assert!(!rows[0].under_notes && s.header_rows(keys)[1].under_notes);

        // An edit that removes the lane and its Undo leave it kept out,
        // whether or not the note editor looked in between.
        for look in [false, true] {
            s.remove_lane(keys, 0);
            if look {
                s.sync_piano();
            }
            s.undo();
            s.sync_piano();
            assert_eq!(eye(&s, keys), Some(false), "looked: {look}");
            assert_eq!(s.doc.project().tracks[0].automation[0].id, kept_out);
        }

        s.save_as(&song).unwrap();
        assert!(!s.is_modified());
        // A plain save writes the choice, and it is no unsaved change.
        s.set_row_shown(keys, 0, true);
        s.set_row_shown(keys, 0, false);
        s.set_row_shown(keys, 0, true);
        assert!(!s.is_modified());
        s.save().unwrap();
        s.new_document();
        s.open(&song).unwrap();
        let keys = s.listed(0);
        s.set_lanes_expanded(keys, true);
        assert_eq!(eye(&s, keys), Some(true), "as the plain save left it");
        s.set_row_shown(keys, 0, false);
        s.save().unwrap();
        s.new_document();
        s.open(&song).unwrap();
        let keys = s.listed(0);
        s.set_lanes_expanded(keys, true);
        assert_eq!(eye(&s, keys), Some(false), "remembered with the project");
        assert!(s.lane_rows(keys).is_empty());
        s.set_row_shown(keys, 0, true);
        assert_eq!(eye(&s, keys), Some(true));
        assert_eq!(s.lane_rows(keys).len(), 1);
    }
}
