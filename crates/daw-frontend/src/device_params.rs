//! What a device's parameters are, without naming Qt: their ranges,
//! tapers, units and the controls that set them.
//!
//! Built-in devices describe theirs with [`BuiltinParams`]; a plugin's are
//! known once it is loaded (see [`LaneParams`](crate::lanes::LaneParams)).
//! Both are a [`ParamDesc`], so a parameter has one range, taper and unit
//! wherever it shows, and [`ParamDesc::scale`] is the one mapping between
//! values and slider or lane positions.
//!
//! The rows under a track set the parameters (see [`crate::lanes`]).

use daw_arrange::{LaneScale, ParamCatalog};
use daw_core::event::ParamId;
use daw_core::plugin::Steps;
use daw_devices::devices::sampler::SAMPLE;
use daw_devices::{ParamKind, ParamSpec, ParamUnit, Taper};
use daw_model::commands::{DeviceField, SetDevice};
use std::path::Path;
use std::time::Duration;

use daw_model::{Bundle, Device, DeviceId, DeviceSource, Document};

use crate::message::Message;

/// What kind of control a parameter gets.
#[derive(Clone, Debug, PartialEq)]
pub enum ParamControl {
    /// A slider over `min..=max`, logarithmic when `log`.
    Continuous { log: bool },
    /// Whole numbers: a spin box.
    Integer,
    /// Off (0) or on (1): a switch.
    Toggle,
    /// One of these labels, by index: a combo box. The labels are words
    /// of the device, which a front end shows in the user's language.
    Choice(Vec<String>),
    /// One of these, by index, like [`Choice`](Self::Choice), but they
    /// are names the user gave things (a sampler's files), shown as they
    /// are; and none of them is the one to go back to.
    Named(Vec<String>),
    /// Only these evenly spaced values from `min` to `max`, not whole
    /// numbers: a slider that stops at each (a plugin's stepped parameter).
    Steps(Steps),
}

/// One parameter of a device, as its row shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct ParamDesc {
    pub id: ParamId,
    pub name: String,
    pub min: f64,
    pub max: f64,
    pub default: f64,
    pub control: ParamControl,
    pub unit: ParamUnit,
    /// An automation lane may play it.
    pub automatable: bool,
}

impl ParamDesc {
    /// The description of a built-in device's parameter.
    pub fn from_spec(spec: &ParamSpec) -> Self {
        Self {
            id: spec.id,
            name: spec.name.to_owned(),
            min: spec.min,
            max: spec.max,
            default: spec.default,
            control: match spec.kind {
                ParamKind::Continuous => ParamControl::Continuous {
                    log: spec.taper == Taper::Log && spec.min > 0.0,
                },
                ParamKind::Integer => ParamControl::Integer,
                ParamKind::Toggle => ParamControl::Toggle,
                ParamKind::Choice(labels) => {
                    ParamControl::Choice(labels.iter().map(|l| (*l).to_owned()).collect())
                }
            },
            unit: spec.unit,
            automatable: spec.automatable,
        }
    }

    /// A plugin parameter: a plain linear slider, or for a stepped one a
    /// switch, a spin box or a slider that stops at each step, as
    /// `ParamInfo` says no more. A plugin source may refine the control and
    /// unit. The range is given low end first, whichever way round the
    /// plugin gave it.
    pub fn from_info(info: &daw_core::plugin::ParamInfo) -> Self {
        let (min, max) = Self::info_range(info);
        Self {
            id: info.id,
            name: info.name.clone(),
            min,
            max,
            default: info.default,
            control: Self::info_control(info),
            unit: ParamUnit::None,
            automatable: info.automatable,
        }
    }

    fn info_range(info: &daw_core::plugin::ParamInfo) -> (f64, f64) {
        (info.min.min(info.max), info.min.max(info.max))
    }

    /// The control for a plugin parameter's steps.
    fn info_control(info: &daw_core::plugin::ParamInfo) -> ParamControl {
        let (min, max) = Self::info_range(info);
        match info.steps {
            None => ParamControl::Continuous { log: false },
            Some(Steps(1)) if (min, max) == (0.0, 1.0) => ParamControl::Toggle,
            Some(s) if Steps::whole(min, max) == Some(s) => ParamControl::Integer,
            Some(s) => ParamControl::Steps(s),
        }
    }

