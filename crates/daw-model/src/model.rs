//! The model tree: plain data, edited only through commands.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

use daw_core::event::ParamId;
use daw_core::level::FADER_FLOOR_DB;
use daw_core::plugin::PluginFormatKind;
use daw_core::time::{SampleTime, TickTime};
use serde::{Deserialize, Serialize};

use crate::error::ModelError;
use crate::id::{ClipId, DeviceId, LaneId, NoteUid, SendId, TrackId};
use crate::regions::{Instance, Region};
use crate::serde_util;

/// The whole document.
///
/// Tracks and clips sit behind `Arc`s so a [`crate::ProjectSnapshot`] shares
/// everything an edit didn't touch. Mutate them through `Arc::make_mut`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Project {
    /// Empty until the user names the project. The UI then shows the bundle's
    /// name, or a localised "Untitled" before the first save.
    pub name: String,
    /// Preferred sample rate; the engine may run at another one.
    pub sample_rate: u32,
    pub tempo: TempoData,
    /// The master bus. It is not part of `tracks` and can't be removed.
    pub master: Arc<Track>,
    /// Ordinary tracks and buses, in display order.
    pub tracks: Vec<Arc<Track>>,
    /// The linked regions (see [`crate::regions`]), in the order they
    /// were made. Shared like the tracks.
    #[serde(default)]
    pub regions: Vec<Arc<Region>>,
    /// The places regions are used on the timeline, sorted by start.
    /// Those inside another region are in that region.
    #[serde(default)]
    pub instances: Vec<Instance>,
}

impl Default for Project {
    fn default() -> Self {
        Self::new("")
    }
}

