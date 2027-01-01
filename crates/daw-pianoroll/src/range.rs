//! The time range: a selected stretch of the song.
//!
//! Dragging in the ruler selects a stretch of time and, with it, every note
//! of the shown instruments that starts in it, whatever its key. The notes
//! are then the selection like any other, so Delete, Transpose and the
//! rest act on them. What the stretch adds: dragging it in the ruler moves
//! its notes in time, Duplicate puts the copy right after the stretch
//! however much of it the notes fill, and the front end loops it.
//!
//! The range lasts while it says where the selected notes are. Selecting
//! notes any other way ends it, and so does showing or hiding an
//! instrument, an edit of the roll's own that leaves a selected note
//! starting outside the stretch, and any change to the notes from
//! elsewhere (an undo, a recording): the stretch would be left where its
//! notes no longer are.
//!
//! A stretch that is moved, nudged, duplicated or pasted onto notes does
//! not take them: they would be carried off by the next move, and a
//! pattern repeated with Duplicate would grow. They are not selected, the
//! stretch stays, and every command, Delete too, acts on its own notes.

use std::collections::{BTreeSet, HashMap};

use daw_arrange::{Outcome, Pointer};
use daw_core::time::TickTime;
use daw_midi::EditNote;
use daw_model::{Command, Document, NoteUid, Project};

use crate::layer;
use crate::{Edit, PianoRoll, commands, outcome_view};

impl PianoRoll {
    /// The selected stretch of time, start before end.
    pub fn time_range(&self) -> Option<(TickTime, TickTime)> {
        self.range
    }

    /// Selects the stretch of time between two song positions, in either
    /// order, and the notes of the shown instruments that start in it. An
    /// empty stretch selects nothing. Ends a gesture under way (see
    /// [`select_all`](Self::select_all)).
    pub fn select_time_range(&mut self, doc: &mut Document, a: TickTime, b: TickTime) -> Outcome {
        self.end_drag(doc);
        self.set_time_range(doc.project(), a, b)
    }

    /// The same for the gesture that draws the range, which goes on.
    pub(crate) fn set_time_range(
        &mut self,
        project: &Project,
        a: TickTime,
        b: TickTime,
    ) -> Outcome {
        self.lanes.clear_selection();
        self.selection.clear();
        self.range = daw_arrange::stretch(a, b);
        if let Some((from, to)) = self.range {
            self.selection = self.starting_in(project, from, to);
        }
        outcome_view()
    }

    /// The notes of the shown instruments that start in the stretch of
    /// the song from `from` to `to`.
    fn starting_in(&self, project: &Project, from: TickTime, to: TickTime) -> BTreeSet<NoteUid> {
        let layers = self.layers(project);
        let inside = layers.iter().map(|l| l.cut(from, to)).flat_map(|l| {
            let starts_inside = move |n: &daw_model::Note| l.in_song(n).start >= from;
            l.ids(starts_inside)
        });
        inside.collect()
    }

    /// Ends the time range unless it still says what is selected, after
    /// the notes changed by `edit` (see the module documentation).
    pub(crate) fn check_time_range(&mut self, project: &Project, edit: Edit) {
        let Some((from, to)) = self.range else {
            return;
        };
        // The stretch may hold notes that are not selected (see the
        // module documentation), but no selected note is outside it.
        let inside = self.starting_in(project, from, to);
        if edit == Edit::Other || !self.selection.is_subset(&inside) {
            self.range = None;
        }
    }

    /// Ends the time range; the notes stay selected.
    pub(crate) fn clear_time_range(&mut self) {
        self.range = None;
    }

    /// Whether the song position `t` is in the selected stretch.
    pub(crate) fn in_time_range(&self, t: TickTime) -> bool {
        self.range.is_some_and(|(from, to)| (from..to).contains(&t))
    }

    /// Puts the time range where `range` is after a move by `dt` ticks:
    /// for an edit that moved its notes that far. The edit's own
    /// [`sync`](Self::sync) saw the notes away from the stretch, so the
    /// stretch is set again from what it was before. Notes that start
    /// there already are not taken: the next move would carry them off.
    pub(crate) fn follow_time_range(&mut self, range: Option<(TickTime, TickTime)>, dt: i64) {
        self.range = range.map(|(from, to)| {
            let dt = dt.max(-from.0);
            (TickTime(from.0 + dt), TickTime(to.0 + dt))
        });
    }

    /// The song position under the pointer on the ruler, on the grid
    /// unless Alt is held, and not before the start of the song.
    pub(crate) fn ruler_tick(&self, project: &Project, p: Pointer) -> TickTime {
        let t = self.view.x_to_tick(p.x - self.keyboard_width);
        let t = match self.grid() {
            Some(g) if !p.alt => g.snap(t, &self.meter(project)),
            _ => t,
        };
        t.max(TickTime(0))
    }

    /// The edit that puts the notes `starts` names `dt` ticks from the
    /// song positions it gives, for a drag of the time range.
    pub(crate) fn range_move_edit(
        &self,
        project: &Project,
        starts: &HashMap<NoteUid, TickTime>,
        dt: i64,
    ) -> Option<Box<dyn Command>> {
        let before = layer::placed(&self.layers(project), |n| starts.contains_key(&n.id));
        let mut after = before.clone();
        for n in &mut after {
            let mut d = n.data();
            d.start = TickTime(starts[&n.note.id].0 + dt);
            n.set_data(d);
        }
        commands::change(&before, &after)
    }
}
