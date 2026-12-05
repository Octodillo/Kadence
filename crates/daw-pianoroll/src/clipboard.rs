//! Copy, cut and paste in the piano roll: the notes of the open clip, and
//! the automation points of the lanes under them.
//!
//! As in the arrange view (see `daw_arrange::clipboard`), the front end
//! keeps the [`Clipboard`] between a copy and a paste, the selected points
//! come before the selected notes, and each of these is one undo step.
//! Pasted notes start at a time on the project's timeline, usually the
//! playhead, which must be inside the open clip.

use daw_arrange::clipboard::{Cut, PasteRefusal, end_of, pasted};
use daw_arrange::{LaneFrame, Outcome};
use daw_core::time::TickTime;
use daw_midi::model as glue;
use daw_model::clipboard::{Clipboard, Content};
use daw_model::{Clip, Document, LaneId, Note, Project};

use crate::PianoRoll;

impl PianoRoll {
    /// The selection for the clipboard: the selected automation points, or
    /// else the selected notes. `None` with nothing selected.
    pub fn copy(&self, project: &Project) -> Option<Clipboard> {
        if self.lanes.points_selected(project) {
            let frame = self.selected_frame(project);
            return self.lanes.copy_points(project, frame.as_ref());
        }
        let (_, m, selected, _) = self.selected(project)?;
        Clipboard::notes(glue::selected_notes(&m, &selected))
    }

    /// Copies the selection (see [`copy`](Self::copy)) and deletes it.
    pub fn cut(&mut self, doc: &mut Document) -> Cut {
        if self.lanes.points_selected(doc.project()) {
            let frame = self.selected_frame(doc.project());
            return self.lanes.cut_points(doc, frame.as_ref());
        }
        let (Some(clipboard), Some((id, _, selected, _))) =
            (self.copy(doc.project()), self.selected(doc.project()))
        else {
            return (None, Outcome::default());
        };
        doc.seal();
        let o = self.execute(doc, glue::cut_selection(id, &selected));
        doc.seal();
        (o.error.is_none().then_some(clipboard), o)
    }

    /// Whether [`paste`](Self::paste) of `clipboard` at `at` would have
    /// somewhere to go, for enabling the action; `Err` says why not.
    pub fn can_paste(
        &self,
        project: &Project,
        clipboard: &Clipboard,
        at: TickTime,
    ) -> Result<(), PasteRefusal> {
        match clipboard.content() {
            Content::Clips(_) => Err(PasteRefusal::NotForThisView),
            Content::Notes(notes) => self.note_place(project, notes, at).map(|_| ()),
            Content::Points(_) => self.paste_lane(project).map(|_| ()),
        }
    }

    /// Pastes `clipboard` with its earliest item at `at` on the timeline
    /// (the playhead) and selects what was pasted: notes into the open
    /// clip, points onto the lane last clicked. Notes that would start
    /// after the clip's end are left out, as none can be drawn there. The
    /// outcome's `locate` is where the pasted stretch ends, so the next
    /// paste follows on.
    pub fn paste(
        &mut self,
        doc: &mut Document,
        clipboard: &Clipboard,
        at: TickTime,
    ) -> Result<Outcome, PasteRefusal> {
        match clipboard.content() {
            Content::Clips(_) => Err(PasteRefusal::NotForThisView),
            Content::Notes(notes) => {
                let (clip, fitting, rel) = self.note_place(doc.project(), notes, at)?;
                let o = self.add_notes(doc, glue::paste_notes(clip.id, fitting, rel));
                let o = pasted(o, end_of(clipboard, at))?;
                // Notes and points aren't selected together.
                self.lanes.clear_selection();
                Ok(o)
            }
            Content::Points(points) => {
                let (lane, frame) = self.paste_lane(doc.project())?;
                let o = self
                    .lanes
                    .paste_points(doc, Some(&frame), lane, points, at)?;
                self.selection.clear();
                Ok(o)
            }
        }
    }

    /// Where notes pasted at `at` on the timeline go: the open clip, those
    /// of `notes` that start inside it, and `at` as a time in the clip.
    fn note_place<'a>(
        &self,
        project: &Project,
        notes: &'a [Note],
        at: TickTime,
    ) -> Result<(Clip, &'a [Note], TickTime), PasteRefusal> {
        let (clip, _) = self.clip(project).ok_or(PasteRefusal::NoClipOpen)?;
        let rel = at.0 - clip.start.0;
        if !(0..clip.length.0).contains(&rel) {
            return Err(PasteRefusal::OutsideClip);
        }
        // Sorted by start, and the first starts at 0, so at least it fits.
        let fitting = notes.partition_point(|n| n.start.0 < clip.length.0 - rel);
        Ok((clip.clone(), &notes[..fitting], TickTime(rel)))
    }

    /// The lane points would be pasted on, and its frame.
    fn paste_lane(&self, project: &Project) -> Result<(LaneId, LaneFrame), PasteRefusal> {
        let lane = self.lanes.selected_lane().ok_or(PasteRefusal::NoLane)?;
        let frame = self.lane_frame(project, lane).ok_or(PasteRefusal::NoLane)?;
        if frame.editable() {
            Ok((lane, frame))
        } else {
            Err(PasteRefusal::LaneNotDescribed)
        }
    }
}