impl Project {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            sample_rate: 48_000,
            tempo: TempoData::default(),
            // Unnamed, so the UI can word it in the user's language.
            master: Arc::new(Track::new(TrackKind::Master, "")),
            tracks: Vec::new(),
            regions: Vec::new(),
            instances: Vec::new(),
        }
    }

    /// All tracks, master first.
    pub fn all_tracks(&self) -> impl Iterator<Item = &Arc<Track>> {
        std::iter::once(&self.master).chain(self.tracks.iter())
    }

    /// Every object ID in the project.
    pub fn all_ids(&self) -> impl Iterator<Item = uuid::Uuid> + '_ {
        let regions = self.regions.iter().flat_map(|r| r.ids());
        let instances = self.instances.iter().flat_map(|i| i.ids());
        self.all_tracks()
            .flat_map(|t| t.ids())
            .chain(regions)
            .chain(instances)
    }

    pub fn track_index(&self, id: TrackId) -> Option<usize> {
        self.tracks.iter().position(|t| t.id == id)
    }

    /// Looks up any track, including the master.
    pub fn track(&self, id: TrackId) -> Option<&Arc<Track>> {
        self.all_tracks().find(|t| t.id == id)
    }

    /// Mutable access to any track, including the master. Copies the track if
    /// a snapshot still shares it.
    pub fn track_mut(&mut self, id: TrackId) -> Result<&mut Track, ModelError> {
        let arc = if self.master.id == id {
            &mut self.master
        } else {
            self.tracks
                .iter_mut()
                .find(|t| t.id == id)
                .ok_or(ModelError::TrackNotFound(id))?
        };
        Ok(Arc::make_mut(arc))
    }

    /// Finds the track holding a clip.
    pub fn clip_location(&self, id: ClipId) -> Option<(TrackId, usize)> {
        self.all_tracks()
            .find_map(|t| t.clips.iter().position(|c| c.id == id).map(|i| (t.id, i)))
    }

    pub fn clip(&self, id: ClipId) -> Option<&Arc<Clip>> {
        let (track, index) = self.clip_location(id)?;
        self.track(track).map(|t| &t.clips[index])
    }

    pub fn clip_mut(&mut self, id: ClipId) -> Result<&mut Clip, ModelError> {
        let (track, index) = self.clip_location(id).ok_or(ModelError::ClipNotFound(id))?;
        Ok(Arc::make_mut(&mut self.track_mut(track)?.clips[index]))
    }

    pub fn device_location(&self, id: DeviceId) -> Option<(TrackId, usize)> {
        self.all_tracks()
            .find_map(|t| t.devices.iter().position(|d| d.id == id).map(|i| (t.id, i)))
    }

    /// The device `id`, on whichever track has it.
    pub fn device(&self, id: DeviceId) -> Option<&Device> {
        self.all_tracks()
            .find_map(|t| t.devices.iter().find(|d| d.id == id))
    }

    pub fn device_mut(&mut self, id: DeviceId) -> Result<&mut Device, ModelError> {
        let (track, index) = self
            .device_location(id)
            .ok_or(ModelError::DeviceNotFound(id))?;
        Ok(&mut self.track_mut(track)?.devices[index])
    }

    pub fn send_location(&self, id: SendId) -> Option<(TrackId, usize)> {
        self.all_tracks()
            .find_map(|t| t.sends.iter().position(|s| s.id == id).map(|i| (t.id, i)))
    }

    pub fn send_mut(&mut self, id: SendId) -> Result<&mut Send, ModelError> {
        let (track, index) = self.send_location(id).ok_or(ModelError::SendNotFound(id))?;
        Ok(&mut self.track_mut(track)?.sends[index])
    }

    pub fn lane_location(&self, id: LaneId) -> Option<(TrackId, usize)> {
        self.all_tracks().find_map(|t| {
            t.automation
                .iter()
                .position(|l| l.id == id)
                .map(|i| (t.id, i))
        })
    }

    pub fn lane_mut(&mut self, id: LaneId) -> Result<&mut AutomationLane, ModelError> {
        let (track, index) = self.lane_location(id).ok_or(ModelError::LaneNotFound(id))?;
        Ok(&mut self.track_mut(track)?.automation[index])
    }

    /// The routing graph: for each track, the tracks it sends audio to.
    fn routing_edges(&self) -> HashMap<TrackId, Vec<TrackId>> {
        self.all_tracks()
            .map(|t| {
                let output = match t.output {
                    TrackOutput::Master if t.kind == TrackKind::Master => None,
                    TrackOutput::Master => Some(self.master.id),
                    TrackOutput::Bus(b) => Some(b),
                };
                let targets = output.into_iter().chain(t.sends.iter().map(|s| s.target));
                (t.id, targets.collect())
            })
            .collect()
    }

    /// Whether audio could flow from `from` to `to` through outputs and sends.
    pub fn feeds(&self, from: TrackId, to: TrackId) -> bool {
        from == to || self.downstream(from).contains(&to)
    }

    /// Every track that audio from `from` reaches through outputs and sends,
    /// directly or through other tracks; `from` itself only if it loops.
    /// A bus can take `source` when it isn't `source` and its downstream set
    /// lacks `source`, so routing choices need one call per bus, not per pair.
    pub fn downstream(&self, from: TrackId) -> HashSet<TrackId> {
        let edges = self.routing_edges();
        let mut seen = HashSet::new();
        let mut stack: Vec<TrackId> = edges.get(&from).into_iter().flatten().copied().collect();
        while let Some(t) = stack.pop() {
            if seen.insert(t) {
                stack.extend(edges.get(&t).into_iter().flatten().copied());
            }
        }
        seen
    }

    /// Whether `target` can receive audio from `source` (as its output or a
    /// send) without creating a loop.
    pub fn can_route(&self, source: TrackId, target: TrackId) -> Result<(), ModelError> {
        let Some(t) = self.track(target) else {
            return Err(ModelError::TrackNotFound(target));
        };
        if !matches!(t.kind, TrackKind::Bus | TrackKind::Master) {
            return Err(ModelError::Invalid(format!("track {target} is not a bus")));
        }
        if source == target || self.feeds(target, source) {
            return Err(ModelError::Invalid(format!(
                "routing {source} to {target} would create a loop"
            )));
        }
        Ok(())
    }

    /// Checks referential integrity: unique IDs, valid routing with no loops,
    /// clip types that match their tracks, automation targets that exist,
    /// and the rules of linked regions.
    /// Every command keeps this true, and loading a file checks it.
    pub fn validate(&self) -> Result<(), ModelError> {
        let bad = |msg: String| Err(ModelError::Invalid(msg));
        if self.master.kind != TrackKind::Master {
            return bad("master track has the wrong kind".into());
        }
        self.tempo.validate()?;
        self.check_unique_ids()?;
        for t in self.all_tracks() {
            if t.kind == TrackKind::Master && t.id != self.master.id {
                return bad(format!("track {} is a second master", t.id));
            }
            t.check()?;
        }
        for t in self.all_tracks() {
            if let TrackOutput::Bus(b) = t.output {
                if t.kind == TrackKind::Master {
                    return bad("master track can't route to a bus".into());
                }
                self.check_target(t.id, b)?;
            }
            for s in &t.sends {
                self.check_target(t.id, s.target)?;
            }
        }
        if has_cycle(&self.routing_edges()) {
            return bad("routing loop between tracks".into());
        }
        self.check_regions()
    }

    /// Checks that no two objects share an ID.
    pub(crate) fn check_unique_ids(&self) -> Result<(), ModelError> {
        let mut ids = HashSet::new();
        match self.all_ids().find(|id| !ids.insert(*id)) {
            Some(dup) => Err(invalid(format!("duplicate id {dup}"))),
            None => Ok(()),
        }
    }

    fn check_target(&self, source: TrackId, target: TrackId) -> Result<(), ModelError> {
        match self.track(target) {
            Some(t) if matches!(t.kind, TrackKind::Bus | TrackKind::Master) => Ok(()),
            Some(_) => Err(ModelError::Invalid(format!(
                "track {source} routes to {target}, which is not a bus"
            ))),
            None => Err(ModelError::TrackNotFound(target)),
        }
    }
}

fn has_cycle(edges: &HashMap<TrackId, Vec<TrackId>>) -> bool {
    // Iterative three-colour DFS: a grey node reached again closes a loop.
    #[derive(Copy, Clone, PartialEq)]
    enum Mark {
        Grey,
        Black,
    }
    let mut marks: HashMap<TrackId, Mark> = HashMap::new();
    for &root in edges.keys() {
        if marks.contains_key(&root) {
            continue;
        }
        let mut stack = vec![(root, 0usize)];
        marks.insert(root, Mark::Grey);
        while let Some((node, i)) = stack.pop() {
            let next = edges.get(&node).and_then(|e| e.get(i)).copied();
            match next {
                None => {
                    marks.insert(node, Mark::Black);
                }
                Some(n) => {
                    stack.push((node, i + 1));
                    match marks.get(&n) {
                        Some(Mark::Grey) => return true,
                        Some(Mark::Black) => {}
                        None => {
                            marks.insert(n, Mark::Grey);
                            stack.push((n, 0));
                        }
                    }
                }
            }
        }
    }
    false
}

