//! Copy, cut, paste and duplicate in the arrange view: clips and
//! automation points, their undo steps, and the pastes that are refused.

use std::collections::BTreeSet;

use daw_arrange::{Arrange, Button, Input, LaneScale, Outcome, PasteRefusal, Pointer, Snap};
use daw_arrange::{Env, Surface};
use daw_core::level::{FADER_MAX_DB, SILENCE_DB};
use daw_core::time::{PPQ, SampleTime, SegmentTempoMap, TickTime};
use daw_model::clipboard::{Clipboard, Content, CopiedNotes};
use daw_model::commands::{AddClip, AddTrack, LaneField, SetLane};
use daw_model::{
    AutomationPoint, AutomationTarget, Clip, ClipId, Document, LaneId, Note, Project, Track,
    TrackId, TrackKind,
};

const BEAT: i64 = PPQ;
const BAR: i64 = 4 * PPQ;

struct Rig {
    doc: Document,
    arrange: Arrange,
    tracks: Vec<TrackId>,
}

impl Rig {
    /// Two audio tracks and an instrument track, snapping off.
    fn new() -> Self {
        let mut doc = Document::new(Project::new("t"));
        let mut tracks = Vec::new();
        for (i, kind) in [TrackKind::Audio, TrackKind::Audio, TrackKind::Instrument]
            .into_iter()
            .enumerate()
        {
            let t = Track::new(kind, format!("T{i}"));
            tracks.push(t.id);
            doc.execute(AddTrack::new(i, t)).unwrap();
        }
        doc.seal();
        let mut arrange = Arrange::new();
        arrange.resize(doc.project(), 1000.0, 900.0);
        arrange.snap = Snap::Off;
        Self {
            doc,
            arrange,
            tracks,
        }
    }

    fn add(&mut self, row: usize, clip: Clip) -> ClipId {
        let id = clip.id;
        self.doc
            .execute(AddClip::new(self.tracks[row], clip))
            .unwrap();
        self.doc.seal();
        id
    }

    fn audio(&mut self, row: usize, start: i64, len: i64) -> ClipId {
        self.add(
            row,
            Clip::new(
                "audio",
                TickTime(start),
                TickTime(len),
                "take.wav",
                SampleTime(7),
            ),
        )
    }

    fn select(&mut self, clips: &[ClipId], row: usize) {
        self.arrange.selection = clips.iter().copied().collect();
        self.arrange.selected_track = Some(self.tracks[row]);
    }

    /// Every clip as (track row, start, length), in track then time order.
    fn layout(&self) -> Vec<(usize, i64, i64)> {
        let tracks = self.doc.project().tracks.iter().enumerate();
        tracks
            .flat_map(|(row, t)| t.clips.iter().map(move |c| (row, c.start.0, c.length.0)))
            .collect()
    }

    fn clip(&self, id: ClipId) -> Clip {
        (**self.doc.project().clip(id).unwrap()).clone()
    }

    fn only_selected(&self) -> ClipId {
        assert_eq!(self.arrange.selection.len(), 1);
        *self.arrange.selection.first().unwrap()
    }

    fn undo_label(&self) -> Option<String> {
        self.doc.history().undo_label()
    }

    // --- Lanes

    /// A lane for `target` on track row `row`, with points at (tick, value).
    fn lane(&mut self, row: usize, target: AutomationTarget, points: &[(i64, f64)]) -> LaneId {
        let o = self
            .arrange
            .add_lane(&mut self.doc, self.tracks[row], target);
        assert!(o.document, "{o:?}");
        let t = self.doc.project().track(self.tracks[row]).unwrap();
        let id = t.automation.iter().find(|l| l.target == target).unwrap().id;
        let points = points
            .iter()
            .map(|&(tick, value)| AutomationPoint::new(TickTime(tick), value))
            .collect();
        self.doc
            .execute(SetLane {
                id,
                field: LaneField::Points(points),
            })
            .unwrap();
        self.doc.seal();
        id
    }

    fn points(&self, lane: LaneId) -> Vec<(i64, f64)> {
        let p = self.doc.project();
        let (t, i) = p.lane_location(lane).unwrap();
        let points = &p.track(t).unwrap().automation[i].points;
        points.iter().map(|p| (p.tick.0, p.value)).collect()
    }

