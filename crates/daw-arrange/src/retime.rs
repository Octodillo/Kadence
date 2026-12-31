//! Edits of a stretch of the song on every track at once.
//!
//! A [`Retime`] takes out what lies in a stretch of time and moves what
//! comes after it, on all tracks together: emptying a stretch, closing it
//! up (Delete Time) and opening a gap (Insert Time) are the same edit with
//! other numbers. What "lies in" the stretch depends on what a thing is:
//!
//! - A note is there when it starts there, however long it sounds, and an
//!   automation point when it is there. A lane gets a point on an edge
//!   that its line crosses, so it plays before and after the stretch what
//!   it played.
//! - An audio clip is cut at the edges of the stretch: the part inside
//!   goes, the parts before and after stay, each with its outer fade.
//! - A box of a linked region goes when all of it is inside. One that
//!   lies across an edge cannot be cut, so an edit that moves things
//!   refuses, and one that only empties the stretch leaves it alone.
//!
//! Notes, clips, points and boxes that start at or after the end of the
//! stretch then move by the same amount, the master track's automation
//! included. What marks time rather than content stays: the loop and the
//! playhead (the session's), and the tempo and time signature changes of a
//! song that has any (the app edits one tempo and one time signature).

use std::sync::Arc;

use daw_core::time::{SampleTime, TickTime};
use daw_model::commands::{
    AddClip, ClipField, EditNotes, EditRegions, LaneField, MoveClip, RegionEdit, RemoveClip,
    RemoveNotes, SetClip, SetLane,
};
use daw_model::{
    AutomationLane, AutomationPoint, Clip, ClipId, Command, Fade, MAX_CURVE, Note, NoteHome,
    Project, Track,
};

use crate::commands::TrimClip;
use crate::{Env, Refusal};

/// Takes out what lies in `from..to` and moves what starts at or after
/// `to` by `dt` ticks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Retime {
    from: TickTime,
    to: TickTime,
    dt: i64,
}

impl Retime {
    /// Empties the stretch; nothing moves.
    pub fn clear(from: TickTime, to: TickTime) -> Self {
        Self { from, to, dt: 0 }
    }

    /// Takes the stretch out of the song: what came after it follows on
    /// from its start.
    pub fn close(from: TickTime, to: TickTime) -> Self {
        let dt = from.0 - to.0;
        Self { from, to, dt }
    }

    /// Opens a gap of `length` at `at`: clips there are cut in two, and
    /// what starts at or after it moves on.
    pub fn open(at: TickTime, length: TickTime) -> Self {
        Self {
            from: at,
            to: at,
            dt: length.0,
        }
    }

    /// The commands of the edit, for `project` as it is: run them in
    /// order as the one step `label`. Empty when there is nothing in the
    /// way and nothing to move. `rate` gives the sample rate of a clip's
    /// file, and is asked only for clips cut at the end of the stretch.
    /// `held` says whether a lane of a track plays each point's value
    /// until the next (a parameter that takes only some values), whatever
    /// the points say.
    pub fn edits(
        &self,
        project: &Project,
        env: &Env,
        label: &str,
        mut rate: impl FnMut(&Clip) -> f64,
        held: impl Fn(&Track, &AutomationLane) -> bool,
    ) -> Result<Vec<Box<dyn Command>>, Refusal> {
        let mut edits = Vec::new();
        for track in project.all_tracks() {
            self.notes(track, &mut edits);
            for clip in &track.clips {
                self.clip(track, clip, env, &mut rate, &mut edits);
            }
            for lane in &track.automation {
                edits.extend(self.lane(lane, held(track, lane)));
            }
        }
        edits.extend(self.boxes(project, label)?);
        Ok(edits)
    }

    fn moved(&self, t: TickTime) -> TickTime {
        TickTime(t.0.saturating_add(self.dt))
    }

    fn notes(&self, track: &Track, edits: &mut Vec<Box<dyn Command>>) {
        let home = NoteHome::Track(track.id);
        let inside = track.notes.iter().filter(|n| self.holds(n.start));
        let gone: Vec<_> = inside.map(|n| n.id).collect();
        if !gone.is_empty() {
            edits.push(Box::new(RemoveNotes::new(home, gone)));
        }
        let after = track.notes.iter().filter(|n| n.start >= self.to);
        let notes: Vec<Note> = after
            .filter(|_| self.dt != 0)
            .map(|n| Note {
                start: self.moved(n.start),
                ..n.clone()
            })
            .collect();
        if !notes.is_empty() {
            edits.push(Box::new(EditNotes { home, notes }));
        }
    }

