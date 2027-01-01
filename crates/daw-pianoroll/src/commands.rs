//! Edits from menus and shortcuts, and how every edit reaches the document.
//!
//! An edit is worked out per layer (see `layer.rs`), on the notes as they
//! are stored, and becomes one command on that layer's home. The commands
//! of all layers run as a single undo step.

use daw_arrange::{Outcome, Refusal};
use daw_core::time::{PPQ, TickTime};
use daw_midi::EditNote;
use daw_midi::edit::{self, Quantize, Snap as NoteSnap};
use daw_midi::grid::Grid;
use daw_midi::model::{self as glue, NoteEdit};
use daw_model::commands::Batch;
use daw_model::{Command, Document, Note, NoteUid, Project};

use crate::layer::{self, Layer, Placed};
use crate::{PianoRoll, outcome_document, outcome_view};

/// One command for `parts`: the only one as it is, several as one step
/// under the first one's name.
pub(crate) fn one_step(mut parts: Vec<Box<dyn Command>>) -> Option<Box<dyn Command>> {
    if parts.len() > 1 {
        let name = parts[0].label();
        return Some(Box::new(Batch::new(name, parts)));
    }
    parts.pop()
}

/// The edit that turns the notes `before` into `after`, which holds the
/// same notes in the same order: one command for all their homes, or
/// `None` when nothing differs.
pub(crate) fn change(before: &[Placed], after: &[Placed]) -> Option<Box<dyn Command>> {
    change_as("Edit Notes", before, after)
}

/// [`change`] under the undo name `label`.
fn change_as(label: &str, before: &[Placed], after: &[Placed]) -> Option<Box<dyn Command>> {
    let parts = layer::homes(before).into_iter().filter_map(|home| {
        let (before, after) = (
            layer::stored_in(before, home),
            layer::stored_in(after, home),
        );
        let edit = NoteEdit::new(home, label).changed(&before, &after);
        edit.into_command()
    });
    one_step(parts.collect())
}

impl PianoRoll {
    pub(crate) fn execute(&mut self, doc: &mut Document, cmd: Option<Box<dyn Command>>) -> Outcome {
        match cmd {
            None => outcome_view(),
            Some(c) => {
                let out = match doc.execute_boxed(c) {
                    Ok(_) => outcome_document(),
                    Err(e) => Outcome::refused(Refusal::Edit(e)),
                };
                self.sync_own(doc.project());
                out
            }
        }
    }

