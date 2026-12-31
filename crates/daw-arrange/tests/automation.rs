//! Automation lanes in the arrange view: layout, point gestures and undo.

use std::sync::Arc;

use daw_arrange::automation::static_value;
use daw_arrange::{
    Arrange, Env, Group, Hit, Input, LaneScale, Menu, Outcome, ParamCatalog, PointShape, Pointer,
    Prim, Reach, RowKind, Snap, Surface,
};
use daw_core::event::ParamId;
use daw_core::level::SILENCE_DB;
use daw_core::time::{PPQ, SegmentTempoMap, TickTime};
use daw_model::commands::{AddDevice, AddSend, AddTrack};
use daw_model::{
    AutomationPoint, AutomationTarget, Device, DeviceSource, Document, LaneId, Project, Send,
    Track, TrackId, TrackKind,
};

const BEAT: i64 = PPQ;
const BAR: i64 = 4 * PPQ;

struct Rig {
    doc: Document,
    arrange: Arrange,
    tempo: SegmentTempoMap,
    tracks: Vec<TrackId>,
}

impl Rig {
    /// Two audio tracks; 64 px tracks and 40 px lanes under a 24 px ruler.
    fn new() -> Self {
        let mut doc = Document::new(Project::new("t"));
        let mut tracks = Vec::new();
        for i in 0..2 {
            let t = Track::new(TrackKind::Audio, format!("T{i}"));
            tracks.push(t.id);
            doc.execute(AddTrack::new(i, t)).unwrap();
        }
        doc.seal();
        let mut arrange = Arrange::new();
        arrange.resize(doc.project(), 1000.0, 600.0);
        arrange.snap = Snap::Off;
        Self {
            doc,
            arrange,
            tempo: SegmentTempoMap::new(120.0),
            tracks,
        }
    }

    fn add_lane(&mut self, row: usize, target: AutomationTarget) -> LaneId {
        let o = self
            .arrange
            .add_lane(&mut self.doc, self.tracks[row], target);
        assert!(o.document, "{o:?}");
        let t = self.doc.project().track(self.tracks[row]).unwrap();
        t.automation.iter().find(|l| l.target == target).unwrap().id
    }

    fn points(&self, lane: LaneId) -> Vec<AutomationPoint> {
        let p = self.doc.project();
        let (t, i) = p.lane_location(lane).unwrap();
        p.track(t).unwrap().automation[i].points.clone()
    }

    fn x(&self, tick: i64) -> f64 {
        self.arrange.view.tick_to_x(TickTime(tick))
    }

    /// The row among track row `row`'s rows that shows its lane `index`.
    fn lane_row(&self, row: usize, index: usize) -> usize {
        let lane = self.doc.project().tracks[row].automation[index].id;
        self.arrange
            .lane_rows(row)
            .iter()
            .position(|r| r.lane == Some(lane))
            .expect("the lane shows")
    }

    /// The y of height `n` (0 bottom, 1 top) in lane `index` of `row`.
    fn y(&self, row: usize, index: usize, n: f64) -> f64 {
        let r = self.arrange.lane_rect(row, self.lane_row(row, index));
        // The lane keeps 4 px free above and below the curve.
        r.bottom() - 4.0 - n * (r.h - 8.0)
    }
}

fn env(tempo: &SegmentTempoMap) -> Env<'_> {
    Env {
        tempo,
        sample_rate: 48_000.0,
        root: None,
        playhead: TickTime(0),
        loop_range: None,
    }
}

// Through `Surface::input`, as the app sends pointer input, so these tests
// also cover how each `Input` reaches the arrange view.
impl Rig {
    fn input(&mut self, input: Input) -> Outcome {
        let tempo = self.tempo.clone();
        self.arrange.input(&mut self.doc, &env(&tempo), input)
    }

    fn click(&mut self, x: f64, y: f64) {
        self.input(Input::Press(Pointer::left(x, y)));
        self.input(Input::Release(Pointer::left(x, y)));
    }

    fn drag(&mut self, from: (f64, f64), to: (f64, f64), modify: impl Fn(&mut Pointer)) {
        let mk = |x, y| {
            let mut p = Pointer::left(x, y);
            modify(&mut p);
            p
        };
        self.input(Input::Press(mk(from.0, from.1)));
        for i in 1..=4 {
            let f = f64::from(i) / 4.0;
            let p = mk(from.0 + (to.0 - from.0) * f, from.1 + (to.1 - from.1) * f);
            self.input(Input::Motion(p));
        }
        self.input(Input::Release(mk(to.0, to.1)));
    }
}

/// The master has no row in the timeline: its rows show where a view lists
/// it, so expanding it leaves the timeline as it was. A track the project
/// does not have cannot be expanded.
#[test]
fn the_master_expands_without_a_row_in_the_timeline() {
    let mut r = Rig::new();
    let project = r.doc.project().clone();
    let height = r.arrange.content_height(&project);
    let master = project.master.id;
    let out = r.arrange.set_expanded(&project, master, true);
    assert!(out.view && !out.document);
    assert!(r.arrange.expanded.contains(&master));
    assert_eq!(r.arrange.content_height(&project), height);
    let rows = r.arrange.rows_of(&project.master);
    assert!(!rows.is_empty());
    // Asking again changes nothing, and the rows are the laid out ones.
    assert_eq!(
        r.arrange.set_expanded(&project, master, true),
        daw_arrange::Outcome::default()
    );
    assert_eq!(r.arrange.rows_of(&project.master), rows);

    let out = r
        .arrange
        .set_expanded(&project, daw_model::TrackId::new(), true);
    assert_eq!(out, daw_arrange::Outcome::default());
    assert_eq!(r.arrange.expanded.len(), 1);
}

#[test]
fn expanded_tracks_grow_by_their_rows() {
    let mut r = Rig::new();
    let a = &r.arrange;
    assert_eq!(a.row_height(0), 64.0);
    assert_eq!(a.row_y(1), 24.0 + 64.0);

    // Adding a lane shows the track's rows: volume, pan and the headings
    // of its effects and sends. A lane is drawn in its control's row, so
    // lanes don't add rows.
    let rows = 4.0 * 40.0;
    let vol = r.add_lane(0, AutomationTarget::Volume);
    assert!(r.arrange.expanded.contains(&r.tracks[0]));
    assert_eq!(r.arrange.row_height(0), 64.0 + rows);
    assert_eq!(r.arrange.row_y(1), 24.0 + 64.0 + rows);
    assert_eq!(
        r.arrange.content_height(r.doc.project()),
        64.0 + rows + 64.0
    );
    r.add_lane(0, AutomationTarget::Pan);
    assert_eq!(r.arrange.row_height(0), 64.0 + rows);

    // Hit testing: clips area, then each row, then the next track.
    let p = r.doc.project();
    let x = r.x(BAR);
    assert!(matches!(r.arrange.hit(p, x, 24.0 + 30.0), Hit::Lane { .. }));
    match r.arrange.hit(p, x, 24.0 + 64.0 + 20.0) {
        Hit::Automation {
            lane, point: None, ..
        } => assert_eq!(lane, Some(vol)),
        h => panic!("{h:?}"),
    }
    match r.arrange.hit(p, x, 24.0 + 64.0 + rows + 10.0) {
        Hit::Lane { row, .. } => assert_eq!(row, 1),
        h => panic!("{h:?}"),
    }

    // Collapsing hides them again; a track without lanes shows the same
    // rows, with nothing drawn in them.
    let project = r.doc.project().clone();
    r.arrange.set_expanded(&project, r.tracks[0], false);
    assert_eq!(r.arrange.row_height(0), 64.0);
    r.arrange.set_expanded(&project, r.tracks[1], true);
    assert_eq!(r.arrange.row_height(1), 64.0 + rows);
    match r.arrange.hit(&project, x, r.arrange.row_y(1) + 80.0) {
        Hit::Automation { lane: None, .. } => {}
        h => panic!("{h:?}"),
    }
}

