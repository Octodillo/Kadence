//! The time range: a selected stretch of the song.
//!
//! Dragging in the ruler selects a stretch of time and, with it, every note
//! of the shown instruments that starts in it, whatever its key. The notes
//! are then the selection like any other, so Delete, Transpose and the
//! rest act on them. What the stretch adds: dragging it in the ruler moves
//! its notes in time, Duplicate puts the copy right after the stretch
//! however much of it the notes fill, and the front end loops it.
//!
//! Selecting notes any other way ends the range.

use std::collections::HashMap;

use daw_arrange::{Outcome, Pointer};
use daw_core::time::TickTime;
use daw_midi::EditNote;
use daw_model::{Command, NoteUid, Project};

use crate::layer;
use crate::{PianoRoll, commands, outcome_view};

impl PianoRoll {
    /// The selected stretch of time, start before end.
    pub fn time_range(&self) -> Option<(TickTime, TickTime)> {
        self.range
    }

    /// Selects the stretch of time between two song positions, in either
    /// order, and the notes of the shown instruments that start in it. An
    /// empty stretch selects nothing.
    pub fn select_time_range(&mut self, project: &Project, a: TickTime, b: TickTime) -> Outcome {
        let (from, to) = (a.min(b).max(TickTime(0)), a.max(b));
        self.lanes.clear_selection();
        self.selection.clear();
        self.range = (from < to).then_some((from, to));
        if self.range.is_some() {
            let layers = self.layers(project);
            let inside = layers.iter().map(|l| l.cut(from, to)).flat_map(|l| {
                let starts_inside = move |n: &daw_model::Note| l.in_song(n).start >= from;
                l.ids(starts_inside)
            });
            self.selection = inside.collect();
        }
        outcome_view()
    }

    /// Ends the time range; the notes stay selected.
    pub(crate) fn clear_time_range(&mut self) {
        self.range = None;
    }

    /// Whether the song position `t` is in the selected stretch.
    pub(crate) fn in_time_range(&self, t: TickTime) -> bool {
        self.range.is_some_and(|(from, to)| (from..to).contains(&t))
    }

    /// Moves the stretch itself by `dt` ticks, after its notes.
    pub(crate) fn shift_time_range(&mut self, dt: i64) {
        if let Some((from, to)) = self.range {
            let dt = dt.max(-from.0);
            self.range = Some((TickTime(from.0 + dt), TickTime(to.0 + dt)));
        }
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