    /// Whether this is what [`from_info`](Self::from_info) makes of `info`,
    /// without making it.
    pub fn describes(&self, info: &daw_core::plugin::ParamInfo) -> bool {
        self.id == info.id
            && self.name == info.name
            && (self.min, self.max) == Self::info_range(info)
            && self.default == info.default
            && self.automatable == info.automatable
            && self.control == Self::info_control(info)
    }

    /// Whether values can be placed along the range: it is finite and not
    /// empty. (A plugin may describe anything.)
    pub fn has_range(&self) -> bool {
        self.min.is_finite() && self.max.is_finite() && self.min < self.max
    }

    /// The values it takes, if only some: the whole numbers of an
    /// integer, toggle or choice, or a plugin's own steps.
    pub fn steps(&self) -> Option<Steps> {
        match self.control {
            ParamControl::Continuous { .. } => None,
            ParamControl::Steps(s) => Some(s),
            ParamControl::Integer
            | ParamControl::Toggle
            | ParamControl::Choice(_)
            | ParamControl::Named(_) => Steps::whole(self.min, self.max),
        }
    }

    fn is_discrete(&self) -> bool {
        !matches!(self.control, ParamControl::Continuous { .. })
    }

    /// Moving its control during playback can record a take: it is
    /// automatable and continuous (a step at a time would only click).
    pub fn records(&self) -> bool {
        self.automatable && !self.is_discrete()
    }

    /// Clamps to the range and puts discrete parameters on their steps.
    /// NaN becomes the default.
    pub fn sanitize(&self, value: f64) -> f64 {
        if value.is_nan() {
            return self.default;
        }
        let v = value.clamp(self.min.min(self.max), self.max.max(self.min));
        match self.steps() {
            Some(s) => s.snap(v, self.min, self.max),
            // A discrete parameter without steps has one value.
            None if self.is_discrete() => v.round(),
            None => v,
        }
    }

    /// How values map to a slider or an automation lane's height.
    pub fn scale(&self) -> LaneScale {
        LaneScale::Range {
            min: self.min,
            max: self.max,
            log: matches!(self.control, ParamControl::Continuous { log: true }),
            steps: self.steps(),
        }
    }

    /// A plain value as a slider position from 0 to 1.
    pub fn to_normalized(&self, value: f64) -> f64 {
        self.scale().to_norm(self.sanitize(value))
    }

    /// How far a recorded take of the parameter may stray from the hand:
    /// a thousandth of a slider's travel (at the bottom of a log taper,
    /// where its steps are finest).
    pub fn tolerance(&self) -> f64 {
        let t = if self.is_discrete() {
            // A whole step would round the thousandth away.
            (self.max - self.min).abs() * 1e-3
        } else {
            (self.scale().from_norm(1e-3) - self.min).abs()
        };
        if t.is_finite() && t > 0.0 { t } else { 1e-6 }
    }

    /// A slider position from 0 to 1 as a plain value.
    pub fn from_normalized(&self, position: f64) -> f64 {
        if position.is_nan() {
            return self.default;
        }
        self.sanitize(self.scale().from_norm(position))
    }