#[test]
fn click_adds_points_and_drag_moves_them_in_one_undo_step() {
    let mut r = Rig::new();
    let lane = r.add_lane(0, AutomationTarget::Pan);
    // Pan runs -1 (bottom) to 1 (top).
    r.click(r.x(BAR), r.y(0, 0, 0.75));
    let pts = r.points(lane);
    assert_eq!(pts.len(), 1);
    assert_eq!(pts[0].tick, TickTime(BAR));
    assert!((pts[0].value - 0.5).abs() < 0.02, "{}", pts[0].value);
    assert!(r.doc.project().track(r.tracks[0]).unwrap().pan == 0.0);

    r.click(r.x(2 * BAR), r.y(0, 0, 0.25));
    assert_eq!(r.points(lane).len(), 2);
    assert!((r.points(lane)[1].value + 0.5).abs() < 0.02);

    // Drag the second point a beat later and to the top.
    let before = r.points(lane);
    r.drag(
        (r.x(2 * BAR), r.y(0, 0, 0.25)),
        (r.x(2 * BAR + BEAT), r.y(0, 0, 1.0)),
        |_| {},
    );
    let after = r.points(lane);
    assert_eq!(after[1].tick, TickTime(2 * BAR + BEAT));
    assert!((after[1].value - 1.0).abs() < 1e-9);
    // One undo puts it back, another removes the second point.
    r.doc.undo().unwrap();
    assert_eq!(r.points(lane), before);
    r.doc.undo().unwrap();
    assert_eq!(r.points(lane).len(), 1);
}

#[test]
fn dragging_from_an_empty_spot_adds_and_moves_one_point() {
    let mut r = Rig::new();
    let lane = r.add_lane(0, AutomationTarget::Volume);
    r.drag(
        (r.x(BAR), r.y(0, 0, 0.5)),
        (r.x(BAR + BEAT), r.y(0, 0, 1.0)),
        |_| {},
    );
    let pts = r.points(lane);
    assert_eq!(pts.len(), 1);
    assert_eq!(pts[0].tick, TickTime(BAR + BEAT));
    assert_eq!(pts[0].value, 6.0);
    // Adding and dragging are one step.
    r.doc.undo().unwrap();
    assert!(r.points(lane).is_empty());
    // Escape during the gesture undoes it too.
    let at = Pointer::left(r.x(BAR), r.y(0, 0, 0.5));
    r.arrange.press(&mut r.doc, at);
    assert_eq!(r.points(lane).len(), 1);
    // The front end grabs the pointer (and stops following the playhead).
    assert!(r.arrange.dragging());
    r.arrange.cancel(&mut r.doc);
    assert!(r.points(lane).is_empty());
    assert!(!r.arrange.dragging());
}

#[test]
fn a_press_ends_a_drag_whose_release_was_lost() {
    let mut r = Rig::new();
    let lane = r.add_lane(0, AutomationTarget::Volume);
    let tempo = r.tempo.clone();
    // A point drag whose release never comes, then a press on the ruler.
    let on_lane = Pointer::left(r.x(BAR), r.y(0, 0, 0.5));
    let on_ruler = Pointer::left(r.x(BAR), 1.0);
    let away = Pointer::left(r.x(3 * BAR), r.y(0, 0, 1.0));
    r.arrange.press(&mut r.doc, on_lane);
    r.arrange.press(&mut r.doc, on_ruler);
    assert_eq!(r.arrange.lanes.dragging(), None);
    r.arrange.release(&mut r.doc, on_ruler);
    // Plain motion afterwards edits nothing.
    let before = r.points(lane);
    r.arrange.motion(&mut r.doc, &env(&tempo), away);
    assert_eq!(r.points(lane), before);
    assert!(!r.arrange.dragging());
}

#[test]
fn points_snap_and_stay_between_their_neighbours() {
    let mut r = Rig::new();
    r.arrange.snap = Snap::Adaptive;
    let lane = r.add_lane(0, AutomationTarget::Pan);
    // A click slightly off the bar lands on it.
    r.click(r.x(BAR) + 3.0, r.y(0, 0, 0.5));
    assert_eq!(r.points(lane)[0].tick, TickTime(BAR));
    r.click(r.x(2 * BAR), r.y(0, 0, 0.5));
    r.click(r.x(3 * BAR), r.y(0, 0, 0.5));
    // Dragging the middle point past the last one stops just before it.
    // (Shift turns snapping off; it would also add to the selection, so
    // select the point alone first.)
    r.click(r.x(2 * BAR), r.y(0, 0, 0.5));
    r.drag(
        (r.x(2 * BAR), r.y(0, 0, 0.5)),
        (r.x(5 * BAR), r.y(0, 0, 0.5)),
        |p| p.shift = true,
    );
    let pts = r.points(lane);
    assert_eq!(pts.len(), 3);
    assert_eq!(pts[1].tick, TickTime(3 * BAR - 1));
    // And it can't go before the start of the song.
    r.click(r.x(BAR), r.y(0, 0, 0.5));
    r.drag(
        (r.x(BAR), r.y(0, 0, 0.5)),
        (r.x(-BAR), r.y(0, 0, 0.5)),
        |p| p.shift = true,
    );
    assert_eq!(r.points(lane)[0].tick, TickTime(0));
}

#[test]
fn selected_points_move_together_and_delete() {
    let mut r = Rig::new();
    let lane = r.add_lane(0, AutomationTarget::Pan);
    for bar in 1..=3 {
        r.click(r.x(bar * BAR), r.y(0, 0, 0.5));
    }
    // Ctrl-click adds the first point to the selection (the last click
    // selected the third).
    let ctrl = |x, y| Pointer {
        ctrl: true,
        ..Pointer::left(x, y)
    };
    let (x1, y1) = (r.x(BAR), r.y(0, 0, 0.5));
    r.arrange.press(&mut r.doc, ctrl(x1, y1));
    r.arrange.release(&mut r.doc, ctrl(x1, y1));
    assert_eq!(
        r.arrange.lanes.selection(r.doc.project()).unwrap().1,
        [0, 2].into_iter().collect()
    );
    r.drag(
        (r.x(3 * BAR), r.y(0, 0, 0.5)),
        (r.x(3 * BAR), r.y(0, 0, 0.75)),
        |_| {},
    );
    let pts = r.points(lane);
    assert!((pts[0].value - 0.5).abs() < 0.02);
    assert!(pts[1].value.abs() < 1e-9);
    assert!((pts[2].value - 0.5).abs() < 0.02);

    // Delete removes both, in one step.
    let o = r.arrange.delete_selection(&mut r.doc);
    assert!(o.document);
    assert_eq!(r.points(lane).len(), 1);
    assert_eq!(r.points(lane)[0].tick, TickTime(2 * BAR));
    r.doc.undo().unwrap();
    assert_eq!(r.points(lane).len(), 3);

    // A double click deletes one point.
    let at = Pointer::left(r.x(2 * BAR), r.y(0, 0, 0.5));
    r.arrange.double_click(&mut r.doc, at);
    assert_eq!(r.points(lane).len(), 2);
}