    fn input(&mut self, input: Input) -> Outcome {
        let tempo = SegmentTempoMap::new(120.0);
        let env = Env {
            tempo: &tempo,
            sample_rate: 48_000.0,
            root: None,
            playhead: TickTime(0),
            loop_range: None,
        };
        self.arrange.input(&mut self.doc, &env, input)
    }

    /// Clicks point `index` of `lane`, adding to the selection with `shift`.
    fn click_point(&mut self, lane: LaneId, index: usize, shift: bool) {
        let project = self.doc.project();
        let frame = self.arrange.lane_frame(project, lane).expect("lane shows");
        let (t, i) = project.lane_location(lane).unwrap();
        let (x, y) = frame.point_pos(&project.track(t).unwrap().automation[i].points[index]);
        let p = Pointer {
            shift,
            ..Pointer::left(x, y)
        };
        self.input(Input::Press(p));
        self.input(Input::Release(p));
    }

    fn selected_points(&self) -> Option<(LaneId, BTreeSet<usize>)> {
        self.arrange.lanes.selection(self.doc.project()).cloned()
    }
}

fn paste(r: &mut Rig, clipboard: &Clipboard, at: i64) -> Result<Outcome, PasteRefusal> {
    r.arrange.paste(&mut r.doc, clipboard, TickTime(at))
}

// ---------------------------------------------------------------------------
// Clips

#[test]
fn a_copied_clip_pastes_at_the_playhead_on_the_selected_track() {
    let mut r = Rig::new();
    let a = r.audio(0, BAR, 2 * BAR);
    r.select(&[a], 0);
    let clipboard = r.arrange.copy(r.doc.project()).expect("a clip is selected");
    // Copying changes nothing.
    assert_eq!(r.layout(), [(0, BAR, 2 * BAR)]);
    assert!(!r.doc.history().can_redo());
    let steps = r.doc.history().undo_len();

    r.arrange.selected_track = Some(r.tracks[1]);
    assert_eq!(
        r.arrange
            .can_paste(r.doc.project(), &clipboard, TickTime(0)),
        Ok(())
    );
    let o = paste(&mut r, &clipboard, 5 * BAR).unwrap();
    assert!(o.document);
    // The playhead goes to the end of the pasted clip.
    assert_eq!(o.locate, Some(TickTime(7 * BAR)));
    assert_eq!(r.layout(), [(0, BAR, 2 * BAR), (1, 5 * BAR, 2 * BAR)]);

    // The copy is selected, and is the original but for its ID and place.
    let copy = r.only_selected();
    assert_ne!(copy, a);
    let mut expected = r.clip(a);
    expected.id = copy;
    expected.start = TickTime(5 * BAR);
    assert_eq!(r.clip(copy), expected);

    // One undo step, which redo brings back as it was.
    assert_eq!(r.doc.history().undo_len(), steps + 1);
    assert_eq!(r.undo_label().as_deref(), Some("Paste"));
    r.doc.undo().unwrap();
    assert_eq!(r.layout(), [(0, BAR, 2 * BAR)]);
    r.doc.redo().unwrap();
    assert_eq!(r.clip(copy), expected);

    // A clipboard pastes as often as asked, each time as new clips.
    paste(&mut r, &clipboard, 9 * BAR).unwrap();
    assert_ne!(r.only_selected(), copy);
    assert_eq!(r.layout().len(), 3);
}

#[test]
fn clips_from_several_tracks_keep_their_layout() {
    let mut r = Rig::new();
    let a = r.audio(0, 2 * BAR, BAR);
    let m = r.audio(1, 2 * BAR + BEAT, BAR);
    let other = r.audio(1, 0, BAR);
    r.select(&[a, m], 0);
    let clipboard = r.arrange.copy(r.doc.project()).unwrap();
    assert_eq!(clipboard.span(), TickTime(BAR + BEAT));

    let o = paste(&mut r, &clipboard, 8 * BAR).unwrap();
    assert_eq!(o.locate, Some(TickTime(9 * BAR + BEAT)));
    assert_eq!(
        r.layout(),
        [
            (0, 2 * BAR, BAR),
            (0, 8 * BAR, BAR),
            (1, 0, BAR),
            (1, 2 * BAR + BEAT, BAR),
            (1, 8 * BAR + BEAT, BAR),
        ]
    );
    assert_eq!(r.arrange.selection.len(), 2);
    assert!(!r.arrange.selection.contains(&other));

    // The copies are clips of their own.
    let ids: Vec<ClipId> = r.arrange.selection.iter().copied().collect();
    assert!(!ids.contains(&a) && !ids.contains(&m));
    r.doc.project().validate().unwrap();
}