    /// Whether something at `t` lies in the stretch.
    fn holds(&self, t: TickTime) -> bool {
        (self.from..self.to).contains(&t)
    }

    fn clip(
        &self,
        track: &Track,
        clip: &Arc<Clip>,
        env: &Env,
        rate: &mut impl FnMut(&Clip) -> f64,
        edits: &mut Vec<Box<dyn Command>>,
    ) {
        let (start, end) = (clip.start, TickTime(clip.start.0 + clip.length.0));
        if end <= self.from {
            return;
        }
        if start >= self.to {
            if self.dt != 0 {
                let to = self.moved(start);
                edits.push(Box::new(MoveClip::new(clip.id, track.id, to)));
            }
            return;
        }
        // It reaches into the stretch, or across the place of a gap.
        let (before, after) = (start < self.from, end > self.to);
        let rest = after.then(|| {
            let mut rest = right_part(clip, env, rate(clip), self.to);
            rest.start = self.moved(rest.start);
            rest
        });
        match (before, rest) {
            (false, None) => edits.push(Box::new(RemoveClip::new(clip.id))),
            (true, rest) => {
                edits.extend(keep_left(clip, self.from));
                edits.extend(rest.map(|r| Box::new(AddClip::new(track.id, r)) as Box<dyn Command>));
            }
            // What is left keeps the clip's ID, so it stays selected and
            // any drag of it goes on.
            (false, Some(rest)) => {
                let id = clip.id;
                if rest.fade_in != clip.fade_in {
                    let field = ClipField::FadeIn(rest.fade_in);
                    edits.push(Box::new(SetClip::new(id, field)));
                }
                if rest.fade_out != clip.fade_out {
                    let field = ClipField::FadeOut(rest.fade_out);
                    edits.push(Box::new(SetClip::new(id, field)));
                }
                let trim = TrimClip::new(id, rest.start, rest.length, rest.offset);
                edits.push(Box::new(trim));
            }
        }
    }

    fn lane(&self, lane: &AutomationLane, held: bool) -> Option<Box<dyn Command>> {
        let points = self.points(lane, held);
        (points != lane.points).then(|| {
            Box::new(SetLane {
                id: lane.id,
                field: LaneField::Points(points),
            }) as Box<dyn Command>
        })
    }

    /// The points of `lane` after the edit: those in the stretch gone,
    /// those after it moved, and a point on each edge where the lane would
    /// otherwise play something else before the stretch or after it. That
    /// is where its line crosses the edge and one end of that line goes or
    /// moves, and where the only points on a side go: a lane plays its
    /// first point's value before it and its last one's after it.
    ///
    /// Straight and held lines stay exactly as they were. Of a bent line
    /// the part before the edge does too, and the part after it gets the
    /// bend that meets the old line half way along, which comes close.
    /// Across an emptied stretch the lane runs straight from edge to edge.
    /// `held` is as for [`edits`](Self::edits).
    fn points(&self, lane: &AutomationLane, held: bool) -> Vec<AutomationPoint> {
        let all = &lane.points;
        let (first_in, first_after) = (
            all.partition_point(|p| p.tick < self.from),
            all.partition_point(|p| p.tick < self.to),
        );
        let (before, after) = (&all[..first_in], &all[first_after..]);
        let cut = first_in < first_after;
        // A held lane has no lines: only a point that goes changes what
        // plays, after it and (the first point) before it.
        let moves = self.dt != 0 && !held;
        let played = |tick| match held {
            true => lane.held_at(tick),
            false => lane.value_at(tick),
        };
        let end = self.moved(self.to);
        // The point the line into what comes after starts from, unless a
        // point stands on the edge itself: it is drawn anew when its start
        // goes or its end moves.
        let on_edge = after.first().is_some_and(|p| p.tick == self.to);
        let into = all[..first_after].last().filter(|_| !on_edge);
        let right = into
            .filter(|_| cut || (moves && !after.is_empty()))
            .map(|start| AutomationPoint {
                tick: end,
                value: played(self.to).unwrap_or(start.value),
                curve: after
                    .first()
                    .map_or(0.0, |next| rest_of_bend(start, next, self.to)),
                step: start.step,
            });
        // Likewise the line out of what comes before.
        let across = !before.is_empty() && !after.is_empty();
        let left = match held {
            true => cut && before.is_empty(),
            false => cut || (moves && across),
        };

        let mut points = before.to_vec();
        let mut edges = Vec::new();
        if left {
            // Closing the stretch up puts what comes after on this edge:
            // where the line jumps there, it holds from the tick before.
            let landing = (end == self.from).then(|| right.as_ref().or(after.first()));
            let tick = match landing.flatten() {
                None => Some(self.from),
                Some(_) => Some(TickTime(self.from.0 - 1))
                    .filter(|tick| tick.0 >= 0 && before.last().is_none_or(|p| p.tick < *tick)),
            };
            if let Some((tick, value)) = tick.and_then(|t| Some((t, played(t)?))) {
                edges.push(tick);
                points.push(AutomationPoint {
                    step: tick != self.from,
                    ..AutomationPoint::new(tick, value)
                });
            }
        }
        edges.extend(right.iter().map(|p| p.tick));
        points.extend(right);
        points.extend(after.iter().map(|p| AutomationPoint {
            tick: self.moved(p.tick),
            ..p.clone()
        }));
        // One edge point going can leave the other with nothing to do.
        let floor = lane.target.ramp_floor();
        while let Some(at) = edges.iter().find_map(|edge| {
            let at = points.binary_search_by_key(edge, |p| p.tick).ok()?;
            changes_nothing(&points, at, held, floor).then_some(at)
        }) {
            edges.retain(|edge| *edge != points[at].tick);
            points.remove(at);
        }
        points
    }

