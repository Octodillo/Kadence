//! Automation lanes: their value ranges, the targets a lane can have, and
//! the arrange view's lane rows under its tracks. Point editing and drawing
//! are the [`lane_editor`](crate::lane_editor)'s, shared with other views.

use std::sync::Arc;

use daw_core::event::ParamId;
use daw_core::level::{FADER_FLOOR_DB, FADER_MAX_DB, stored_db};
use daw_core::plugin::{Stepped, Steps};
use daw_core::time::TickTime;
use daw_model::commands::{AddLane, LaneField, RemoveLane, SetLane};
use daw_model::{
    AutomationLane, AutomationPoint, AutomationTarget, Device, Document, LaneId, Project, Track,
    TrackId,
};

use crate::lane_editor::{LaneFrame, LaneGrid, lane_of};
use crate::rows::Group;
use crate::scene::Rect;
use crate::{Arrange, Button, Hit, Menu, Outcome, Pointer, Reach};

/// How a lane maps its target's values to heights.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum LaneScale {
    /// A level in dB from `floor` to `max`, linear in dB; the bottom is
    /// silence ([`daw_core::level::SILENCE_DB`]).
    Db { floor: f64, max: f64 },
    /// Plain values from `min` to `max`. `log` spaces them logarithmically
    /// (`min` must be positive). A parameter with `steps` (a switch, a
    /// list, whole numbers) takes only those values, and its lane holds
    /// each point's value until the next instead of ramping.
    Range {
        min: f64,
        max: f64,
        log: bool,
        steps: Option<Steps>,
    },
}

impl LaneScale {
    pub const LEVEL: Self = Self::Db {
        floor: FADER_FLOOR_DB,
        max: FADER_MAX_DB,
    };
    pub const PAN: Self = Self::Range {
        min: -1.0,
        max: 1.0,
        log: false,
        steps: None,
    };
    pub const UNIT: Self = Self::Range {
        min: 0.0,
        max: 1.0,
        log: false,
        steps: None,
    };

    /// Whether its target takes only some values, so its lane holds
    /// between points (see [`Range`](Self::Range)).
    pub fn is_stepped(self) -> bool {
        matches!(self, Self::Range { steps: Some(_), .. })
    }

    /// Whether heights are proportional to values (in dB for levels), so
    /// a straight ramp is a straight line.
    pub fn is_linear(self) -> bool {
        !matches!(self, Self::Range { log: true, .. })
    }

    /// The value nearest `v` that its target takes: `v` itself unless it is
    /// [stepped](Self::is_stepped). (A point may sit between steps, drawn
    /// before its parameter was known to be stepped.)
    pub fn snap(self, v: f64) -> f64 {
        match self {
            Self::Range {
                min,
                max,
                steps: Some(s),
                ..
            } => Stepped::new(s, min, max).snap(v),
            _ => v,
        }
    }

    /// What `lane`, drawn along this scale, plays at `tick`: holding each
    /// point's value, on its step, if [stepped](Self::is_stepped), else
    /// along each segment's shape. `None` without points.
    pub fn lane_value(self, lane: &AutomationLane, tick: TickTime) -> Option<f64> {
        if self.is_stepped() {
            lane.held_at(tick).map(|v| self.snap(v))
        } else {
            lane.value_at(tick)
        }
    }

    /// `v` as a height from 0 (bottom) to 1 (top).
    pub fn to_norm(self, v: f64) -> f64 {
        let n = match self {
            Self::Db { floor, max } => {
                if v <= floor {
                    0.0
                } else {
                    (v - floor) / (max - floor)
                }
            }
            Self::Range { min, max, log, .. } => {
                if log && min > 0.0 && max > min {
                    (v.max(min) / min).ln() / (max / min).ln()
                } else if max > min {
                    (v - min) / (max - min)
                } else {
                    0.0
                }
            }
        };
        if n.is_finite() {
            n.clamp(0.0, 1.0)
        } else {
            0.0
        }
    }

    /// `v` if it is on the scale, else the nearest value that is. Unlike a
    /// trip through `to_norm` and `from_norm`, a value on the scale comes
    /// back exactly. On a level scale the bottom and anything that is not
    /// above it, a NaN included, is silence ([`stored_db`]).
    pub fn clamp(self, v: f64) -> f64 {
        match self {
            Self::Db { floor, max } => stored_db(v, floor, max),
            Self::Range { min, max, .. } if max > min => self.snap(v.clamp(min, max)),
            Self::Range { min, .. } => min,
        }
    }