#[test]
fn a_paste_with_nowhere_to_go_changes_nothing_and_says_why() {
    let mut r = Rig::new();
    // A fourth track, so the tracks are audio, audio, instrument, audio.
    let last = Track::new(TrackKind::Audio, "T3");
    r.tracks.push(last.id);
    r.doc.execute(AddTrack::new(3, last)).unwrap();
    r.doc.seal();
    let a = r.audio(0, 0, BAR);
    let b = r.audio(1, 0, BAR);
    r.select(&[a, b], 0);
    let both = r.arrange.copy(r.doc.project()).unwrap();
    r.select(&[b], 1);
    let one = r.arrange.copy(r.doc.project()).unwrap();
    let before = r.doc.project().clone();
    let steps = r.doc.history().undo_len();
    let tracks = r.tracks.clone();

    let refused = |r: &mut Rig, clipboard: &Clipboard, why: PasteRefusal| {
        assert_eq!(
            r.arrange.can_paste(r.doc.project(), clipboard, TickTime(0)),
            Err(why.clone())
        );
        assert_eq!(paste(r, clipboard, 4 * BAR), Err(why));
        assert_eq!(*r.doc.project(), before);
        assert_eq!(r.doc.history().undo_len(), steps);
    };

    // The second clip was a track below the first: from the last track
    // that is past the end.
    r.arrange.selected_track = Some(r.tracks[3]);
    refused(&mut r, &both, PasteRefusal::TooFewTracks);
    // An instrument track takes no clips, whichever of them lands on it.
    r.arrange.selected_track = Some(r.tracks[2]);
    refused(&mut r, &one, PasteRefusal::WrongTrackKind(tracks[2]));
    r.arrange.selected_track = Some(r.tracks[1]);
    refused(&mut r, &both, PasteRefusal::WrongTrackKind(tracks[2]));
    // No track, or one that is gone (the master track holds no clips).
    r.arrange.selected_track = None;
    refused(&mut r, &one, PasteRefusal::NoTrackSelected);
    r.arrange.selected_track = Some(r.doc.project().master.id);
    refused(&mut r, &one, PasteRefusal::NoTrackSelected);

    // Notes belong in the piano roll.
    let note = Note::new(TickTime(0), TickTime(BEAT), 60, 0.8);
    let notes = Clipboard::notes([CopiedNotes::new(r.tracks[2], "keys", vec![note])]).unwrap();
    r.arrange.selected_track = Some(r.tracks[2]);
    refused(&mut r, &notes, PasteRefusal::NotForThisView);

    // Past the end of the timeline the model refuses, however far past.
    r.arrange.selected_track = Some(r.tracks[0]);
    for far in [daw_model::MAX_PROJECT_TICK.0 + 1, i64::MAX] {
        assert!(matches!(
            paste(&mut r, &both, far),
            Err(PasteRefusal::Edit(_))
        ));
    }
    assert_eq!(*r.doc.project(), before);
    assert_eq!(r.doc.history().undo_len(), steps);
}

#[test]
fn a_paste_that_only_partly_fits_leaves_nothing_behind() {
    let mut r = Rig::new();
    let a = r.audio(0, 0, BAR);
    let b = r.audio(0, 2 * BAR, BAR);
    r.select(&[a, b], 0);
    let clipboard = r.arrange.copy(r.doc.project()).unwrap();
    let before = r.doc.project().clone();
    let steps = r.doc.history().undo_len();
    // The first clip would start on the last tick; the second past it.
    let at = daw_model::MAX_PROJECT_TICK.0;
    assert!(matches!(
        paste(&mut r, &clipboard, at),
        Err(PasteRefusal::Edit(_))
    ));
    assert_eq!(*r.doc.project(), before);
    assert_eq!(r.doc.history().undo_len(), steps);
    assert_eq!(r.arrange.selection, BTreeSet::from([a, b]));
}

