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
use daw_model::{Document, Note, Project};

use crate::PianoRoll;
use crate::layer::{Layer, Placed};

impl PianoRoll {
    /// The selection for the clipboard: the selected automation points, or
    /// else the selected notes. `None` with nothing selected.
    pub fn copy(&self, project: &Project) -> Option<Clipboard> {
        if self.lanes.points_selected(project) {
            let frame = self.selected_frame(project);
            return self.lanes.copy_points(project, frame.as_ref());
        }
        let selected = self.selected_in_song(project);
        Clipboard::notes(selected.into_iter().map(Placed::into_song_note))
    }

    /// Copies the selection (see [`copy`](Self::copy)) and deletes it.
    pub fn cut(&mut self, doc: &mut Document) -> Cut {
        self.end_drag(doc);
        if self.lanes.points_selected(doc.project()) {
            let frame = self.selected_frame(doc.project());
            return self.lanes.cut_points(doc, frame.as_ref());
        }
        let Some(clipboard) = self.copy(doc.project()) else {
            return (None, Outcome::default());
        };
        doc.seal();
        let o = self.per_layer(doc, |l, ids| glue::cut_selection(l.home, ids));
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
                let (home, fitting, rel) = self.note_place(doc.project(), notes, at)?;
                let (origin, length) = (home.origin, home.length);
                let end = fitting.iter().map(|n| n.start.0 + n.length.0).max();
                let next = (rel.0.saturating_add(end.unwrap_or(0))).min(length.0);
                let (edit, ids) = glue::paste_notes(home.home, fitting, rel).unzip();
                let o = self.add_notes(doc, edit, ids.unwrap_or_default());
                let o = paste_outcome(o, TickTime(origin.0 + next))?;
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

    /// Where notes pasted at `at` on the timeline go: the layer that takes
    /// new notes, those of `notes` that start inside its home, and `at` as
    /// a time in that home.
    fn note_place<'p, 'a>(
        &self,
        project: &'p Project,
        notes: &'a [Note],
        at: TickTime,
    ) -> Result<(Layer<'p>, &'a [Note], TickTime), PasteRefusal> {
        let home = self.current(project).ok_or(PasteRefusal::NoClipOpen)?;
        let rel = home.home_time(at);
        if !(0..home.length.0).contains(&rel.0) {
            return Err(PasteRefusal::OutsideClip);
        }
        // Sorted by start, and the first starts at 0, so at least it fits.
        let fitting = notes.partition_point(|n| n.start.0 < home.length.0 - rel.0);
        Ok((home, &notes[..fitting], rel))
    }
}