pub(crate) fn invalid(msg: impl Into<String>) -> ModelError {
    ModelError::Invalid(msg.into())
}

pub(crate) fn check_finite(v: f64, what: &str) -> Result<(), ModelError> {
    if v.is_finite() {
        Ok(())
    } else {
        Err(invalid(format!("{what} must be finite")))
    }
}

/// The last tick anything in a project may be at or last for: about 18
/// years at 120 BPM. A project file can hold any 64-bit number; held to
/// this, positions and lengths add up far inside an `i64`, and with the
/// tempo held to [`TempoData::BPM_RANGE`] so do their sample positions.
pub const MAX_PROJECT_TICK: TickTime = TickTime(1 << 40);

/// The furthest into its file an audio clip may start, in samples.
pub const MAX_AUDIO_OFFSET: SampleTime = SampleTime(1 << 48);

/// Checks `t` is within `0..=`[`MAX_PROJECT_TICK`].
pub fn check_tick(t: TickTime, what: &str) -> Result<(), ModelError> {
    if (0..=MAX_PROJECT_TICK.0).contains(&t.0) {
        Ok(())
    } else {
        Err(invalid(format!("{what} is out of range")))
    }
}

/// Checks a length in ticks: positive and no more than
/// [`MAX_PROJECT_TICK`].
pub fn check_length(t: TickTime, what: &str) -> Result<(), ModelError> {
    if t.0 > 0 {
        check_tick(t, what)
    } else {
        Err(invalid(format!("{what} must be positive")))
    }
}

/// Checks where an audio clip starts in its file: within
/// `0..=`[`MAX_AUDIO_OFFSET`].
pub fn check_audio_offset(offset: SampleTime) -> Result<(), ModelError> {
    if (0..=MAX_AUDIO_OFFSET.0).contains(&offset.0) {
        Ok(())
    } else {
        Err(invalid("audio offset is out of range"))
    }
}

pub(crate) fn check_points(points: &[AutomationPoint]) -> Result<(), ModelError> {
    let range = -MAX_PROJECT_TICK.0..=MAX_PROJECT_TICK.0;
    if points.iter().any(|p| !range.contains(&p.tick.0)) {
        return Err(invalid("automation point is out of range"));
    }
    if points.windows(2).any(|w| w[0].tick >= w[1].tick) {
        return Err(invalid(
            "automation points must be strictly increasing in time",
        ));
    }
    if points
        .iter()
        .any(|p| !p.value.is_finite() || !p.curve.is_finite())
    {
        return Err(invalid("automation values must be finite"));
    }
    Ok(())
}

/// Tempo and meter changes. The engine builds a `daw_core::time::TempoMap`
/// from this.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TempoData {
    /// Sorted by tick; the first point is at tick 0.
    pub tempos: Vec<TempoPoint>,
    /// Sorted by tick; the first one is at tick 0.
    pub meters: Vec<MeterPoint>,
}

impl Default for TempoData {
    fn default() -> Self {
        Self {
            tempos: vec![TempoPoint {
                tick: TickTime(0),
                bpm: 120.0,
                ramp: false,
            }],
            meters: vec![MeterPoint {
                tick: TickTime(0),
                numerator: 4,
                denominator: 4,
            }],
        }
    }
}

impl TempoData {
    pub fn validate(&self) -> Result<(), ModelError> {
        let bad = |m: &str| Err(ModelError::Invalid(m.into()));
        if self.tempos.first().map(|p| p.tick) != Some(TickTime(0)) {
            return bad("tempo map must start at tick 0");
        }
        if self.meters.first().map(|p| p.tick) != Some(TickTime(0)) {
            return bad("meter map must start at tick 0");
        }
        if self.tempos.windows(2).any(|w| w[0].tick >= w[1].tick)
            || self.meters.windows(2).any(|w| w[0].tick >= w[1].tick)
        {
            return bad("tempo and meter points must be strictly increasing");
        }
        // Increasing from 0, so the last ones are the furthest.
        let last = [
            self.tempos.last().map(|p| p.tick),
            self.meters.last().map(|m| m.tick),
        ];
        if last.into_iter().flatten().any(|t| t > MAX_PROJECT_TICK) {
            return bad("tempo or meter point is out of range");
        }
        if self
            .tempos
            .iter()
            .any(|p| !Self::BPM_RANGE.contains(&p.bpm))
        {
            return bad("tempo is out of range");
        }
        if self
            .meters
            .iter()
            .any(|m| m.numerator == 0 || !m.denominator.is_power_of_two())
        {
            return bad("bad time signature");
        }
        Ok(())
    }

    /// The tempos a project may hold: far wider than the UI offers, and
    /// narrow enough that no position turns into a sample count an `i64`
    /// cannot hold.
    pub const BPM_RANGE: std::ops::RangeInclusive<f64> = 1.0..=100_000.0;