#[test]
fn cut_takes_the_clips_and_pastes_them_back_elsewhere() {
    let mut r = Rig::new();
    let a = r.audio(0, BAR, BAR);
    let b = r.audio(0, 3 * BAR, BAR);
    let kept = r.audio(1, 0, BAR);
    let original = r.clip(a);
    r.select(&[a, b], 0);

    let (clipboard, o) = r.arrange.cut(&mut r.doc);
    let clipboard = clipboard.expect("two clips were cut");
    assert!(o.document);
    assert_eq!(r.layout(), [(1, 0, BAR)]);
    assert!(r.arrange.selection.is_empty());
    assert_eq!(r.undo_label().as_deref(), Some("Cut Clips"));

    paste(&mut r, &clipboard, 0).unwrap();
    assert_eq!(r.layout(), [(0, 0, BAR), (0, 2 * BAR, BAR), (1, 0, BAR)]);
    // Undoing the paste and the cut puts the very clips back.
    r.doc.undo().unwrap();
    r.doc.undo().unwrap();
    assert_eq!(r.clip(a), original);
    assert!(r.doc.project().clip(kept).is_some());

    // One clip is named as one, and nothing selected cuts nothing.
    r.select(&[a], 0);
    r.arrange.cut(&mut r.doc);
    assert_eq!(r.undo_label().as_deref(), Some("Cut Clip"));
    let steps = r.doc.history().undo_len();
    let (nothing, o) = r.arrange.cut(&mut r.doc);
    assert_eq!((nothing, o), (None, Outcome::default()));
    assert_eq!(r.doc.history().undo_len(), steps);
    assert_eq!(r.arrange.copy(r.doc.project()), None);
}

#[test]
fn duplicate_copies_each_clip_after_the_selection_on_its_own_track() {
    let mut r = Rig::new();
    let a = r.audio(0, BAR, BAR);
    let m = r.audio(1, BAR + BEAT, 2 * BAR);
    // Whichever track is selected: the copies stay with their originals.
    r.select(&[a, m], 2);
    let o = r.arrange.duplicate_selection(&mut r.doc);
    assert!(o.document);
    assert_eq!(o.locate, None);
    // The selection runs from bar 1 to bar 3 and a beat; the copies start
    // where it ends.
    let shift = 2 * BAR + BEAT;
    assert_eq!(
        r.layout(),
        [
            (0, BAR, BAR),
            (0, BAR + shift, BAR),
            (1, BAR + BEAT, 2 * BAR),
            (1, BAR + BEAT + shift, 2 * BAR),
        ]
    );
    assert_eq!(r.arrange.selection.len(), 2);
    assert!(!r.arrange.selection.contains(&a) && !r.arrange.selection.contains(&m));
    assert_eq!(r.undo_label().as_deref(), Some("Duplicate"));
    r.doc.undo().unwrap();
    assert_eq!(r.layout().len(), 2);
    r.doc.project().validate().unwrap();
}

#[test]
fn a_clipboard_survives_the_system_clipboard() {
    let mut r = Rig::new();
    let a = r.audio(0, BAR, BAR);
    let m = r.audio(1, BAR, BAR);
    r.select(&[a, m], 0);
    let copied = r.arrange.copy(r.doc.project()).unwrap();
    let read = Clipboard::from_json(&copied.to_json(None).unwrap()).unwrap();
    assert_eq!(read, copied);
    paste(&mut r, &read, 4 * BAR).unwrap();
    assert_eq!(r.layout().len(), 4);
    r.doc.project().validate().unwrap();
}

// ---------------------------------------------------------------------------
// Automation points

