//! The track list as the track headers show it, without naming Qt.
//!
//! [`TrackRow`] is one track beside the timeline: its name, colour and
//! switches, what it records from, its instrument, and the rows under it
//! as their headers show them ([`HeaderRow`]). [`AppState::track_rows`] reads
//! them all at once, so the list model over them
//! (`Tracks`, in the Plasma front end) can tell which rows changed. The edits
//! a header makes are here too, each one undo step.

use crate::lanes::MASTER_ROW;
use daw_arrange::Rgba;
use daw_arrange::rows::{Group, LaneRow, RowKind};
use daw_model::commands::{MoveTrack, RemoveTrack, SetTrack, TrackField};
use daw_model::{
    AudioInput, AutomationTarget, InputChannels, MidiInput, Monitoring, Track, TrackId,
    TrackKind as ModelKind,
};
use daw_plugin_host::Realtime;
use daw_session::PluginStatus;

use crate::device_panel::ParamDesc;
use crate::instrument::{self, InstrumentChoice};
use crate::lanes::{LaneKind, LaneMode, TargetName, group_name, target_name};
use crate::session_mixer;
use crate::state::AppState;

/// The kinds of track the list holds (the master is not in it).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum TrackKind {
    Audio,
    Instrument,
    Bus,
}

impl TrackKind {
    /// `None` for the master, which has no row.
    pub fn of(kind: ModelKind) -> Option<Self> {
        match kind {
            ModelKind::Audio => Some(Self::Audio),
            ModelKind::Instrument => Some(Self::Instrument),
            ModelKind::Bus => Some(Self::Bus),
            ModelKind::Master => None,
        }
    }

    pub fn model(self) -> ModelKind {
        match self {
            Self::Audio => ModelKind::Audio,
            Self::Instrument => ModelKind::Instrument,
            Self::Bus => ModelKind::Bus,
        }
    }
}

/// The instrument in an instrument track's slot.
#[derive(Clone, Debug, PartialEq)]
pub struct InstrumentRow {
    pub name: String,
    /// The device's id, for the device panel.
    pub device: String,
    /// Its index among the app's instrument choices.
    pub choice: Option<usize>,
}

/// One row under a track, as its header shows it: a control, with or
/// without an automation lane, or the heading of a group of them (see
/// [`daw_arrange::rows`]).
#[derive(Clone, Debug, PartialEq)]
pub struct HeaderRow {
    /// What it is. A parameter under its device's heading goes by its own
    /// name alone (no `detail`).
    pub name: TargetName,
    /// How many groups it is inside.
    pub depth: u8,
    /// Whether the group it is the heading of is open.
    pub open: bool,
    /// The control's lane, as its index among the track's lanes.
    pub lane: Option<usize>,
    /// The lane's mode; a control without a lane reads.
    pub mode: LaneMode,
    /// How a device parameter's value is worded; `None` for other rows
    /// and for parameters nothing describes.
    pub param: Option<ParamDesc>,
    /// What the row's actions address in the Mixer: an effect's heading
    /// its place among the strip's inserts, a send's level its place
    /// among the strip's sends.
    pub item: Option<usize>,
    /// A device heading whose plugin is still loading on another thread:
    /// its parameters are not known yet.
    pub loading: bool,
    /// The device an Instrument or effect heading stands for; `None` for
    /// other rows, and for an Instrument heading without one.
    pub device: Option<DeviceHead>,
    /// How many an Effects or Sends heading holds.
    pub count: Option<usize>,
    /// How many of an Effects heading's are switched on.
    pub on: Option<usize>,
    /// Whether the control's lane shows in the timelines.
    pub shown: bool,
    /// Set on a sampler's Sample parameter, which also offers files.
    pub sample: Option<SampleRow>,
}

/// The sampler behind its Sample row.
#[derive(Clone, Debug, PartialEq)]
pub struct SampleRow {
    pub device: daw_model::DeviceId,
    /// The sample it plays is not where the project says.
    pub missing: bool,
}

/// What a device's heading shows and switches.
#[derive(Clone, Debug, PartialEq)]
pub struct DeviceHead {
    pub id: daw_model::DeviceId,
    /// Off means bypassed: audio goes around it.
    pub enabled: bool,
    /// How its plugin is doing; `None` for a built-in device.
    pub status: Option<PluginStatus>,
    /// Its plugin got no real-time priority, so it may drop out.
    pub not_realtime: bool,
}

