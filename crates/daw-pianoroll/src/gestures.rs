//! Pointer input: what a press, a drag and a release on the roll do.
//!
//! The pointer is in item pixels and the grid in song ticks. A gesture
//! names notes by ID, looks them up in the [layers](crate::layer) on every
//! step, and ends in commands on the notes' homes.

use std::collections::{BTreeSet, HashMap, HashSet};

use daw_arrange::{Button, Cursor, Env, Outcome, Pointer, Rect};
use daw_core::time::TickTime;
use daw_midi::EditNote;
use daw_midi::edit::Snap as NoteSnap;
use daw_midi::model as glue;
use daw_midi::player::Preview;
use daw_model::commands::AddNotes;
use daw_model::{Document, Note, NoteUid, Project};

use crate::layer::{self, Placed};
use crate::view::{Drag, DragKind, NotePart, PianoRollView};
use crate::{Area, PianoRoll, outcome_view};

/// How close to a stem a velocity press must be: a target as wide as a
/// fingertip, for touch screens too.
const STEM_TOLERANCE: f64 = 10.0;

#[derive(Clone, Debug)]
pub(crate) enum Gesture {
    /// Pressed, not yet moved past the threshold.
    Pending {
        press: Pointer,
        area: Area,
        hit: Option<(NoteUid, NotePart)>,
    },
    /// Still holding the double-click that added note `id`.
    Drawn { id: NoteUid },
    /// Moving or resizing the selection by `grabbed`.
    Notes {
        drag: Drag,
        ids: Vec<NoteUid>,
        grabbed: NoteUid,
    },
    /// Holding the pointer down on the keyboard strip.
    Keys,
    /// Rubber-band selection.
    Band {
        x0: f64,
        y0: f64,
        x1: f64,
        y1: f64,
        base: BTreeSet<NoteUid>,
    },
    /// Drawing velocities; `ids` are the notes it may change. `grabbed` is
    /// the note whose stem was pressed: it follows the pointer up and down
    /// until the pointer moves sideways away from it.
    Velocity {
        last: (f64, f64),
        ids: HashSet<NoteUid>,
        grabbed: Option<NoteUid>,
    },
}

impl PianoRoll {
    /// The note the pointer wants to hear: the key or note pressed, at the
    /// key a note has been dragged to. `None` once the pointer is up.
    pub fn audition(&self) -> Option<Preview> {
        self.audition
    }

    fn audition_key(&self, key: u8) -> Preview {
        Preview {
            key,
            channel: 0,
            velocity: self.new_velocity as f32,
        }
    }

    fn audition_note(n: &Note) -> Preview {
        Preview {
            key: n.key,
            channel: n.channel,
            velocity: n.velocity as f32,
        }
    }

    /// Whether the last input asked for a context menu (cleared on read).
    pub fn take_menu_request(&mut self) -> bool {
        std::mem::take(&mut self.menu_requested)
    }

    /// The topmost note under a point, and which part of it.
    fn note_under(&self, project: &Project, x: f64, y: f64) -> Option<(NoteUid, NotePart)> {
        let v = self.grid_view();
        let (lx, ly) = self.local(x, y);
        let layers = self.layers(project);
        layers.iter().rev().find_map(|l| {
            let hit = v.hit_test(l.song_notes(), lx, ly, self.reach)?;
            Some((l.notes[hit.index].id, hit.part))
        })
    }

    /// What a press at a point takes hold of: the note under it or, where
    /// there is none, the note whose end is nearest among those the
    /// pointer reaches from beside them (of equals, the topmost). Only
    /// for taking hold: what a double click deletes or a menu is about is
    /// the note under the pointer.
    fn hit(&self, project: &Project, x: f64, y: f64) -> Option<(NoteUid, NotePart)> {
        let under = self.note_under(project, x, y);
        under.or_else(|| {
            let v = self.grid_view();
            let (lx, ly) = self.local(x, y);
            let layers = self.layers(project);
            let ends = layers.iter().rev().filter_map(|l| {
                let (hit, distance) = v.end_near(l.song_notes(), lx, ly, self.reach)?;
                Some(((l.notes[hit.index].id, hit.part), distance))
            });
            ends.min_by(|a, b| a.1.total_cmp(&b.1)).map(|(hit, _)| hit)
        })
    }