    /// How QML names the unit; it words the value with it.
    pub fn unit_name(&self) -> &'static str {
        match self.unit {
            ParamUnit::None => "",
            ParamUnit::Decibels => "dB",
            ParamUnit::Hertz => "Hz",
            ParamUnit::Milliseconds => "ms",
            ParamUnit::Percent => "percent",
            ParamUnit::Semitones => "semitones",
            ParamUnit::Cents => "cents",
            ParamUnit::Octaves => "octaves",
            ParamUnit::Ratio => "ratio",
            ParamUnit::Pan => "pan",
        }
    }

    /// The labels of a choice parameter, or the names of a named one;
    /// empty for other kinds.
    pub fn choices(&self) -> &[String] {
        match &self.control {
            ParamControl::Choice(labels) | ParamControl::Named(labels) => labels,
            _ => &[],
        }
    }

    /// The value a reset puts it back to: its default, unless it has
    /// none to speak of (see [`ParamControl::Named`]).
    pub fn reset_value(&self) -> Option<f64> {
        (!matches!(self.control, ParamControl::Named(_))).then_some(self.default)
    }

    /// Which of an option parameter's choices `value` is, counted from 0;
    /// `None` for another kind of control.
    pub fn choice_at(&self, value: f64) -> Option<usize> {
        let last = self.choices().len().checked_sub(1)?;
        let step = (self.sanitize(value) - self.min).round().max(0.0) as usize;
        Some(step.min(last))
    }

    /// Where on its scale an option parameter's choice `choice` is; `None`
    /// for another kind of control or a choice it does not have.
    pub fn choice_position(&self, choice: usize) -> Option<f64> {
        (choice < self.choices().len()).then(|| self.to_normalized(self.min + choice as f64))
    }

    /// How many steps a "steps" slider stops at past its first; 0 for
    /// other controls.
    pub fn step_count(&self) -> u32 {
        match self.control {
            ParamControl::Steps(s) => s.0,
            _ => 0,
        }
    }

    /// How QML names the kind of control: "continuous", "integer",
    /// "toggle", "choice", "named" or "steps".
    pub fn control_name(&self) -> &'static str {
        match self.control {
            ParamControl::Continuous { .. } => "continuous",
            ParamControl::Integer => "integer",
            ParamControl::Toggle => "toggle",
            ParamControl::Choice(_) => "choice",
            ParamControl::Named(_) => "named",
            ParamControl::Steps(_) => "steps",
        }
    }
}

/// The built-in devices of `daw-devices`.
#[derive(Debug, Default)]
pub struct BuiltinParams;

impl BuiltinParams {
    fn specs(device: &Device) -> &'static [ParamSpec] {
        match &device.source {
            DeviceSource::Builtin { kind } => daw_devices::param_specs(kind).unwrap_or(&[]),
            // Plugins describe their parameters once they are loaded.
            _ => &[],
        }
    }

    /// The specs in the order they show: a sampler's sample before the
    /// settings of how it plays. (The specs' own order is the saved one.)
    fn shown(device: &Device) -> Vec<&'static ParamSpec> {
        let mut specs: Vec<_> = Self::specs(device).iter().collect();
        if daw_session::is_sampler(device) {
            specs.sort_by_key(|s| s.id != SAMPLE);
        }
        specs
    }

    fn spec(device: &Device, param: ParamId) -> Option<&'static ParamSpec> {
        Self::specs(device).iter().find(|s| s.id == param)
    }

    /// One parameter of a built-in device.
    pub fn param(&self, device: &Device, param: ParamId) -> Option<ParamDesc> {
        Self::spec(device, param).map(|spec| Self::desc(device, spec))
    }

    /// `spec` as `device` has it: a sampler's Sample parameter chooses
    /// among the samples the sampler lists, by their files' names.
    fn desc(device: &Device, spec: &ParamSpec) -> ParamDesc {
        let desc = ParamDesc::from_spec(spec);
        if spec.id != SAMPLE || !daw_session::is_sampler(device) {
            return desc;
        }
        let samples = crate::sampler::samples(device);
        let names = crate::sampler::names(&samples);
        ParamDesc {
            // A scale needs two ends, also with one sample or none (a
            // value past the list plays its last sample).
            max: names.len().saturating_sub(1).max(1) as f64,
            // And a lane something to switch between.
            automatable: names.len() > 1,
            control: ParamControl::Named(names),
            ..desc
        }
    }

    /// The name of a parameter, for headers.
    pub fn name(&self, device: &Device, param: ParamId) -> Option<&'static str> {
        Self::spec(device, param).map(|s| s.name)
    }
}

impl ParamCatalog for BuiltinParams {
    fn listed(&self, device: &Device) -> Vec<ParamId> {
        Self::shown(device).iter().map(|s| s.id).collect()
    }

    fn can_automate(&self, device: &Device, param: ParamId) -> bool {
        self.param(device, param).is_none_or(|p| p.automatable)
    }

    fn automatable(&self, device: &Device) -> Vec<ParamId> {
        Self::shown(device)
            .into_iter()
            .map(|spec| Self::desc(device, spec))
            .filter(|p| p.automatable)
            .map(|p| p.id)
            .collect()
    }

    fn scale(&self, device: &Device, param: ParamId) -> Option<LaneScale> {
        self.param(device, param).map(|p| p.scale())
    }

    fn default_value(&self, device: &Device, param: ParamId) -> Option<f64> {
        Self::spec(device, param).map(|s| s.default)
    }