#[test]
fn shapes_and_curve_bending() {
    let mut r = Rig::new();
    let lane = r.add_lane(0, AutomationTarget::Pan);
    r.click(r.x(BAR), r.y(0, 0, 0.0));
    r.click(r.x(2 * BAR), r.y(0, 0, 1.0));
    // Select the first point and make it a step.
    r.click(r.x(BAR), r.y(0, 0, 0.0));
    r.arrange.set_point_shape(&mut r.doc, PointShape::Step);
    assert!(r.points(lane)[0].step);
    assert_eq!(
        r.arrange.point_shape(r.doc.project()),
        Some(PointShape::Step)
    );
    r.arrange.set_point_shape(&mut r.doc, PointShape::SlowStart);
    let p = &r.points(lane)[0];
    assert!(!p.step && p.curve < 0.0);

    // Alt-dragging up over the rising segment makes it rise early.
    r.arrange.set_point_shape(&mut r.doc, PointShape::Linear);
    r.drag(
        (r.x(BAR + 2 * BEAT), r.y(0, 0, 0.5)),
        (r.x(BAR + 2 * BEAT), r.y(0, 0, 0.5) - 40.0),
        |p| p.alt = true,
    );
    let pts = r.points(lane);
    assert_eq!(pts.len(), 2, "alt-drag adds no point");
    assert!((pts[0].curve - 1.0).abs() < 1e-9, "{}", pts[0].curve);
    r.doc.undo().unwrap();
    assert_eq!(r.points(lane)[0].curve, 0.0);
}

/// A right click on a lane asks for the point menu: with the shape of the
/// point under it, which it selects, or beside the points with none. The
/// Menu key asks for the same for the selected points.
#[test]
fn the_point_menu_says_the_shape_of_the_point_under_it() {
    let mut r = Rig::new();
    r.add_lane(0, AutomationTarget::Pan);
    r.click(r.x(BAR), r.y(0, 0, 0.0));
    r.arrange.set_point_shape(&mut r.doc, PointShape::Step);
    r.click(r.x(2 * BAR), r.y(0, 0, 1.0));
    let right = |r: &mut Rig, x: f64, y: f64| {
        let p = Pointer {
            button: daw_arrange::Button::Right,
            ..Pointer::left(x, y)
        };
        let out = r.input(Input::Press(p));
        r.input(Input::Release(p));
        out.context_menu
    };

    let (x, y) = (r.x(BAR), r.y(0, 0, 0.0));
    let on_point = Menu::Points(Some(PointShape::Step));
    assert_eq!(right(&mut r, x, y), Some(on_point));
    assert_eq!(r.arrange.selection_menu(r.doc.project()), on_point);

    let (x, y) = (r.x(3 * BAR), r.y(0, 0, 0.5));
    assert_eq!(right(&mut r, x, y), Some(Menu::Points(None)));
    // The point stays selected, as after any press beside it with a
    // button that adds none.
    assert_eq!(r.arrange.selection_menu(r.doc.project()), on_point);

    // A row without a lane has nothing to offer.
    assert_eq!(r.arrange.lane_rows(0)[0].lane, None);
    let (x, y) = (r.x(BAR), r.arrange.lane_rect(0, 0).y + 5.0);
    assert_eq!(right(&mut r, x, y), None);
}

/// Selected points whose shape can't be told (their lane does not show)
/// still have the point menu, not the clips'.
#[test]
fn the_menu_key_opens_the_point_menu_for_points_without_a_shape() {
    let mut r = Rig::new();
    r.add_lane(0, AutomationTarget::Pan);
    r.click(r.x(BAR), r.y(0, 0, 0.0));
    // The lane goes out of sight without the view's own command, which
    // would deselect its points.
    r.arrange.expanded.remove(&r.tracks[0]);
    r.arrange.relayout(r.doc.project());
    assert!(r.arrange.has_selection(r.doc.project()));
    assert_eq!(r.arrange.point_shape(r.doc.project()), None);
    assert_eq!(
        r.arrange.selection_menu(r.doc.project()),
        Menu::Points(None)
    );
}

/// The timeline's menu is not about points selected on a lane either: a
/// right click on the ruler, which a left press there leaves selected,
/// deselects them.
#[test]
fn a_right_click_on_the_ruler_deselects_the_points() {
    let mut r = Rig::new();
    r.add_lane(0, AutomationTarget::Pan);
    r.click(r.x(BAR), r.y(0, 0, 0.0));
    assert!(r.arrange.has_selection(r.doc.project()));
    let p = Pointer {
        button: daw_arrange::Button::Right,
        ..Pointer::left(r.x(BAR), 2.0)
    };
    let out = r.input(Input::Press(p));
    assert_eq!(out.context_menu, Some(Menu::Timeline));
    assert!(!r.arrange.has_selection(r.doc.project()));
    assert_eq!(r.arrange.selection_menu(r.doc.project()), Menu::Timeline);
}

#[test]
fn level_lanes_reach_silence_and_lanes_toggle_and_remove() {
    let mut r = Rig::new();
    let lane = r.add_lane(0, AutomationTarget::Volume);
    r.click(r.x(BAR), r.y(0, 0, 0.0));
    assert_eq!(r.points(lane)[0].value, SILENCE_DB);

    r.arrange.set_lane_enabled(&mut r.doc, lane, false);
    let p = r.doc.project();
    assert!(!p.track(r.tracks[0]).unwrap().automation[0].enabled);
    r.doc.undo().unwrap();
    assert!(r.doc.project().track(r.tracks[0]).unwrap().automation[0].enabled);

    r.arrange.remove_lane(&mut r.doc, lane);
    assert!(
        r.doc
            .project()
            .track(r.tracks[0])
            .unwrap()
            .automation
            .is_empty()
    );
    // Still expanded: its rows stay, without the lane.
    assert_eq!(r.arrange.row_height(0), 64.0 + 4.0 * 40.0);
    assert!(r.arrange.lane_rows(0).iter().all(|x| x.lane.is_none()));
    r.doc.undo().unwrap();
    assert_eq!(r.points(lane).len(), 1);
}

struct Catalog;

impl ParamCatalog for Catalog {
    fn automatable(&self, _: &Device) -> Vec<ParamId> {
        vec![0, 1]
    }
    fn scale(&self, _: &Device, param: ParamId) -> Option<LaneScale> {
        (param < 2).then_some(LaneScale::Range {
            min: 20.0,
            max: 20_000.0,
            log: true,
            steps: None,
        })
    }
    fn default_value(&self, _: &Device, _: ParamId) -> Option<f64> {
        Some(1000.0)
    }
    fn is_instrument(&self, d: &Device) -> bool {
        d.name == "Synth"
    }
}

/// The rows of track row `row` as (depth, kind) pairs.
fn kinds(r: &Rig, row: usize) -> Vec<(u8, RowKind)> {
    r.arrange
        .lane_rows(row)
        .iter()
        .map(|x| (x.depth, x.kind))
        .collect()
}