    /// The pointer shape for a position.
    pub fn cursor(&self, project: &Project, x: f64, y: f64) -> Cursor {
        if let Some(c) = self.lanes.cursor() {
            return c;
        }
        match self.area(x, y) {
            Area::Lanes => self.lane_cursor(project, x, y),
            Area::Ruler => Cursor::Pointing,
            Area::Notes => match self.hit(project, x, y) {
                Some((_, NotePart::Body)) => Cursor::Move,
                Some(_) => Cursor::ResizeHorizontal,
                None => Cursor::Arrow,
            },
            _ => Cursor::Arrow,
        }
    }

    pub fn press(&mut self, doc: &mut Document, env: &Env, p: Pointer) -> Outcome {
        doc.seal();
        self.gesture = None;
        self.audition = None;
        // At most one gesture at a time: a lane drag whose release got
        // lost ends here.
        self.lanes.end_drag(doc);
        let area = self.area(p.x, p.y);
        if area == Area::Lanes {
            return self.press_lane(doc, p);
        }
        if p.button != Button::Middle && area != Area::Ruler {
            self.lanes.clear_selection();
        }
        let project = doc.project();
        if p.button == Button::Right {
            if area == Area::Notes {
                if let Some((id, _)) = self.note_under(project, p.x, p.y)
                    && !self.selection.contains(&id)
                {
                    self.selection = BTreeSet::from([id]);
                }
                self.menu_requested = true;
            }
            return outcome_view();
        }
        if p.button != Button::Left {
            return Outcome::default();
        }
        match area {
            Area::Ruler => {
                let t = self.view.x_to_tick(p.x - self.keyboard_width);
                let t = match self.grid() {
                    Some(g) if !p.alt => g.snap(t, &self.meter(project)),
                    _ => t,
                };
                Outcome {
                    locate: Some(TickTime(t.0.max(0))),
                    ..outcome_view()
                }
            }
            Area::Keyboard => {
                let layers = self.layers(project);
                if layers.is_empty() {
                    return Outcome::default();
                }
                let key = self.grid_view().y_to_key(p.y - self.ruler_height);
                let row: Vec<NoteUid> = layers
                    .iter()
                    .flat_map(|l| l.ids(|n| n.key == key))
                    .collect();
                if p.ctrl && !row.is_empty() && row.iter().all(|id| self.selection.contains(id)) {
                    for id in &row {
                        self.selection.remove(id);
                    }
                } else {
                    if !p.shift && !p.ctrl {
                        self.selection.clear();
                    }
                    self.selection.extend(row);
                }
                self.audition = Some(self.audition_key(key));
                self.gesture = Some(Gesture::Keys);
                outcome_view()
            }
            Area::Notes => {
                let hit = self.hit(project, p.x, p.y);
                match hit {
                    Some((id, _)) if p.ctrl => {
                        if !self.selection.remove(&id) {
                            self.selection.insert(id);
                        }
                    }
                    Some((id, _)) if p.shift => {
                        self.selection.insert(id);
                    }
                    Some((id, _)) if !self.selection.contains(&id) => {
                        self.selection = BTreeSet::from([id]);
                    }
                    Some(_) => {}
                    None if !p.shift && !p.ctrl => self.selection.clear(),
                    None => {}
                }
                if let Some((id, _)) = hit
                    && let Some((_, n)) = layer::find(&self.layers(project), id)
                {
                    self.audition = Some(Self::audition_note(n));
                }
                self.gesture = Some(Gesture::Pending {
                    press: p,
                    area,
                    hit,
                });
                outcome_view()
            }
            Area::Velocity => {
                let layers = self.layers(project);
                if layers.is_empty() {
                    return Outcome::default();
                }
                // The selected notes, or every note when none is.
                let mut targets = layer::placed(&layers, |n| self.selection.contains(&n.id));
                if targets.is_empty() {
                    targets = layer::placed(&layers, |_| true);
                }
                let (lx, _) = self.local(p.x, p.y);
                let (top, lane) = self.velocity_lane();
                let ly = p.y - top;
                let v = self.grid_view();
                let hit = lane.hit_test(&v, targets.iter().map(Placed::data), lx, STEM_TOLERANCE);
                let out = match hit {
                    Some(i) => {
                        // Every note on the stem: a chord's stems coincide.
                        let x = v.note_rect(&targets[i].data()).x;
                        let mut all = targets.clone();
                        for n in &mut all {
                            if v.note_rect(&n.data()).x == x {
                                n.note.velocity = lane.y_to_velocity(ly);
                            }
                        }
                        self.execute_drag(doc, &targets, &all)
                    }
                    None => outcome_view(),
                };
                self.gesture = Some(Gesture::Velocity {
                    last: (lx, ly),
                    ids: targets.iter().map(|n| n.note.id).collect(),
                    grabbed: hit.map(|i| targets[i].note.id),
                });
                let _ = env;
                out
            }
            Area::Corner => Outcome::default(),
            Area::Lanes => unreachable!("handled by press_lane"),
        }
    }

