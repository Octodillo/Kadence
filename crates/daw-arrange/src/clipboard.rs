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
//! - points go on the lane last clicked (see
//!   [`LaneEditor::focus`](crate::LaneEditor::focus)), and replace the
//!   points in the stretch of time they cover.
//!
//! Every one of these is one undo step. A paste that can go nowhere changes
//! nothing and says why in a [`PasteRefusal`].

use std::collections::BTreeSet;
use std::ops::ControlFlow;

use daw_core::time::TickTime;
use daw_model::clipboard::{Clipboard, Content, CopiedClip, CopiedPoint, renew_ids};
use daw_model::commands::{AddClip, Batch, RemoveClip};
use daw_model::{
    AutomationPoint, Clip, ClipId, Command, Document, LaneId, ModelError, Project, TrackId,
};

use crate::lane_editor::{LaneEditor, LaneFrame, LaneGrid, lane_of};
use crate::{Arrange, Outcome, Refusal};

/// Why a paste changed nothing, as data for the front end to word.
#[derive(Clone, Debug, PartialEq)]
pub enum PasteRefusal {
    /// The clipboard holds what this view has no place for: notes in the
    /// arrange view, clips in the piano roll.
    NotForThisView,
    /// Clips need a selected track to go on.
    NoTrackSelected,
    /// The clips came from tracks further apart than there are tracks from
    /// the selected one down.
    TooFewTracks,
    /// This track doesn't take the kind of clip that would land on it (an
    /// audio clip on an instrument track, say).
    WrongTrackKind(TrackId),
    /// Notes need an open clip to go into.
    NoClipOpen,
    /// The place to paste notes at is not inside the open clip.
    OutsideClip,
    /// Points need a lane to go on: none was clicked, or it no longer shows.
    NoLane,
    /// Nothing describes the lane's range (see
    /// [`Refusal::LaneNotDescribed`]).
    LaneNotDescribed,
    /// The model refused the edit: the paste would reach past the end of
    /// the timeline, say.
    Edit(ModelError),
}

/// What [`Arrange::cut`] and its like give back: what was cut, for the
/// clipboard, and what that changed. Without a clipboard nothing was cut.
pub type Cut = (Option<Clipboard>, Outcome);

/// What a paste that got as far as an edit comes to: the edit's outcome with
/// the playhead sent to `end`, where the pasted stretch ends, so pasting
/// again carries on from there; or why the edit was refused.
pub fn pasted(outcome: Outcome, end: TickTime) -> Result<Outcome, PasteRefusal> {
    match outcome.error {
        Some(Refusal::Edit(e)) => Err(PasteRefusal::Edit(e)),
        Some(Refusal::LaneNotDescribed) => Err(PasteRefusal::LaneNotDescribed),
        Some(Refusal::NoteOutsideClip) => Err(PasteRefusal::OutsideClip),
        None => Ok(Outcome {
            locate: Some(end),
            ..outcome
        }),
    }
}

/// `at` plus the clipboard's span, where a paste at `at` ends.
pub fn end_of(clipboard: &Clipboard, at: TickTime) -> TickTime {
    TickTime(at.0.saturating_add(clipboard.span().0))
}

// ---------------------------------------------------------------------------
// Automation points

/// Why copies of points are being put on a lane.
#[derive(Copy, Clone)]
enum PointsEdit {
    Paste,
    Duplicate,
}

impl PointsEdit {
    fn label(&self) -> &'static str {
        match self {
            Self::Paste => "Paste Automation",
            Self::Duplicate => "Duplicate Automation",
        }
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

    /// Puts `points` on `lane`, drawn in `frame` (`None` if it doesn't
    /// show), the first of them at `at`, and selects them. They replace the
    /// lane's points from `at` to the last of them, so the stretch plays as
    /// it did where it was copied. A point from a lane for something else
    /// lands as high in this one as it was in its own.
    pub fn paste_points(
        &mut self,
        doc: &mut Document,
        frame: Option<&LaneFrame>,
        lane: LaneId,
        points: &[CopiedPoint],
        at: TickTime,
    ) -> Result<Outcome, PasteRefusal> {
        let frame = frame.ok_or(PasteRefusal::NoLane)?;
        if !frame.editable() {
            return Err(PasteRefusal::LaneNotDescribed);
        }
        let end =
            at.0.saturating_add(points.last().map_or(0, |p| p.point.tick.0));
        let o = self.put_points(doc, frame, lane, points, at, PointsEdit::Paste);
        pasted(o, TickTime(end))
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
        let Content::Points(points) = clipboard.content() else {
            return Outcome::view();
        };
        let last = lane_of(doc.project(), lane)
            .and_then(|(_, l)| l.points.get(*selected.last()?))
            .map_or(TickTime(0), |p| p.tick);
        let at = grid.snap.next(last, frame.view.px_per_tick(), &grid.meter);
        self.put_points(doc, frame, lane, points, at, PointsEdit::Duplicate)
    }