#[test]
fn rows_unfold_groups_and_keep_automated_controls() {
    use AutomationTarget::{Pan, Volume};
    use RowKind::{Control, Group as G};
    let mut r = Rig::new();
    let bus = Track::new(TrackKind::Bus, "Bus");
    let bus_id = bus.id;
    r.doc.execute(AddTrack::new(2, bus)).unwrap();
    let send = Send::new(bus_id);
    let send_level = AutomationTarget::SendLevel { send: send.id };
    let track = r.tracks[0];
    r.doc.execute(AddSend { track, send }).unwrap();
    let dev = Device::new(
        "EQ",
        DeviceSource::Builtin {
            kind: "daw.eq".into(),
        },
    );
    let eq = Group::Device(dev.id);
    let param = |param| AutomationTarget::DeviceParam {
        device: dev.id,
        param,
    };
    r.doc
        .execute(AddDevice {
            track,
            index: 0,
            device: dev.clone(),
        })
        .unwrap();
    r.arrange.params = Some(Arc::new(Catalog));

    // A track unfolds into volume, pan and its closed groups.
    let project = r.doc.project().clone();
    r.arrange.set_expanded(&project, track, true);
    let closed = vec![
        (0, Control(Volume)),
        (0, Control(Pan)),
        (0, G(Group::Effects)),
        (0, G(Group::Sends)),
    ];
    assert_eq!(kinds(&r, 0), closed);
    assert_eq!(r.arrange.row_height(0), 64.0 + 4.0 * 40.0);

    // Effects lists the effects; an effect lists its parameters.
    assert!(
        r.arrange
            .set_group_open(&project, track, Group::Effects, true)
            .view
    );
    assert_eq!(kinds(&r, 0)[2..4], [(0, G(Group::Effects)), (1, G(eq))]);
    assert!(r.arrange.lane_rows(0)[2].open);
    r.arrange.set_group_open(&project, track, eq, true);
    assert_eq!(
        kinds(&r, 0)[3..6],
        [(1, G(eq)), (2, Control(param(0))), (2, Control(param(1)))]
    );
    r.arrange
        .set_group_open(&project, track, Group::Sends, true);
    assert_eq!(kinds(&r, 0).last(), Some(&(1, Control(send_level))));

    // A click beside a control without a lane starts automating it: a
    // log-scaled parameter, so the middle is the geometric mean.
    let rect = r.arrange.lane_rect(0, 5);
    r.click(r.x(BAR), rect.y + rect.h / 2.0);
    let t = r.doc.project().track(track).unwrap().clone();
    let lane = t.lane_for(param(1)).expect("a lane");
    assert_eq!(r.arrange.lane_rows(0)[5].lane, Some(lane.id));
    let v = lane.points[0].value;
    assert!((v - 632.46).abs() < 5.0, "{v}");
    assert_eq!(
        static_value(r.arrange.params.as_ref(), &t, param(1)),
        1000.0
    );
    // A click beside a group's heading does nothing to the document.
    let revision = r.doc.revision();
    let heading = r.arrange.lane_rect(0, 2);
    r.click(r.x(BAR), heading.y + 5.0);
    assert_eq!(r.doc.revision(), revision);

    // Closing a group puts away what has no lane: the effect keeps its
    // automated parameter, and closed Effects lists it directly.
    let project = r.doc.project().clone();
    r.arrange.set_group_open(&project, track, eq, false);
    assert_eq!(kinds(&r, 0)[3..5], [(1, G(eq)), (2, Control(param(1)))]);
    r.arrange
        .set_group_open(&project, track, Group::Effects, false);
    r.arrange
        .set_group_open(&project, track, Group::Sends, false);
    assert_eq!(
        kinds(&r, 0)[2..],
        [
            (0, G(Group::Effects)),
            (1, Control(param(1))),
            (0, G(Group::Sends))
        ]
    );
    // The lane is still found, in its new row.
    let frame = r.arrange.lane_frame(&project, lane.id).unwrap();
    assert_eq!(frame.rect, r.arrange.lane_rect(0, 3));

    // Removing the effect forgets its fold.
    r.arrange.set_group_open(&project, track, eq, true);
    assert!(r.arrange.open.contains(&(track, eq)));
    r.doc
        .execute(daw_model::commands::RemoveDevice::new(dev.id))
        .unwrap();
    r.arrange.relayout(r.doc.project());
    assert!(!r.arrange.open.contains(&(track, eq)));
    assert_eq!(kinds(&r, 0), closed);

    // The master has no pan and no sends.
    let master = r.doc.project().master.clone();
    assert_eq!(
        r.arrange
            .rows_of(&master)
            .iter()
            .map(|x| x.kind)
            .collect::<Vec<_>>(),
        [Control(Volume), G(Group::Effects)]
    );

    // An instrument track's first device is its instrument, not an effect.
    let mut inst = Track::new(TrackKind::Instrument, "I");
    let synth = Device::new(
        "Synth",
        DeviceSource::Builtin {
            kind: "daw.synth".into(),
        },
    );
    let synth_param = AutomationTarget::DeviceParam {
        device: synth.id,
        param: 0,
    };
    inst.devices.push(synth);
    inst.devices.push(dev);
    r.arrange.open.insert((inst.id, Group::Instrument));
    r.arrange.open.insert((inst.id, Group::Effects));
    let rows = r.arrange.rows_of(&inst);
    let got: Vec<_> = rows.iter().map(|x| (x.depth, x.kind)).collect();
    assert_eq!(
        got[2..6],
        [
            (0, G(Group::Instrument)),
            (1, Control(synth_param)),
            (
                1,
                Control(AutomationTarget::DeviceParam {
                    device: inst.devices[0].id,
                    param: 1
                })
            ),
            (0, G(Group::Effects)),
        ]
    );
    assert_eq!(got[6], (1, G(eq)));
}

#[test]
fn scene_draws_points_only_for_expanded_tracks() {
    let mut r = Rig::new();
    let lane = r.add_lane(0, AutomationTarget::Pan);
    r.click(r.x(BAR), r.y(0, 0, 0.5));
    r.click(r.x(2 * BAR), r.y(0, 0, 1.0));
    assert_eq!(r.points(lane).len(), 2);
    let point_squares = |s: &daw_arrange::Scene| {
        s.prims
            .iter()
            .filter(|p| matches!(p, Prim::RoundRect { r, .. } if r.w == 7.0 && r.h == 7.0))
            .count()
    };
    let project = r.doc.project().clone();
    let env_tempo = r.tempo.clone();
    let env = env(&env_tempo);
    let s = r.arrange.scene(&project, &env);
    assert_eq!(point_squares(&s), 2);
    r.arrange.set_expanded(&project, r.tracks[0], false);
    let s = r.arrange.scene(&project, &env);
    assert_eq!(point_squares(&s), 0);
}

