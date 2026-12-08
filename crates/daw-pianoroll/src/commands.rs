//! Edits from menus and shortcuts, and how every edit reaches the document.
//!
//! An edit is worked out per [layer](crate::layer), on the notes as they
//! are stored, and becomes one command on that layer's home. The commands
//! of all layers run as a single undo step.

use daw_arrange::{Outcome, Refusal};
use daw_core::time::{PPQ, TickTime};
use daw_midi::edit::{self, Quantize, Snap as NoteSnap};
use daw_midi::grid::{Grid, Meter};
use daw_midi::model::{self as glue, NoteEdit};
use daw_midi::{EditNote, NoteData};
use daw_model::commands::Batch;
use daw_model::{Command, Document, Note, NoteUid, Project};

use crate::layer::{self, Layer, Placed};
use crate::{PianoRoll, outcome_document, outcome_view};

/// One command for `parts`: the only one as it is (so a drag's steps can
/// merge), several as one step under the first one's name.
fn one_step(mut parts: Vec<Box<dyn Command>>) -> Option<Box<dyn Command>> {
    if parts.len() > 1 {
        let name = parts[0].label();
        return Some(Box::new(Batch::new(name, parts)));
    }
    parts.pop()
}

impl PianoRoll {
    pub fn meter(&self, project: &Project) -> Meter {
        glue::meter(&project.tempo)
    }

    /// The grid edits snap to at this zoom, if any.
    pub fn grid(&self) -> Option<Grid> {
        self.snap.grid(self.view.px_per_tick())
    }

    pub(crate) fn execute(&mut self, doc: &mut Document, cmd: Option<Box<dyn Command>>) -> Outcome {
        match cmd {
            None => outcome_view(),
            Some(c) => {
                let out = match doc.execute_boxed(c) {
                    Ok(_) => outcome_document(),
                    Err(e) => Outcome::refused(Refusal::Edit(e)),
                };
                self.sync(doc.project());
                out
            }
        }
    }

    /// Drops selected IDs whose notes are gone (after an undo, a glue or a
    /// deleted clip) and points whose lane changed, and counts the lane
    /// rows. The front end calls it before reading the selection or the
    /// layout.
    pub fn sync(&mut self, project: &Project) {
        if !self.selection.is_empty() {
            let ids = layer::note_ids(&self.layers(project));
            self.selection.retain(|s| ids.contains(s));
        }
        self.lane_count = self.lane_track(project).map_or(0, |t| t.automation.len());
        self.lanes.check(project);
        self.forget_hidden_points(project);
        self.clamp_scroll();
    }