/// A plugin's status as QML tells them apart; empty for a built-in device.
pub fn status_name(status: Option<&PluginStatus>) -> &'static str {
    match status {
        None => "",
        Some(PluginStatus::Running) => "running",
        Some(PluginStatus::Crashed) => "crashed",
        Some(PluginStatus::Missing) => "missing",
        Some(PluginStatus::Waiting) => "waiting",
        Some(PluginStatus::Failed(_)) => "failed",
        Some(PluginStatus::NoLoader) => "unavailable",
        Some(PluginStatus::Loading) => "loading",
    }
}

/// One track, as its header shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct TrackRow {
    pub id: TrackId,
    /// Whether it is the selected track.
    pub selected: bool,
    pub name: String,
    pub kind: TrackKind,
    pub color: Rgba,
    pub muted: bool,
    pub soloed: bool,
    /// Armed for recording.
    pub armed: bool,
    /// The hardware inputs an audio track records, and whether it monitors
    /// them while armed.
    pub audio_input: AudioInput,
    /// The live MIDI an instrument track listens to.
    pub midi_input: MidiInput,
    pub instrument: Option<InstrumentRow>,
    /// The track's strip among the Mixer's rows.
    pub strip: Option<usize>,
    /// Whether the track shows the rows under it.
    pub expanded: bool,
    /// The rows under it while it is expanded.
    pub rows: Vec<HeaderRow>,
}

/// A switch on a track that a key flips for the selected one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrackSwitch {
    Mute,
    Solo,
    /// Armed for recording: audio and instrument tracks only.
    Arm,
}

impl AppState {
    /// Every track in list order. A row's place here is its track's place
    /// in the project, which the edits below take: the master is never
    /// among a project's tracks.
    pub fn track_rows(&self) -> Vec<TrackRow> {
        let project = self.doc.project();
        let strips = session_mixer::strip_rows(project);
        daw_arrange::track_colors(project)
            .enumerate()
            .filter_map(|(row, (t, color))| {
                let instrument = instrument::instrument_of(t).map(|d| InstrumentRow {
                    name: d.name.clone(),
                    device: d.id.to_string(),
                    choice: self.instruments.position(&d.source),
                });
                let expanded = self.arrange.expanded.contains(&t.id);
                Some(TrackRow {
                    id: t.id,
                    selected: self.arrange.selected_track == Some(t.id),
                    name: t.name.clone(),
                    kind: TrackKind::of(t.kind)?,
                    color,
                    muted: t.mute,
                    soloed: t.solo,
                    armed: t.armed,
                    audio_input: t.audio_input,
                    midi_input: t.midi_input.clone(),
                    instrument,
                    strip: strips.get(&t.id).copied(),
                    expanded,
                    rows: if expanded {
                        self.header_rows(row)
                    } else {
                        Vec::new()
                    },
                })
            })
            .collect()
    }

    /// The rows the track at `row` shows under it when expanded, as the
    /// timeline lays them out; none for no such track.
    pub fn header_rows(&self, row: usize) -> Vec<HeaderRow> {
        let Some(t) = self.doc.project().tracks.get(row) else {
            return Vec::new();
        };
        self.rows_of_track(row as i32, t)
    }

    /// The master's rows, which show under it as a track's do.
    pub fn master_rows(&self) -> Vec<HeaderRow> {
        self.rows_of_track(MASTER_ROW, &self.doc.project().master)
    }

    fn rows_of_track(&self, row: i32, t: &daw_model::Track) -> Vec<HeaderRow> {
        let rows = self.arrange.rows_of(t);
        // The headings above the current row, outermost first.
        let mut headings: Vec<&LaneRow> = Vec::new();
        let mut out = Vec::with_capacity(rows.len());
        for r in &rows {
            while headings.last().is_some_and(|h| h.depth >= r.depth) {
                headings.pop();
            }
            out.push(match r.kind {
                RowKind::Group(g) => HeaderRow {
                    name: group_name(t, g),
                    depth: r.depth,
                    open: r.open,
                    lane: None,
                    mode: LaneMode::Read,
                    param: None,
                    item: match g {
                        Group::Device(id) => instrument::effect_index(t, id),
                        _ => None,
                    },
                    loading: heading_device(t, g).is_some_and(|d| self.plugin_is_loading(d.id)),
                    device: heading_device(t, g).map(|d| {
                        let session = self.engine.session();
                        DeviceHead {
                            id: d.id,
                            enabled: d.enabled,
                            status: session.and_then(|s| s.plugin_status(d.id)),
                            not_realtime: session.and_then(|s| s.plugin_realtime(d.id))
                                == Some(Realtime::Refused),
                        }
                    }),
                    sample: None,
                    shown: true,
                    count: match g {
                        Group::Effects => Some(effects(t).count()),
                        Group::Sends => Some(t.sends.len()),
                        _ => None,
                    },
                    on: matches!(g, Group::Effects)
                        .then(|| effects(t).filter(|d| d.enabled).count()),
                },
                RowKind::Control(target) => {
                    // Under its device's heading (or the fold of the rest
                    // of its parameters) a parameter needs no device name.
                    let named = matches!(
                        headings.last().and_then(|h| h.group()),
                        Some(Group::Device(_) | Group::Instrument | Group::More(_))
                    );
                    HeaderRow {
                        depth: r.depth,
                        ..self.control_row(row, t, target, named)
                    }
                }
            });
            if r.group().is_some() {
                headings.push(r);
            }
        }
        out
    }