    /// Each layer with the IDs of its selected notes, in stored order.
    /// Empty when nothing is open.
    fn selected<'a>(&self, project: &'a Project) -> Vec<(Layer<'a>, Vec<NoteUid>)> {
        let layers = self.layers(project).into_iter();
        layers
            .map(|l| (l, l.ids(|n| self.selection.contains(&n.id))))
            .collect()
    }

    /// Runs `edit` on each layer's selected notes, as one undo step. A
    /// gesture under way ends first, as before every command: a button
    /// may be held while a key is pressed, and the two would edit by turns.
    pub(crate) fn per_layer(
        &mut self,
        doc: &mut Document,
        edit: impl Fn(&Layer, &[NoteUid]) -> Option<Box<dyn Command>>,
    ) -> Outcome {
        self.end_drag(doc);
        let selected = self.selected(doc.project());
        if selected.is_empty() {
            return Outcome::default();
        }
        let parts = selected.iter().filter_map(|(l, ids)| edit(l, ids));
        let step = one_step(parts.collect());
        self.execute(doc, step)
    }

    /// Runs an in-place edit on the selection. `op` gets the layer and its
    /// selected notes as they are stored.
    pub(crate) fn edit_selected(
        &mut self,
        doc: &mut Document,
        label: &str,
        op: impl Fn(&Layer, &mut [Note]),
    ) -> Outcome {
        if self.layers(doc.project()).is_empty() {
            return Outcome::default();
        }
        doc.seal();
        let out = self.per_layer(doc, |l, ids| {
            glue::edit_selection(l.home, l.notes, ids, label, |notes| op(l, notes))
        });
        doc.seal();
        out
    }

    /// Runs an edit on the whole selection at once, where what happens to
    /// a note depends on the notes of the other instruments too. `op` gets
    /// the selected notes of every layer at their song positions.
    fn edit_selected_together(
        &mut self,
        doc: &mut Document,
        label: &str,
        op: impl FnOnce(&mut [Placed]),
    ) -> Outcome {
        self.end_drag(doc);
        let before = self.selected_in_song(doc.project());
        let mut after = before.clone();
        op(&mut after);
        doc.seal();
        let out = match change_as(label, &before, &after) {
            Some(cmd) => self.execute(doc, Some(cmd)),
            None => Outcome::default(),
        };
        doc.seal();
        out
    }

    /// Selects every note that can be picked. Like each way here to
    /// select or to change what is shown without the pointer, it ends a
    /// gesture under way, keeping what the gesture did: the pointer's next
    /// move would else go on from what is no longer so.
    pub fn select_all(&mut self, doc: &mut Document) -> Outcome {
        self.end_drag(doc);
        let layers = self.layers(doc.project());
        if !layers.is_empty() {
            self.selection = layer::note_ids(&layers).into_iter().collect();
        }
        self.clear_time_range();
        self.lanes.clear_selection();
        outcome_view()
    }

    /// Selects nothing. Ends a gesture under way (see
    /// [`select_all`](Self::select_all)).
    pub fn select_none(&mut self, doc: &mut Document) -> Outcome {
        self.end_drag(doc);
        self.selection.clear();
        self.clear_time_range();
        self.lanes.clear_selection();
        outcome_view()
    }

    /// Deletes the selected automation points, or else the selected notes.
    pub fn delete_selection(&mut self, doc: &mut Document) -> Outcome {
        if self.lanes.points_selected(doc.project()) {
            return self.delete_points(doc);
        }
        if self.layers(doc.project()).is_empty() {
            return Outcome::default();
        }
        let out = self.per_layer(doc, |l, ids| glue::delete_selection(l.home, ids));
        self.selection.clear();
        out
    }

    pub fn quantize(&mut self, doc: &mut Document, q: Quantize) -> Outcome {
        let meter = self.meter(doc.project());
        let grid = self.grid().unwrap_or_else(|| Grid::note(16));
        self.edit_selected(doc, "Quantize", |l, n| {
            edit::quantize(n, &l.snap(&grid, &meter), q)
        })
    }

    pub fn transpose(&mut self, doc: &mut Document, semitones: i32) -> Outcome {
        self.edit_selected(doc, "Transpose", |_, n| {
            edit::transpose(n, semitones);
        })
    }

    /// Moves the selection one grid step (a beat with snapping off) left
    /// for `steps < 0` or right, and the time range with it.
    pub fn nudge(&mut self, doc: &mut Document, steps: i32) -> Outcome {
        let first = self.selected_in_song(doc.project());
        let first = first
            .iter()
            .map(|n| n.data().start)
            .min()
            .unwrap_or_default();
        let meter = self.meter(doc.project());
        let step = match self.grid() {
            Some(g) => g.step_at(first, &meter),
            None => PPQ,
        };
        // Every instrument's notes move as far as the first of them can.
        let dt = (step * i64::from(steps)).max(-first.0);
        let range = self.time_range();
        let out = self.edit_selected(doc, "Nudge", |_, n| {
            edit::nudge(n, dt);
        });
        if out.document {
            self.follow_time_range(range, dt);
        }
        out
    }

    pub fn set_velocity(&mut self, doc: &mut Document, velocity: f64) -> Outcome {
        self.edit_selected(doc, "Set Velocity", |_, n| edit::set_velocity(n, velocity))
    }

    pub fn scale_velocity(&mut self, doc: &mut Document, factor: f64) -> Outcome {
        self.edit_selected(doc, "Scale Velocity", |_, n| {
            edit::scale_velocity(n, factor)
        })
    }

    /// Mutes the selected notes, or, when every one of them is muted
    /// already, lets them play again.
    pub fn toggle_mute(&mut self, doc: &mut Document) -> Outcome {
        let mute = self.selection_muted(doc.project()) != Some(true);
        let label = if mute { "Mute Notes" } else { "Unmute Notes" };
        self.edit_selected(doc, label, |_, n| edit::set_muted(n, mute))
    }

    /// Whether every selected note is muted; `None` with no note selected.
    pub fn selection_muted(&self, project: &Project) -> Option<bool> {
        let selected = self.selected_in_song(project);
        (!selected.is_empty()).then(|| selected.iter().all(|p| p.note.muted))
    }

    /// Lengthens each selected note to the next one of its own
    /// instrument: a line is an instrument's, not the selection's.
    pub fn legato(&mut self, doc: &mut Document) -> Outcome {
        self.edit_selected(doc, "Legato", |_, n| edit::legato(n))
    }

    /// Nudges the selected notes' timing and velocity at random: every
    /// note its own way, whichever instrument it is on.
    pub fn humanize(&mut self, doc: &mut Document, seed: u64) -> Outcome {
        self.edit_selected_together(doc, "Humanize", |n| edit::humanize(n, PPQ / 32, 0.08, seed))
    }

    /// Mirrors the selection in time inside its span in the song, so the
    /// instruments stay together.
    pub fn reverse(&mut self, doc: &mut Document) -> Outcome {
        self.edit_selected_together(doc, "Reverse", edit::reverse)
    }

    pub fn glue(&mut self, doc: &mut Document) -> Outcome {
        self.per_layer(doc, |l, ids| glue::glue_selection(l.home, l.notes, ids, 0))
    }

    pub fn fix_overlaps(&mut self, doc: &mut Document) -> Outcome {
        self.per_layer(doc, |l, ids| {
            glue::trim_overlaps_selection(l.home, l.notes, ids)
        })
    }

    /// Splits selected notes at the playhead.
    pub fn split_at(&mut self, doc: &mut Document, at: TickTime) -> Outcome {
        self.per_layer(doc, |l, ids| {
            glue::split_selection(l.home, l.notes, ids, l.home_time(at))
        })
    }

    /// Duplicates the selection right after itself and selects the copies:
    /// the selected automation points, or else the selected notes. With a
    /// time range, the copies start where it ends.
    pub fn duplicate(&mut self, doc: &mut Document) -> Outcome {
        self.end_drag(doc);
        if self.lanes.points_selected(doc.project()) {
            let frame = self.selected_frame(doc.project());
            let grid = self.lane_grid(doc.project());
            return self.lanes.duplicate_points(doc, frame.as_ref(), &grid);
        }
        let selected = self.selected(doc.project());
        if selected.is_empty() {
            return Outcome::default();
        }
        // One offset for every layer: the length of the time range, or
        // else the whole selection's span in the song.
        let range = self.time_range();
        let offset = range.map(|(from, to)| to.0 - from.0).unwrap_or_else(|| {
            let meter = self.meter(doc.project());
            let grid = self.grid();
            let snap = grid.as_ref().map(|g| NoteSnap::new(g, &meter, TickTime(0)));
            edit::duplicate_offset(&self.selected_in_song(doc.project()), snap.as_ref())
        });
        let copies = selected
            .iter()
            .filter_map(|(l, ids)| glue::duplicate_selection(l.home, l.notes, ids, offset));
        let (parts, ids): (Vec<_>, Vec<_>) = copies.unzip();
        let out = self.add_notes(doc, one_step(parts), ids.concat());
        // The stretch goes with the copies, so duplicating again goes on.
        if out.document {
            self.follow_time_range(range, offset);
        }
        out
    }

    /// Runs an edit that adds the notes `ids` and selects them.
    pub(crate) fn add_notes(
        &mut self,
        doc: &mut Document,
        edit: Option<Box<dyn Command>>,
        ids: Vec<NoteUid>,
    ) -> Outcome {
        let out = match edit {
            Some(cmd) => {
                doc.seal();
                let out = self.execute(doc, Some(cmd));
                doc.seal();
                out
            }
            None => outcome_view(),
        };
        // With nothing to add there may still be notes to select: those a
        // paste found in its place already.
        if out.error.is_none() && !ids.is_empty() {
            self.selection = ids.into_iter().collect();
            self.clear_time_range();
        }
        out
    }
}