#[test]
fn many_expanded_lanes_draw_quickly() {
    // 200 tracks with two lanes of 200 points each: a frame stays cheap.
    let mut doc = Document::new(Project::new("big"));
    for i in 0..200 {
        let mut t = Track::new(TrackKind::Audio, format!("T{i}"));
        for target in [AutomationTarget::Volume, AutomationTarget::Pan] {
            let mut l = daw_model::AutomationLane::new(target);
            l.points = (0..200)
                .map(|k| AutomationPoint::new(TickTime(k * BEAT), (k % 2) as f64 * 0.5))
                .collect();
            t.automation.push(l);
        }
        doc.execute(AddTrack::new(i, t)).unwrap();
    }
    let mut a = Arrange::new();
    for t in &doc.project().tracks {
        a.expanded.insert(t.id);
    }
    a.resize(doc.project(), 1920.0, 1080.0);
    let tempo = SegmentTempoMap::new(120.0);
    let env = Env {
        tempo: &tempo,
        sample_rate: 48_000.0,
        root: None,
        playhead: TickTime(0),
        loop_range: None,
    };
    let project = doc.project().clone();
    let start = std::time::Instant::now();
    for _ in 0..10 {
        a.scroll_y += 500.0;
        let _ = a.scene(&project, &env);
    }
    let per_frame = start.elapsed() / 10;
    // Generous for debug builds on slow CI; release is far below a frame.
    assert!(per_frame.as_millis() < 100, "{per_frame:?}");
}

#[test]
fn undo_and_cancel_drop_a_point_selection_they_made_stale() {
    let mut r = Rig::new();
    let lane = r.add_lane(0, AutomationTarget::Pan);
    r.click(r.x(0), r.y(0, 0, 0.5));
    r.click(r.x(4 * BAR), r.y(0, 0, 0.5));
    r.doc.seal();
    // Adding a point between selects it (index 1); undo takes it away, and
    // Delete must not then remove the point at 4 bars in its place.
    r.click(r.x(2 * BAR), r.y(0, 0, 0.75));
    assert!(r.arrange.lanes.points_selected(r.doc.project()));
    // A point alone is a selection for the edit commands.
    assert!(r.arrange.has_selection(r.doc.project()));
    r.doc.undo().unwrap();
    assert!(!r.arrange.lanes.points_selected(r.doc.project()));
    assert!(!r.arrange.has_selection(r.doc.project()));
    r.arrange.delete_selection(&mut r.doc);
    assert_eq!(r.points(lane).len(), 2);
    assert_eq!(r.points(lane)[1].tick, TickTime(4 * BAR));

    // The same after Escape during a click that added a point.
    let at = Pointer::left(r.x(2 * BAR), r.y(0, 0, 0.75));
    r.arrange.press(&mut r.doc, at);
    r.arrange.cancel(&mut r.doc);
    assert_eq!(r.points(lane).len(), 2);
    r.arrange.delete_points(&mut r.doc);
    assert_eq!(r.points(lane).len(), 2);
    let tempo = r.tempo.clone();
    r.arrange.scene(&r.doc.project().clone(), &env(&tempo));
    assert_eq!(r.arrange.lanes.selected_lane(), None);

    // Edits made here keep it.
    r.click(r.x(4 * BAR), r.y(0, 0, 0.5));
    r.arrange.set_point_shape(&mut r.doc, PointShape::Step);
    r.arrange.set_point_shape(&mut r.doc, PointShape::Linear);
    assert!(r.arrange.lanes.points_selected(r.doc.project()));
}

#[test]
fn moving_points_in_time_keeps_their_values() {
    use daw_model::commands::{LaneField, SetLane};
    let mut r = Rig::new();
    let lane = r.add_lane(0, AutomationTarget::Volume);
    // Values the lane can't show, as a take or a file may leave them.
    let pts = vec![
        AutomationPoint::new(TickTime(BAR), -80.0),
        AutomationPoint::new(TickTime(2 * BAR), 12.0),
    ];
    r.doc
        .execute(SetLane {
            id: lane,
            field: LaneField::Points(pts),
        })
        .unwrap();
    r.doc.seal();
    for (from, to) in [(BAR, BAR + BEAT), (2 * BAR, 2 * BAR + BEAT)] {
        let y = r.y(0, 0, if from == BAR { 0.0 } else { 1.0 });
        r.drag((r.x(from), y), (r.x(to), y), |_| {});
    }
    let pts = r.points(lane);
    assert_eq!(pts[0].tick, TickTime(BAR + BEAT));
    assert_eq!(pts[0].value, -80.0);
    assert_eq!(pts[1].tick, TickTime(2 * BAR + BEAT));
    assert_eq!(pts[1].value, 12.0);
}

/// Issue #204 item 8, for lanes: Escape takes a point drag back without
/// leaving it to redo, and a drag back to the start is no edit.
#[test]
fn cancelled_and_returned_point_drags_leave_no_step() {
    let mut r = Rig::new();
    let lane = r.add_lane(0, AutomationTarget::Pan);
    r.click(r.x(BAR), r.y(0, 0, 0.5));
    // Something to redo, which a drag that comes to nothing must leave.
    r.click(r.x(2 * BAR), r.y(0, 0, 0.5));
    r.doc.undo().unwrap();
    let redo = r.doc.history().redo_label();
    let before = r.points(lane);
    let steps = r.doc.history().undo_len();
    let position = r.doc.history().position();
    let tempo = r.tempo.clone();
    let env = env(&tempo);
    let (x, y) = (r.x(BAR), r.y(0, 0, 0.5));

    r.arrange.press(&mut r.doc, Pointer::left(x, y));
    r.arrange
        .motion(&mut r.doc, &env, Pointer::left(x + 64.0, y - 10.0));
    assert_ne!(r.points(lane), before);
    assert_eq!(r.doc.history().undo_len(), steps + 1);
    let o = r.arrange.cancel(&mut r.doc);
    assert!(o.document && o.error.is_none());
    assert_eq!(r.points(lane), before);
    assert_eq!(r.doc.history().redo_len(), 1, "only the old redo step");
    assert_eq!(r.doc.history().redo_label(), redo);
    assert_eq!(r.doc.history().position(), position);

    r.arrange.press(&mut r.doc, Pointer::left(x, y));
    let away = Pointer::left(x + 64.0, y - 10.0);
    assert!(r.arrange.motion(&mut r.doc, &env, away).document);
    // The same spot again is nothing new: no edit, no resync.
    let revision = r.doc.revision();
    assert_eq!(r.arrange.motion(&mut r.doc, &env, away), Outcome::default());
    assert_eq!(r.doc.revision(), revision);
    r.arrange.motion(&mut r.doc, &env, Pointer::left(x, y));
    r.arrange.release(&mut r.doc, Pointer::left(x, y));
    assert_eq!(r.points(lane), before);
    assert_eq!(r.doc.history().undo_len(), steps);
    assert_eq!(r.doc.history().position(), position);

    // Escape during the click that adds a point takes the point away too.
    let x = r.x(3 * BAR);
    r.arrange.press(&mut r.doc, Pointer::left(x, y));
    r.arrange
        .motion(&mut r.doc, &env, Pointer::left(x + 30.0, y - 5.0));
    assert_eq!(r.points(lane).len(), 2);
    assert_eq!(r.doc.history().undo_len(), steps + 1);
    r.arrange.cancel(&mut r.doc);
    assert_eq!(r.points(lane), before);
    assert_eq!(r.doc.history().redo_len(), 1);
    assert_eq!(r.doc.history().redo_label(), redo);
}