    pub fn motion(&mut self, doc: &mut Document, p: Pointer) -> Outcome {
        if let Some(o) = self.drag_lane(doc, p) {
            return o;
        }
        let Some(g) = self.gesture.clone() else {
            return Outcome::default();
        };
        match g {
            Gesture::Pending { press, area, hit } => {
                let dragged = self.reach.dragged((press.x, press.y), (p.x, p.y));
                if !dragged || area != Area::Notes {
                    return Outcome::default();
                }
                match hit {
                    Some((id, part)) => {
                        let (lx, ly) = self.local(press.x, press.y);
                        let begun =
                            self.begin_note_drag(doc.project(), id, |view, grabbed, sel| {
                                Drag::begin(part.into(), view, lx, ly, grabbed, sel)
                            });
                        if !begun {
                            return Outcome::default();
                        }
                    }
                    None => {
                        self.gesture = Some(Gesture::Band {
                            x0: press.x,
                            y0: press.y,
                            x1: press.x,
                            y1: press.y,
                            base: self.selection.clone(),
                        });
                    }
                }
                self.motion(doc, p)
            }
            Gesture::Drawn { id } => {
                let project = doc.project();
                let layers = self.layers(project);
                let Some((layer, note)) = layer::find(&layers, id) else {
                    return Outcome::default();
                };
                // The note keeps its length while the pointer is inside it,
                // however the hand wobbles; past its end, the end follows
                // the pointer.
                let end = layer.in_song(note).end();
                if self.view.x_to_tick(self.local(p.x, p.y).0) <= end {
                    return Outcome::default();
                }
                let begun = self.begin_note_drag(project, id, |_, grabbed, sel| {
                    Drag::begin_at(DragKind::ResizeEnd, end, grabbed.key, grabbed, sel)
                });
                if !begun {
                    return Outcome::default();
                }
                self.motion(doc, p)
            }
            Gesture::Keys => {
                if self.layers(doc.project()).is_empty() {
                    return Outcome::default();
                }
                // Sliding along the keys plays each one, glissando.
                let key = self.grid_view().y_to_key(p.y - self.ruler_height);
                if self.audition.is_none_or(|a| a.key != key) {
                    self.audition = Some(self.audition_key(key));
                    return outcome_view();
                }
                Outcome::default()
            }
            Gesture::Notes { drag, ids, grabbed } => {
                let project = doc.project();
                let wanted: HashSet<NoteUid> = ids.iter().copied().collect();
                let dragged = layer::placed(&self.layers(project), |n| wanted.contains(&n.id));
                // The grabbed note's home, or any dragged note's if it is
                // gone.
                let by_grabbed = dragged.iter().find(|p| p.note.id == grabbed);
                let Some(origin) = by_grabbed.or(dragged.first()).map(|p| p.origin) else {
                    return Outcome::default();
                };
                let mut by_id: HashMap<NoteUid, Placed> =
                    dragged.into_iter().map(|p| (p.note.id, p)).collect();
                let meter = self.meter(project);
                let grid = self.grid();
                // The grid as the grabbed note's home sees it.
                let snap = match (&grid, p.alt) {
                    (Some(g), false) => Some(NoteSnap::new(g, &meter, origin)),
                    _ => None,
                };
                let v = self.grid_view();
                let (lx, ly) = self.local(p.x, p.y);
                let data = drag.update(&v, lx, ly, snap.as_ref());
                let mut before: Vec<Placed> = Vec::with_capacity(ids.len());
                let mut after: Vec<Placed> = Vec::with_capacity(ids.len());
                for (id, d) in ids.iter().zip(data) {
                    if let Some(n) = by_id.remove(id) {
                        let mut moved = n.clone();
                        moved.note.set_data(d);
                        before.push(n);
                        after.push(moved);
                    }
                }
                // Follow the grabbed note to its new key; moving in time
                // alone keeps the note sounding as it is.
                if let Some(n) = after.iter().find(|n| n.note.id == grabbed)
                    && self.audition.is_some_and(|a| a.key != n.note.key)
                {
                    self.audition = Some(Self::audition_note(&n.note));
                }
                self.execute_drag(doc, &before, &after)
            }
            Gesture::Band { x0, y0, base, .. } => {
                self.gesture = Some(Gesture::Band {
                    x0,
                    y0,
                    x1: p.x,
                    y1: p.y,
                    base: base.clone(),
                });
                let layers = self.layers(doc.project());
                if layers.is_empty() {
                    return outcome_view();
                }
                let (ax, ay) = self.local(x0, y0);
                let (bx, by) = self.local(p.x, p.y);
                let band = Rect::spanning(ax, ay, bx, by);
                let v = self.grid_view();
                self.selection = base;
                for l in &layers {
                    let touched = v.notes_in_rect(l.song_notes(), &band);
                    self.selection
                        .extend(touched.into_iter().map(|i| l.notes[i].id));
                }
                outcome_view()
            }
            Gesture::Velocity { last, ids, grabbed } => {
                let layers = self.layers(doc.project());
                if layers.is_empty() {
                    return Outcome::default();
                }
                let (lx, _) = self.local(p.x, p.y);
                let (top, lane) = self.velocity_lane();
                let ly = p.y - top;
                let v = self.grid_view();
                let before = layer::placed(&layers, |n| ids.contains(&n.id));
                let mut targets = before.clone();
                lane.draw_line(&v, &mut targets, last, (lx, ly));
                // The pressed stem follows the pointer even when it is not
                // exactly over it, while it stays within reach.
                // The whole stem moves, as for a chord.
                let stem = grabbed
                    .and_then(|id| targets.iter().find(|n| n.note.id == id))
                    .map(|n| v.note_rect(&n.data()).x)
                    .filter(|x| (x - lx).abs() <= STEM_TOLERANCE);
                if let Some(x) = stem {
                    for n in &mut targets {
                        if v.note_rect(&n.data()).x == x {
                            n.note.velocity = lane.y_to_velocity(ly);
                        }
                    }
                }
                let grabbed = grabbed.filter(|_| stem.is_some());
                self.gesture = Some(Gesture::Velocity {
                    last: (lx, ly),
                    ids,
                    grabbed,
                });
                self.execute_drag(doc, &before, &targets)
            }
        }
    }