    /// The boxes of linked regions: those inside the stretch go, those
    /// after it move.
    fn boxes(&self, project: &Project, label: &str) -> Result<Option<Box<dyn Command>>, Refusal> {
        let mut edits = Vec::new();
        for instance in &project.instances {
            let Some(region) = project.region(instance.region) else {
                continue;
            };
            let (start, end) = (instance.start, instance.start.0 + region.length.0);
            if start >= self.to {
                if self.dt != 0 {
                    edits.push(RegionEdit::MoveInstance(instance.id, self.moved(start)));
                }
            } else if start >= self.from && end <= self.to.0 {
                edits.push(RegionEdit::RemoveInstance(instance.id));
            } else if end > self.from.0 && self.dt != 0 {
                // Across an edge: half a box is no box.
                return Err(Refusal::RegionAcrossEdge(region.name.clone()));
            }
        }
        Ok((!edits.is_empty())
            .then(|| Box::new(EditRegions::new(label, edits)) as Box<dyn Command>))
    }
}

/// The bend ([`AutomationPoint::curve`]) for the rest of the line from
/// `start` to `next` when it is cut at `at`, between them: the one whose
/// middle is where the middle of that part of the old line was.
fn rest_of_bend(start: &AutomationPoint, next: &AutomationPoint, at: TickTime) -> f64 {
    if start.step || start.curve == 0.0 {
        return 0.0;
    }
    let x = (at.0 - start.tick.0) as f64 / (next.tick.0 - start.tick.0) as f64;
    let (from, middle) = (start.shape(x), start.shape(x + (1.0 - x) / 2.0));
    // How far up the rest of the line its middle is: `0.5 ^ (2 ^ -curve)`.
    let height = (middle - from) / (1.0 - from);
    let curve = -(height.ln() / 0.5f64.ln()).log2();
    if curve.is_finite() {
        curve.clamp(-MAX_CURVE, MAX_CURVE)
    } else {
        0.0
    }
}