    /// Slowest and fastest tempo the UI offers.
    pub const MIN_BPM: f64 = 20.0;
    pub const MAX_BPM: f64 = 999.0;
    /// Smallest and largest time signature numerator the UI offers.
    pub const MIN_NUMERATOR: u8 = 1;
    pub const MAX_NUMERATOR: u8 = 32;
    /// Largest time signature denominator the UI offers (a 1/32 note).
    pub const MAX_DENOMINATOR: u8 = 32;

    /// The time signature denominators the UI offers, smallest first: the
    /// powers of two up to [`MAX_DENOMINATOR`](Self::MAX_DENOMINATOR),
    /// which are the ones [`with_meter_at`](Self::with_meter_at) keeps as
    /// given.
    pub fn denominators() -> impl Iterator<Item = u8> {
        (0..u8::BITS)
            .map(|power| 1 << power)
            .take_while(|d| *d <= Self::MAX_DENOMINATOR)
    }

    /// The tempo point in effect at `tick`: the last one at or before it.
    pub fn tempo_index_at(&self, tick: TickTime) -> usize {
        self.tempos
            .iter()
            .rposition(|p| p.tick <= tick)
            .unwrap_or(0)
    }

    /// The time signature point in effect at `tick`.
    pub fn meter_index_at(&self, tick: TickTime) -> usize {
        self.meters
            .iter()
            .rposition(|m| m.tick <= tick)
            .unwrap_or(0)
    }

    /// The tempo of the point in effect at `tick` (where a ramp starts, for
    /// a ramp).
    pub fn bpm_at(&self, tick: TickTime) -> f64 {
        self.tempos
            .get(self.tempo_index_at(tick))
            .map_or(120.0, |p| p.bpm)
    }

    /// The time signature in effect at `tick`, as (numerator, denominator).
    pub fn meter_at(&self, tick: TickTime) -> (u8, u8) {
        self.meters
            .get(self.meter_index_at(tick))
            .map_or((4, 4), |m| (m.numerator, m.denominator))
    }

    /// This map with the tempo in effect at `tick` set to `bpm`, clamped to
    /// [`MIN_BPM`](Self::MIN_BPM)..=[`MAX_BPM`](Self::MAX_BPM). Every
    /// position stays in ticks, so clips keep their bar and beat.
    pub fn with_bpm_at(&self, tick: TickTime, bpm: f64) -> Self {
        let mut out = self.clone();
        let bpm = if bpm.is_finite() { bpm } else { 120.0 };
        let i = out.tempo_index_at(tick);
        if let Some(p) = out.tempos.get_mut(i) {
            p.bpm = bpm.clamp(Self::MIN_BPM, Self::MAX_BPM);
        }
        out
    }