#[test]
fn copied_points_paste_on_the_lane_last_clicked_and_replace_what_they_cover() {
    let mut r = Rig::new();
    let from = r.lane(
        0,
        AutomationTarget::Pan,
        &[(0, -1.0), (BEAT, 0.25), (BAR, 1.0)],
    );
    let to = r.lane(
        1,
        AutomationTarget::Pan,
        &[(0, 0.0), (2 * BAR + BEAT, 0.5), (3 * BAR, -0.5)],
    );
    r.click_point(from, 1, false);
    r.click_point(from, 2, true);
    // The selected points come before the selected clips.
    let clip = r.audio(0, 0, BAR);
    r.arrange.selection.insert(clip);
    let clipboard = r
        .arrange
        .copy(r.doc.project())
        .expect("points are selected");
    let Content::Points(copied) = clipboard.content() else {
        panic!("{clipboard:?}");
    };
    assert_eq!(copied.points.len(), 2);
    assert_eq!(copied.target, AutomationTarget::Pan);
    assert_eq!(clipboard.span(), TickTime(BAR - BEAT));

    // Nothing was clicked on the other lane yet.
    r.arrange.lanes.focus(to);
    assert_eq!(
        r.arrange
            .can_paste(r.doc.project(), &clipboard, TickTime(0)),
        Ok(())
    );
    let o = paste(&mut r, &clipboard, 2 * BAR).unwrap();
    assert!(o.document);
    // The playhead goes a grid step (a beat, with snapping off) past the
    // last pasted point.
    assert_eq!(o.locate, Some(TickTime(3 * BAR)));
    // The point inside the pasted stretch is gone; those around it stay.
    assert_eq!(
        r.points(to),
        [
            (0, 0.0),
            (2 * BAR, 0.25),
            (3 * BAR - BEAT, 1.0),
            (3 * BAR, -0.5)
        ]
    );
    assert_eq!(r.points(from).len(), 3);
    // The pasted points are selected, and the clips no longer.
    assert_eq!(r.selected_points(), Some((to, BTreeSet::from([1, 2]))));
    assert!(r.arrange.selection.is_empty());

    assert_eq!(r.undo_label().as_deref(), Some("Paste Automation"));
    r.doc.undo().unwrap();
    assert_eq!(
        r.points(to),
        [(0, 0.0), (2 * BAR + BEAT, 0.5), (3 * BAR, -0.5)]
    );
}

/// Any program can put text under Kadence's type on the clipboard, with
/// values no fader reaches.
#[test]
fn pasted_points_are_held_to_the_range_of_their_lane() {
    let mut r = Rig::new();
    let lane = r.lane(0, AutomationTarget::Volume, &[(0, -6.0), (BAR, -3.0)]);
    r.click_point(lane, 0, false);
    r.click_point(lane, 1, true);
    let copied = r.arrange.copy(r.doc.project()).unwrap();
    let text = copied.to_json(None).unwrap();
    let text = text.replace("\"value\":-6.0", "\"value\":1e300");
    let text = text.replace("\"value\":-3.0", "\"value\":-1e300");
    let hostile = Clipboard::from_json(&text).expect("the text is read");
    paste(&mut r, &hostile, 2 * BAR).expect("pastes");
    let top = (2 * BAR, FADER_MAX_DB);
    let bottom = (3 * BAR, SILENCE_DB);
    assert_eq!(r.points(lane)[2..], [top, bottom]);
}

#[test]
fn points_land_as_high_in_a_lane_for_something_else() {
    let mut r = Rig::new();
    // Pan runs -1 to 1, so 0.5 is three quarters up.
    let pan = r.lane(0, AutomationTarget::Pan, &[(0, 0.5), (BEAT, -1.0)]);
    let volume = r.lane(0, AutomationTarget::Volume, &[]);
    r.click_point(pan, 0, false);
    r.click_point(pan, 1, true);
    let clipboard = r.arrange.copy(r.doc.project()).unwrap();

    r.arrange.lanes.focus(volume);
    paste(&mut r, &clipboard, BAR).unwrap();
    let pasted = r.points(volume);
    let level = LaneScale::LEVEL;
    assert_eq!(pasted.len(), 2);
    assert_eq!(pasted[0].0, BAR);
    assert!(
        // Drawn levels are kept to a hundredth of a dB.
        (level.to_norm(pasted[0].1) - 0.75).abs() < 1e-3,
        "{pasted:?}"
    );
    // The bottom of a level lane is silence.
    assert_eq!(pasted[1], (BAR + BEAT, daw_core::level::SILENCE_DB));

    // Back on a pan lane the values are exactly what was copied.
    r.arrange.lanes.focus(pan);
    paste(&mut r, &clipboard, 2 * BAR).unwrap();
    assert_eq!(r.points(pan)[2..], [(2 * BAR, 0.5), (2 * BAR + BEAT, -1.0)]);
}