    /// The automation lanes of the track at `row` alone, in lane order;
    /// none for no such track.
    pub fn lane_rows(&self, row: usize) -> Vec<HeaderRow> {
        let Some(t) = self.doc.project().tracks.get(row) else {
            return Vec::new();
        };
        let hidden = self.piano.view_settings().hidden_lanes();
        let lanes = t.automation.iter().filter(|l| !hidden.contains(&l.id));
        lanes
            .map(|l| self.control_row(row as i32, t, l.target, false))
            .collect()
    }

    /// The row of the control `target` of track `t` (at `row`), outside
    /// any group. `under_device`: it is listed under its device's heading,
    /// which names the device for it.
    fn control_row(
        &self,
        row: i32,
        t: &Track,
        target: AutomationTarget,
        under_device: bool,
    ) -> HeaderRow {
        let mut name = target_name(self.doc.project(), &self.lanes.params, t, target);
        if under_device && name.kind == LaneKind::DeviceParam {
            name.detail.clear();
        }
        let lane = t.automation.iter().position(|l| l.target == target);
        let lane_id = lane.and_then(|i| t.automation.get(i)).map(|l| l.id);
        let hidden = self.piano.view_settings().hidden_lanes();
        HeaderRow {
            shown: lane_id.is_none_or(|id| !hidden.contains(&id)),
            name,
            depth: 0,
            open: false,
            lane,
            mode: lane.map_or(LaneMode::Read, |l| self.lane_mode(row, l as i32)),
            param: self.target_param(row, target),
            item: match target {
                AutomationTarget::SendLevel { send } => t.sends.iter().position(|s| s.id == send),
                _ => None,
            },
            loading: false,
            device: None,
            count: None,
            on: None,
            sample: self.sample_row(t, target),
        }
    }

    fn sample_row(&self, t: &daw_model::Track, target: AutomationTarget) -> Option<SampleRow> {
        let AutomationTarget::DeviceParam { device, param } = target else {
            return None;
        };
        let d = t.devices.iter().find(|d| d.id == device)?;
        if param != daw_devices::devices::sampler::SAMPLE || !daw_session::is_sampler(d) {
            return None;
        }
        let mut panel = crate::device_panel::DevicePanel::default();
        panel.open(device);
        let mut view = panel.view(self.doc.project())?.sampler?;
        view.look_for_sample(self.doc.bundle());
        Some(SampleRow {
            device,
            missing: view.missing,
        })
    }

    /// Switches a device on, or off (bypassed), as an undo step.
    pub fn set_device_enabled(&mut self, id: daw_model::DeviceId, on: bool) {
        let mut panel = crate::device_panel::DevicePanel::default();
        panel.open(id);
        self.doc.seal();
        if let Err(e) = panel.set_enabled(&mut self.doc, on) {
            self.report(e);
        }
        self.sync();
    }

    /// Opens the rows of the track holding device `id` down to its
    /// parameters, and selects the track. Returns the track's index
    /// ([`MASTER_ROW`] for the master), `None` for no such device.
    pub fn reveal_device(&mut self, id: daw_model::DeviceId) -> Option<i32> {
        let project = self.doc.project();
        let (track_id, _) = project.device_location(id)?;
        let track = if track_id == project.master.id {
            MASTER_ROW
        } else {
            let at = project.tracks.iter().position(|t| t.id == track_id)?;
            self.arrange.selected_track = Some(track_id);
            self.set_lanes_expanded(at as i32, true);
            at as i32
        };
        let rows = |s: &Self| match usize::try_from(track) {
            Ok(at) => s.header_rows(at),
            Err(_) => s.master_rows(),
        };
        let heading = |r: &HeaderRow| r.device.as_ref().is_some_and(|d| d.id == id);
        // An effect's heading is inside the Effects group.
        if !rows(self).iter().any(heading)
            && let Some(at) = rows(self)
                .iter()
                .position(|r| r.name.kind == LaneKind::Effects)
        {
            self.set_row_open(track, at as i32, true);
        }
        if let Some(at) = rows(self).iter().position(heading) {
            self.set_row_open(track, at as i32, true);
        }
        self.view_revision += 1;
        self.touch();
        Some(track)
    }