/// Whether the lane plays the same without the point at `at` of `points`:
/// it lies on a straight line between its neighbours, or holds the value
/// the lane holds there anyway. A point where a bend starts or ends is
/// always needed. `held` is as for [`Retime::edits`], `floor` the lane's
/// [`ramp_floor`](daw_model::AutomationTarget::ramp_floor).
fn changes_nothing(points: &[AutomationPoint], at: usize, held: bool, floor: f64) -> bool {
    let point = &points[at];
    let holds = |p: &AutomationPoint| held || p.step;
    let straight = |p: &AutomationPoint| !holds(p) && p.curve == 0.0;
    let before = at.checked_sub(1).map(|i| &points[i]);
    match (before, points.get(at + 1)) {
        (None, None) => false,
        // Level with its only neighbour: the lane plays that value there
        // and beyond it either way.
        (None, Some(next)) => next.value == point.value,
        (Some(before), None) => before.value == point.value,
        // Held at its value up to it: it changes nothing if that value
        // goes on to the next point, held or as a level line.
        (Some(before), Some(next)) if holds(before) => {
            before.value == point.value
                && (holds(point) || (straight(point) && next.value == point.value))
        }
        (Some(before), Some(next)) => {
            // A point that holds for its own tick alone plays as one of a
            // straight line does.
            let alone = !held && next.tick.0 == point.tick.0 + 1;
            let on_the_line = || {
                let (from, to) = (before.tick.0, next.tick.0);
                let x = (point.tick.0 - from) as f64 / (to - from) as f64;
                same_value(before.towards(next.value, x, floor), point.value)
            };
            straight(before) && (straight(point) || alone) && on_the_line()
        }
    }
}

/// Whether two values of a lane are one, give or take the rounding of
/// working a line out from two different pairs of points: a billionth of
/// the larger one, and of 1 for values smaller than that.
fn same_value(a: f64, b: f64) -> bool {
    a == b || (a - b).abs() <= 1e-9 * a.abs().max(b.abs()).max(1.0)
}

/// The edits that leave of `clip` what comes before `at`, a place inside
/// it: the clip ends there, without a fade-out (its shape stays for a new
/// one), and its fade-in is no longer than it.
pub(crate) fn keep_left(clip: &Clip, at: TickTime) -> Vec<Box<dyn Command>> {
    let length = at.0 - clip.start.0;
    let (fade_in, _) = fitted_fades(clip);
    let mut edits: Vec<Box<dyn Command>> = Vec::new();
    let mut set = |field| edits.push(Box::new(SetClip::new(clip.id, field)));
    if fade_in.min(length) != clip.fade_in.length.0 {
        let fade = Fade::new(TickTime(fade_in.min(length)), clip.fade_in.shape);
        set(ClipField::FadeIn(fade));
    }
    if !clip.fade_out.is_none() {
        set(ClipField::FadeOut(Fade::new(
            TickTime(0),
            clip.fade_out.shape,
        )));
    }
    set(ClipField::Length(TickTime(length)));
    edits
}

/// What comes of `clip` from `at` on, a place inside it, as a clip of its
/// own: the same audio at the same time, without a fade-in (its shape
/// stays for a new one), and with a fade-out no longer than it. The
/// cut-off part of a fade is lost, as in most DAWs.
pub(crate) fn right_part(clip: &Clip, env: &Env, rate: f64, at: TickTime) -> Clip {
    let mut right = clip.clone();
    right.id = ClipId::new();
    right.start = at;
    right.length = TickTime(clip.start.0 + clip.length.0 - at.0);
    let shift = env.ticks_to_samples(at).0 - env.ticks_to_samples(clip.start).0;
    right.offset = SampleTime(clip.offset.0 + env.engine_to_file(shift, rate));
    let (_, fade_out) = fitted_fades(clip);
    right.fade_in = Fade::new(TickTime(0), clip.fade_in.shape);
    right.fade_out.length = TickTime(fade_out.min(right.length.0));
    right
}

fn fitted_fades(clip: &Clip) -> (i64, i64) {
    daw_model::fit_fades(clip.fade_in.length.0, clip.fade_out.length.0, clip.length.0)
}

#[cfg(test)]
mod tests {
    use daw_model::AutomationTarget;

    use super::*;

    fn point(tick: i64, value: f64) -> AutomationPoint {
        AutomationPoint::new(TickTime(tick), value)
    }

    fn held(tick: i64, value: f64) -> AutomationPoint {
        AutomationPoint {
            step: true,
            ..point(tick, value)
        }
    }

    fn bent(tick: i64, value: f64, curve: f64) -> AutomationPoint {
        AutomationPoint {
            curve,
            ..point(tick, value)
        }
    }

    fn lane_from(points: &[(i64, f64)]) -> AutomationLane {
        let points = points.iter().map(|&(tick, value)| point(tick, value));
        lane(AutomationTarget::Volume, points.collect())
    }