#[test]
fn cut_points_leave_their_lane_ready_for_the_paste() {
    let mut r = Rig::new();
    let lane = r.lane(
        0,
        AutomationTarget::Pan,
        &[(0, 0.0), (BEAT, 0.5), (BAR, 1.0)],
    );
    r.click_point(lane, 1, false);
    let (clipboard, o) = r.arrange.cut(&mut r.doc);
    let clipboard = clipboard.expect("a point was cut");
    assert!(o.document);
    assert_eq!(r.points(lane), [(0, 0.0), (BAR, 1.0)]);
    assert_eq!(r.undo_label().as_deref(), Some("Cut Automation"));
    assert!(!r.arrange.lanes.points_selected(r.doc.project()));

    // Cutting again takes nothing, and neither Delete nor Duplicate have
    // points to work on.
    let steps = r.doc.history().undo_len();
    assert_eq!(r.arrange.cut(&mut r.doc), (None, Outcome::default()));
    r.arrange.delete_selection(&mut r.doc);
    r.arrange.duplicate_selection(&mut r.doc);
    assert_eq!(r.doc.history().undo_len(), steps);

    paste(&mut r, &clipboard, 2 * BAR).unwrap();
    assert_eq!(r.points(lane), [(0, 0.0), (BAR, 1.0), (2 * BAR, 0.5)]);
    r.doc.undo().unwrap();
    r.doc.undo().unwrap();
    assert_eq!(r.points(lane), [(0, 0.0), (BEAT, 0.5), (BAR, 1.0)]);
}

#[test]
fn duplicate_repeats_the_selected_points_a_grid_step_on() {
    let mut r = Rig::new();
    let lane = r.lane(
        0,
        AutomationTarget::Pan,
        &[(0, 0.0), (BEAT, 0.5), (2 * BEAT + 7, 1.0), (3 * BEAT, -1.0)],
    );
    r.click_point(lane, 0, false);
    r.click_point(lane, 1, true);
    // With snapping off a step is a beat: the copies start at beat 2 and
    // replace the point they cover up to beat 3.
    let o = r.arrange.duplicate_selection(&mut r.doc);
    assert!(o.document);
    assert_eq!(
        r.points(lane),
        [(0, 0.0), (BEAT, 0.5), (2 * BEAT, 0.0), (3 * BEAT, 0.5)]
    );
    assert_eq!(r.selected_points(), Some((lane, BTreeSet::from([2, 3]))));
    assert_eq!(r.undo_label().as_deref(), Some("Duplicate Automation"));
    r.doc.undo().unwrap();
    assert_eq!(r.points(lane).len(), 4);
}

#[test]
fn points_need_a_lane_that_shows() {
    let mut r = Rig::new();
    let lane = r.lane(0, AutomationTarget::Pan, &[(0, 0.0)]);
    r.click_point(lane, 0, false);
    let clipboard = r.arrange.copy(r.doc.project()).unwrap();
    let before = r.doc.project().clone();

    // A view no lane was worked on in has none to paste on.
    let mut fresh = Arrange::new();
    fresh.resize(r.doc.project(), 1000.0, 900.0);
    fresh.snap = Snap::Off;
    fresh.expanded = r.arrange.expanded.clone();
    fresh.relayout(r.doc.project());
    assert_eq!(
        fresh.can_paste(r.doc.project(), &clipboard, TickTime(0)),
        Err(PasteRefusal::NoLane)
    );
    assert_eq!(
        fresh.paste(&mut r.doc, &clipboard, TickTime(BAR)),
        Err(PasteRefusal::NoLane)
    );
    r.arrange = fresh;

    // A right click between points is enough to say where Paste goes.
    let frame = r.arrange.lane_frame(r.doc.project(), lane).unwrap();
    let p = Pointer {
        button: Button::Right,
        ..Pointer::left(frame.tick_x(TickTime(2 * BAR)), frame.value_y(0.0))
    };
    r.input(Input::Press(p));
    r.input(Input::Release(p));
    assert_eq!(*r.doc.project(), before);
    assert_eq!(
        r.arrange
            .can_paste(r.doc.project(), &clipboard, TickTime(0)),
        Ok(())
    );

    // Hidden, the lane takes nothing.
    let project = r.doc.project().clone();
    r.arrange.set_expanded(&project, r.tracks[0], false);
    assert_eq!(paste(&mut r, &clipboard, BAR), Err(PasteRefusal::NoLane));
    assert_eq!(*r.doc.project(), before);
}