    /// This map with the time signature in effect at `tick` set to
    /// `numerator`/`denominator`. The numerator is clamped to
    /// [`MIN_NUMERATOR`](Self::MIN_NUMERATOR)..=
    /// [`MAX_NUMERATOR`](Self::MAX_NUMERATOR); the denominator is
    /// rounded down to a power of two from 1 to
    /// [`MAX_DENOMINATOR`](Self::MAX_DENOMINATOR).
    pub fn with_meter_at(&self, tick: TickTime, numerator: u8, denominator: u8) -> Self {
        let mut out = self.clone();
        let denominator = denominator.clamp(1, Self::MAX_DENOMINATOR);
        let denominator = 1 << (7 - denominator.leading_zeros().min(7));
        let i = out.meter_index_at(tick);
        if let Some(m) = out.meters.get_mut(i) {
            m.numerator = numerator.clamp(Self::MIN_NUMERATOR, Self::MAX_NUMERATOR);
            m.denominator = denominator;
        }
        out
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TempoPoint {
    pub tick: TickTime,
    pub bpm: f64,
    /// Ramp linearly to the next point instead of jumping.
    #[serde(default)]
    pub ramp: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MeterPoint {
    pub tick: TickTime,
    pub numerator: u8,
    pub denominator: u8,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrackKind {
    Audio,
    Instrument,
    Bus,
    Master,
}

impl TrackKind {
    /// Whether a track of this kind holds audio clips.
    pub fn takes_clips(self) -> bool {
        self == TrackKind::Audio
    }

    /// Whether a track of this kind holds notes.
    pub fn takes_notes(self) -> bool {
        self == TrackKind::Instrument
    }

    /// Whether a track of this kind can be armed and recorded onto.
    pub fn records(self) -> bool {
        matches!(self, TrackKind::Audio | TrackKind::Instrument)
    }
}

/// Where a track's output goes.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrackOutput {
    /// The master bus (for the master itself: the hardware output).
    Master,
    Bus(TrackId),
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Color(pub u8, pub u8, pub u8);

/// Which live MIDI an instrument track listens to.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct MidiInput {
    /// The source's port name (`client:port`, as the audio system lists
    /// it). `None` takes every input.
    #[serde(default)]
    pub device: Option<String>,
    /// MIDI channel, 0 to 15. `None` takes every channel.
    #[serde(default)]
    pub channel: Option<u8>,
}

impl MidiInput {
    /// Whether an event on `channel` passes the channel filter.
    pub fn accepts_channel(&self, channel: u8) -> bool {
        self.channel.is_none_or(|c| c == channel)
    }
}

/// Which hardware inputs an audio track records, counted from 0.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InputChannels {
    /// One input, recorded as a mono file.
    Mono(u16),
    /// Two neighbouring inputs from this one on, recorded as a stereo file.
    Stereo(u16),
}

impl InputChannels {
    /// The first input used.
    pub fn first(self) -> u16 {
        match self {
            Self::Mono(c) | Self::Stereo(c) => c,
        }
    }

    /// How many inputs are used, which is the channel count of a take.
    pub fn count(self) -> u16 {
        match self {
            Self::Mono(_) => 1,
            Self::Stereo(_) => 2,
        }
    }
}

impl Default for InputChannels {
    fn default() -> Self {
        Self::Mono(0)
    }
}

/// When an audio track plays its input through.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Monitoring {
    /// Never. The default, so arming a track with a built-in microphone
    /// next to the speakers doesn't howl.
    #[default]
    Off,
    /// While the track is armed, except during playback that isn't
    /// recording, so takes can be played back.
    Auto,
}

/// What an audio track records from and how it monitors it.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct AudioInput {
    pub channels: InputChannels,
    pub monitor: Monitoring,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Track {
    pub id: TrackId,
    pub kind: TrackKind,
    pub name: String,
    #[serde(default)]
    pub color: Option<Color>,
    /// Fader gain in dB.
    pub volume_db: f64,
    /// -1 (left) to 1 (right).
    pub pan: f64,
    pub mute: bool,
    pub solo: bool,
    /// Armed for recording: the Record action records onto it.
    #[serde(default)]
    pub armed: bool,
    /// What an audio track records. Other kinds ignore it.
    #[serde(default)]
    pub audio_input: AudioInput,
    /// The live MIDI an instrument track takes.
    #[serde(default)]
    pub midi_input: MidiInput,
    pub output: TrackOutput,
    /// The audio clips of an audio track, sorted by start tick.
    #[serde(default)]
    pub clips: Vec<Arc<Clip>>,
    /// The notes of an instrument track, at song positions, sorted by
    /// start, then key, then id. Commands reach them through
    /// [`NoteHome::Track`](crate::NoteHome). Shared like the clips, so
    /// that a copy of the track for an edit elsewhere on it, or for the
    /// engine's snapshot, does not copy them.
    #[serde(default)]
    pub notes: Arc<Vec<Note>>,
    /// Processing order: first device runs first.
    #[serde(default)]
    pub devices: Vec<Device>,
    #[serde(default)]
    pub sends: Vec<Send>,
    #[serde(default)]
    pub automation: Vec<AutomationLane>,
}

impl Track {
    pub fn new(kind: TrackKind, name: impl Into<String>) -> Self {
        Self {
            id: TrackId::new(),
            kind,
            name: name.into(),
            color: None,
            volume_db: 0.0,
            pan: 0.0,
            mute: false,
            solo: false,
            armed: false,
            midi_input: MidiInput::default(),
            audio_input: AudioInput::default(),
            output: TrackOutput::Master,
            clips: Vec::new(),
            notes: Arc::default(),
            devices: Vec::new(),
            sends: Vec::new(),
            automation: Vec::new(),
        }
    }

    /// Checks everything about the track that doesn't depend on other
    /// tracks: value ranges, sorted clips and notes on a track of their
    /// kind, and automation lanes that target this track's own sends and
    /// devices.
    pub fn check(&self) -> Result<(), ModelError> {
        let bad = |msg: String| Err(ModelError::Invalid(msg));
        check_finite(self.volume_db, "volume")?;
        if !(-1.0..=1.0).contains(&self.pan) {
            return bad(format!("track {} pan out of range", self.id));
        }
        if self.midi_input.channel.is_some_and(|c| c > 15) {
            return bad(format!("track {} MIDI channel out of range", self.id));
        }
        if self.armed && !self.kind.records() {
            return bad(format!("track {} can't record", self.id));
        }
        if !self.clips.is_sorted_by_key(|c| c.start) {
            return bad(format!("clips on track {} are not sorted", self.id));
        }
        if !self.clips.is_empty() && !self.kind.takes_clips() {
            return bad(format!("track {} can't hold clips", self.id));
        }
        for c in &self.clips {
            c.check()?;
        }
        if !self.notes.is_empty() && !self.kind.takes_notes() {
            return bad(format!("track {} can't hold notes", self.id));
        }
        crate::notes::check_stored(&self.notes, None, format_args!("on track {}", self.id))?;
        for d in &self.devices {
            if d.params.values().any(|v| !v.is_finite()) {
                return bad(format!("device {} has a non-finite parameter", d.id));
            }
        }
        for s in &self.sends {
            check_finite(s.level_db, "send level")?;
        }
        let mut lane_targets = HashSet::new();
        for l in &self.automation {
            let ok = self.has_target(l.target);
            if !ok {
                return bad(format!("lane {} targets something not on its track", l.id));
            }
            if !lane_targets.insert(l.target) {
                return bad(format!("track {} has two lanes for one target", self.id));
            }
            check_points(&l.points)?;
        }
        Ok(())
    }

    /// Whether `target` is something on this track: its fader or pan, one
    /// of its sends or a parameter of one of its devices.
    pub fn has_target(&self, target: AutomationTarget) -> bool {
        match target {
            AutomationTarget::Volume | AutomationTarget::Pan => true,
            AutomationTarget::SendLevel { send } => self.sends.iter().any(|x| x.id == send),
            AutomationTarget::DeviceParam { device, .. } => {
                self.devices.iter().any(|x| x.id == device)
            }
        }
    }

