//! The time range: a selected stretch of the song, on every track.
//!
//! Dragging in the ruler selects a stretch of time. It is no selection of
//! things but of time itself: Delete empties it on all tracks, Delete Time
//! takes it out of the song and Insert Time opens a gap as long as it in
//! front of it (see [`retime`](crate::retime) for what that does to notes,
//! clips, automation and the boxes of linked regions). The front end loops
//! it.
//!
//! Clips, automation points and a time range are not selected together:
//! selecting one ends the others. An edit leaves the range where it is,
//! and so does Undo, since it marks time and not what the edit changed;
//! only Delete Time ends it, as its time is gone. A click in the ruler
//! moves the playhead and ends it.

use daw_core::time::TickTime;
use daw_model::commands::Batch;
use daw_model::{Document, Project};

use crate::retime::Retime;
use crate::{Arrange, Env, Outcome, Pointer};

impl Arrange {
    /// The selected stretch of time, start before end.
    pub fn time_range(&self) -> Option<(TickTime, TickTime)> {
        self.range
    }

    /// Selects the stretch of time between two song positions, in either
    /// order, in place of any clips and automation points. An empty
    /// stretch selects nothing.
    pub fn select_time_range(&mut self, a: TickTime, b: TickTime) -> Outcome {
        let (from, to) = (a.min(b).max(TickTime(0)), a.max(b));
        self.selection.clear();
        self.lanes.clear_selection();
        self.range = (from < to).then_some((from, to));
        Outcome::view()
    }

    /// Ends the time range.
    pub fn clear_time_range(&mut self) {
        self.range = None;
    }

    /// The song position under the pointer on the ruler, on the grid and
    /// not before the start of the song.
    pub(crate) fn ruler_tick(&self, project: &Project, p: Pointer) -> TickTime {
        let t = self.view.x_to_tick(p.x);
        let t = self
            .snap
            .apply(t, self.view.px_per_tick(), &self.meter(project));
        t.max(TickTime(0))
    }

    /// Delete: empties the time range on every track, where nothing
    /// moves, or without one deletes the selection (see
    /// [`delete_selection`](Self::delete_selection)).
    pub fn delete(&mut self, doc: &mut Document, env: &Env) -> Outcome {
        let Some((from, to)) = self.range else {
            return self.delete_selection(doc);
        };
        let label = "Delete in Time Range";
        self.retime(doc, env, Retime::clear(from, to), label)
    }

    /// Takes the time range out of the song on every track: what came
    /// after it follows on from its start. Ends the range.
    pub fn delete_time(&mut self, doc: &mut Document, env: &Env) -> Outcome {
        let Some((from, to)) = self.range else {
            return Outcome::default();
        };
        let label = "Delete Time";
        let out = self.retime(doc, env, Retime::close(from, to), label);
        if out.error.is_none() {
            self.range = None;
        }
        out
    }

    /// Opens a gap as long as the time range at its start, on every
    /// track: the range then covers the gap.
    pub fn insert_time(&mut self, doc: &mut Document, env: &Env) -> Outcome {
        let Some((from, to)) = self.range else {
            return Outcome::default();
        };
        let label = "Insert Time";
        self.retime(doc, env, Retime::open(from, TickTime(to.0 - from.0)), label)
    }

    fn retime(&mut self, doc: &mut Document, env: &Env, edit: Retime, label: &str) -> Outcome {
        self.end_drag(doc);
        let rate = |clip: &daw_model::Clip| self.file_rate(env, &clip.source);
        let edits = match edit.edits(doc.project(), env, label, rate) {
            Ok(edits) if edits.is_empty() => return Outcome::view(),
            Ok(edits) => edits,
            Err(refusal) => return Outcome::refused(refusal),
        };
        doc.seal();
        let done = doc.execute(Batch::new(label, edits)).map(|_| ());
        doc.seal();
        Outcome::from_result(done)
    }
}