    /// The value at height `n` (0 to 1). On a level scale a height that
    /// rounds to the bottom, or is no number, is silence ([`stored_db`]).
    pub fn from_norm(self, n: f64) -> f64 {
        let n = n.clamp(0.0, 1.0);
        match self {
            Self::Db { floor, max } => {
                // Whole hundredths of a dB, as the mixer shows them. A height
                // that rounds to the bottom is the bottom: silence.
                let db = ((floor + n * (max - floor)) * 100.0).round() / 100.0;
                stored_db(db, floor, max)
            }
            Self::Range {
                min,
                max,
                log,
                steps,
            } => {
                let v = if log && min > 0.0 && max > min {
                    min * (max / min).powf(n)
                } else {
                    min + n * (max - min)
                };
                match steps {
                    Some(s) => s.snap(v, min, max),
                    None => v,
                }
            }
        }
    }
}

/// What a front end knows about device parameters: which ones can be
/// automated and their ranges. Built-in devices and plugins describe their
/// parameters differently, so the arrange view asks through this.
pub trait ParamCatalog: Send + Sync {
    /// The parameters of `device` to offer a new lane for, in display
    /// order. (A lane can exist for one that is not offered.)
    fn automatable(&self, device: &Device) -> Vec<ParamId>;
    /// Every parameter of `device` to show a control for, in display
    /// order: the automatable ones, and those a plugin does not let a host
    /// automate, which a row can still set.
    fn listed(&self, device: &Device) -> Vec<ParamId> {
        self.automatable(device)
    }
    /// Whether a lane may automate `param` of `device`.
    fn can_automate(&self, _device: &Device, _param: ParamId) -> bool {
        true
    }
    /// The range of one parameter, if `device` has it.
    fn scale(&self, device: &Device, param: ParamId) -> Option<LaneScale>;
    /// The value a parameter has when the document doesn't store one: the
    /// device's own, or its default.
    fn default_value(&self, device: &Device, param: ParamId) -> Option<f64>;
    /// Whether `device`, first in an instrument track's chain, is the
    /// track's instrument rather than an effect.
    fn is_instrument(&self, device: &Device) -> bool;
    /// Changes whenever `automatable` may answer differently for a device
    /// it answered before (a plugin loaded and described its parameters),
    /// so rows made from it are made again.
    fn revision(&self) -> u64 {
        0
    }
}

impl std::fmt::Debug for dyn ParamCatalog {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ParamCatalog")
    }
}

/// Shapes the context menu gives a segment.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum PointShape {
    Linear,
    /// Hold, then jump at the next point.
    Step,
    /// Starts slowly and speeds up toward the next value.
    SlowStart,
    /// Moves quickly at first and settles into the next value.
    FastStart,
}

impl PointShape {
    const BEND: f64 = 1.5;

    /// The shape of the segment after `p`.
    pub fn of(p: &AutomationPoint) -> Self {
        if p.step {
            Self::Step
        } else if p.curve < 0.0 {
            Self::SlowStart
        } else if p.curve > 0.0 {
            Self::FastStart
        } else {
            Self::Linear
        }
    }

    pub(crate) fn apply(self, p: &mut AutomationPoint) {
        (p.step, p.curve) = match self {
            Self::Linear => (false, 0.0),
            Self::Step => (true, 0.0),
            Self::SlowStart => (false, -Self::BEND),
            Self::FastStart => (false, Self::BEND),
        };
    }
}

/// How `target` on `track` maps to heights; device parameters by `params`.
/// `None` for a device parameter nothing describes (no catalog, or the
/// catalog doesn't know it: its plugin is not loaded), whose real range is
/// unknown.
pub fn target_scale(
    params: Option<&Arc<dyn ParamCatalog>>,
    track: &Track,
    target: AutomationTarget,
) -> Option<LaneScale> {
    match target {
        AutomationTarget::Volume | AutomationTarget::SendLevel { .. } => Some(LaneScale::LEVEL),
        AutomationTarget::Pan => Some(LaneScale::PAN),
        AutomationTarget::DeviceParam { device, param } => track
            .devices
            .iter()
            .find(|d| d.id == device)
            .and_then(|d| params?.scale(d, param)),
    }
}

/// How `target` on `track` is drawn: along its [`target_scale`], or a plain
/// 0 to 1 scale where that is unknown.
pub fn lane_scale(
    params: Option<&Arc<dyn ParamCatalog>>,
    track: &Track,
    target: AutomationTarget,
) -> LaneScale {
    target_scale(params, track, target).unwrap_or(LaneScale::UNIT)
}