    /// The lane that automates `target`; a track has at most one.
    pub fn lane_for(&self, target: AutomationTarget) -> Option<&AutomationLane> {
        self.automation.iter().find(|l| l.target == target)
    }

    /// Every object ID in the track, including its notes'.
    pub fn ids(&self) -> impl Iterator<Item = uuid::Uuid> + '_ {
        std::iter::once(self.id.0)
            .chain(self.clips.iter().map(|c| c.id.0))
            .chain(self.notes.iter().map(|n| n.id.0))
            .chain(self.devices.iter().map(|d| d.id.0))
            .chain(self.sends.iter().map(|s| s.id.0))
            .chain(self.automation.iter().map(|l| l.id.0))
    }

    /// Where a clip starting at `start` belongs to keep `clips` sorted.
    pub(crate) fn clip_insert_index(&self, start: TickTime) -> usize {
        self.clips.partition_point(|c| c.start <= start)
    }
}

/// A stretch of an audio file on an audio track's timeline.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Clip {
    pub id: ClipId,
    pub name: String,
    /// Position on the timeline.
    pub start: TickTime,
    pub length: TickTime,
    #[serde(default)]
    pub muted: bool,
    /// The file it plays: relative to the bundle root, for example
    /// `audio/take1.wav`. Absolute paths are allowed for files left outside
    /// the bundle.
    pub source: PathBuf,
    /// Where playback starts inside the file.
    pub offset: SampleTime,
    pub gain_db: f64,
    /// Fades at the clip's start and end. Their lengths may add up to more
    /// than the clip after a trim; playback then shortens both in proportion.
    #[serde(default)]
    pub fade_in: Fade,
    #[serde(default)]
    pub fade_out: Fade,
}

impl Clip {
    /// Checks the clip's own values: a position and a length in range, a
    /// source and sound values.
    pub fn check(&self) -> Result<(), ModelError> {
        check_tick(self.start, "clip start")?;
        check_length(self.length, "clip length")?;
        if self.source.as_os_str().is_empty() {
            return Err(invalid("audio clip needs a source file"));
        }
        check_finite(self.gain_db, "clip gain")?;
        check_audio_offset(self.offset)?;
        check_tick(self.fade_in.length, "fade length")?;
        check_tick(self.fade_out.length, "fade length")?;
        Ok(())
    }

    /// A clip playing `source` from `offset` at unity gain without fades.
    pub fn new(
        name: impl Into<String>,
        start: TickTime,
        length: TickTime,
        source: impl Into<PathBuf>,
        offset: SampleTime,
    ) -> Self {
        Self {
            id: ClipId::new(),
            name: name.into(),
            start,
            length,
            muted: false,
            source: source.into(),
            offset,
            gain_db: 0.0,
            fade_in: Fade::default(),
            fade_out: Fade::default(),
        }
    }
}

/// A fade at one end of an audio clip. A zero length means no fade.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Fade {
    pub length: TickTime,
    pub shape: FadeShape,
}

impl Fade {
    pub fn new(length: TickTime, shape: FadeShape) -> Self {
        Self { length, shape }
    }

    pub fn is_none(&self) -> bool {
        self.length.0 <= 0
    }
}

/// Shortens a clip's fade-in and fade-out lengths in proportion so they fit
/// its `length` together. Works in any unit (ticks, samples).
pub fn fit_fades(fade_in: i64, fade_out: i64, length: i64) -> (i64, i64) {
    let (fi, fo, len) = (fade_in.max(0), fade_out.max(0), length.max(0));
    let sum = i128::from(fi) + i128::from(fo);
    if sum <= i128::from(len) {
        return (fi, fo);
    }
    let fi_fit = (i128::from(fi) * i128::from(len) / sum) as i64;
    (fi_fit, len - fi_fit)
}

/// How a fade's gain rises from silence to full level.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FadeShape {
    /// Gain rises in a straight line.
    #[default]
    Linear,
    /// Quarter sine: two overlapping clips fading in and out keep a constant
    /// power, the usual crossfade.
    EqualPower,
    /// Raised cosine: slow at both ends.
    SCurve,
}

impl FadeShape {
    pub const ALL: [FadeShape; 3] = [Self::Linear, Self::EqualPower, Self::SCurve];

    /// Gain at `x` through a fade-in, `x` from 0 (silent) to 1 (full).
    /// A fade-out uses the same curve backwards. Doesn't allocate.
    pub fn gain(self, x: f32) -> f32 {
        let x = x.clamp(0.0, 1.0);
        match self {
            Self::Linear => x,
            Self::EqualPower => (x * std::f32::consts::FRAC_PI_2).sin(),
            Self::SCurve => 0.5 - 0.5 * (x * std::f32::consts::PI).cos(),
        }
    }
}

/// The longest spelling or IPA text of a [`Lyric`], in bytes: a syllable
/// is a few letters, and a note with a whole line on it still fits.
pub const MAX_LYRIC_BYTES: usize = 256;

/// The words of a note, for an instrument that sings: a spelling and what
/// is sung. Both are typed by the user and neither is made from the other.
///
/// Most notes have no words, and notes are copied on every edit, so a
/// lyric costs a note one pointer, and nothing more while it is empty.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "Words", into = "Words")]
pub struct Lyric(Option<Box<Words>>);

/// A [`Lyric`] as a file holds it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Words {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    text: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    ipa: String,
}