#[test]
fn the_lane_stays_the_paste_target_through_undo() {
    let mut r = Rig::new();
    let lane = r.lane(0, AutomationTarget::Pan, &[(0, 0.0), (BEAT, 0.5)]);
    r.click_point(lane, 1, false);
    let (clipboard, _) = r.arrange.cut(&mut r.doc);
    let clipboard = clipboard.unwrap();
    let can_paste = |r: &Rig| {
        r.arrange
            .can_paste(r.doc.project(), &clipboard, TickTime(0))
    };

    // Undoing the cut changes the lane's points under the view.
    r.doc.undo().unwrap();
    r.arrange.relayout(r.doc.project());
    assert_eq!(can_paste(&r), Ok(()));
    paste(&mut r, &clipboard, BAR).unwrap();
    assert_eq!(r.points(lane), [(0, 0.0), (BEAT, 0.5), (BAR, 0.5)]);

    // And so does undoing a paste, and redoing one.
    r.doc.undo().unwrap();
    paste(&mut r, &clipboard, 2 * BAR).unwrap();
    assert_eq!(r.points(lane), [(0, 0.0), (BEAT, 0.5), (2 * BAR, 0.5)]);
    r.doc.undo().unwrap();
    r.doc.redo().unwrap();
    assert_eq!(r.points(lane), [(0, 0.0), (BEAT, 0.5), (2 * BAR, 0.5)]);

    // Duplicating clips leaves it the target too.
    let clip = r.audio(0, 0, BAR);
    r.select(&[clip], 0);
    r.arrange.duplicate_selection(&mut r.doc);
    assert_eq!(can_paste(&r), Ok(()));

    // Until the lane itself goes.
    r.arrange.remove_lane(&mut r.doc, lane);
    assert_eq!(can_paste(&r), Err(PasteRefusal::NoLane));
}

#[test]
fn pasting_again_where_the_playhead_went_repeats_the_shape() {
    let mut r = Rig::new();
    let lane = r.lane(0, AutomationTarget::Pan, &[(0, -1.0), (BEAT, 1.0)]);
    r.click_point(lane, 0, false);
    r.click_point(lane, 1, true);
    let clipboard = r.arrange.copy(r.doc.project()).unwrap();

    let first = paste(&mut r, &clipboard, BAR).unwrap();
    let next = first.locate.expect("a paste moves the playhead");
    assert_eq!(next, TickTime(BAR + 2 * BEAT));
    paste(&mut r, &clipboard, next.0).unwrap();
    // Both ramps are whole.
    assert_eq!(
        r.points(lane),
        [
            (0, -1.0),
            (BEAT, 1.0),
            (BAR, -1.0),
            (BAR + BEAT, 1.0),
            (BAR + 2 * BEAT, -1.0),
            (BAR + 3 * BEAT, 1.0)
        ]
    );

    // Clips follow on end to end.
    r.arrange.lanes.clear_selection();
    let clip = r.audio(0, 0, BAR);
    r.select(&[clip], 0);
    let clips = r.arrange.copy(r.doc.project()).unwrap();
    let first = paste(&mut r, &clips, 4 * BAR).unwrap();
    paste(&mut r, &clips, first.locate.unwrap().0).unwrap();
    assert_eq!(
        r.layout(),
        [(0, 0, BAR), (0, 4 * BAR, BAR), (0, 5 * BAR, BAR)]
    );
}