/// The value `target` has when no lane plays: the fader, pan knob, send
/// level or device parameter as set.
pub fn static_value(
    params: Option<&Arc<dyn ParamCatalog>>,
    track: &Track,
    target: AutomationTarget,
) -> f64 {
    match target {
        AutomationTarget::Volume => track.volume_db,
        AutomationTarget::Pan => track.pan,
        AutomationTarget::SendLevel { send } => track
            .sends
            .iter()
            .find(|s| s.id == send)
            .map_or(0.0, |s| s.level_db),
        AutomationTarget::DeviceParam { device, param } => {
            let Some(d) = track.devices.iter().find(|d| d.id == device) else {
                return 0.0;
            };
            d.params
                .get(&param)
                .copied()
                .or_else(|| params?.default_value(d, param))
                .unwrap_or(0.0)
        }
    }
}

/// The arrange view's lanes: drawn in the rows under each expanded track
/// (see [`Arrange::lane_rows`]) and edited by its
/// [`LaneEditor`](crate::lane_editor::LaneEditor).
impl Arrange {
    // -----------------------------------------------------------------------
    // Lanes: ranges, values and geometry

    /// The rectangle lane row `index` of track row `row` covers.
    pub fn lane_rect(&self, row: usize, index: usize) -> Rect {
        Rect::new(0.0, self.lane_y(row, index), self.width, self.lane_height)
    }

    /// The frame of lane row `index` of track row `row`, for `target`.
    pub(crate) fn frame_at(
        &self,
        track: &Track,
        row: usize,
        index: usize,
        target: AutomationTarget,
    ) -> LaneFrame {
        LaneFrame::new(
            self.view,
            self.lane_rect(row, index),
            target_scale(self.params.as_ref(), track, target),
        )
    }

    /// The grid lane edits snap to.
    pub fn lane_grid(&self, project: &Project) -> LaneGrid {
        LaneGrid {
            snap: self.snap,
            meter: self.meter(project),
        }
    }

    /// The frame `lane` is drawn in, if it shows.
    pub fn lane_frame(&self, project: &Project, lane: LaneId) -> Option<LaneFrame> {
        let (t, l) = lane_of(project, lane)?;
        let row = project.tracks.iter().position(|x| x.id == t.id)?;
        let index = self
            .lane_rows(row)
            .iter()
            .position(|r| r.lane == Some(lane))?;
        Some(self.frame_at(t, row, index, l.target))
    }

    /// The automation part of [`hit`](Self::hit): `y` is below the clips of
    /// track row `row`.
    pub(crate) fn lane_hit(
        &self,
        track: &Track,
        row: usize,
        x: f64,
        y: f64,
        tick: TickTime,
        reach: Reach,
    ) -> Hit {
        let index = ((y - self.lane_y(row, 0)) / self.lane_height)
            .floor()
            .max(0.0) as usize;
        let lane = self
            .lane_rows(row)
            .get(index)
            .and_then(|r| r.lane_in(track));
        let point = lane.and_then(|l| {
            self.frame_at(track, row, index, l.target)
                .point_at(l, x, y, reach)
        });
        Hit::Automation {
            track: track.id,
            row,
            index,
            lane: lane.map(|l| l.id),
            tick,
            point,
        }
    }

    /// A press on a lane row (see [`press`](Self::press)).
    pub(crate) fn press_lane(&mut self, doc: &mut Document, p: Pointer, hit: Hit) -> Outcome {
        let Hit::Automation {
            track,
            row,
            index,
            lane,
            point,
            ..
        } = hit
        else {
            return Outcome::default();
        };
        self.selected_track = Some(track);
        self.selection.clear();
        let menu = p.button == Button::Right;
        // A plain click beside a control without a lane starts automating
        // it: the lane is added, and the press goes on to add its first
        // point.
        let lane = lane.or_else(|| {
            let starts = p.button == Button::Left && !p.alt && !p.ctrl;
            let target = self
                .lane_rows(row)
                .get(index)?
                .target()
                .filter(|&t| starts && self.takes_lane(doc.project(), track, t))?;
            self.new_lane(doc, track, target).ok()
        });
        // A row without a lane (a group, or a control nothing automates
        // yet) has no menu.
        let Some(lane) = lane else {
            self.lanes.clear_selection();
            return Outcome::view();
        };
        // A hit lane's track is expanded, so its frame is there.
        let project = doc.project();
        let Some(frame) = self.lane_frame(project, lane) else {
            return Outcome::view();
        };
        let grid = self.lane_grid(project);
        // A lane that can't be edited has no point menu: the press says why.
        let menu = menu && frame.editable();
        let o = self.lanes.press(doc, &frame, &grid, p, lane, point);
        let shape = self.lanes.menu_shape(doc.project(), &frame, point);
        Outcome {
            context_menu: menu.then_some(Menu::Points(shape)),
            ..o
        }
    }