    fn put_points(
        &mut self,
        doc: &mut Document,
        frame: &LaneFrame,
        lane: LaneId,
        copied: &[CopiedPoint],
        at: TickTime,
        edit: PointsEdit,
    ) -> Outcome {
        self.end_drag(doc);
        let (Some((_, l)), Some(last)) = (lane_of(doc.project(), lane), copied.last()) else {
            return Outcome::view();
        };
        let placed = |p: &CopiedPoint| AutomationPoint {
            tick: TickTime(at.0.saturating_add(p.point.tick.0)),
            value: frame.scale.at_height(p.height, p.point.value),
            ..p.point.clone()
        };
        let covered = at..=placed(last).tick;
        let before = l.points.partition_point(|p| p.tick < *covered.start());
        let after = l.points.partition_point(|p| p.tick <= *covered.end());
        let mut points = l.points[..before].to_vec();
        points.extend(copied.iter().map(placed));
        let selected: BTreeSet<usize> = (before..points.len()).collect();
        points.extend_from_slice(&l.points[after..]);
        self.replace_points(doc, lane, points, selected, edit.label())
    }
}

// ---------------------------------------------------------------------------
// The arrange view

/// Why copies of clips are being added.
#[derive(Copy, Clone)]
enum ClipsEdit {
    Paste,
    Duplicate,
}

impl ClipsEdit {
    fn label(&self) -> &'static str {
        match self {
            Self::Paste => "Paste",
            Self::Duplicate => "Duplicate",
        }
    }
}

impl Arrange {
    /// The selection for the clipboard: the selected automation points, or
    /// else the selected clips. `None` with nothing selected.
    pub fn copy(&mut self, project: &Project) -> Option<Clipboard> {
        if self.lanes.points_selected(project) {
            let frame = self.selected_frame(project);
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

    /// Whether [`paste`](Self::paste) of `clipboard` would have somewhere to
    /// go, for enabling the action; `Err` says why not.
    pub fn can_paste(
        &mut self,
        project: &Project,
        clipboard: &Clipboard,
    ) -> Result<(), PasteRefusal> {
        match clipboard.content() {
            Content::Clips(clips) => {
                Self::clip_tracks(project, self.paste_row(project)?, clips).map(|_| ())
            }
            Content::Notes(_) => Err(PasteRefusal::NotForThisView),
            Content::Points(_) => self.paste_lane(project).map(|_| ()),
        }
    }

    /// Pastes `clipboard` with its earliest item at `at` (the playhead) and
    /// selects what was pasted: clips from the selected track down, points
    /// on the lane last clicked. The outcome's `locate` is where the pasted
    /// stretch ends, so the next paste follows on.
    pub fn paste(
        &mut self,
        doc: &mut Document,
        clipboard: &Clipboard,
        at: TickTime,
    ) -> Result<Outcome, PasteRefusal> {
        self.end_drag(doc);
        match clipboard.content() {
            Content::Clips(clips) => {
                let project = doc.project();
                let tracks = Self::clip_tracks(project, self.paste_row(project)?, clips)?;
                let o = self.add_clips(doc, &tracks, clips, at, ClipsEdit::Paste);
                pasted(o, end_of(clipboard, at))
            }
            Content::Notes(_) => Err(PasteRefusal::NotForThisView),
            Content::Points(points) => {
                let (lane, frame) = self.paste_lane(doc.project())?;
                let o = self
                    .lanes
                    .paste_points(doc, Some(&frame), lane, points, at)?;
                // Clips and points aren't selected together.
                self.selection.clear();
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
                let at = end_of(&clipboard, first);
                self.add_clips(doc, &tracks, clips, at, ClipsEdit::Duplicate)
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
                if track.kind.accepts(&c.clip.content) {
                    Ok(track.id)
                } else {
                    Err(PasteRefusal::WrongTrackKind(track.id))
                }
            })
            .collect()
    }

    /// The lane points would be pasted on, and its frame.
    fn paste_lane(&mut self, project: &Project) -> Result<(LaneId, LaneFrame), PasteRefusal> {
        let lane = self.lanes.selected_lane().ok_or(PasteRefusal::NoLane)?;
        let frame = self.selected_frame(project).ok_or(PasteRefusal::NoLane)?;
        if frame.editable() {
            Ok((lane, frame))
        } else {
            Err(PasteRefusal::LaneNotDescribed)
        }
    }

    /// Adds a copy of each of `clips` to the track at the same place in
    /// `tracks`, the earliest of them at `at`, as one undo step, and
    /// selects the copies.
    fn add_clips(
        &mut self,
        doc: &mut Document,
        tracks: &[TrackId],
        clips: &[CopiedClip],
        at: TickTime,
        edit: ClipsEdit,
    ) -> Outcome {
        let copies: Vec<(TrackId, Clip)> = tracks
            .iter()
            .zip(clips)
            .map(|(&track, c)| {
                let mut copy = c.clip.clone();
                renew_ids(&mut copy);
                copy.start = TickTime(at.0.saturating_add(c.clip.start.0));
                (track, copy)
            })
            .collect();
        let ids: BTreeSet<ClipId> = copies.iter().map(|(_, c)| c.id).collect();
        let items = copies
            .into_iter()
            .map(|(track, copy)| Box::new(AddClip::new(track, copy)) as Box<dyn Command>)
            .collect();
        doc.seal();
        let r = doc.execute(Batch::new(edit.label(), items)).map(|_| ());
        doc.seal();
        if r.is_ok() {
            self.selection = ids;
            self.lanes.clear_selection();
        }
        Outcome::from_result(r)
    }
}