    pub fn release(&mut self, doc: &mut Document, p: Pointer) -> Outcome {
        let sounded = self.audition.take().is_some();
        if let Some(o) = self.lanes.release(doc, p) {
            return o;
        }
        let mut out = match self.gesture.take() {
            Some(Gesture::Band { .. }) => outcome_view(),
            // A click (no drag) on a note of a larger selection selects
            // only it, as in the arrange view.
            Some(Gesture::Pending {
                press,
                hit: Some((id, _)),
                ..
            }) if !press.shift && !press.ctrl && self.selection.len() > 1 => {
                self.selection = BTreeSet::from([id]);
                outcome_view()
            }
            Some(Gesture::Pending { .. } | Gesture::Drawn { .. } | Gesture::Keys) | None => {
                Outcome::default()
            }
            Some(g @ (Gesture::Notes { .. } | Gesture::Velocity { .. })) => {
                // Apply the final position, then close the undo step.
                self.gesture = Some(g);
                let out = self.motion(doc, p);
                self.gesture = None;
                out
            }
        };
        // Redraw the key that was sounding as released.
        out.view |= sounded;
        doc.seal();
        out
    }

    /// Turns the gesture into a drag of the selection by note `id`, which
    /// `begin` starts from the view, that note and the selected notes (as
    /// they are stored). `false` if `id` is not a selected note.
    fn begin_note_drag(
        &mut self,
        project: &Project,
        id: NoteUid,
        begin: impl FnOnce(&PianoRollView, &Note, &[Note]) -> Drag,
    ) -> bool {
        let sel: Vec<Note> =
            layer::placed(&self.layers(project), |n| self.selection.contains(&n.id))
                .into_iter()
                .map(|p| p.note)
                .collect();
        let Some(grabbed) = sel.iter().find(|n| n.id == id) else {
            return false;
        };
        self.gesture = Some(Gesture::Notes {
            drag: begin(&self.grid_view(), grabbed, &sel),
            ids: sel.iter().map(|n| n.id).collect(),
            grabbed: id,
        });
        true
    }

