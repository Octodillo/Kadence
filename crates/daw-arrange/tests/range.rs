//! The time range in the arrangement: selecting it in the ruler, and
//! Delete, Delete Time and Insert Time on every track at once.

use std::sync::Arc;

use daw_arrange::{Arrange, Env, Pointer, Refusal};
use daw_core::time::{PPQ, SampleTime, SegmentTempoMap, TickTime};
use daw_model::commands::{AddClip, AddLane, AddTrack, EditRegions, RegionEdit};
use daw_model::regions::{Instance, Region};
use daw_model::{
    AutomationLane, AutomationPoint, AutomationTarget, Clip, ClipId, Color, Document, Fade, Note,
    Project, Track, TrackId, TrackKind,
};

const BEAT: i64 = PPQ;
const BAR: i64 = 4 * PPQ;
/// Samples in a beat at 120 bpm and 48 kHz.
const BEAT_SAMPLES: i64 = 24_000;

struct Rig {
    doc: Document,
    arrange: Arrange,
    tempo: SegmentTempoMap,
    audio: TrackId,
    keys: TrackId,
}

impl Rig {
    /// An audio track and an instrument with a note on the first beat of
    /// each of bars 1 to 4 (ticks 0, BAR, ..), the last two bars long; a
    /// volume lane on the audio track and a pan lane on the master, with a
    /// point on each bar line from 0 to 4 bars.
    fn new() -> Self {
        let mut doc = Document::new(Project::new("t"));
        let audio = Track::new(TrackKind::Audio, "voice");
        let mut keys = Track::new(TrackKind::Instrument, "keys");
        let note = |bar: i64, bars: i64| {
            Note::new(
                TickTime(bar * BAR),
                TickTime(bars * BAR),
                60 + bar as u8,
                0.8,
            )
        };
        keys.notes = vec![note(0, 1), note(1, 1), note(2, 1), note(3, 2)].into();
        let (audio_id, keys_id, master) = (audio.id, keys.id, doc.project().master.id);
        doc.execute(AddTrack::new(0, audio)).unwrap();
        doc.execute(AddTrack::new(1, keys)).unwrap();
        for (track, target) in [
            (audio_id, AutomationTarget::Volume),
            (master, AutomationTarget::Pan),
        ] {
            let mut lane = AutomationLane::new(target);
            lane.points = (0..=4)
                .map(|bar| AutomationPoint::new(TickTime(bar * BAR), 0.5))
                .collect();
            doc.execute(AddLane { track, lane }).unwrap();
        }
        doc.seal();
        let mut arrange = Arrange::new();
        arrange.resize(doc.project(), 4000.0, 400.0);
        Self {
            doc,
            arrange,
            tempo: SegmentTempoMap::new(120.0),
            audio: audio_id,
            keys: keys_id,
        }
    }

    fn clip(&mut self, start: i64, length: i64) -> ClipId {
        let mut clip = Clip::new(
            "take",
            TickTime(start),
            TickTime(length),
            "missing.wav",
            SampleTime(1000),
        );
        clip.fade_in = Fade::new(TickTime(BEAT), Default::default());
        clip.fade_out = Fade::new(TickTime(BEAT), Default::default());
        let id = clip.id;
        self.doc.execute(AddClip::new(self.audio, clip)).unwrap();
        self.doc.seal();
        id
    }