    /// Applies one step of a drag: `after` holds the new values of the
    /// notes `before`. Every step names the same notes, so the steps of
    /// one drag merge into one undo step (see [`NoteEdit::drag`]).
    pub(crate) fn execute_drag(
        &mut self,
        doc: &mut Document,
        before: &[Placed],
        after: &[Placed],
    ) -> Outcome {
        let steps = layer::homes(before).into_iter().filter_map(|home| {
            NoteEdit::new(home, "Edit Notes")
                .drag()
                .changed(
                    &layer::stored_in(before, home),
                    &layer::stored_in(after, home),
                )
                .into_command()
        });
        match one_step(steps.collect()) {
            Some(cmd) => self.execute(doc, Some(cmd)),
            None => Outcome::default(),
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

    /// Runs `edit` on each layer's selected notes, as one undo step.
    pub(crate) fn per_layer(
        &mut self,
        doc: &mut Document,
        edit: impl Fn(&Layer, &[NoteUid]) -> Option<Box<dyn Command>>,
    ) -> Outcome {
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
    fn edit_selected(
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

    pub fn select_all(&mut self, project: &Project) -> Outcome {
        let layers = self.layers(project);
        if !layers.is_empty() {
            self.selection = layer::note_ids(&layers).into_iter().collect();
        }
        self.lanes.clear_selection();
        outcome_view()
    }

    pub fn select_none(&mut self) -> Outcome {
        self.selection.clear();
        self.lanes.clear_selection();
        outcome_view()
    }

    /// Deletes the selected automation points, or else the selected notes.
    pub fn delete_selection(&mut self, doc: &mut Document) -> Outcome {
        if self.lanes.points_selected(doc.project()) {
            return self.delete_points(doc);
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
    /// for `steps < 0` or right.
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
        self.edit_selected(doc, "Nudge", |_, n| {
            edit::nudge(n, step * i64::from(steps));
        })
    }

    pub fn set_velocity(&mut self, doc: &mut Document, velocity: f64) -> Outcome {
        self.edit_selected(doc, "Set Velocity", |_, n| edit::set_velocity(n, velocity))
    }

    pub fn scale_velocity(&mut self, doc: &mut Document, factor: f64) -> Outcome {
        self.edit_selected(doc, "Scale Velocity", |_, n| {
            edit::scale_velocity(n, factor)
        })
    }

    pub fn legato(&mut self, doc: &mut Document) -> Outcome {
        self.edit_selected(doc, "Legato", |_, n| edit::legato(n))
    }

    pub fn humanize(&mut self, doc: &mut Document, seed: u64) -> Outcome {
        self.edit_selected(doc, "Humanize", |_, n| {
            edit::humanize(n, PPQ / 32, 0.08, seed)
        })
    }

    pub fn reverse(&mut self, doc: &mut Document) -> Outcome {
        self.edit_selected(doc, "Reverse", |_, n| edit::reverse(n))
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
    /// the selected automation points, or else the selected notes.
    pub fn duplicate(&mut self, doc: &mut Document) -> Outcome {
        if self.lanes.points_selected(doc.project()) {
            let frame = self.selected_frame(doc.project());
            let grid = self.lane_grid(doc.project());
            return self.lanes.duplicate_points(doc, frame.as_ref(), &grid);
        }
        let selected = self.selected(doc.project());
        if selected.is_empty() {
            return Outcome::default();
        }
        // One offset for every layer, from the whole selection's span in
        // the song.
        let meter = self.meter(doc.project());
        let grid = self.grid();
        let snap = grid.as_ref().map(|g| NoteSnap::new(g, &meter, TickTime(0)));
        let offset = edit::duplicate_offset(&self.selected_in_song(doc.project()), snap.as_ref());
        let copies = selected
            .iter()
            .filter_map(|(l, ids)| glue::duplicate_selection(l.home, l.notes, ids, offset));
        let (parts, ids): (Vec<_>, Vec<_>) = copies.unzip();
        self.add_notes(doc, one_step(parts), ids.concat())
    }

    /// Runs an edit that adds the notes `ids` and selects them.
    pub(crate) fn add_notes(
        &mut self,
        doc: &mut Document,
        edit: Option<Box<dyn Command>>,
        ids: Vec<NoteUid>,
    ) -> Outcome {
        let Some(cmd) = edit else {
            return outcome_view();
        };
        doc.seal();
        let out = self.execute(doc, Some(cmd));
        doc.seal();
        if out.error.is_none() {
            self.selection = ids.into_iter().collect();
        }
        out
    }

    /// The selected notes of every layer, placed in the song.
    pub(crate) fn selected_in_song(&self, project: &Project) -> Vec<Placed> {
        layer::placed(&self.layers(project), |n| self.selection.contains(&n.id))
    }

    /// The stored notes of the layer that takes new notes (the open clip's,
    /// timed from its start), for tests and the front end.
    pub fn notes<'a>(&self, project: &'a Project) -> &'a [Note] {
        self.current(project).map_or(&[], |l| l.notes)
    }

    /// The selected notes' data as stored, for the front end's status line.
    pub fn selected_data(&self, project: &Project) -> Vec<NoteData> {
        let selected = self.selected_in_song(project);
        selected.iter().map(|p| p.note.data()).collect()
    }
}