    fn is_instrument(&self, device: &Device) -> bool {
        crate::instrument::is_instrument(&device.source)
    }
}

/// Whether the sample `source`, as the project stores it, is not where
/// the project (in `bundle`, if saved) says it is.
pub(crate) fn sample_is_missing(source: &Path, bundle: Option<&Bundle>) -> bool {
    let path = match bundle {
        Some(b) => b.resolve(source),
        None => source.to_path_buf(),
    };
    !path.is_file()
}

/// Switches device `id` on, or off (bypassed: audio goes around it), as
/// an undo step of its own. Nothing for no such device, or one already so.
pub fn set_device_enabled(doc: &mut Document, id: DeviceId, on: bool) -> Result<(), Message> {
    let project = doc.project();
    let Some(device) = project
        .device_location(id)
        .and_then(|(t, i)| project.track(t)?.devices.get(i))
    else {
        return Ok(());
    };
    if device.enabled == on {
        return Ok(());
    }
    doc.seal();
    let r = doc.execute(SetDevice {
        id,
        field: DeviceField::Enabled(on),
    });
    doc.seal();
    r.map(|_| ()).map_err(Message::from)
}

/// How often a plugin's own values are read again while the document
/// changes (an undo, its editor's state stored) or the plugin is down.
pub(crate) const PLUGIN_REREAD: Duration = Duration::from_millis(500);

