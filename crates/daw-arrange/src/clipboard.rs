//! Copy, cut, paste and duplicate, for the clips of the arrange view and
//! for the automation points of any view that shows lanes.
//!
//! Nothing here keeps a clipboard: `copy` and `cut` hand the front end a
//! [`Clipboard`], which it gives back to `paste` (after a trip over the
//! system clipboard, if it likes). What is selected decides what Copy,
//! Cut and Duplicate take, as it does for Delete: the selected automation
//! points if there are any, the selected clips otherwise.
//!
//! Paste puts the earliest thing copied at a time the front end names,
//! usually the playhead:
//!
//! - clips go on the selected track, and clips copied from the tracks
//!   below their topmost one on the tracks as far below it;
//! - points go on the lane last worked on (see
//!   [`LaneEditor::focused_lane`]), and replace the points in the stretch
//!   of time they cover. On a lane for the same thing they keep their
//!   values; on any other they sit as high as they did in their own.
//!
//! Every one of these is one undo step. A paste that can go nowhere changes
//! nothing and says why in a [`PasteRefusal`].

use std::collections::BTreeSet;
use std::mem;
use std::ops::ControlFlow;

use daw_core::time::TickTime;
use daw_model::clipboard::{Clipboard, Content, CopiedClip, CopiedPoints};
use daw_model::commands::{AddClip, Batch, RemoveClip};
use daw_model::files::source_for;
use daw_model::{
    AutomationPoint, AutomationTarget, Clip, ClipId, Command, Document, LaneId, MAX_PROJECT_TICK,
    ModelError, Project, TrackId,
};

use crate::lane_editor::{LaneEditor, LaneFrame, LaneGrid, lane_of};
use crate::{Arrange, Outcome, Refusal};

/// Why a paste changed nothing, as data for the front end to word.
#[derive(Clone, Debug, PartialEq)]
pub enum PasteRefusal {
    /// The clipboard holds what this view has no place for: notes in the
    /// arrange view, clips in the piano roll.
    NotForThisView,
    /// The time to paste at is before the start of the timeline.
    BeforeStart,
    /// Clips need a selected track to go on.
    NoTrackSelected,
    /// The clips came from tracks further apart than there are tracks from
    /// the selected one down.
    TooFewTracks,
    /// This track takes no clips (an instrument track or a bus), and one
    /// would land on it.
    WrongTrackKind(TrackId),
    /// Notes need an instrument track to go on.
    NoInstrument,
    /// Notes of several instruments go back each to its own, and the
    /// project has no instrument track that is this one or has its name.
    NoSuchInstrument(String),
    /// Points need a lane to go on: none was worked on, or it no longer
    /// shows.
    NoLane,
    /// Nothing describes the lane's range (see
    /// [`Refusal::LaneNotDescribed`]).
    LaneNotDescribed,
    /// The model refused the edit: the paste would reach past the end of
    /// the timeline, say.
    Edit(ModelError),
}

impl From<Refusal> for PasteRefusal {
    fn from(r: Refusal) -> Self {
        match r {
            Refusal::Edit(e) => Self::Edit(e),
            Refusal::LaneNotDescribed => Self::LaneNotDescribed,
            // No paste inserts or deletes time, so this does not come up.
            Refusal::RegionAcrossEdge(name) => Self::Edit(ModelError::Invalid(format!(
                "linked region {name:?} lies across the edge"
            ))),
        }
    }
}

/// What [`Arrange::cut`] and its like give back: what was cut, for the
/// clipboard, and what that changed. Without a clipboard nothing was cut.
pub type Cut = (Option<Clipboard>, Outcome);

/// What a paste whose edit came to `edit` returns, for a view that pastes
/// (the piano roll is one): the outcome with the playhead sent to `next`,
/// where a paste that follows this one belongs, or why the edit was
/// refused.
pub fn paste_outcome(edit: Outcome, next: TickTime) -> Result<Outcome, PasteRefusal> {
    match edit.error {
        Some(refusal) => Err(refusal.into()),
        None => Ok(Outcome {
            locate: Some(next.min(MAX_PROJECT_TICK)),
            ..edit
        }),
    }
}