    /// A linked region of `bars` bars for the instrument, with a box at
    /// each of `starts` (in bars).
    fn boxes(&mut self, bars: i64, starts: &[i64]) -> Vec<Instance> {
        let region = Region::new("riff", Color(1, 2, 3), TickTime(bars * BAR), [self.keys]);
        let instances: Vec<Instance> = starts
            .iter()
            .map(|bar| Instance::new(region.id, TickTime(bar * BAR)))
            .collect();
        let mut edits = vec![RegionEdit::AddRegion(Arc::new(region))];
        edits.extend(instances.iter().cloned().map(RegionEdit::AddInstance));
        self.doc
            .execute(EditRegions::new("Create Linked Region", edits))
            .unwrap();
        self.doc.seal();
        instances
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

    fn select(&mut self, from: i64, to: i64) {
        self.arrange.select_time_range(TickTime(from), TickTime(to));
    }

    fn run(
        &mut self,
        edit: impl FnOnce(&mut Arrange, &mut Document, &Env) -> daw_arrange::Outcome,
    ) {
        let tempo = self.tempo.clone();
        let out = edit(&mut self.arrange, &mut self.doc, &Self::env(&tempo));
        assert_eq!(out.error, None);
    }

    fn x(&self, tick: i64) -> f64 {
        self.arrange.view.tick_to_x(TickTime(tick))
    }

    /// The instrument's notes: start and length in beats.
    fn notes(&self) -> Vec<(i64, i64)> {
        let notes = &self.doc.project().track(self.keys).unwrap().notes;
        notes
            .iter()
            .map(|n| (n.start.0 / BEAT, n.length.0 / BEAT))
            .collect()
    }

    /// The audio track's clips in time order: start and length in beats,
    /// the file offset in beats past the rig's 1000 samples, and the
    /// lengths of the fades in beats.
    fn clips(&self) -> Vec<(i64, i64, i64, (i64, i64))> {
        let track = self.doc.project().track(self.audio).unwrap();
        let mut clips: Vec<_> = track
            .clips
            .iter()
            .map(|c| {
                (
                    c.start.0 / BEAT,
                    c.length.0 / BEAT,
                    (c.offset.0 - 1000) / BEAT_SAMPLES,
                    (c.fade_in.length.0 / BEAT, c.fade_out.length.0 / BEAT),
                )
            })
            .collect();
        clips.sort_unstable();
        clips
    }

    /// The points of the audio track's lane and of the master's, in beats.
    fn points(&self) -> [Vec<i64>; 2] {
        let project = self.doc.project();
        let of = |track: &Track| -> Vec<i64> {
            let points = track.automation[0].points.iter();
            points.map(|p| p.tick.0 / BEAT).collect()
        };
        [of(project.track(self.audio).unwrap()), of(&project.master)]
    }

    fn box_starts(&self) -> Vec<i64> {
        let instances = self.doc.project().instances.iter();
        instances.map(|i| i.start.0 / BAR).collect()
    }
}

#[test]
fn a_drag_in_the_ruler_selects_a_stretch_and_a_click_ends_it() {
    let mut r = Rig::new();
    let clip = r.clip(0, BAR);
    r.arrange.selection = [clip].into();
    let tempo = r.tempo.clone();
    let env = Rig::env(&tempo);
    let at = |r: &Rig, tick: i64| Pointer::left(r.x(tick), 5.0);

    // Bar 2 to bar 4, drawn backwards and a little off the bar lines.
    let p = Pointer::left(r.x(3 * BAR) + 3.0, 5.0);
    assert_eq!(r.arrange.press(&mut r.doc, p).locate, None);
    let p = Pointer::left(r.x(BAR) - 3.0, 5.0);
    r.arrange.motion(&mut r.doc, &env, p);
    let range = Some((TickTime(BAR), TickTime(3 * BAR)));
    assert_eq!(r.arrange.time_range(), range);
    assert!(r.arrange.selection.is_empty(), "not clips and a range");
    // Escape brings back what was selected.
    r.arrange.cancel(&mut r.doc);
    assert_eq!(r.arrange.time_range(), None);
    assert_eq!(r.arrange.selection, [clip].into());

    let p = at(&r, BAR);
    r.arrange.press(&mut r.doc, p);
    let p = at(&r, 3 * BAR);
    r.arrange.motion(&mut r.doc, &env, p);
    let out = r.arrange.release(&mut r.doc, p);
    assert_eq!(r.arrange.time_range(), range);
    assert_eq!(out.locate, Some(TickTime(BAR)), "play from its start");

    // An edit and its undo leave the stretch: it marks time.
    r.run(|a, doc, env| a.delete(doc, env));
    r.doc.undo().unwrap();
    assert_eq!(r.arrange.time_range(), range);

    // A press on a clip selects the clip instead; so does Select All.
    let p = Pointer::left(r.x(BEAT), r.arrange.row_y(0) + 20.0);
    r.arrange.press(&mut r.doc, p);
    r.arrange.release(&mut r.doc, p);
    assert_eq!(r.arrange.time_range(), None);
    assert_eq!(r.arrange.selection, [clip].into());
    r.select(BAR, 3 * BAR);
    r.arrange.select_all(r.doc.project());
    assert_eq!(r.arrange.time_range(), None);

    // A click in the ruler moves the playhead and ends the range.
    r.select(BAR, 3 * BAR);
    let p = at(&r, 2 * BAR);
    r.arrange.press(&mut r.doc, p);
    let out = r.arrange.release(&mut r.doc, p);
    assert_eq!(out.locate, Some(TickTime(2 * BAR)));
    assert_eq!(r.arrange.time_range(), None);
}

#[test]
fn delete_empties_the_stretch_on_every_track_and_cuts_clips_at_its_edges() {
    let mut r = Rig::new();
    // One clip across the stretch, one inside it, one reaching into it
    // from each side, one clear of it.
    r.clip(0, 6 * BAR);
    let inside = r.clip(BAR + BEAT, BEAT);
    r.clip(BAR + 2 * BEAT, 2 * BAR);
    r.clip(BEAT, BAR);
    r.clip(5 * BAR, BAR);
    let before = r.doc.project().clone();
    let steps = r.doc.history().undo_len();

    r.select(BAR, 3 * BAR);
    r.run(|a, doc, env| a.delete(doc, env));
    assert_eq!(r.doc.history().undo_len(), steps + 1);
    assert_eq!(
        r.doc.history().undo_label().as_deref(),
        Some("Delete in Time Range")
    );
    // Notes that start in it go, however long; the one that sounds into
    // it from before stays whole.
    assert_eq!(r.notes(), [(0, 4), (12, 8)]);
    assert_eq!(r.points(), [vec![0, 12, 16], vec![0, 12, 16]]);
    assert!(r.doc.project().clip(inside).is_none());
    assert_eq!(
        r.clips(),
        [
            // The long clip's two ends: the fade-in stays left, the
            // fade-out right, and the right end plays on from where it is.
            (0, 4, 0, (1, 0)),
            (1, 3, 0, (1, 0)),
            (12, 2, 6, (0, 1)),
            (12, 12, 12, (0, 1)),
            (20, 4, 0, (1, 1)),
        ]
    );
    assert_eq!(
        r.arrange.time_range(),
        Some((TickTime(BAR), TickTime(3 * BAR)))
    );

    r.doc.undo().unwrap();
    assert_eq!(*r.doc.project(), before);
    // Nothing in it: nothing to do, no step.
    r.select(40 * BAR, 41 * BAR);
    r.run(|a, doc, env| a.delete(doc, env));
    assert_eq!(r.doc.history().undo_len(), steps);
}

#[test]
fn delete_time_closes_the_stretch_and_insert_time_opens_it_again() {
    let mut r = Rig::new();
    r.clip(0, 6 * BAR);
    r.clip(5 * BAR, BAR);
    let before = r.doc.project().clone();

    r.select(BAR, 3 * BAR);
    r.run(|a, doc, env| a.delete_time(doc, env));
    assert_eq!(r.doc.history().undo_label().as_deref(), Some("Delete Time"));
    assert_eq!(r.arrange.time_range(), None, "its time is gone");
    assert_eq!(r.notes(), [(0, 4), (4, 8)]);
    assert_eq!(r.points(), [vec![0, 4, 8], vec![0, 4, 8]]);
    assert_eq!(
        r.clips(),
        [(0, 4, 0, (1, 0)), (4, 12, 12, (0, 1)), (12, 4, 0, (1, 1))]
    );

    // A gap of two bars at bar 2: the clip that lies across is cut, and
    // the stretch covers the gap.
    r.select(BAR, 3 * BAR);
    r.run(|a, doc, env| a.insert_time(doc, env));
    assert_eq!(r.doc.history().undo_label().as_deref(), Some("Insert Time"));
    assert_eq!(
        r.arrange.time_range(),
        Some((TickTime(BAR), TickTime(3 * BAR)))
    );
    assert_eq!(r.notes(), [(0, 4), (12, 8)]);
    assert_eq!(r.points(), [vec![0, 12, 16], vec![0, 12, 16]]);
    assert_eq!(
        r.clips(),
        [(0, 4, 0, (1, 0)), (12, 12, 12, (0, 1)), (20, 4, 0, (1, 1))]
    );

    r.doc.undo().unwrap();
    r.doc.undo().unwrap();
    assert_eq!(*r.doc.project(), before);
}

#[test]
fn insert_time_cuts_a_clip_in_two_where_the_gap_opens() {
    let mut r = Rig::new();
    let clip = r.clip(0, 2 * BAR);
    r.select(BAR, 2 * BAR);
    r.run(|a, doc, env| a.insert_time(doc, env));
    assert_eq!(r.clips(), [(0, 4, 0, (1, 0)), (8, 4, 4, (0, 1))]);
    // The first half is the clip there was.
    assert_eq!(r.doc.project().clip(clip).unwrap().start, TickTime(0));
    // A note on the edge moves with what follows; one before it stays.
    assert_eq!(r.notes(), [(0, 4), (8, 4), (12, 4), (16, 8)]);
}

#[test]
fn boxes_of_linked_regions_go_and_move_whole_or_stop_the_edit() {
    let mut r = Rig::new();
    // Boxes of two bars at bars 3, 6 and 9 (ticks 2, 5 and 8 bars).
    r.boxes(2, &[2, 5, 8]);

    // The second box is inside; the third moves up.
    r.select(5 * BAR, 7 * BAR);
    r.run(|a, doc, env| a.delete_time(doc, env));
    assert_eq!(r.box_starts(), [2, 6]);
    r.doc.undo().unwrap();
    assert_eq!(r.box_starts(), [2, 5, 8]);

    // A box across an edge cannot be cut: nothing happens, and why is
    // said.
    let steps = r.doc.history().undo_len();
    let tempo = r.tempo.clone();
    // Delete Time looks at both edges, Insert Time at where the gap opens.
    for (from, to, insert) in [(3, 4, true), (1, 3, false), (3, 9, true)] {
        r.select(from * BAR, to * BAR);
        let across = Some(Refusal::RegionAcrossEdge("riff".into()));
        let env = Rig::env(&tempo);
        assert_eq!(r.arrange.delete_time(&mut r.doc, &env).error, across);
        if insert {
            assert_eq!(r.arrange.insert_time(&mut r.doc, &env).error, across);
        }
        assert_eq!(r.doc.history().undo_len(), steps);
        assert!(r.arrange.time_range().is_some());
    }
    // Delete only empties: the box across the edge stays, the one inside
    // goes.
    r.select(3 * BAR, 7 * BAR);
    r.run(|a, doc, env| a.delete(doc, env));
    assert_eq!(r.box_starts(), [2, 8]);
    r.doc.undo().unwrap();

    // On an edge is not across it.
    r.select(4 * BAR, 5 * BAR);
    r.run(|a, doc, env| a.insert_time(doc, env));
    assert_eq!(r.box_starts(), [2, 6, 9]);
}

#[test]
fn time_that_would_run_past_the_end_of_a_song_is_refused_whole() {
    let mut r = Rig::new();
    let end = daw_model::MAX_PROJECT_TICK.0;
    let before = r.doc.project().clone();
    let steps = r.doc.history().undo_len();
    r.select(0, end);
    let tempo = r.tempo.clone();
    let out = r.arrange.insert_time(&mut r.doc, &Rig::env(&tempo));
    assert!(matches!(out.error, Some(Refusal::Edit(_))));
    assert_eq!(*r.doc.project(), before);
    assert_eq!(r.doc.history().undo_len(), steps);
}

#[test]
fn clips_selected_by_an_edit_end_the_range() {
    let mut r = Rig::new();
    let clip = r.clip(0, BAR);
    let tempo = r.tempo.clone();
    let env = Rig::env(&tempo);

    // Pasted clips are the selection, so Delete is for them.
    r.arrange.selection = [clip].into();
    r.arrange.selected_track = Some(r.audio);
    let copied = r.arrange.copy(r.doc.project()).unwrap();
    r.select(0, BAR);
    let at = TickTime(8 * BAR);
    r.arrange.paste(&mut r.doc, &copied, at).unwrap();
    assert_eq!(r.arrange.time_range(), None);
    assert_eq!(r.arrange.selection.len(), 1);
    r.run(|a, doc, env| a.delete(doc, env));
    assert_eq!(r.clips().len(), 1, "the pasted clip went, not the stretch");
    assert_eq!(r.clips()[0].0, 0);

    // So are the halves of a split.
    r.arrange.selection.clear();
    r.select(4 * BAR, 5 * BAR);
    let out = r.arrange.split_at(&mut r.doc, &env, TickTime(2 * BEAT));
    assert_eq!(out.error, None);
    assert_eq!(r.arrange.time_range(), None);
    assert!(!r.arrange.selection.is_empty());
}

#[test]
fn escape_brings_selected_points_back() {
    let mut r = Rig::new();
    let tempo = r.tempo.clone();
    let env = Rig::env(&tempo);
    let lane = r.doc.project().track(r.audio).unwrap().automation[0].id;
    r.arrange.lanes.select_point(r.doc.project(), lane, 1);

    let p = Pointer::left(r.x(BAR), 5.0);
    r.arrange.press(&mut r.doc, p);
    let p = Pointer::left(r.x(3 * BAR), 5.0);
    r.arrange.motion(&mut r.doc, &env, p);
    assert!(r.arrange.time_range().is_some());
    assert!(!r.arrange.lanes.points_selected(r.doc.project()));
    r.arrange.cancel(&mut r.doc);
    assert_eq!(r.arrange.time_range(), None);
    assert!(r.arrange.lanes.points_selected(r.doc.project()));
}

/// Gives the audio track's volume lane `points`.
fn with_points(r: &mut Rig, points: Vec<AutomationPoint>) {
    let lane = r.doc.project().track(r.audio).unwrap().automation[0].id;
    let field = daw_model::commands::LaneField::Points(points);
    r.doc
        .execute(daw_model::commands::SetLane { id: lane, field })
        .unwrap();
    r.doc.seal();
}

/// What the audio track's volume lane plays at each of `ticks`.
fn played(r: &Rig, ticks: &[i64]) -> Vec<f64> {
    let lane = &r.doc.project().track(r.audio).unwrap().automation[0];
    let at = |&t: &i64| lane.value_at(TickTime(t)).unwrap();
    ticks.iter().map(at).collect()
}

fn point_ticks(r: &Rig) -> Vec<i64> {
    let lane = &r.doc.project().track(r.audio).unwrap().automation[0];
    lane.points.iter().map(|p| p.tick.0).collect()
}

/// #319: the points in the range went, and the line between the points
/// left on either side was drawn anew across it. (`retime.rs` tests the
/// points of each case; this the three edits as the user makes them.)
#[test]
fn automation_outside_the_range_plays_as_it_did() {
    let point = |bar: i64, value| AutomationPoint::new(TickTime(bar * BAR), value);
    let peak = vec![point(0, 0.0), point(2, 1.0), point(4, 0.0)];
    let ramp = vec![point(0, 0.0), point(4, 1.0)];

    // Delete over bars 1 to 3: an edge point on each side, as one step.
    let mut r = Rig::new();
    with_points(&mut r, peak);
    let outside = [BAR / 2, BAR, 3 * BAR + BAR / 2, 4 * BAR];
    let was = played(&r, &outside);
    r.select(BAR, 3 * BAR);
    r.run(|a, doc, env| a.delete(doc, env));
    assert_eq!(played(&r, &outside), was);
    assert_eq!(point_ticks(&r), [0, BAR, 3 * BAR, 4 * BAR]);
    r.doc.undo().unwrap();
    assert_eq!(point_ticks(&r), [0, 2 * BAR, 4 * BAR]);

    // Insert Time in the middle of a ramp: it holds across the gap.
    let mut r = Rig::new();
    with_points(&mut r, ramp.clone());
    let was = played(&r, &[BAR, 2 * BAR, 3 * BAR]);
    r.select(2 * BAR, 6 * BAR);
    r.run(|a, doc, env| a.insert_time(doc, env));
    assert_eq!(played(&r, &[BAR, 2 * BAR, 7 * BAR]), was);
    assert_eq!(played(&r, &[4 * BAR, 6 * BAR]), [0.5, 0.5]);

    // Delete Time out of the middle of a ramp: a jump where it closes.
    let mut r = Rig::new();
    with_points(&mut r, ramp);
    r.select(BAR, 3 * BAR);
    r.run(|a, doc, env| a.delete_time(doc, env));
    assert_eq!(
        played(&r, &[BAR / 2, BAR, BAR + BAR / 2]),
        [0.125, 0.75, 0.875]
    );
}

/// A parameter that takes steps holds each point's value: its lane gets
/// no points for lines it does not play.
#[test]
fn a_stepped_parameters_lane_gets_no_edge_points() {
    use daw_arrange::{LaneScale, ParamCatalog};
    use daw_core::event::ParamId;
    use daw_core::plugin::Steps;
    use daw_model::{Device, DeviceSource};

    #[derive(Debug)]
    struct Switches;
    impl ParamCatalog for Switches {
        fn automatable(&self, _: &Device) -> Vec<ParamId> {
            vec![0]
        }
        fn scale(&self, _: &Device, _: ParamId) -> Option<LaneScale> {
            let steps = Some(Steps(3));
            Some(LaneScale::Range {
                min: 0.0,
                max: 2.0,
                log: false,
                steps,
            })
        }
        fn default_value(&self, _: &Device, _: ParamId) -> Option<f64> {
            Some(0.0)
        }
        fn is_instrument(&self, _: &Device) -> bool {
            false
        }
    }

    let mut r = Rig::new();
    let kind = "daw.eq".into();
    let device = Device::new("EQ", DeviceSource::Builtin { kind });
    let mut lane = AutomationLane::new(AutomationTarget::DeviceParam {
        device: device.id,
        param: 0,
    });
    let point = |bar: i64, value| AutomationPoint::new(TickTime(bar * BAR), value);
    lane.points = vec![point(0, 0.0), point(4, 2.0)];
    let (track, id) = (r.audio, lane.id);
    let add = daw_model::commands::AddDevice {
        track,
        index: 0,
        device,
    };
    r.doc.execute(add).unwrap();
    r.doc.execute(AddLane { track, lane }).unwrap();
    r.doc.seal();
    r.arrange.params = Some(Arc::new(Switches));

    r.select(BAR, 2 * BAR);
    r.run(|a, doc, env| a.insert_time(doc, env));
    let lanes = &r.doc.project().track(track).unwrap().automation;
    let lane = lanes.iter().find(|l| l.id == id).unwrap();
    let ticks: Vec<_> = lane.points.iter().map(|p| p.tick.0).collect();
    assert_eq!(ticks, [0, 5 * BAR]);
}

/// #319: a piece without a fade forgot which shape the clip fades with.
#[test]
fn the_pieces_of_a_cut_clip_keep_its_fade_shapes() {
    use daw_model::FadeShape::EqualPower;
    let mut r = Rig::new();
    let source = "missing.wav";
    let mut clip = Clip::new(
        "take",
        TickTime(0),
        TickTime(8 * BAR),
        source,
        SampleTime(0),
    );
    clip.fade_in = Fade::new(TickTime(BEAT), EqualPower);
    clip.fade_out = Fade::new(TickTime(BEAT), EqualPower);
    r.doc.execute(AddClip::new(r.audio, clip)).unwrap();
    r.doc.seal();
    r.select(2 * BAR, 4 * BAR);
    r.run(|a, doc, env| a.delete(doc, env));
    let clips = &r.doc.project().track(r.audio).unwrap().clips;
    let fades: Vec<_> = clips.iter().map(|c| (c.fade_in, c.fade_out)).collect();
    let (none, beat) = (
        Fade::new(TickTime(0), EqualPower),
        Fade::new(TickTime(BEAT), EqualPower),
    );
    assert_eq!(fades, [(beat, none), (none, beat)]);
}

/// #319: a click that slid a little landed on the grid line, up to half a
/// bar away when zoomed out, where a still click lands where it is.
#[test]
fn a_ruler_click_that_wobbles_moves_the_playhead_like_a_still_one() {
    let mut r = Rig::new();
    let tempo = r.tempo.clone();
    let env = Rig::env(&tempo);
    let x = r.x(BEAT / 3);
    let press = Pointer::left(x, 5.0);
    r.arrange.press(&mut r.doc, press);
    let still = r.arrange.release(&mut r.doc, press).locate;
    assert!(still.is_some_and(|t| t != TickTime(0) && t.0 < BEAT / 2));

    r.arrange.press(&mut r.doc, press);
    let wobble = Pointer::left(x + 9.0, 5.0);
    r.arrange.motion(&mut r.doc, &env, wobble);
    assert_eq!(r.arrange.release(&mut r.doc, wobble).locate, still);
    assert_eq!(r.arrange.time_range(), None);
}

#[test]
fn notes_moved_by_inserted_time_keep_their_lyrics() {
    let mut r = Rig::new();
    let home = daw_model::NoteHome::Track(r.keys);
    let words = |r: &Rig| -> Vec<(daw_model::NoteUid, daw_model::Lyric)> {
        let notes = &r.doc.project().track(r.keys).unwrap().notes;
        notes.iter().map(|n| (n.id, n.lyric.clone())).collect()
    };
    let mut notes = r.doc.project().track(r.keys).unwrap().notes.to_vec();
    for (note, text) in notes.iter_mut().zip(["Glo", "ri", "a", "in"]) {
        note.lyric = daw_model::Lyric::new(text, text);
    }
    r.doc
        .execute(daw_model::commands::EditNotes { home, notes })
        .unwrap();
    let before = words(&r);
    r.select(BAR, 2 * BAR);
    r.run(|a, doc, env| a.insert_time(doc, env));
    assert_eq!(r.notes(), [(0, 4), (8, 4), (12, 4), (16, 8)]);
    assert_eq!(words(&r), before);
}

/// A drag in the ruler that comes back to where it began is a click: the
/// playhead goes where a still click puts it, and the clips or points that
/// were selected are selected again, but not a time range, which a click
/// ends. Escape brings the time range back too.
#[test]
fn a_ruler_drag_that_comes_back_selects_again_what_was_selected_but_no_range() {
    let tempo = SegmentTempoMap::new(120.0);
    let env = Rig::env(&tempo);
    let mut r = Rig::new();
    let clip = r.clip(0, BAR);
    // Off the grid, so that the click and the grid line differ.
    let x = r.x(BEAT / 3);
    let press = Pointer::left(x, 5.0);
    let far = Pointer::left(r.x(3 * BAR), 5.0);
    let back = Pointer::left(x + 2.0, 5.0);
    r.arrange.press(&mut r.doc, press);
    let still = r.arrange.release(&mut r.doc, press).locate;

    r.arrange.selection = [clip].into();
    r.arrange.press(&mut r.doc, press);
    r.arrange.motion(&mut r.doc, &env, far);
    assert!(r.arrange.selection.is_empty());
    r.arrange.motion(&mut r.doc, &env, back);
    let out = r.arrange.release(&mut r.doc, back);
    assert_eq!(out.locate, still);
    assert_eq!(r.arrange.time_range(), None);
    assert_eq!(r.arrange.selection, [clip].into());

    // A time range: Escape brings it back, a drag that came back does not.
    r.arrange.selection.clear();
    r.select(4 * BAR, 5 * BAR);
    r.arrange.press(&mut r.doc, press);
    r.arrange.motion(&mut r.doc, &env, far);
    r.arrange.cancel(&mut r.doc);
    let kept = Some((TickTime(4 * BAR), TickTime(5 * BAR)));
    assert_eq!(r.arrange.time_range(), kept);
    r.arrange.press(&mut r.doc, press);
    r.arrange.motion(&mut r.doc, &env, far);
    r.arrange.motion(&mut r.doc, &env, back);
    let out = r.arrange.release(&mut r.doc, back);
    assert_eq!(out.locate, still);
    assert_eq!(r.arrange.time_range(), None);

    // Automation points.
    let lane = r.doc.project().track(r.audio).unwrap().automation[0].id;
    r.arrange.lanes.select_point(r.doc.project(), lane, 1);
    r.arrange.press(&mut r.doc, press);
    r.arrange.motion(&mut r.doc, &env, far);
    assert!(!r.arrange.lanes.points_selected(r.doc.project()));
    r.arrange.motion(&mut r.doc, &env, back);
    r.arrange.release(&mut r.doc, back);
    assert!(r.arrange.lanes.points_selected(r.doc.project()));
}