/// How many of a plugin's own values are read at most: each is a round
/// trip to its sandbox that the thread of the user interface waits for.
/// The rows read this many of those in sight (see
/// `AppState::read_plugin_values`).
pub(crate) const MAX_PLUGIN_READS: usize = 256;

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use daw_core::plugin::Steps;
    use daw_devices::devices::sampler::SAMPLE;
    use daw_model::commands::AddDevice;
    use daw_model::{Project, Track, TrackKind};

    use super::*;

    #[test]
    fn an_option_is_counted_from_the_bottom_of_its_scale() {
        // A scale that does not start at 0.
        let p = ParamDesc {
            id: 1,
            name: "Shape".into(),
            min: 2.0,
            max: 4.0,
            default: 2.0,
            control: ParamControl::Choice(vec!["a".into(), "b".into(), "c".into()]),
            unit: ParamUnit::None,
            automatable: true,
        };
        assert_eq!(p.choice_at(2.0), Some(0));
        assert_eq!(p.choice_at(3.4), Some(1));
        assert_eq!(p.choice_at(4.0), Some(2));
        assert_eq!(p.choice_at(-7.0), Some(0), "out of range");
        assert_eq!(p.choice_at(f64::NAN), p.choice_at(p.default));
        for choice in 0..3 {
            let at = p.choice_position(choice).unwrap();
            assert_eq!(p.choice_at(p.from_normalized(at)), Some(choice));
        }
        assert_eq!(p.choice_position(3), None);
        let slider = ParamDesc {
            control: ParamControl::Continuous { log: false },
            ..p
        };
        assert_eq!(slider.choice_at(3.0), None);
        assert_eq!(slider.choice_position(1), None);
    }

    /// An instrument track whose instrument is a sampler.
    fn sampler_rig() -> (Document, DeviceId) {
        let mut project = Project::new("Panel");
        let track = Track::new(TrackKind::Instrument, "Drums");
        let tid = track.id;
        project.tracks = vec![Arc::new(track)];
        let mut doc = Document::new(project);
        let kind = daw_devices::devices::sampler::INFO.id;
        let device = Device::new(kind, DeviceSource::Builtin { kind: kind.into() });
        let id = device.id;
        doc.execute(AddDevice {
            track: tid,
            index: 0,
            device,
        })
        .unwrap();
        doc.seal();
        (doc, id)
    }

    #[test]
    fn a_samplers_sample_parameter_is_a_choice_of_its_samples_and_comes_first() {
        use crate::sampler::{Slot, load};
        let (mut doc, id) = sampler_rig();
        let sample = |doc: &Document| {
            let d = doc.project().device(id).unwrap();
            (BuiltinParams.param(d, SAMPLE).unwrap(), d.clone())
        };
        let (none, d) = sample(&doc);
        assert_eq!(none.choices(), Vec::<String>::new());
        assert!(!none.automatable);
        assert_eq!(BuiltinParams.listed(&d)[0], SAMPLE);
        assert!(!BuiltinParams.automatable(&d).contains(&SAMPLE));

        load(&mut doc, id, Path::new("audio/kick.wav"), Slot::New).unwrap();
        let (one, _) = sample(&doc);
        assert_eq!(one.choices(), ["kick"]);
        assert!(!one.automatable, "nothing to switch between");

        load(&mut doc, id, Path::new("audio/snare drum.flac"), Slot::New).unwrap();
        let (two, d) = sample(&doc);
        assert_eq!(two.choices(), ["kick", "snare drum"]);
        assert_eq!((two.min, two.max, two.automatable), (0.0, 1.0, true));
        assert!(BuiltinParams.can_automate(&d, SAMPLE));
        assert_eq!(
            BuiltinParams.automatable(&d)[0],
            SAMPLE,
            "offered for a lane, in the order the rows show"
        );
        assert!(
            matches!(two.control, ParamControl::Named(_)) && two.control_name() == "named",
            "file names are shown as they are"
        );
        assert_eq!(two.reset_value(), None, "no sample is the default one");
        assert_eq!(
            two.choice_at(0.6),
            Some(1),
            "the nearest, as the sampler plays"
        );
    }

    #[test]
    fn take_tolerance_follows_the_range_and_taper() {
        let info = daw_core::plugin::ParamInfo {
            id: 1,
            name: "Cutoff".into(),
            min: 0.0,
            max: 2000.0,
            default: 0.0,
            automatable: true,
            steps: None,
        };
        let linear = ParamDesc::from_info(&info);
        assert_eq!(linear.tolerance(), 2.0);
        let mut log = linear.clone();
        log.min = 20.0;
        log.max = 20000.0;
        log.control = ParamControl::Continuous { log: true };
        // About 0.7% of the value at the bottom of the range.
        assert!(
            (log.tolerance() - 0.138).abs() < 1e-3,
            "{}",
            log.tolerance()
        );
        let mut flat = linear;
        flat.max = flat.min;
        assert!(flat.tolerance() > 0.0);
    }

    #[test]
    fn stepped_plugin_parameters_snap_to_their_steps() {
        let info = |min, max, steps: Option<u32>| daw_core::plugin::ParamInfo {
            id: 1,
            name: "Mode".into(),
            min,
            max,
            default: min,
            automatable: true,
            steps: steps.map(Steps),
        };
        let toggle = ParamDesc::from_info(&info(0.0, 1.0, Some(1)));
        assert_eq!(toggle.control, ParamControl::Toggle);
        assert_eq!(toggle.sanitize(0.7), 1.0);
        let modes = ParamDesc::from_info(&info(0.0, 3.0, Some(3)));
        assert_eq!(modes.control, ParamControl::Integer);
        assert_eq!(modes.from_normalized(0.4), 1.0);
        assert!(modes.scale().is_stepped());
        assert!(!modes.records(), "a step at a time would only click");
        // Five steps of a quarter: a slider that stops at each.
        let quarters = ParamDesc::from_info(&info(-1.0, 0.0, Some(4)));
        assert_eq!(quarters.control, ParamControl::Steps(Steps(4)));
        assert_eq!(quarters.control_name(), "steps");
        assert_eq!(quarters.sanitize(-0.3), -0.25);
        assert_eq!(quarters.from_normalized(0.5), -0.5);
        assert!(quarters.describes(&info(-1.0, 0.0, Some(4))));
        assert!(!quarters.describes(&info(-1.0, 0.0, None)));
        // No steps: continuous, as before.
        let smooth = ParamDesc::from_info(&info(0.0, 3.0, None));
        assert_eq!(smooth.control, ParamControl::Continuous { log: false });
        assert_eq!(smooth.sanitize(1.4), 1.4);
        assert!(!smooth.scale().is_stepped());
    }

    #[test]
    fn only_stepped_sliders_have_a_step_count() {
        let of = |max: f64, steps| {
            ParamDesc::from_info(&daw_core::plugin::ParamInfo {
                id: 1,
                name: "P".into(),
                min: 0.0,
                max,
                default: 0.0,
                steps,
                automatable: true,
            })
            .step_count()
        };
        assert_eq!(of(1.5, Some(Steps(3))), 3);
        assert_eq!(of(1.5, None), 0, "continuous");
        assert_eq!(of(8.0, Some(Steps(8))), 0, "whole numbers get a spin box");
    }
}