impl From<Words> for Lyric {
    fn from(words: Words) -> Self {
        Self::new(words.text, words.ipa)
    }
}

impl From<Lyric> for Words {
    fn from(lyric: Lyric) -> Self {
        lyric.0.map(|words| *words).unwrap_or_default()
    }
}

impl Lyric {
    pub fn new(text: impl Into<String>, ipa: impl Into<String>) -> Self {
        let words = Words {
            text: text.into(),
            ipa: ipa.into(),
        };
        // One form for "no words", so that equal lyrics compare equal.
        let any = !(words.text.is_empty() && words.ipa.is_empty());
        Self(any.then(|| Box::new(words)))
    }

    /// The spelling shown on the note, such as "Glo".
    pub fn text(&self) -> &str {
        self.0.as_ref().map_or("", |words| &words.text)
    }

    /// What is sung, in the International Phonetic Alphabet, such as "glɔ".
    /// A lyric without it is shown and not sung.
    pub fn ipa(&self) -> &str {
        self.0.as_ref().map_or("", |words| &words.ipa)
    }

    /// Whether the note has no words at all.
    pub fn is_empty(&self) -> bool {
        self.0.is_none()
    }

    /// The lyric nearest to what was typed or pasted that a note can
    /// hold (see [`check`](Self::check)): each text as one line, without
    /// white space around it, and cut where it gets too long. The cut is
    /// between characters, not between letters: the last letter can lose
    /// a mark that follows it.
    pub fn fitting(text: &str, ipa: &str) -> Self {
        Self::new(fit(text), fit(ipa))
    }

    /// Checks that each text is short, is one line of text and has no
    /// white space around it (so none is only white space). Characters
    /// that shape text without showing, such as joiners and direction
    /// marks, are let through: some scripts need them.
    pub fn check(&self) -> Result<(), ModelError> {
        for text in [self.text(), self.ipa()] {
            if text.len() > MAX_LYRIC_BYTES {
                return Err(invalid("lyric is too long"));
            }
            if text.chars().any(breaks_a_line) {
                return Err(invalid("lyric holds a control character"));
            }
            if text.trim() != text {
                return Err(invalid("lyric has white space around it"));
            }
        }
        Ok(())
    }
}

/// One text of [`Lyric::fitting`].
fn fit(text: &str) -> String {
    let line = |c: char| if breaks_a_line(c) { ' ' } else { c };
    let line: String = text.chars().map(line).collect();
    let line = line.trim();
    let mut end = line.len().min(MAX_LYRIC_BYTES);
    while !line.is_char_boundary(end) {
        end -= 1;
    }
    line[..end].trim_end().to_owned()
}

/// Whether `c` is a control character or one of Unicode's two line
/// breaks that are not.
fn breaks_a_line(c: char) -> bool {
    c.is_control() || matches!(c, '\u{2028}' | '\u{2029}')
}

/// A note of an instrument track.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Note {
    pub id: NoteUid,
    pub start: TickTime,
    pub length: TickTime,
    pub channel: u8,
    pub key: u8,
    /// 0 to 1.
    pub velocity: f64,
    /// Kept and shown, but not played.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub muted: bool,
    /// Its words. They belong to the note: they move, copy, paste and
    /// repeat with it, and an instrument that does not sing leaves them
    /// alone. A syllable starts once: of a split note the first part has
    /// it, and notes glued into one are sung on the first one's.
    #[serde(default, skip_serializing_if = "Lyric::is_empty")]
    pub lyric: Lyric,
}

impl Note {
    /// Checks key, channel and velocity ranges, a positive length and the
    /// lyric.
    pub fn check(&self) -> Result<(), ModelError> {
        if self.key > 127 || self.channel > 15 {
            return Err(invalid("note key or channel out of range"));
        }
        check_tick(self.start, "note start")?;
        check_length(self.length, "note length")?;
        if !(0.0..=1.0).contains(&self.velocity) {
            return Err(invalid("velocity must be within 0..1"));
        }
        self.lyric.check()
    }