    /// Moves an effect to place `to` among its track's effects, as an undo
    /// step. An instrument stays where it is.
    pub fn move_effect(&mut self, id: daw_model::DeviceId, to: usize) {
        let mut panel = crate::device_panel::DevicePanel::default();
        panel.open(id);
        let Some(view) = panel.view(self.doc.project()) else {
            return;
        };
        if view.is_instrument() {
            return;
        }
        let first = usize::from(view.instrument_track);
        let to = first + to.min(view.chain_len - 1 - first);
        if let Err(e) = panel.move_by(&mut self.doc, to as isize - view.index as isize) {
            self.report(e);
        }
        self.sync();
    }

    /// Restarts a device's crashed plugin with its state.
    pub fn reload_plugin(&mut self, id: daw_model::DeviceId) {
        if self
            .engine
            .session_mut()
            .is_some_and(|s| s.reload_plugin(id))
        {
            self.view_revision += 1;
            self.touch();
        }
    }

    /// Whether the plugin of device `id` is still loading on another thread.
    fn plugin_is_loading(&self, id: daw_model::DeviceId) -> bool {
        self.engine
            .session()
            .and_then(|s| s.plugin_status(id))
            .is_some_and(|s| s == PluginStatus::Loading)
    }

    /// Hardware inputs the running audio engine has.
    pub fn input_count(&self) -> u16 {
        self.engine.session().map_or(0, |s| s.config().inputs)
    }

    fn track_id(&self, row: usize) -> Option<TrackId> {
        self.doc.project().tracks.get(row).map(|t| t.id)
    }

    /// The number for the next default track name of `kind`, as in
    /// "Audio 3".
    pub fn next_track_number(&self, kind: TrackKind) -> usize {
        let kind = kind.model();
        let tracks = &self.doc.project().tracks;
        tracks.iter().filter(|t| t.kind == kind).count() + 1
    }

    /// Adds a track after the selected one (or at the end) and selects it.
    /// An instrument track starts with the default instrument.
    pub fn add_track(&mut self, kind: TrackKind, name: String) {
        let p = self.doc.project();
        let at = self
            .arrange
            .selected_track
            .and_then(|id| p.track_index(id))
            .map_or(p.tracks.len(), |i| i + 1);
        let track = Track::new(kind.model(), name);
        let id = track.id;
        let command = instrument::add_track(at, track, self.instruments.default_choice());
        match self.doc.execute_boxed(command) {
            Ok(_) => self.arrange.selected_track = Some(id),
            Err(e) => self.report(e.into()),
        }
        self.doc.seal();
    }

    pub fn remove_track(&mut self, row: usize) {
        let Some(id) = self.track_id(row) else {
            return;
        };
        if let Err(e) = self.doc.execute(RemoveTrack::new(id)) {
            self.report(e.into());
        }
        self.doc.seal();
        if self.arrange.selected_track == Some(id) {
            self.arrange.selected_track = None;
        }
    }

    /// Moves the track at `from` to row `to`.
    pub fn move_track(&mut self, from: usize, to: usize) {
        let Some(id) = self.track_id(from) else {
            return;
        };
        if to >= self.doc.project().tracks.len() || to == from {
            return;
        }
        if let Err(e) = self.doc.execute(MoveTrack::new(id, to)) {
            self.report(e.into());
        }
        self.doc.seal();
    }

    /// Sets one field of the track at `row`.
    pub fn set_track_field(&mut self, row: usize, field: TrackField) {
        let Some(id) = self.track_id(row) else {
            return;
        };
        if let Err(e) = self.doc.execute(SetTrack::new(id, field)) {
            self.report(e.into());
        }
        self.doc.seal();
    }