/// A drag of several points that ends where it began is still a drag: it
/// keeps them all selected.
#[test]
fn a_returned_drag_keeps_the_points_selected() {
    let mut r = Rig::new();
    let lane = r.add_lane(0, AutomationTarget::Pan);
    for bar in 1..=2 {
        r.click(r.x(bar * BAR), r.y(0, 0, 0.5));
    }
    let (x, y) = (r.x(BAR), r.y(0, 0, 0.5));
    let ctrl = Pointer {
        ctrl: true,
        ..Pointer::left(x, y)
    };
    r.arrange.press(&mut r.doc, ctrl);
    r.arrange.release(&mut r.doc, ctrl);
    let before = r.points(lane);
    let tempo = r.tempo.clone();
    let env = env(&tempo);
    r.arrange.press(&mut r.doc, Pointer::left(x, y));
    r.arrange
        .motion(&mut r.doc, &env, Pointer::left(x + 40.0, y - 10.0));
    assert_ne!(r.points(lane), before);
    r.arrange.motion(&mut r.doc, &env, Pointer::left(x, y));
    r.arrange.release(&mut r.doc, Pointer::left(x, y));
    assert_eq!(r.points(lane), before);
    assert_eq!(
        r.arrange.lanes.selection(r.doc.project()).unwrap().1.len(),
        2
    );
}

/// Issue #204 item 2: a press on a point with a little pointer jitter is a
/// click. It selects the point and leaves it, and the history, alone.
#[test]
fn clicking_a_point_does_not_move_it() {
    let mut r = Rig::new();
    let lane = r.add_lane(0, AutomationTarget::Volume);
    for bar in 1..=2 {
        r.click(r.x(bar * BAR), r.y(0, 0, 0.5));
    }
    r.doc.seal();
    let before = r.points(lane);
    let steps = r.doc.history().undo_len();
    let tempo = r.tempo.clone();
    let env = env(&tempo);

    // Both points selected, then a shaky click on the first.
    let (x, y) = (r.x(BAR), r.y(0, 0, 0.5));
    let ctrl = Pointer {
        ctrl: true,
        ..Pointer::left(x, y)
    };
    r.arrange.press(&mut r.doc, ctrl);
    r.arrange.release(&mut r.doc, ctrl);
    assert_eq!(
        r.arrange.lanes.selection(r.doc.project()).unwrap().1.len(),
        2
    );
    r.arrange.press(&mut r.doc, Pointer::left(x, y));
    for (dx, dy) in [(0.0, 1.0), (1.0, 2.0), (-2.0, 1.0)] {
        let o = r
            .arrange
            .motion(&mut r.doc, &env, Pointer::left(x + dx, y + dy));
        assert!(!o.document);
    }
    r.arrange
        .release(&mut r.doc, Pointer::left(x - 2.0, y + 1.0));
    assert_eq!(r.points(lane), before, "the click changed the value");
    assert_eq!(r.doc.history().undo_len(), steps);
    assert_eq!(
        r.arrange.lanes.selection(r.doc.project()).unwrap().1,
        [0].into_iter().collect(),
        "a click selects only the point clicked"
    );

    // Past the dead zone it is a drag, measured from the press.
    r.arrange.press(&mut r.doc, Pointer::left(x, y));
    r.arrange
        .motion(&mut r.doc, &env, Pointer::left(x, y - 10.0));
    r.arrange.release(&mut r.doc, Pointer::left(x, y - 10.0));
    assert!(r.points(lane)[0].value > before[0].value);
    assert_eq!(r.doc.history().undo_len(), steps + 1);

    // A press that adds a point drags it at once.
    let x = r.x(3 * BAR);
    r.arrange.press(&mut r.doc, Pointer::left(x, y));
    r.arrange
        .motion(&mut r.doc, &env, Pointer::left(x, y - 1.0));
    let added = r.points(lane)[2].value;
    r.arrange
        .motion(&mut r.doc, &env, Pointer::left(x, y - 2.0));
    assert!(r.points(lane)[2].value > added);
    r.arrange.release(&mut r.doc, Pointer::left(x, y - 2.0));
}

#[test]
fn rows_say_where_a_hit_landed() {
    let mut r = Rig::new();
    // Collapsed: no rows.
    assert!(r.arrange.lane_rows(1).is_empty());
    let project = r.doc.project().clone();
    r.arrange.set_expanded(&project, r.tracks[1], true);
    let rows = r.arrange.lane_rows(1);
    assert_eq!(rows.len(), 4);
    assert_eq!(rows[1].target(), Some(AutomationTarget::Pan));
    assert_eq!(rows[1].lane, None);

    let pan = r.add_lane(1, AutomationTarget::Pan);
    assert_eq!(r.arrange.lane_rows(1)[1].lane, Some(pan));
    // A hit names the row it landed in, and frames come from the same rows.
    let x = r.x(BAR);
    let y = r.arrange.lane_rect(1, 1).y + 5.0;
    match r.arrange.hit(r.doc.project(), x, y) {
        Hit::Automation { index, lane, .. } => {
            assert_eq!(index, 1);
            assert_eq!(lane, Some(pan));
        }
        h => panic!("{h:?}"),
    }
    let frame = r.arrange.lane_frame(r.doc.project(), pan).unwrap();
    assert_eq!(frame.rect, r.arrange.lane_rect(1, 1));
    // Rows of a collapsed track are gone, and so are its frames.
    let project = r.doc.project().clone();
    r.arrange.set_expanded(&project, r.tracks[1], false);
    assert!(r.arrange.lane_rows(1).is_empty());
    assert!(r.arrange.lane_frame(&project, pan).is_none());
}

/// Issue #204 item 5.
#[test]
fn select_all_selects_clips_instead_of_points() {
    use daw_core::time::SampleTime;
    use daw_model::Clip;
    use daw_model::commands::AddClip;
    let mut r = Rig::new();
    let lane = r.add_lane(0, AutomationTarget::Pan);
    let track = r.doc.project().tracks[0].id;
    let clip = Clip::new(
        "a",
        TickTime(0),
        TickTime(BAR),
        "missing.wav",
        SampleTime(0),
    );
    r.doc.execute(AddClip::new(track, clip)).unwrap();
    r.doc.seal();
    r.click(r.x(BAR), r.y(0, 0, 0.5));
    assert!(r.arrange.lanes.points_selected(r.doc.project()));

    r.arrange.select_all(r.doc.project());
    assert!(!r.arrange.lanes.points_selected(r.doc.project()));
    r.arrange.delete_selection(&mut r.doc);
    assert!(r.doc.project().tracks[0].clips.is_empty());
    assert_eq!(r.points(lane).len(), 1, "Delete took the point");
}

/// A catalog whose devices' parameters become known later, as a plugin's
/// do once it loads.
#[derive(Default)]
struct Loading {
    params: std::sync::Mutex<Vec<ParamId>>,
    revision: std::sync::atomic::AtomicU64,
}

impl ParamCatalog for Loading {
    fn automatable(&self, _: &Device) -> Vec<ParamId> {
        self.params.lock().unwrap().clone()
    }
    fn scale(&self, device: &Device, param: ParamId) -> Option<LaneScale> {
        Catalog.scale(device, param)
    }
    fn default_value(&self, device: &Device, param: ParamId) -> Option<f64> {
        Catalog.default_value(device, param)
    }
    fn is_instrument(&self, _: &Device) -> bool {
        false
    }
    fn revision(&self) -> u64 {
        self.revision.load(std::sync::atomic::Ordering::Relaxed)
    }
}