    fn lane(target: AutomationTarget, points: Vec<AutomationPoint>) -> AutomationLane {
        AutomationLane {
            points,
            ..AutomationLane::new(target)
        }
    }

    /// `lane` after `edit`, checked: it is in order, one point to a tick,
    /// and plays at every tick before the stretch, and at every tick after
    /// it, within `slack` of what it played there.
    fn edited(edit: Retime, before: &AutomationLane, stepped: bool, slack: f64) -> AutomationLane {
        let after = AutomationLane {
            points: edit.points(before, stepped),
            ..before.clone()
        };
        let ticks: Vec<i64> = after.points.iter().map(|p| p.tick.0).collect();
        assert!(ticks.is_sorted_by(|a, b| a < b), "{ticks:?}");
        let plays = |lane: &AutomationLane, tick: i64| match stepped {
            true => lane.held_at(TickTime(tick)),
            false => lane.value_at(TickTime(tick)),
        };
        let last = before.points.last().map_or(0, |p| p.tick.0) + 8;
        for tick in (0..edit.from.0).chain(edit.to.0..last) {
            let now = if tick < edit.from.0 {
                tick
            } else {
                tick + edit.dt
            };
            let (was, is) = (plays(before, tick), plays(&after, now));
            let close = match (was, is) {
                (Some(was), Some(is)) => was == is || (was - is).abs() <= slack,
                (was, is) => was == is,
            };
            assert!(
                close,
                "{edit:?} at {tick}: played {was:?}, plays {is:?}: {ticks:?}"
            );
        }
        after
    }

    fn ticks(lane: &AutomationLane) -> Vec<i64> {
        lane.points.iter().map(|p| p.tick.0).collect()
    }

    /// The three edits of the stretch `from..to`.
    fn edits(from: i64, to: i64) -> [Retime; 3] {
        let (from, to) = (TickTime(from), TickTime(to));
        let length = TickTime(to.0 - from.0);
        [
            Retime::clear(from, to),
            Retime::close(from, to),
            Retime::open(from, length),
        ]
    }

    #[test]
    fn straight_and_held_lines_play_outside_the_stretch_as_they_did() {
        let lanes = [
            vec![],
            vec![point(20, 0.5)],
            vec![point(0, 0.0), point(40, 1.0)],
            vec![point(0, 0.0), point(20, 1.0), point(40, 0.0)],
            vec![
                point(4, 0.0),
                point(10, 1.0),
                point(30, 0.25),
                point(36, 0.5),
            ],
            vec![point(12, 0.25), point(18, 0.75)],
            vec![held(0, 0.25), point(40, 1.0)],
            vec![point(4, 0.0), held(14, 0.5), point(30, 1.0)],
            vec![
                point(9, 0.0),
                point(10, 1.0),
                held(19, 0.5),
                point(20, 0.0),
                point(30, 1.0),
            ],
        ];
        for points in lanes {
            for target in [AutomationTarget::Pan, AutomationTarget::Volume] {
                let lane = lane(target, points.clone());
                for (from, to) in [(10, 20), (0, 10), (12, 18), (10, 11), (20, 40), (36, 50)] {
                    for edit in edits(from, to) {
                        edited(edit, &lane, false, 1e-9);
                        edited(edit, &lane, true, 0.0);
                    }
                }
            }
        }
    }

    /// Levels ramp from the floor up, so a line from below it is no
    /// straight line between its two values.
    #[test]
    fn lines_from_below_the_level_floor_play_as_they_did() {
        let points = vec![
            point(14, 0.0),
            point(21, -90.0),
            held(24, 0.0),
            held(27, -50.0),
            point(33, 0.0),
        ];
        let lane = lane(AutomationTarget::Volume, points);
        for edit in edits(22, 28) {
            edited(edit, &lane, false, 1e-9);
        }
        let silent = lane_from(&[(0, f64::NEG_INFINITY), (40, 0.0)]);
        for edit in edits(10, 20) {
            edited(edit, &silent, false, 1e-9);
        }
    }

