//! Copy, cut and paste in the piano roll: the notes shown, and the
//! automation points of the lanes under them.
//!
//! As in the arrange view (see `daw_arrange::clipboard`), the front end
//! keeps the [`Clipboard`] between a copy and a paste, the selected points
//! come before the selected notes, and each of these is one undo step.
//! Pasted notes start at a time on the project's timeline, usually the
//! playhead, and go to the current instrument.

use daw_arrange::Outcome;
use daw_arrange::clipboard::{Cut, PasteRefusal, check_paste_time, paste_outcome};
use daw_core::time::TickTime;
use daw_midi::model as glue;
use daw_model::clipboard::{Clipboard, Content};
use daw_model::{Document, Project};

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
            Content::Notes(_) => {
                self.note_place(project)?;
            }
            Content::Points(_) => {
                self.lanes
                    .paste_target(|lane| self.lane_frame(project, lane))?;
            }
        }
        check_paste_time(at)
    }

    /// Pastes `clipboard` with its earliest item at `at` on the timeline
    /// (the playhead) and selects what was pasted: notes onto the current
    /// instrument, points onto the lane last worked on. Notes land beside
    /// any already there, as drawn ones do. The outcome's `locate` is
    /// where a paste that follows this one belongs: the end of the pasted
    /// notes.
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
                let home = self.note_place(doc.project())?;
                let end = notes.iter().map(|n| n.start.0 + n.length.0).max();
                let next = at.0.saturating_add(end.unwrap_or(0));
                let rel = home.home_time(at);
                let (edit, ids) = glue::paste_notes(home.home, notes, rel).unzip();
                let o = self.add_notes(doc, edit, ids.unwrap_or_default());
                let o = paste_outcome(o, TickTime(next))?;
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

    /// Where pasted notes go: the layer that takes new notes.
    fn note_place<'p>(&self, project: &'p Project) -> Result<Layer<'p>, PasteRefusal> {
        self.current(project).ok_or(PasteRefusal::NoInstrument)
    }
}