#[test]
fn an_open_device_lists_its_parameters_once_they_are_known() {
    let mut r = Rig::new();
    let track = r.tracks[0];
    let dev = Device::new(
        "Filter",
        DeviceSource::Builtin {
            kind: "daw.eq".into(),
        },
    );
    let id = dev.id;
    r.doc
        .execute(AddDevice {
            track,
            index: 0,
            device: dev,
        })
        .unwrap();
    let catalog = Arc::new(Loading::default());
    r.arrange.params = Some(catalog.clone());
    r.arrange.expanded.insert(track);
    r.arrange.open.insert((track, Group::Effects));
    r.arrange.open.insert((track, Group::Device(id)));
    r.arrange.relayout(r.doc.project());
    let before = r.arrange.lane_rows(0).len();

    // Laid out again with nothing changed: the same rows.
    *catalog.params.lock().unwrap() = vec![0, 1];
    r.arrange.relayout(r.doc.project());
    assert_eq!(r.arrange.lane_rows(0).len(), before);

    // The catalog says it changed: the device's parameters show.
    catalog
        .revision
        .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    r.arrange.relayout(r.doc.project());
    assert_eq!(r.arrange.lane_rows(0).len(), before + 2);
    let track = r.doc.project().track(track).unwrap().clone();
    assert_eq!(r.arrange.rows_of(&track).len(), before + 2);
}

#[test]
fn a_device_with_many_parameters_folds_the_rest() {
    use daw_arrange::rows::FIRST_PARAMS;
    let mut r = Rig::new();
    let track = r.tracks[0];
    let dev = Device::new(
        "Big",
        DeviceSource::Builtin {
            kind: "daw.eq".into(),
        },
    );
    let id = dev.id;
    r.doc
        .execute(AddDevice {
            track,
            index: 0,
            device: dev,
        })
        .unwrap();
    let count = FIRST_PARAMS as ParamId + 8;
    let catalog = Arc::new(Loading::default());
    *catalog.params.lock().unwrap() = (0..count).collect();
    r.arrange.params = Some(catalog);
    r.arrange.expanded.insert(track);
    r.arrange.open.insert((track, Group::Effects));
    r.arrange.open.insert((track, Group::Device(id)));
    r.arrange.relayout(r.doc.project());
    let params = |r: &Rig| {
        r.arrange
            .lane_rows(0)
            .iter()
            .filter(|x| {
                matches!(
                    x.kind,
                    RowKind::Control(AutomationTarget::DeviceParam { .. })
                )
            })
            .count()
    };
    let more = |r: &Rig| {
        r.arrange
            .lane_rows(0)
            .iter()
            .position(|x| x.kind == RowKind::Group(Group::More(id)))
    };
    // The first ones, then the fold of the rest, closed.
    assert_eq!(params(&r), FIRST_PARAMS);
    let at = more(&r).expect("a More heading");
    assert_eq!(r.arrange.lane_rows(0)[at].depth, 2);

    // Opened, the rest show inside it.
    r.arrange.open.insert((track, Group::More(id)));
    r.arrange.relayout(r.doc.project());
    assert_eq!(params(&r), count as usize);
    assert!(
        r.arrange.lane_rows(0)[at + 1..=at + 8]
            .iter()
            .all(|x| x.depth == 3)
    );

    // A closed device keeps an automated one of the rest in view, and
    // no fold.
    let last = AutomationTarget::DeviceParam {
        device: id,
        param: count - 1,
    };
    r.add_lane(0, last);
    r.arrange.open.remove(&(track, Group::Device(id)));
    r.arrange.relayout(r.doc.project());
    assert_eq!(params(&r), 1);
    assert_eq!(more(&r), None);
}

/// A catalog that knows a device's parameters only while `known`, as a
/// plugin's are known only while it is loaded.
#[derive(Default)]
struct Unloadable {
    known: std::sync::atomic::AtomicBool,
}

impl Unloadable {
    fn known(&self) -> bool {
        self.known.load(std::sync::atomic::Ordering::Relaxed)
    }

    fn set_known(&self, on: bool) {
        self.known.store(on, std::sync::atomic::Ordering::Relaxed);
    }
}

impl ParamCatalog for Unloadable {
    fn automatable(&self, _: &Device) -> Vec<ParamId> {
        if self.known() { vec![0] } else { Vec::new() }
    }
    fn scale(&self, device: &Device, param: ParamId) -> Option<LaneScale> {
        Catalog.scale(device, param).filter(|_| self.known())
    }
    fn default_value(&self, device: &Device, param: ParamId) -> Option<f64> {
        Catalog
            .default_value(device, param)
            .filter(|_| self.known())
    }
    fn is_instrument(&self, _: &Device) -> bool {
        false
    }
    fn revision(&self) -> u64 {
        u64::from(self.known())
    }
}

#[test]
fn lanes_of_an_undescribed_parameter_are_read_only() {
    use daw_arrange::{Cursor, Refusal};

    let mut r = Rig::new();
    let track = r.tracks[0];
    let dev = Device::new(
        "Plugin",
        DeviceSource::Builtin {
            kind: "daw.eq".into(),
        },
    );
    let device = dev.id;
    r.doc
        .execute(AddDevice {
            track,
            index: 0,
            device: dev,
        })
        .unwrap();
    let catalog = Arc::new(Unloadable::default());
    catalog.set_known(true);
    r.arrange.params = Some(catalog.clone());
    let lane = r.add_lane(0, AutomationTarget::DeviceParam { device, param: 0 });
    r.arrange.open.insert((track, Group::Effects));
    r.arrange.open.insert((track, Group::Device(device)));
    r.arrange.relayout(r.doc.project());

    // While the plugin is loaded, the lane is edited as any other; the
    // first point stays selected.
    r.click(r.x(2 * BAR), r.y(0, 0, 0.25));
    r.click(r.x(BAR), r.y(0, 0, 0.5));
    let points = r.points(lane);
    assert_eq!(points.len(), 2);
    assert!(r.arrange.lanes.points_selected(r.doc.project()));
    let steps = r.doc.history().undo_len();
    let first = |r: &Rig| {
        let scale = Catalog
            .scale(&r.doc.project().tracks[0].devices[0], 0)
            .unwrap();
        (r.x(BAR), r.y(0, 0, scale.to_norm(points[0].value)))
    };

    // Its plugin goes away: the range is unknown and the lane is drawn on
    // a plain 0 to 1 scale, where nothing may change.
    catalog.set_known(false);
    r.arrange.relayout(r.doc.project());
    let refused = Some(Refusal::LaneNotDescribed);
    let at = |r: &Rig, n: f64| r.y(0, 0, LaneScale::UNIT.to_norm(n));
    let (x, y) = (r.x(BAR), at(&r, points[0].value));
    assert_eq!(r.arrange.cursor(r.doc.project(), x, y), Cursor::Arrow);
    let empty = (r.x(3 * BAR), at(&r, 0.5));
    assert_eq!(
        r.arrange.cursor(r.doc.project(), empty.0, empty.1),
        Cursor::Arrow
    );

    // Adding a point.
    let o = r.input(Input::Press(Pointer::left(empty.0, empty.1)));
    assert_eq!(o.error, refused);
    assert!(!o.document);
    r.input(Input::Release(Pointer::left(empty.0, empty.1)));
    // The point menu: there is none, the press says why instead.
    let right = Pointer {
        button: daw_arrange::Button::Right,
        ..Pointer::left(x, y)
    };
    let o = r.input(Input::Press(right));
    assert_eq!((o.error, o.context_menu), (refused.clone(), None));
    r.input(Input::Release(right));
    // Moving one.
    r.drag((x, y), (x + 50.0, at(&r, 1.0)), |_| {});
    // Deleting one, by a double click or the earlier selection.
    let o = r.input(Input::DoubleClick(Pointer::left(x, y)));
    assert_eq!(o.error, refused);
    assert!(!r.arrange.lanes.points_selected(r.doc.project()));
    assert_eq!(r.points(lane), points);
    assert_eq!(r.doc.history().undo_len(), steps, "nothing to undo");

    // A selection made while it was known, then commands on it.
    catalog.set_known(true);
    r.arrange.relayout(r.doc.project());
    let (x, y) = first(&r);
    r.click(x, y);
    assert!(r.arrange.lanes.points_selected(r.doc.project()));
    catalog.set_known(false);
    let o = r.arrange.set_point_shape(&mut r.doc, PointShape::Step);
    assert_eq!(o.error, refused);
    assert_eq!(r.points(lane), points);
    // Delete, likewise.
    catalog.set_known(true);
    let (x, y) = first(&r);
    r.click(x, y);
    catalog.set_known(false);
    let o = r.arrange.delete_points(&mut r.doc);
    assert_eq!(o.error, refused);
    assert_eq!(r.points(lane), points);

    // Back again: editable again.
    catalog.set_known(true);
    r.arrange.relayout(r.doc.project());
    r.click(r.x(3 * BAR), r.y(0, 0, 0.5));
    assert_eq!(r.points(lane).len(), 3);
}