    /// Ends the gesture in progress, a note drag or a lane drag, so
    /// another edit (an undo, a command from elsewhere) doesn't race it.
    pub fn end_drag(&mut self, doc: &mut Document) {
        // Only a gesture that was going closes the undo step, so edits
        // that merge (a fader drag elsewhere) keep merging.
        if self.gesture.take().is_some() {
            doc.seal();
        }
        self.audition = None;
        self.lanes.end_drag(doc);
    }

    /// Whether the pointer is held down on something here: the view must
    /// not move under it.
    pub fn dragging(&self) -> bool {
        self.gesture.is_some() || self.lanes.dragging().is_some()
    }

    /// Escape: ends the gesture. A drag already applied stays (one undo
    /// step), like the arrange view.
    pub fn cancel(&mut self, doc: &mut Document) -> Outcome {
        self.gesture = None;
        self.audition = None;
        if let Some(o) = self.lanes.cancel(doc) {
            return o;
        }
        doc.seal();
        outcome_view()
    }

    /// A double-click, which the front end sends after the second press and
    /// before its release. On empty space it adds a note that sounds, and
    /// that [`motion`](Self::motion) sets the length of, until that release.
    pub fn double_click(&mut self, doc: &mut Document, p: Pointer) -> Outcome {
        if self.area(p.x, p.y) == Area::Lanes {
            return self.double_click_lane(doc, p);
        }
        if self.area(p.x, p.y) != Area::Notes {
            return Outcome::default();
        }
        self.gesture = None;
        // The second press auditioned the note this may delete.
        self.audition = None;
        let project = doc.project();
        let layers = self.layers(project);
        if let Some((id, _)) = self.note_under(project, p.x, p.y) {
            self.selection.remove(&id);
            let home = layer::find(&layers, id).map(|(l, _)| l.home);
            return self.execute(doc, home.and_then(|h| glue::delete_selection(h, &[id])));
        }
        let Some(target) = self.current_of(&layers) else {
            return Outcome::default();
        };
        let meter = self.meter(project);
        let grid = self.grid();
        let snap = match (&grid, p.alt) {
            (Some(g), false) => Some(target.snap(g, &meter)),
            _ => None,
        };
        let (lx, ly) = self.local(p.x, p.y);
        let note = self.grid_view().new_note(
            target.home_time(self.view.x_to_tick(lx)),
            ly,
            snap.as_ref(),
            self.new_length,
            self.new_velocity,
        );
        let Some(note) = note.map(glue::new_note) else {
            return Outcome::default();
        };
        // A bare `AddNotes`, which takes in the resize that may follow, so
        // the note and its length are one undo step.
        let add = AddNotes {
            home: target.home,
            notes: vec![note.clone()],
        };
        let out = self.execute(doc, Some(Box::new(add)));
        if out.error.is_none() {
            self.selection = BTreeSet::from([note.id]);
            self.audition = Some(Self::audition_note(&note));
            self.gesture = Some(Gesture::Drawn { id: note.id });
        }
        out
    }

    /// Whether a one-finger touch drag from `(x, y)` should scroll the view
    /// rather than edit: on the grid where there is no note (as on empty
    /// lane space in the arrangement). On a note, the keyboard, the ruler,
    /// the velocity lane or an automation lane it edits, as a mouse would.
    pub fn touch_pans(&self, project: &Project, x: f64, y: f64) -> bool {
        self.area(x, y) == Area::Notes && self.hit(project, x, y).is_none()
    }

    /// Whether a right click at `(x, y)` asks for a context menu: on the
    /// grid and on the automation lanes.
    pub fn has_menu_at(&self, x: f64, y: f64) -> bool {
        matches!(self.area(x, y), Area::Notes | Area::Lanes)
    }

    pub(crate) fn band(&self) -> Option<Rect> {
        match &self.gesture {
            Some(Gesture::Band { x0, y0, x1, y1, .. }) => Some(Rect::spanning(*x0, *y0, *x1, *y1)),
            _ => None,
        }
    }
}