/// `Err` for a paste at `at` if that is before the start of the timeline.
pub fn check_paste_time(at: TickTime) -> Result<(), PasteRefusal> {
    if at.0 < 0 {
        Err(PasteRefusal::BeforeStart)
    } else {
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Automation points

/// Whether lanes for `a` and `b` give their values the same meaning, so a
/// point of one can go on the other as it is: both a track's volume, say.
/// Two parameters do only if they are the same one.
fn same_values(a: AutomationTarget, b: AutomationTarget) -> bool {
    use AutomationTarget::DeviceParam;
    match (a, b) {
        (DeviceParam { .. }, DeviceParam { .. }) => a == b,
        _ => mem::discriminant(&a) == mem::discriminant(&b),
    }
}

impl LaneEditor {
    /// The selected points, for the clipboard. `frame` is their lane's, as
    /// for the commands on the selection.
    pub fn copy_points(&self, project: &Project, frame: Option<&LaneFrame>) -> Option<Clipboard> {
        let frame = frame.filter(|f| f.editable())?;
        let (lane, selected) = self.selection(project)?;
        let (_, l) = lane_of(project, *lane)?;
        Clipboard::points(
            l.target,
            selected
                .iter()
                .filter_map(|&i| l.points.get(i))
                .map(|p| (p.clone(), frame.scale.to_norm(p.value))),
        )
    }

    /// Copies the selected points and deletes them.
    pub fn cut_points(&mut self, doc: &mut Document, frame: Option<&LaneFrame>) -> Cut {
        self.end_drag(doc);
        let Some(clipboard) = self.copy_points(doc.project(), frame) else {
            return (None, Outcome::default());
        };
        let label = "Cut Automation";
        let o = self.remove_points(doc, frame, Some(label));
        (o.error.is_none().then_some(clipboard), o)
    }

    /// The lane a paste of points goes to and its frame, which `frame_of`
    /// gives if the lane shows.
    pub fn paste_target(
        &self,
        frame_of: impl FnOnce(LaneId) -> Option<LaneFrame>,
    ) -> Result<(LaneId, LaneFrame), PasteRefusal> {
        let lane = self.focused_lane().ok_or(PasteRefusal::NoLane)?;
        let frame = frame_of(lane).ok_or(PasteRefusal::NoLane)?;
        if frame.editable() {
            Ok((lane, frame))
        } else {
            Err(PasteRefusal::LaneNotDescribed)
        }
    }

    /// Puts `copied` on `lane`, drawn in `frame`, the first of them at
    /// `at`, and selects them. They replace the lane's points from `at` to
    /// the last of them, so the stretch plays as it did where it was
    /// copied. Points from a lane for something else land as high in this
    /// one as they were in their own. The outcome's `locate` is one step of
    /// `grid` after the last point, where pasting again repeats the shape.
    pub fn paste_points(
        &mut self,
        doc: &mut Document,
        frame: &LaneFrame,
        grid: &LaneGrid,
        lane: LaneId,
        copied: &CopiedPoints,
        at: TickTime,
    ) -> Result<Outcome, PasteRefusal> {
        check_paste_time(at)?;
        if !frame.editable() {
            return Err(PasteRefusal::LaneNotDescribed);
        }
        let label = "Paste Automation";
        let (o, last) = self.put_points(doc, frame, lane, copied, at, label)?;
        paste_outcome(o, grid.after(frame, last))
    }

    /// Copies the selected points to one grid step after the last of them
    /// (see [`paste_points`](Self::paste_points)) and selects the copies.
    pub fn duplicate_points(
        &mut self,
        doc: &mut Document,
        frame: Option<&LaneFrame>,
        grid: &LaneGrid,
    ) -> Outcome {
        self.end_drag(doc);
        let (lane, selected) = match self.editable_selection(doc.project(), frame) {
            ControlFlow::Continue(s) => s,
            ControlFlow::Break(o) => return o,
        };
        let (Some(frame), Some(clipboard)) = (frame, self.copy_points(doc.project(), frame)) else {
            return Outcome::view();
        };
        let (Content::Points(copied), Some(last)) = (
            clipboard.content(),
            lane_of(doc.project(), lane).and_then(|(_, l)| l.points.get(*selected.last()?)),
        ) else {
            return Outcome::view();
        };
        let at = grid.after(frame, last.tick);
        let label = "Duplicate Automation";
        match self.put_points(doc, frame, lane, copied, at, label) {
            Ok((o, _)) => o,
            Err(_) => Outcome::view(),
        }
    }

    /// Replaces `lane`'s points from `at` on with `copied` as the edit
    /// `label`. Returns what that did and where the last of them went.
    /// Every value is held to the lane's scale: the clipboard's text can
    /// come from anywhere.
    fn put_points(
        &mut self,
        doc: &mut Document,
        frame: &LaneFrame,
        lane: LaneId,
        copied: &CopiedPoints,
        at: TickTime,
        label: &str,
    ) -> Result<(Outcome, TickTime), PasteRefusal> {
        let (_, l) = lane_of(doc.project(), lane).ok_or(PasteRefusal::NoLane)?;
        let as_they_are = same_values(copied.target, l.target);
        let placed: Vec<AutomationPoint> = copied
            .points
            .iter()
            .map(|p| AutomationPoint {
                tick: TickTime(at.0.saturating_add(p.point.tick.0)),
                value: frame.scale.clamp(if as_they_are {
                    p.point.value
                } else {
                    frame.scale.from_norm(p.height)
                }),
                ..p.point.clone()
            })
            .collect();
        let last = placed.last().map_or(at, |p| p.tick);
        let before = l.points.partition_point(|p| p.tick < at);
        let after = l.points.partition_point(|p| p.tick <= last);
        let mut points = l.points[..before].to_vec();
        points.extend(placed);
        let selected: BTreeSet<usize> = (before..points.len()).collect();
        points.extend_from_slice(&l.points[after..]);
        let o = self.replace_points(doc, lane, points, selected, label);
        Ok((o, last))
    }
}

// ---------------------------------------------------------------------------
// The arrange view

impl Arrange {
    /// The frame of the lane points are selected on, as it was last laid
    /// out (for reading; edits lay the rows out afresh first).
    fn points_frame(&self, project: &Project) -> Option<LaneFrame> {
        self.lane_frame(project, self.lanes.selected_lane()?)
    }

    /// The selection for the clipboard: the selected automation points, or
    /// else the selected clips. `None` with nothing selected.
    pub fn copy(&self, project: &Project) -> Option<Clipboard> {
        if self.lanes.points_selected(project) {
            let frame = self.points_frame(project);
            return self.lanes.copy_points(project, frame.as_ref());
        }
        self.copy_clips(project)
    }

    fn copy_clips(&self, project: &Project) -> Option<Clipboard> {
        let rows = project.tracks.iter().enumerate();
        Clipboard::clips(rows.flat_map(|(row, t)| {
            t.clips
                .iter()
                .filter(|c| self.selection.contains(&c.id))
                .map(move |c| (row, (**c).clone()))
        }))
    }

    /// Copies the selection (see [`copy`](Self::copy)) and deletes it.
    pub fn cut(&mut self, doc: &mut Document) -> Cut {
        self.end_drag(doc);
        if self.lanes.points_selected(doc.project()) {
            let frame = self.selected_frame(doc.project());
            return self.lanes.cut_points(doc, frame.as_ref());
        }
        let Some(clipboard) = self.copy_clips(doc.project()) else {
            return (None, Outcome::default());
        };
        let o = self.remove_clips(doc, true);
        (o.error.is_none().then_some(clipboard), o)
    }

    /// Deletes the selected clips, as a cut if `cut`.
    pub(crate) fn remove_clips(&mut self, doc: &mut Document, cut: bool) -> Outcome {
        let ids: Vec<ClipId> = self
            .selected_clips(doc.project())
            .iter()
            .map(|(_, c)| c.id)
            .collect();
        if ids.is_empty() {
            return Outcome::default();
        }
        let label = match (cut, ids.len()) {
            (false, 1) => "Delete Clip",
            (false, _) => "Delete Clips",
            (true, 1) => "Cut Clip",
            (true, _) => "Cut Clips",
        };
        let items = ids
            .iter()
            .map(|&id| Box::new(RemoveClip::new(id)) as Box<dyn Command>)
            .collect();
        doc.seal();
        let r = doc.execute(Batch::new(label, items)).map(|_| ());
        doc.seal();
        if r.is_ok() {
            self.selection.clear();
        }
        Outcome::from_result(r)
    }

    /// Whether [`paste`](Self::paste) of `clipboard` at `at` has somewhere
    /// to go; `Err` says why not. (The model may still refuse the edit
    /// itself.)
    pub fn can_paste(
        &self,
        project: &Project,
        clipboard: &Clipboard,
        at: TickTime,
    ) -> Result<(), PasteRefusal> {
        match clipboard.content() {
            Content::Notes(_) => return Err(PasteRefusal::NotForThisView),
            Content::Clips(clips) => {
                Self::clip_tracks(project, self.paste_row(project)?, clips)?;
            }
            Content::Points(_) => {
                self.lanes
                    .paste_target(|lane| self.lane_frame(project, lane))?;
            }
        }
        check_paste_time(at)
    }

    /// Pastes `clipboard` with its earliest item at `at` (the playhead) and
    /// selects what was pasted: clips from the selected track down, points
    /// on the lane last worked on. The outcome's `locate` is where a paste
    /// that follows this one belongs: the end of the pasted clips, or a
    /// grid step after the last pasted point.
    pub fn paste(
        &mut self,
        doc: &mut Document,
        clipboard: &Clipboard,
        at: TickTime,
    ) -> Result<Outcome, PasteRefusal> {
        self.end_drag(doc);
        self.relayout(doc.project());
        self.can_paste(doc.project(), clipboard, at)?;
        match clipboard.content() {
            Content::Notes(_) => Err(PasteRefusal::NotForThisView),
            Content::Clips(clips) => {
                let project = doc.project();
                let tracks = Self::clip_tracks(project, self.paste_row(project)?, clips)?;
                let label = "Paste";
                let o = self.add_clips(doc, &tracks, clips, at, label);
                paste_outcome(o, TickTime(at.0.saturating_add(clipboard.span().0)))
            }
            Content::Points(points) => {
                let project = doc.project();
                let (lane, frame) = self
                    .lanes
                    .paste_target(|lane| self.lane_frame(project, lane))?;
                let grid = self.lane_grid(project);
                let o = self
                    .lanes
                    .paste_points(doc, &frame, &grid, lane, points, at)?;
                // Points aren't selected together with clips or a time range.
                self.select_clips(BTreeSet::new());
                Ok(o)
            }
        }
    }

    /// Copies the selection to just after itself and selects the copies:
    /// the selected automation points, or else the selected clips.
    pub fn duplicate_selection(&mut self, doc: &mut Document) -> Outcome {
        self.end_drag(doc);
        if self.lanes.points_selected(doc.project()) {
            let frame = self.selected_frame(doc.project());
            let grid = self.lane_grid(doc.project());
            return self.lanes.duplicate_points(doc, frame.as_ref(), &grid);
        }
        let project = doc.project();
        let selected = self.selected_clips(project);
        let (Some(first), Some(top), Some(clipboard)) = (
            selected.iter().map(|(_, c)| c.start).min(),
            project
                .tracks
                .iter()
                .position(|t| selected.iter().any(|(s, _)| s.id == t.id)),
            self.copy_clips(project),
        ) else {
            return Outcome::default();
        };
        let Content::Clips(clips) = clipboard.content() else {
            return Outcome::default();
        };
        // Each copy lands on its original's track, right after the last
        // of the originals.
        match Self::clip_tracks(project, top, clips) {
            Ok(tracks) => {
                let at = TickTime(first.0.saturating_add(clipboard.span().0));
                let label = "Duplicate";
                self.add_clips(doc, &tracks, clips, at, label)
            }
            Err(_) => Outcome::default(),
        }
    }

    /// The row of the selected track, which pasted clips go on.
    fn paste_row(&self, project: &Project) -> Result<usize, PasteRefusal> {
        self.selected_track
            .and_then(|t| project.tracks.iter().position(|x| x.id == t))
            .ok_or(PasteRefusal::NoTrackSelected)
    }

    /// The track each of `clips` goes on, in their order, when the topmost
    /// of them goes on track row `top`.
    fn clip_tracks(
        project: &Project,
        top: usize,
        clips: &[CopiedClip],
    ) -> Result<Vec<TrackId>, PasteRefusal> {
        clips
            .iter()
            .map(|c| {
                let track = top
                    .checked_add(c.row)
                    .and_then(|row| project.tracks.get(row))
                    .ok_or(PasteRefusal::TooFewTracks)?;
                if track.kind.takes_clips() {
                    Ok(track.id)
                } else {
                    Err(PasteRefusal::WrongTrackKind(track.id))
                }
            })
            .collect()
    }

    /// Adds a copy of each of `clips` to the track at the same place in
    /// `tracks`, the earliest of them at `at`, as the one undo step
    /// `label`, and selects the copies. An audio file is named as this
    /// project names it: by its place in the bundle if it is inside.
    fn add_clips(
        &mut self,
        doc: &mut Document,
        tracks: &[TrackId],
        clips: &[CopiedClip],
        at: TickTime,
        label: &str,
    ) -> Outcome {
        let copies: Vec<(TrackId, Clip)> = tracks
            .iter()
            .zip(clips)
            .map(|(&track, c)| {
                let mut copy = c.clip.clone();
                copy.id = ClipId::new();
                copy.start = TickTime(at.0.saturating_add(c.clip.start.0));
                copy.source = source_for(&copy.source, doc.bundle());
                (track, copy)
            })
            .collect();
        let ids: BTreeSet<ClipId> = copies.iter().map(|(_, c)| c.id).collect();
        let items = copies
            .into_iter()
            .map(|(track, copy)| Box::new(AddClip::new(track, copy)) as Box<dyn Command>)
            .collect();
        doc.seal();
        let r = doc.execute(Batch::new(label, items)).map(|_| ());
        doc.seal();
        if r.is_ok() {
            self.select_clips(ids);
            // Clips and points aren't selected together.
            self.lanes.clear_selection();
        }
        Outcome::from_result(r)
    }
}