#[test]
fn a_finger_takes_the_nearest_point_from_millimetres_away() {
    let mut r = Rig::new();
    let lane = r.add_lane(0, AutomationTarget::Pan);
    r.click(r.x(BAR), r.y(0, 0, 0.5));
    r.click(r.x(BAR + BEAT), r.y(0, 0, 0.5));
    assert_eq!(r.points(lane).len(), 2);
    // 12 px left of the first point: a mouse press there adds a point, a
    // finger takes the first one (not the second, further away) and drags.
    let from = (r.x(BAR) - 12.0, r.y(0, 0, 0.5));
    let at = |r: &Rig| r.arrange.hit(r.doc.project(), from.0, from.1);
    assert!(matches!(at(&r), Hit::Automation { point: None, .. }));
    r.arrange.set_reach(Reach::finger(8.4));
    assert!(matches!(at(&r), Hit::Automation { point: Some(0), .. }));
    r.drag(from, (from.0, r.y(0, 0, 1.0)), |_| {});
    let points = r.points(lane);
    assert_eq!(points.len(), 2);
    assert!((points[0].value - 1.0).abs() < 1e-9, "{}", points[0].value);
    assert!(points[1].value.abs() < 0.02);
}

#[test]
fn a_double_tap_near_a_point_deletes_only_the_point_under_it() {
    let mut r = Rig::new();
    let lane = r.add_lane(0, AutomationTarget::Pan);
    r.click(r.x(BAR), r.y(0, 0, 0.5));
    r.arrange.set_reach(Reach::finger(8.4));
    // 20 px beside the point: a press takes it, a double tap and the menu
    // do not.
    let (x, y) = (r.x(BAR) + 20.0, r.y(0, 0, 0.5));
    let hit = r.arrange.hit(r.doc.project(), x, y);
    assert!(matches!(hit, Hit::Automation { point: Some(0), .. }));
    let under = r.arrange.under(r.doc.project(), x, y);
    assert!(matches!(under, Hit::Automation { point: None, .. }));
    r.input(Input::DoubleClick(Pointer::left(x, y)));
    assert_eq!(r.points(lane).len(), 1);
    r.input(Input::DoubleClick(Pointer::left(r.x(BAR), y)));
    assert_eq!(r.points(lane).len(), 0);
}

#[test]
fn a_tap_on_a_point_that_slides_a_little_does_not_move_it() {
    let mut r = Rig::new();
    let lane = r.add_lane(0, AutomationTarget::Pan);
    r.click(r.x(BAR), r.y(0, 0, 0.5));
    let before = r.points(lane);
    r.arrange.set_reach(Reach::finger(8.4));
    let from = (r.x(BAR), r.y(0, 0, 0.5));
    r.drag(from, (from.0, from.1 + 6.0), |_| {});
    assert_eq!(r.points(lane), before);
}

/// A device with three parameters, of which a host may automate two.
struct Guarded;

impl ParamCatalog for Guarded {
    fn automatable(&self, _: &Device) -> Vec<ParamId> {
        vec![0, 1]
    }
    fn listed(&self, _: &Device) -> Vec<ParamId> {
        vec![0, 1, 2]
    }
    fn can_automate(&self, _: &Device, param: ParamId) -> bool {
        param < 2
    }
    fn scale(&self, _: &Device, param: ParamId) -> Option<LaneScale> {
        (param < 3).then_some(LaneScale::Range {
            min: 0.0,
            max: 1.0,
            log: false,
            steps: None,
        })
    }
    fn default_value(&self, _: &Device, _: ParamId) -> Option<f64> {
        Some(0.5)
    }
    fn is_instrument(&self, _: &Device) -> bool {
        false
    }
}

#[test]
fn a_parameter_that_cannot_be_automated_has_a_row_and_takes_no_lane() {
    let mut r = Rig::new();
    let track = r.tracks[0];
    let dev = Device::new(
        "EQ",
        DeviceSource::Builtin {
            kind: "daw.eq".into(),
        },
    );
    let param = |param| AutomationTarget::DeviceParam {
        device: dev.id,
        param,
    };
    r.doc
        .execute(AddDevice {
            track,
            index: 0,
            device: dev.clone(),
        })
        .unwrap();
    r.arrange.params = Some(Arc::new(Guarded));
    r.arrange.expanded.insert(track);
    r.arrange.open.insert((track, Group::Effects));
    r.arrange.open.insert((track, Group::Device(dev.id)));
    r.arrange.relayout(r.doc.project());

    // All three have a row under the device's heading.
    let rows: Vec<_> = r
        .arrange
        .lane_rows(0)
        .iter()
        .filter_map(|row| row.target())
        .filter(|t| matches!(t, AutomationTarget::DeviceParam { .. }))
        .collect();
    assert_eq!(rows, [param(0), param(1), param(2)]);
    let row_of = |r: &Rig, target| {
        let rows = r.arrange.lane_rows(0);
        rows.iter()
            .position(|row| row.target() == Some(target))
            .unwrap()
    };

    // Neither a click beside it nor the header's way gives the guarded
    // one a lane, and neither is an error.
    let revision = r.doc.revision();
    let rect = r.arrange.lane_rect(0, row_of(&r, param(2)));
    r.click(r.x(BAR), rect.y + rect.h / 2.0);
    let o = r.arrange.add_lane(&mut r.doc, track, param(2));
    assert!(o.error.is_none(), "{o:?}");
    assert!(!o.document);
    assert_eq!(r.doc.revision(), revision);
    assert!(r.doc.project().track(track).unwrap().automation.is_empty());

    // Its neighbour takes one as ever.
    let rect = r.arrange.lane_rect(0, row_of(&r, param(1)));
    r.click(r.x(BAR), rect.y + rect.h / 2.0);
    let t = r.doc.project().track(track).unwrap();
    assert!(t.lane_for(param(1)).is_some());
}