    // -----------------------------------------------------------------------
    // Commands on lanes and points

    /// Deletes the selected automation points. Unlike calling the lane
    /// editor directly, this also ends a clip drag in progress.
    pub fn delete_points(&mut self, doc: &mut Document) -> Outcome {
        self.end_drag(doc);
        let frame = self.selected_frame(doc.project());
        self.lanes.delete_points(doc, frame.as_ref())
    }

    /// Gives the segments after the selected points `shape`. Unlike calling
    /// the lane editor directly, this also ends a clip drag in progress.
    pub fn set_point_shape(&mut self, doc: &mut Document, shape: PointShape) -> Outcome {
        self.end_drag(doc);
        let frame = self.selected_frame(doc.project());
        self.lanes.set_point_shape(doc, frame.as_ref(), shape)
    }

    /// The shape of the segment after the first selected point, for the
    /// point menu to check; `None` where shapes don't apply (see
    /// [`LaneEditor::selected_shape`](crate::LaneEditor::selected_shape)).
    pub fn point_shape(&self, project: &Project) -> Option<PointShape> {
        let frame = self.lane_frame(project, self.lanes.selected_lane()?);
        self.lanes.selected_shape(project, frame.as_ref())
    }

    /// The frame of the lane points are selected on, if it shows.
    pub(crate) fn selected_frame(&mut self, project: &Project) -> Option<LaneFrame> {
        self.relayout(project);
        self.lane_frame(project, self.lanes.selected_lane()?)
    }

    /// Whether `target` on `track` may have a lane: not a parameter its
    /// plugin does not let a host automate, which has a control only.
    fn takes_lane(&self, project: &Project, track: TrackId, target: AutomationTarget) -> bool {
        let AutomationTarget::DeviceParam { device, param } = target else {
            return true;
        };
        let (Some(catalog), Some(t)) = (&self.params, project.track(track)) else {
            return true;
        };
        t.devices
            .iter()
            .find(|d| d.id == device)
            .is_none_or(|d| catalog.can_automate(d, param))
    }

    /// Adds an empty lane for `target` on `track`, as its own undo step.
    /// The callers ask `takes_lane` first.
    fn new_lane(
        &mut self,
        doc: &mut Document,
        track: TrackId,
        target: AutomationTarget,
    ) -> Result<LaneId, daw_model::ModelError> {
        let lane = AutomationLane::new(target);
        let id = lane.id;
        doc.seal();
        let r = doc.execute(AddLane { track, lane });
        doc.seal();
        self.relayout(doc.project());
        r.map(|_| id)
    }

    /// Adds a lane for `target` on `track` and shows the track's rows.
    /// The lane starts with no points, so the control keeps its value
    /// until one is added.
    pub fn add_lane(
        &mut self,
        doc: &mut Document,
        track: TrackId,
        target: AutomationTarget,
    ) -> Outcome {
        self.end_drag(doc);
        if !self.takes_lane(doc.project(), track, target) {
            return Outcome::default();
        }
        self.expanded.insert(track);
        Outcome::from_result(self.new_lane(doc, track, target).map(|_| ()))
    }

    pub fn remove_lane(&mut self, doc: &mut Document, lane: LaneId) -> Outcome {
        self.end_drag(doc);
        self.lanes.forget_lanes(|l| l == lane);
        let r = doc.execute(RemoveLane::new(lane)).map(|_| ());
        doc.seal();
        self.relayout(doc.project());
        Outcome::from_result(r)
    }

    /// Turns a lane on (it plays) or off (the control keeps its own value).
    pub fn set_lane_enabled(&mut self, doc: &mut Document, lane: LaneId, on: bool) -> Outcome {
        self.end_drag(doc);
        if lane_of(doc.project(), lane).is_some_and(|(_, l)| l.enabled == on) {
            return Outcome::default();
        }
        doc.seal();
        let r = doc
            .execute(SetLane {
                id: lane,
                field: LaneField::Enabled(on),
            })
            .map(|_| ());
        doc.seal();
        Outcome::from_result(r)
    }

    /// Opens or closes a group among a track's rows. Closing it puts away
    /// the controls in it that no lane automates.
    pub fn set_group_open(
        &mut self,
        project: &Project,
        track: TrackId,
        group: Group,
        on: bool,
    ) -> Outcome {
        let changed = if on {
            self.open.insert((track, group))
        } else {
            self.open.remove(&(track, group))
        };
        self.relayout(project);
        self.clamp_scroll(project);
        if changed {
            Outcome::view()
        } else {
            Outcome::default()
        }
    }