    pub fn new(start: TickTime, length: TickTime, key: u8, velocity: f64) -> Self {
        Self {
            id: NoteUid::new(),
            start,
            length,
            channel: 0,
            key,
            velocity,
            muted: false,
            lyric: Lyric::default(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Device {
    pub id: DeviceId,
    pub name: String,
    pub enabled: bool,
    pub source: DeviceSource,
    /// Parameter values (plain, not normalized) that differ from the
    /// device's defaults.
    #[serde(default)]
    pub params: BTreeMap<ParamId, f64>,
    /// Opaque state from the plugin's own save function. Stored as base64.
    #[serde(default)]
    pub state: Option<StateBlob>,
}

impl Device {
    pub fn new(name: impl Into<String>, source: DeviceSource) -> Self {
        Self {
            id: DeviceId::new(),
            name: name.into(),
            enabled: true,
            source,
            params: BTreeMap::new(),
            state: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum DeviceSource {
    /// One of our own devices, by catalog ID (see `daw-devices`).
    Builtin { kind: String },
    /// A plugin, by `PluginDescriptor::format` and `PluginDescriptor::id`.
    Plugin {
        format: PluginFormatKind,
        id: String,
    },
}

/// Opaque plugin state. Shared so copying a track doesn't copy it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct StateBlob(#[serde(with = "serde_util::base64_bytes")] pub Arc<[u8]>);

impl From<Vec<u8>> for StateBlob {
    fn from(v: Vec<u8>) -> Self {
        Self(v.into())
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Send {
    pub id: SendId,
    /// A bus or the master.
    pub target: TrackId,
    pub level_db: f64,
    /// Tap the signal before the fader instead of after it.
    pub pre_fader: bool,
}

impl Send {
    pub fn new(target: TrackId) -> Self {
        Self {
            id: SendId::new(),
            target,
            level_db: 0.0,
            pre_fader: false,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AutomationTarget {
    Volume,
    Pan,
    SendLevel { send: SendId },
    DeviceParam { device: DeviceId, param: ParamId },
}

impl AutomationTarget {
    /// Whether the target is a level in dB (volume, send level).
    pub fn is_level(self) -> bool {
        matches!(self, Self::Volume | Self::SendLevel { .. })
    }

    /// The lowest value ramps on this target pass through. Level lanes ramp
    /// from [`FADER_FLOOR_DB`] up: a ramp between silence (or any lower
    /// level) and a louder level plays from there, as the arrange view draws
    /// it, instead of spending most of its length far below hearing. Other
    /// targets ramp over their whole range.
    pub fn ramp_floor(self) -> f64 {
        if self.is_level() {
            FADER_FLOOR_DB
        } else {
            f64::NEG_INFINITY
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AutomationLane {
    pub id: LaneId,
    pub target: AutomationTarget,
    pub enabled: bool,
    /// Sorted by tick, at most one point per tick.
    pub points: Vec<AutomationPoint>,
}

impl AutomationLane {
    pub fn new(target: AutomationTarget) -> Self {
        Self {
            id: LaneId::new(),
            target,
            enabled: true,
            points: Vec::new(),
        }
    }

    /// The lane's value at `tick`: the first point's value before it, the
    /// last one's after it, and in between the segment's shape (see
    /// [`AutomationPoint::shape`]). `None` without points.
    pub fn value_at(&self, tick: TickTime) -> Option<f64> {
        let (i, p) = self.point_before(tick)?;
        match self.points.get(i + 1) {
            // Between `p` and the next point (not before the first).
            Some(next) if p.tick <= tick => {
                let x = (tick.0 - p.tick.0) as f64 / (next.tick.0 - p.tick.0) as f64;
                Some(p.towards(next.value, x, self.target.ramp_floor()))
            }
            _ => Some(p.value),
        }
    }

    /// The lane's value at `tick` if every point holds its value until the
    /// next, as a lane of a parameter that takes only some values plays:
    /// the value of the last point at or before `tick`, the first point's
    /// before it. `None` without points.
    pub fn held_at(&self, tick: TickTime) -> Option<f64> {
        self.point_before(tick).map(|(_, p)| p.value)
    }

    /// The last point at or before `tick` and its index, or the first point
    /// if all are after it. `None` without points.
    fn point_before(&self, tick: TickTime) -> Option<(usize, &AutomationPoint)> {
        let i = self
            .points
            .partition_point(|p| p.tick <= tick)
            .saturating_sub(1);
        Some((i, self.points.get(i)?))
    }
}

/// The strongest bend [`AutomationPoint::curve`] is played with; larger
/// values count as this.
pub const MAX_CURVE: f64 = 4.0;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AutomationPoint {
    pub tick: TickTime,
    /// In the target's own unit (dB, pan position, plain param value).
    pub value: f64,
    /// Shape of the segment to the next point: 0 is linear, negative bends
    /// toward the start value, positive toward the end value, and
    /// `f64::INFINITY` is not allowed. Use `step` for a jump.
    #[serde(default)]
    pub curve: f64,
    /// Hold this value until the next point, then jump.
    #[serde(default)]
    pub step: bool,
}

impl AutomationPoint {
    /// A point starting a straight segment.
    pub fn new(tick: TickTime, value: f64) -> Self {
        Self {
            tick,
            value,
            curve: 0.0,
            step: false,
        }
    }

    /// How far the segment from this point has moved toward the next
    /// point's value, `x` (0 to 1) of the way along it: `x` raised to
    /// `2^-curve`, so 0 is a straight line, positive curves rise early and
    /// negative ones late. `curve` is clamped to [`MAX_CURVE`]. A step
    /// stays at 0 until the end.
    pub fn shape(&self, x: f64) -> f64 {
        let x = x.clamp(0.0, 1.0);
        if self.step {
            return if x >= 1.0 { 1.0 } else { 0.0 };
        }
        let c = self.curve.clamp(-MAX_CURVE, MAX_CURVE);
        if c == 0.0 { x } else { x.powf((-c).exp2()) }
    }

    /// The value `x` (0 to 1) of the way from this point to the next one,
    /// whose value is `next`. Between the points both ends count as at
    /// least `floor` (see [`AutomationTarget::ramp_floor`]), unless both
    /// are below it.
    pub fn towards(&self, next: f64, x: f64, floor: f64) -> f64 {
        let s = self.shape(x);
        if s <= 0.0 && x < 1.0 {
            return self.value;
        }
        if x >= 1.0 {
            return next;
        }
        let floor = floor.min(self.value.max(next));
        let (a, b) = (self.value.max(floor), next.max(floor));
        a + (b - a) * s
    }
}