    /// Flips `switch` on the selected track; nothing without one, or for
    /// a switch that kind of track has not got.
    pub fn toggle_selected_track(&mut self, switch: TrackSwitch) {
        let tracks = &self.doc.project().tracks;
        let selected = self.arrange.selected_track;
        let Some((row, track)) = tracks
            .iter()
            .enumerate()
            .find(|(_, t)| Some(t.id) == selected)
        else {
            return;
        };
        let field = match switch {
            TrackSwitch::Mute => TrackField::Mute(!track.mute),
            TrackSwitch::Solo => TrackField::Solo(!track.solo),
            TrackSwitch::Arm if track.kind.records() => TrackField::Armed(!track.armed),
            TrackSwitch::Arm => return,
        };
        self.set_track_field(row, field);
    }

    /// Selects the track `rows` below the selected one (above, when
    /// negative), stopping at the first and the last. With none selected,
    /// that is the first track going down and the last going up. Returns
    /// the row now selected.
    pub fn select_track_by(&mut self, rows: isize) -> Option<usize> {
        let tracks = &self.doc.project().tracks;
        let last = tracks.len().checked_sub(1)?;
        let selected = self.arrange.selected_track;
        let row = match tracks.iter().position(|t| Some(t.id) == selected) {
            Some(row) => row.saturating_add_signed(rows).min(last),
            None if rows < 0 => last,
            None => 0,
        };
        self.arrange.selected_track = Some(tracks[row].id);
        Some(row)
    }

    /// Renames the track at `row`; a blank name is ignored.
    pub fn rename_track(&mut self, row: usize, name: String) {
        if !name.trim().is_empty() {
            self.set_track_field(row, TrackField::Name(name));
        }
    }

    /// Changes the audio input of the track at `row` with `change`, unless
    /// that leaves it as it was.
    fn change_audio_input(&mut self, row: usize, change: impl FnOnce(&mut AudioInput)) {
        let Some(before) = self.doc.project().tracks.get(row).map(|t| t.audio_input) else {
            return;
        };
        let mut input = before;
        change(&mut input);
        if input != before {
            self.set_track_field(row, TrackField::AudioInput(input));
        }
    }

    /// Sets which hardware inputs an audio track records: `first` alone, or
    /// the stereo pair from `first` on.
    pub fn set_track_input(&mut self, row: usize, first: u16, stereo: bool) {
        self.change_audio_input(row, |input| {
            input.channels = if stereo {
                InputChannels::Stereo(first)
            } else {
                InputChannels::Mono(first)
            };
        });
    }

    /// Sets whether an audio track monitors its input while armed.
    pub fn set_track_monitor_auto(&mut self, row: usize, on: bool) {
        self.change_audio_input(row, |input| {
            input.monitor = if on {
                Monitoring::Auto
            } else {
                Monitoring::Off
            };
        });
    }

    /// Sets which live MIDI an instrument track takes.
    pub fn set_track_midi_input(&mut self, row: usize, input: MidiInput) {
        let same = |t: &std::sync::Arc<Track>| t.midi_input == input;
        if self.doc.project().tracks.get(row).is_none_or(same) {
            return;
        }
        self.set_track_field(row, TrackField::MidiInput(input));
    }

    /// Swaps the instrument of the track at `row` for `choice`.
    pub fn set_track_instrument(&mut self, row: usize, choice: &InstrumentChoice) {
        let Some(id) = self.track_id(row) else {
            return;
        };
        let Some(command) = instrument::set_instrument(self.doc.project(), id, choice) else {
            return;
        };
        if let Err(e) = self.doc.execute_boxed(command) {
            self.report(e.into());
        }
        self.doc.seal();
    }
}

/// The track's effects: every device but an instrument track's instrument.
fn effects(t: &daw_model::Track) -> impl Iterator<Item = &daw_model::Device> {
    let instrument = usize::from(t.kind == daw_model::TrackKind::Instrument);
    t.devices.iter().skip(instrument)
}