    /// Shows or hides a track's rows; the master's too, where a view lists
    /// it. Nothing for a track the project does not have.
    pub fn set_expanded(&mut self, project: &Project, track: TrackId, on: bool) -> Outcome {
        if project.track(track).is_none() {
            return Outcome::default();
        }
        let changed = if on {
            self.expanded.insert(track)
        } else {
            self.expanded.remove(&track)
        };
        if !on {
            self.lanes
                .forget_lanes(|l| project.lane_location(l).is_some_and(|(t, _)| t == track));
        }
        self.relayout(project);
        self.clamp_scroll(project);
        if changed {
            Outcome::view()
        } else {
            Outcome::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use daw_core::level::SILENCE_DB;

    #[test]
    fn scales_round_trip() {
        for s in [LaneScale::LEVEL, LaneScale::PAN, LaneScale::UNIT] {
            for n in [0.1, 0.25, 0.5, 0.9, 1.0] {
                let v = s.from_norm(n);
                assert!((s.to_norm(v) - n).abs() < 1e-3, "{s:?} {n}");
            }
        }
        assert_eq!(LaneScale::LEVEL.from_norm(0.0), SILENCE_DB);
        // A height that rounds to the bottom is the bottom, not a point
        // stored at the floor, which would play as a very quiet level.
        assert_eq!(LaneScale::LEVEL.from_norm(6e-5), SILENCE_DB);
        assert_eq!(LaneScale::LEVEL.from_norm(f64::NAN), SILENCE_DB);
        assert_eq!(LaneScale::LEVEL.from_norm(1e-3), -59.93);
        assert_eq!(LaneScale::LEVEL.from_norm(1.0), FADER_MAX_DB);
        // On the scale a level is what a fader stores: silence at the
        // bottom and under it, and for no number at all.
        assert_eq!(LaneScale::LEVEL.clamp(FADER_FLOOR_DB), SILENCE_DB);
        assert_eq!(LaneScale::LEVEL.clamp(-59.5), -59.5);
        assert_eq!(LaneScale::LEVEL.clamp(20.0), FADER_MAX_DB);
        assert_eq!(LaneScale::LEVEL.clamp(f64::NAN), SILENCE_DB);
        assert_eq!(LaneScale::LEVEL.to_norm(SILENCE_DB), 0.0);
        let log = LaneScale::Range {
            min: 20.0,
            max: 20000.0,
            log: true,
            steps: None,
        };
        assert!((log.from_norm(0.5) - 632.46).abs() < 0.1);
        assert_eq!(log.to_norm(0.0), 0.0);
        let steps = LaneScale::Range {
            min: 0.0,
            max: 3.0,
            log: false,
            steps: Some(Steps(3)),
        };
        assert_eq!(steps.from_norm(0.4), 1.0);
        assert!(steps.is_stepped() && !LaneScale::UNIT.is_stepped());
        // Steps of a half.
        let halves = LaneScale::Range {
            min: -1.0,
            max: 1.0,
            log: false,
            steps: Some(Steps(4)),
        };
        assert_eq!(halves.from_norm(0.6), 0.0);
        assert_eq!(halves.from_norm(0.7), 0.5);
    }

    #[test]
    fn lanes_of_stepped_targets_hold_between_points() {
        let mut lane = AutomationLane::new(AutomationTarget::Pan);
        lane.points = vec![
            AutomationPoint::new(TickTime(100), 0.0),
            AutomationPoint::new(TickTime(200), 2.0),
        ];
        let stepped = LaneScale::Range {
            min: 0.0,
            max: 3.0,
            log: false,
            steps: Some(Steps(3)),
        };
        let smooth = LaneScale::UNIT;
        let at = |s: LaneScale, t| s.lane_value(&lane, TickTime(t));
        assert_eq!(at(smooth, 150), Some(1.0));
        assert_eq!(at(stepped, 150), Some(0.0));
        assert_eq!(at(stepped, 50), Some(0.0), "before the first point");
        assert_eq!(at(stepped, 200), Some(2.0));
        assert_eq!(at(stepped, 900), Some(2.0), "after the last");
        assert_eq!(
            stepped.lane_value(&AutomationLane::new(AutomationTarget::Pan), TickTime(0)),
            None
        );
        // A point between steps plays, and shows, on the nearest one.
        lane.points[1].value = 1.6;
        assert_eq!(stepped.lane_value(&lane, TickTime(200)), Some(2.0));
        assert_eq!(stepped.snap(1.4), 1.0);
        assert_eq!(smooth.snap(0.4), 0.4);
    }
}
