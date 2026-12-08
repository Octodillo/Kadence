//! Copy, cut and paste in the piano roll: the notes of the open clip, and
//! the automation points of the lanes under them.
//!
//! As in the arrange view (see `daw_arrange::clipboard`), the front end
//! keeps the [`Clipboard`] between a copy and a paste, the selected points
//! come before the selected notes, and each of these is one undo step.
//! Pasted notes start at a time on the project's timeline, usually the
//! playhead, which must be inside the open clip.

use daw_arrange::Outcome;
use daw_arrange::clipboard::{Cut, PasteRefusal, check_paste_time, paste_outcome};
use daw_core::time::TickTime;
use daw_midi::model as glue;
use daw_model::clipboard::{Clipboard, Content};
use daw_model::{Clip, Document, Note, NoteHome, Project};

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
        self.end_drag(doc);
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

    /// Whether [`paste`](Self::paste) of `clipboard` at `at` has somewhere
    /// to go, for enabling the action; `Err` says why not. (The model may
    /// still refuse the edit itself.)
    pub fn can_paste(
        &self,
        project: &Project,
        clipboard: &Clipboard,
        at: TickTime,
    ) -> Result<(), PasteRefusal> {
        match clipboard.content() {
            Content::Clips(_) => return Err(PasteRefusal::NotForThisView),
            Content::Notes(notes) => {
                self.note_place(project, notes, at)?;
            }
            Content::Points(_) => {
                self.lanes
                    .paste_target(|lane| self.lane_frame(project, lane))?;
            }
        }
        check_paste_time(at)
    }

    /// Pastes `clipboard` with its earliest item at `at` on the timeline
    /// (the playhead) and selects what was pasted: notes into the open
    /// clip, points onto the lane last worked on. Notes that would start
    /// after the clip's end are left out, as none can be drawn there;
    /// notes land beside any already there, as drawn ones do. The
    /// outcome's `locate` is where a paste that follows this one belongs:
    /// the end of the pasted notes, or of the clip if they ring past it.
    pub fn paste(
        &mut self,
        doc: &mut Document,
        clipboard: &Clipboard,
        at: TickTime,
    ) -> Result<Outcome, PasteRefusal> {
        self.end_drag(doc);
        self.can_paste(doc.project(), clipboard, at)?;
        match clipboard.content() {
            Content::Clips(_) => Err(PasteRefusal::NotForThisView),
            Content::Notes(notes) => {
                let (clip, fitting, rel) = self.note_place(doc.project(), notes, at)?;
                let end = fitting.iter().map(|n| n.start.0 + n.length.0).max();
                let next = (rel.0.saturating_add(end.unwrap_or(0))).min(clip.length.0);
                let o = self.add_notes(
                    doc,
                    glue::paste_notes(NoteHome::Clip(clip.id), fitting, rel),
                );
                let o = paste_outcome(o, TickTime(clip.start.0 + next))?;
                // Notes and points aren't selected together.
                self.lanes.clear_selection();
                Ok(o)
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
}