/// The device the heading of group `g` on track `t` stands for.
fn heading_device(t: &daw_model::Track, g: Group) -> Option<&daw_model::Device> {
    match g {
        Group::Instrument => t.devices.first(),
        Group::Device(id) => t.devices.iter().find(|d| d.id == id),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::StubEngine;

    fn state() -> AppState {
        AppState::with_engine(Box::new(StubEngine::default()))
    }

    fn names(s: &AppState) -> Vec<String> {
        s.track_rows().into_iter().map(|t| t.name).collect()
    }

    #[test]
    fn a_new_track_follows_the_selected_one_and_is_selected() {
        let mut s = state();
        s.add_track(TrackKind::Audio, "A".into());
        s.add_track(TrackKind::Bus, "B".into());
        s.arrange.selected_track = Some(s.track_rows()[0].id);
        s.add_track(TrackKind::Instrument, "C".into());

        assert_eq!(names(&s), ["A", "C", "B"]);
        let rows = s.track_rows();
        let selected: Vec<bool> = rows.iter().map(|t| t.selected).collect();
        assert_eq!(selected, [false, true, false]);
        assert_eq!(rows[1].kind, TrackKind::Instrument);
        assert!(rows[1].instrument.is_some(), "the default instrument");
        assert!(rows[0].instrument.is_none());
        assert_eq!(s.next_track_number(TrackKind::Audio), 2);
    }

    #[test]
    fn keys_flip_the_switches_of_the_selected_track_only() {
        let mut s = state();
        s.add_track(TrackKind::Audio, "A".into());
        s.add_track(TrackKind::Bus, "B".into());
        let switches = |s: &AppState| -> Vec<(bool, bool, bool)> {
            let rows = s.track_rows();
            rows.iter().map(|t| (t.muted, t.soloed, t.armed)).collect()
        };

        // The bus is selected: it mutes and solos, but cannot be armed.
        for switch in [TrackSwitch::Mute, TrackSwitch::Solo, TrackSwitch::Arm] {
            s.toggle_selected_track(switch);
        }
        assert_eq!(switches(&s), [(false, false, false), (true, true, false)]);

        s.select_track_by(-1);
        s.toggle_selected_track(TrackSwitch::Arm);
        s.toggle_selected_track(TrackSwitch::Mute);
        s.toggle_selected_track(TrackSwitch::Mute);
        assert_eq!(switches(&s), [(false, false, true), (true, true, false)]);

        // Each flip is an edit that undo takes back.
        s.doc.undo().unwrap();
        s.doc.undo().unwrap();
        s.doc.undo().unwrap();
        assert_eq!(switches(&s), [(false, false, false), (true, true, false)]);

        // With no track selected the keys do nothing.
        s.arrange.selected_track = None;
        let revision = s.doc.revision();
        s.toggle_selected_track(TrackSwitch::Solo);
        assert_eq!(s.doc.revision(), revision);
    }

    #[test]
    fn stepping_through_the_tracks_stops_at_both_ends() {
        let mut s = state();
        assert_eq!(s.select_track_by(1), None, "no tracks");
        for name in ["A", "B", "C"] {
            s.add_track(TrackKind::Audio, name.into());
        }
        let selected = |s: &AppState| -> Vec<String> {
            let rows = s.track_rows().into_iter();
            rows.filter(|t| t.selected).map(|t| t.name).collect()
        };

        // From no selection: down starts at the top, up at the bottom.
        s.arrange.selected_track = None;
        assert_eq!(s.select_track_by(1), Some(0));
        s.arrange.selected_track = None;
        assert_eq!(s.select_track_by(-1), Some(2));

        assert_eq!(s.select_track_by(1), Some(2), "already the last");
        assert_eq!(s.select_track_by(-1), Some(1));
        assert_eq!(selected(&s), ["B"]);
        assert_eq!(s.select_track_by(-5), Some(0));
        assert_eq!(selected(&s), ["A"]);
    }

    #[test]
    fn removing_the_selected_track_clears_the_selection() {
        let mut s = state();
        s.add_track(TrackKind::Audio, "A".into());
        s.add_track(TrackKind::Audio, "B".into());
        s.remove_track(1);
        assert_eq!(names(&s), ["A"]);
        assert_eq!(s.arrange.selected_track, None);
        // No such row: nothing happens.
        s.remove_track(5);
        assert_eq!(names(&s), ["A"]);
    }

    #[test]
    fn moves_stay_inside_the_list() {
        let mut s = state();
        for name in ["A", "B", "C"] {
            s.add_track(TrackKind::Audio, name.into());
        }
        s.move_track(0, 2);
        assert_eq!(names(&s), ["B", "C", "A"]);
        let steps = s.doc.revision();
        s.move_track(0, 3);
        s.move_track(1, 1);
        s.move_track(7, 0);
        assert_eq!(names(&s), ["B", "C", "A"]);
        assert_eq!(s.doc.revision(), steps, "no undo step for a move nowhere");
    }

    #[test]
    fn settings_that_change_nothing_are_not_undo_steps() {
        let mut s = state();
        s.add_track(TrackKind::Audio, "A".into());
        s.rename_track(0, "  ".into());
        assert_eq!(names(&s), ["A"]);

        s.set_track_input(0, 2, true);
        assert_eq!(
            s.track_rows()[0].audio_input.channels,
            InputChannels::Stereo(2)
        );
        let steps = s.doc.revision();
        s.set_track_input(0, 2, true);
        let monitor = s.track_rows()[0].audio_input.monitor == Monitoring::Auto;
        s.set_track_monitor_auto(0, monitor);
        s.set_track_midi_input(0, MidiInput::default());
        assert_eq!(s.doc.revision(), steps);

        s.set_track_monitor_auto(0, !monitor);
        assert_ne!(s.doc.revision(), steps);
    }

    #[test]
    fn rows_say_what_the_mixer_calls_their_strip_effect_and_send() {
        use crate::session_mixer::strip_id;
        let mut s = state();
        // The bus comes first in the list, but last among the strips.
        s.add_track(TrackKind::Bus, "Bus".into());
        s.add_track(TrackKind::Instrument, "Keys".into());
        let rows = s.track_rows();
        let (bus, keys) = (rows[0].id, rows[1].id);
        assert_eq!(rows[1].strip, Some(0));
        assert_eq!(rows[0].strip, Some(1));

        let effect = s.mixer.effects()[0].id.clone();
        for _ in 0..2 {
            assert!(s.mixer.add_insert(&mut s.doc, strip_id(keys), &effect));
        }
        assert!(s.mixer.add_send(&mut s.doc, strip_id(keys), strip_id(bus)));
        for group in [Group::Effects, Group::Sends] {
            s.arrange.open.insert((keys, group));
        }
        s.arrange.expanded.insert(keys);

        // The instrument comes first in the chain; the effects after it
        // count from 0, as the Mixer's inserts do.
        let rows = s.header_rows(1);
        let items = |kind| -> Vec<Option<usize>> {
            rows.iter()
                .filter(|r| r.name.kind == kind)
                .map(|r| r.item)
                .collect()
        };
        assert_eq!(items(LaneKind::Device), [Some(0), Some(1)]);
        assert_eq!(items(LaneKind::Send), [Some(0)]);
        assert_eq!(items(LaneKind::Volume), [None]);
    }

    #[test]
    fn device_headings_carry_their_device_and_bypass_it() {
        let mut s = state();
        s.add_track(TrackKind::Instrument, "Keys".into());
        s.set_lanes_expanded(0, true);
        let heading = |s: &AppState| {
            s.header_rows(0)
                .into_iter()
                .find(|r| r.device.is_some())
                .and_then(|r| r.device)
                .unwrap()
        };
        let synth = s.doc.project().tracks[0].devices[0].id;
        assert_eq!(heading(&s).id, synth);
        assert!(heading(&s).enabled);

        s.set_device_enabled(synth, false);
        assert!(!heading(&s).enabled);
        assert_eq!(
            s.doc.history().undo_label().as_deref(),
            Some("Bypass Device")
        );
        s.doc.undo().unwrap();
        assert!(heading(&s).enabled, "one undo step");
    }

    #[test]
    fn a_plugins_status_has_a_name_qml_can_tell_apart() {
        use daw_session::PluginStatus as S;
        let names = [
            (None, ""),
            (Some(S::Running), "running"),
            (Some(S::Crashed), "crashed"),
            (Some(S::Missing), "missing"),
            (Some(S::Waiting), "waiting"),
            (Some(S::Failed("no".into())), "failed"),
            (Some(S::NoLoader), "unavailable"),
            (Some(S::Loading), "loading"),
        ];
        for (status, name) in names {
            assert_eq!(status_name(status.as_ref()), name);
        }
    }

    #[test]
    fn a_samplers_sample_row_names_its_sampler() {
        let mut s = state();
        s.add_track(TrackKind::Instrument, "Drums".into());
        let track = s.doc.project().tracks[0].id;
        let device = daw_model::Device::new(
            "Sampler",
            daw_model::DeviceSource::Builtin {
                kind: "daw.sampler".into(),
            },
        );
        let id = device.id;
        let old = s.doc.project().tracks[0].devices[0].id;
        s.doc
            .execute(daw_model::commands::RemoveDevice::new(old))
            .unwrap();
        s.doc
            .execute(daw_model::commands::AddDevice {
                track,
                index: 0,
                device,
            })
            .unwrap();
        s.set_lanes_expanded(0, true);
        let samples = |s: &AppState| -> Vec<SampleRow> {
            s.header_rows(0)
                .into_iter()
                .filter_map(|r| r.sample)
                .collect()
        };
        // The Instrument group starts closed.
        let group = s
            .header_rows(0)
            .iter()
            .position(|r| r.device.is_some())
            .unwrap();
        s.set_row_open(0, group as i32, true);
        assert_eq!(
            samples(&s),
            [SampleRow {
                device: id,
                missing: false
            }]
        );
    }

    #[test]
    fn effects_and_sends_headings_count_what_is_there() {
        let mut s = state();
        s.add_track(TrackKind::Bus, "Verb".into());
        s.add_track(TrackKind::Instrument, "Keys".into());
        let keys = 1;
        let track = s.doc.project().tracks[keys].id;
        s.set_lanes_expanded(keys as i32, true);
        let counts = |s: &AppState| -> Vec<(Option<usize>, Option<usize>)> {
            let rows = s.header_rows(keys).into_iter();
            rows.filter(|r| r.count.is_some() || r.on.is_some())
                .map(|r| (r.on, r.count))
                .collect()
        };
        // Effects (the instrument is not one), then Sends.
        assert_eq!(counts(&s), [(Some(0), Some(0)), (None, Some(0))]);

        for (index, kind) in [(1, "daw.eq"), (2, "daw.delay")] {
            let device = daw_model::Device::new(
                kind,
                daw_model::DeviceSource::Builtin { kind: kind.into() },
            );
            let id = device.id;
            s.doc
                .execute(daw_model::commands::AddDevice {
                    track,
                    index,
                    device,
                })
                .unwrap();
            if index == 2 {
                s.set_device_enabled(id, false);
            }
        }
        s.sync();
        assert_eq!(counts(&s), [(Some(1), Some(2)), (None, Some(0))]);
    }

    #[test]
    fn an_effect_moves_to_another_effects_place() {
        let mut s = state();
        s.add_track(TrackKind::Instrument, "Keys".into());
        let track = s.doc.project().tracks[0].id;
        let mut ids = Vec::new();
        for (index, kind) in [(1, "daw.eq"), (2, "daw.delay"), (3, "daw.reverb")] {
            let device = daw_model::Device::new(
                kind,
                daw_model::DeviceSource::Builtin { kind: kind.into() },
            );
            ids.push(device.id);
            s.doc
                .execute(daw_model::commands::AddDevice {
                    track,
                    index,
                    device,
                })
                .unwrap();
        }
        let synth = s.doc.project().tracks[0].devices[0].id;
        let order = |s: &AppState| -> Vec<daw_model::DeviceId> {
            s.doc.project().tracks[0]
                .devices
                .iter()
                .map(|d| d.id)
                .collect()
        };
        let [eq, delay, reverb] = ids[..] else {
            unreachable!()
        };

        // Places count the effects alone: the instrument stays first.
        s.move_effect(reverb, 0);
        assert_eq!(order(&s), [synth, reverb, eq, delay]);
        s.doc.undo().unwrap();
        assert_eq!(order(&s), [synth, eq, delay, reverb], "one undo step");
        s.move_effect(eq, 9);
        assert_eq!(
            order(&s),
            [synth, delay, reverb, eq],
            "past the end is last"
        );
        s.move_effect(synth, 2);
        assert_eq!(order(&s)[0], synth, "the instrument doesn't move");
    }

    #[test]
    fn revealing_a_device_opens_the_rows_down_to_it() {
        let mut s = state();
        s.add_track(TrackKind::Instrument, "Keys".into());
        let (keys, master) = {
            let p = s.doc.project();
            (p.tracks[0].id, p.master.id)
        };
        let add = |s: &mut AppState, track, index| {
            let device = daw_model::Device::new(
                "EQ",
                daw_model::DeviceSource::Builtin {
                    kind: "daw.eq".into(),
                },
            );
            let id = device.id;
            s.doc
                .execute(daw_model::commands::AddDevice {
                    track,
                    index,
                    device,
                })
                .unwrap();
            id
        };
        let effect = add(&mut s, keys, 1);
        let on_master = add(&mut s, master, 0);
        let synth = s.doc.project().tracks[0].devices[0].id;
        // Open, its heading has its parameters under it.
        let opened = |rows: Vec<HeaderRow>, id| {
            rows.iter()
                .any(|r| r.open && r.device.as_ref().is_some_and(|d| d.id == id))
        };

        assert_eq!(s.reveal_device(effect), Some(0));
        assert!(opened(s.header_rows(0), effect));
        assert_eq!(s.arrange.selected_track, Some(keys));
        assert_eq!(s.reveal_device(synth), Some(0));
        assert!(opened(s.header_rows(0), synth));
        assert_eq!(s.reveal_device(on_master), Some(MASTER_ROW));
        assert!(opened(s.master_rows(), on_master));
        assert_eq!(s.reveal_device(daw_model::DeviceId::new()), None);
    }
}