    #[test]
    fn an_edge_gets_a_point_only_where_the_lane_needs_it() {
        let peak = lane_from(&[(0, 0.0), (20, 1.0), (40, 0.0)]);
        let [clear, close, open] = edits(10, 30);
        assert_eq!(ticks(&edited(clear, &peak, false, 1e-9)), [0, 10, 30, 40]);
        // The two sides meet at one value: one point for both.
        assert_eq!(ticks(&edited(close, &peak, false, 1e-9)), [0, 10, 20]);
        assert_eq!(
            ticks(&edited(open, &peak, false, 1e-9)),
            [0, 10, 30, 40, 60]
        );
        // A jump where they do not, held from the tick before.
        let ramp = lane_from(&[(0, 0.0), (40, 1.0)]);
        let closed = edited(close, &ramp, false, 1e-9);
        assert_eq!(ticks(&closed), [0, 9, 10, 20]);
        assert!(closed.points[1].step);

        // Nor does a held line get points that hold what it holds anyway.
        let steps = lane(AutomationTarget::Pan, vec![held(10, 0.1), point(21, 0.9)]);
        let opened = edited(Retime::open(TickTime(18), TickTime(1)), &steps, false, 0.0);
        assert_eq!(ticks(&opened), [10, 22]);
        let level = lane(AutomationTarget::Pan, vec![held(16, 0.3), point(26, 0.3)]);
        let cleared = edited(
            Retime::clear(TickTime(21), TickTime(29)),
            &level,
            false,
            0.0,
        );
        assert_eq!(ticks(&cleared), [16]);

        // Level lines need none, and a lane the edit does not reach gives
        // no command at all.
        let level = lane_from(&[(0, 0.5), (10, 0.5), (20, 0.5), (30, 0.5), (40, 0.5)]);
        assert_eq!(ticks(&edited(clear, &level, false, 1e-9)), [0, 30, 40]);
        assert!(
            Retime::clear(TickTime(21), TickTime(30))
                .lane(&peak, false)
                .is_none()
        );
        assert!(
            Retime::open(TickTime(50), TickTime(8))
                .lane(&peak, false)
                .is_none()
        );

        // A straight line through a held value is not the held value.
        let step = lane(
            AutomationTarget::Pan,
            vec![point(10, 0.0), held(15, 0.5), point(30, 1.0)],
        );
        let cleared = edited(
            Retime::clear(TickTime(10), TickTime(20)),
            &step,
            false,
            1e-9,
        );
        assert_eq!(ticks(&cleared), [10, 20, 30]);

        // A lane with points only in the stretch plays their values on
        // either side, so it keeps them on the edges.
        let inside = lane_from(&[(12, 0.25), (18, 0.75)]);
        assert_eq!(ticks(&edited(clear, &inside, false, 1e-9)), [10, 30]);
        let one = lane_from(&[(20, 0.5)]);
        assert_eq!(ticks(&edited(clear, &one, false, 1e-9)), [30]);
        assert_eq!(ticks(&edited(close, &one, false, 1e-9)), [10]);
    }

    /// A parameter that takes only some values holds each point's value,
    /// whatever the point says: there is no line to keep.
    #[test]
    fn a_held_lane_gets_no_points_for_lines() {
        let lane = lane_from(&[(0, 0.0), (40, 1.0)]);
        let [clear, close, open] = edits(10, 30);
        assert_eq!(ticks(&edited(open, &lane, true, 0.0)), [0, 60]);
        assert_eq!(ticks(&edited(clear, &lane, true, 0.0)), [0, 40]);
        assert_eq!(ticks(&edited(close, &lane, true, 0.0)), [0, 20]);
        // The value a point that goes was holding stays after the stretch.
        let lane = lane_from(&[(0, 0.0), (20, 1.0), (40, 2.0)]);
        let cleared = edited(clear, &lane, true, 0.0);
        assert_eq!(ticks(&cleared), [0, 30, 40]);
        assert_eq!(cleared.points[1].value, 1.0);
    }

    /// The part of a bent line before the edge is the same bend; the part
    /// after it comes close.
    #[test]
    fn a_bent_line_comes_close() {
        for curve in [-4.0, -2.0, -1.0, 1.0, 2.0, 4.0] {
            let lane = lane(
                AutomationTarget::Pan,
                vec![bent(0, 0.0, curve), point(400, 1.0)],
            );
            for at in [100, 200, 300] {
                let [clear, close, open] = edits(at, at + 40);
                for edit in [clear, close, open] {
                    edited(edit, &lane, false, 0.08);
                }
            }
        }
    }
}