#[test]
fn values_on_the_scale_are_kept_as_they_are_on_a_lane_for_the_same_thing() {
    let mut r = Rig::new();
    // Levels no drawn point has: between hundredths of a dB, under the
    // fader's floor, and over its top. The first is on the scale and is
    // kept to the last digit; the others go to its ends.
    let odd = [(0, -6.123456), (BEAT, -70.0), (2 * BEAT, 30.0)];
    let kept = [-6.123456, SILENCE_DB, FADER_MAX_DB];
    let lane = r.lane(0, AutomationTarget::Volume, &odd);
    let other = r.lane(1, AutomationTarget::Volume, &[]);
    for i in 0..3 {
        r.click_point(lane, i, i > 0);
    }
    let clipboard = r.arrange.copy(r.doc.project()).unwrap();

    r.arrange.duplicate_selection(&mut r.doc);
    let doubled = r.points(lane);
    assert_eq!(doubled.len(), 6);
    let values: Vec<f64> = doubled[3..].iter().map(|p| p.1).collect();
    assert_eq!(values, kept);

    // Another track's volume lane means the same by them, also after a
    // trip over the system clipboard.
    let read = Clipboard::from_json(&clipboard.to_json(None).unwrap()).unwrap();
    r.arrange.lanes.focus(other);
    paste(&mut r, &read, BAR).unwrap();
    let ticks = [BAR, BAR + BEAT, BAR + 2 * BEAT];
    assert_eq!(
        r.points(other),
        ticks.into_iter().zip(kept).collect::<Vec<_>>()
    );
}

#[test]
fn duplicate_puts_points_on_the_next_grid_line() {
    use daw_midi::grid::{Division, Grid};
    let mut r = Rig::new();
    r.arrange.snap = Snap::Fixed(Grid::new(Division::Bar));
    let lane = r.lane(0, AutomationTarget::Pan, &[(BEAT, 0.0), (BAR + 7, 0.5)]);
    r.click_point(lane, 0, false);
    r.click_point(lane, 1, true);
    r.arrange.duplicate_selection(&mut r.doc);
    // The next bar line after the last point; the copies keep their spacing.
    assert_eq!(
        r.points(lane),
        [
            (BEAT, 0.0),
            (BAR + 7, 0.5),
            (2 * BAR, 0.0),
            (3 * BAR - BEAT + 7, 0.5)
        ]
    );
}

#[test]
fn nothing_pastes_before_the_start_of_the_timeline() {
    let mut r = Rig::new();
    let lane = r.lane(0, AutomationTarget::Pan, &[(0, 0.0)]);
    r.click_point(lane, 0, false);
    let points = r.arrange.copy(r.doc.project()).unwrap();
    r.arrange.lanes.clear_selection();
    let clip = r.audio(0, 0, BAR);
    r.select(&[clip], 0);
    let clips = r.arrange.copy(r.doc.project()).unwrap();
    let before = r.doc.project().clone();
    for clipboard in [&points, &clips] {
        assert_eq!(
            r.arrange
                .can_paste(r.doc.project(), clipboard, TickTime(-1)),
            Err(PasteRefusal::BeforeStart)
        );
        for at in [-1, i64::MIN] {
            assert_eq!(paste(&mut r, clipboard, at), Err(PasteRefusal::BeforeStart));
        }
    }
    assert_eq!(*r.doc.project(), before);
    // Past its end the model refuses points as it does clips.
    assert!(matches!(
        paste(&mut r, &points, i64::MAX),
        Err(PasteRefusal::Edit(_))
    ));
    assert_eq!(*r.doc.project(), before);
}

#[test]
fn a_pasted_audio_clip_names_its_file_as_the_project_does() {
    let mut r = Rig::new();
    let dir = tempfile::tempdir().unwrap();
    r.doc.save_as(dir.path().join("song")).unwrap();
    let root = r.doc.bundle().expect("saved").root().to_path_buf();
    // "take.wav" is a path inside the bundle.
    let a = r.audio(0, 0, BAR);
    r.select(&[a], 0);
    let copied = r.arrange.copy(r.doc.project()).unwrap();
    let json = copied.to_json(Some(&root)).unwrap();

    // Back in the same project the whole path is inside the bundle again.
    let read = Clipboard::from_json(&json).unwrap();
    assert_eq!(read.sources().next(), Some(root.join("take.wav").as_path()));
    paste(&mut r, &read, 2 * BAR).unwrap();
    let audio = &r.clip(r.only_selected());
    assert_eq!(audio.source, std::path::Path::new("take.wav"));

    // In a project elsewhere it stays the whole path to the same file.
    let mut elsewhere = Rig::new();
    elsewhere.arrange.selected_track = Some(elsewhere.tracks[0]);
    paste(&mut elsewhere, &read, 0).unwrap();
    let audio = &elsewhere.clip(elsewhere.only_selected());
    assert_eq!(audio.source, root.join("take.wav"));
}
