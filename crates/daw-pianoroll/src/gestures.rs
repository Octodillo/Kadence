//! Pointer input: what a press, a drag and a release on the roll do.
//!
//! The pointer is in item pixels and the grid in song ticks. A gesture
//! names notes by ID, looks them up in the [layers](crate::layer) on every
//! step, and ends in commands on the notes' homes.

use std::collections::{BTreeSet, HashMap, HashSet};

use daw_arrange::{Button, Cursor, DragStep, Env, Outcome, Pointer, RangeDraw, Reach, Rect};
use daw_core::time::TickTime;
use daw_midi::EditNote;
use daw_midi::edit::Snap as NoteSnap;
use daw_midi::model as glue;
use daw_midi::player::Preview;
use daw_model::commands::AddNotes;
use daw_model::{Command, Document, Note, NoteHome, NoteUid, Project, TrackId};

use crate::Audition;
use crate::layer::{self, Layer, Placed};
use crate::view::{Drag, DragKind, NotePart, PianoRollView};
use crate::{Area, Menu, PianoRoll, commands, outcome_view};

/// How close to a stem a velocity press must be: a target as wide as a
/// fingertip, for touch screens too.
const STEM_TOLERANCE: f64 = 10.0;

/// What a drag in the ruler goes back to: the selected notes and the time
/// range before it.
pub(crate) type BeforeRange = (BTreeSet<NoteUid>, Option<(TickTime, TickTime)>);

#[derive(Clone, Debug)]
pub(crate) enum Gesture {
    /// Pressed, not yet moved past the threshold.
    Pending {
        press: Pointer,
        area: Area,
        hit: Option<(NoteUid, NotePart)>,
    },
    /// Still holding the double-click that added `note` to `home`, as the
    /// undo step `step`.
    Drawn {
        home: NoteHome,
        note: Note,
        step: DragStep,
    },
    /// Moving or resizing notes, and the undo step that holds the edit so
    /// far.
    Notes { drag: NoteDrag, step: DragStep },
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
    /// Drawing velocities; `ids` are the notes it may change and `drawn`
    /// the velocities it has given so far. `grabbed` is the note whose
    /// stem was pressed: it follows the pointer up and down until the
    /// pointer moves sideways away from it.
    Velocity {
        last: (f64, f64),
        ids: HashSet<NoteUid>,
        grabbed: Option<NoteUid>,
        drawn: HashMap<NoteUid, f64>,
        step: DragStep,
    },
    /// Dragging out a time range in the ruler.
    Range(RangeDraw<BeforeRange>),
    /// Moving the time range and its notes: where the pointer took hold,
    /// the range and each note's song position then.
    RangeMove {
        grab: TickTime,
        range: (TickTime, TickTime),
        starts: HashMap<NoteUid, TickTime>,
        step: DragStep,
    },
}

/// What a drag of notes needs to know of its press. Every pointer move
/// works the edit out from this again (see [`DragStep`]).
#[derive(Clone, Debug)]
pub(crate) struct NoteDrag {
    drag: Drag,
    /// The notes that move, in the order `drag` holds them.
    ids: Vec<NoteUid>,
    grabbed: NoteUid,
    /// The note the gesture itself added, and where: the drag's undo step
    /// then holds the adding too, so taken back, the note is gone.
    drawn: Option<(NoteHome, Note)>,
}

impl PianoRoll {
    /// The note the pointer wants to hear: the key or note pressed, at the
    /// key a note has been dragged to. `None` once the pointer is up.
    pub fn audition(&self) -> Option<Preview> {
        self.audition.map(|a| a.preview)
    }

    /// The track that should sound [`audition`](Self::audition): the one
    /// whose note was pressed, else the current instrument.
    pub fn audition_track(&self, project: &Project) -> Option<TrackId> {
        let from = self.audition.and_then(|a| a.from);
        from.or_else(|| self.track(project))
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

    /// The context menu the last press asked for, where the pointer is
    /// (cleared on read).
    pub fn take_menu_request(&mut self) -> Option<Menu> {
        self.menu_requested.take()
    }

    /// The menu a right click on the selection would open, for the Menu
    /// key: no place on the grid is the keyboard's.
    pub fn selection_menu(&self, project: &Project) -> Menu {
        if self.lanes.points_selected(project) {
            Menu::Points(self.point_shape(project))
        } else {
            Menu::Notes
        }
    }

    /// The topmost note under a point, and which part of it.
    fn note_under(&self, project: &Project, x: f64, y: f64) -> Option<(NoteUid, NotePart)> {
        let layers = self.in_view(self.layers(project));
        let (hit, _) = self.note_in(&layers, x, y, self.reach)?;
        Some(hit)
    }

    /// The topmost note of `layers` under a point with its part, and the
    /// instrument it belongs to.
    fn note_in(
        &self,
        layers: &[Layer],
        x: f64,
        y: f64,
        reach: Reach,
    ) -> Option<((NoteUid, NotePart), TrackId)> {
        let v = self.grid_view();
        let (lx, ly) = self.local(x, y);
        layers.iter().rev().find_map(|l| {
            let hit = v.hit_test(l.song_notes(), lx, ly, reach)?;
            Some(((l.notes[hit.index].id, hit.part), l.track))
        })
    }

    /// The instrument of the note under a point on the note grid: a shown
    /// one's before a faded one's behind it. For the status line, which
    /// names it so that instruments are not told apart by colour alone.
    pub fn instrument_at(&self, project: &Project, x: f64, y: f64) -> Option<TrackId> {
        if self.area(x, y) != Area::Notes {
            return None;
        }
        let shown = self.in_view(self.layers(project));
        let hit = self.note_in(&shown, x, y, self.reach.exact());
        hit.map(|(_, track)| track)
            .or_else(|| self.faded_at(project, x, y))
    }

    /// The faded instrument whose note is under a point, where no shown
    /// note is: the one that "Show" in the context menu is about.
    pub fn faded_at(&self, project: &Project, x: f64, y: f64) -> Option<TrackId> {
        if self.area(x, y) != Area::Notes || self.note_under(project, x, y).is_some() {
            return None;
        }
        let faded = self.in_view(self.scenery(project));
        let hit = self.note_in(&faded, x, y, self.reach.exact());
        hit.map(|(_, track)| track)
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
            let layers = self.in_view(self.layers(project));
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

    pub fn press(&mut self, doc: &mut Document, _env: &Env, p: Pointer) -> Outcome {
        doc.seal();
        // A press on the roll is not in the fields: typing is over.
        self.end_lyrics();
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
                    self.clear_time_range();
                }
                self.menu_requested = Some(Menu::Notes);
            }
            return outcome_view();
        }
        if p.button != Button::Left {
            return Outcome::default();
        }
        match area {
            // A click moves the playhead, when the button comes up; a drag
            // selects a stretch of time or moves the selected one.
            Area::Ruler => {
                self.gesture = Some(Gesture::Pending {
                    press: p,
                    area,
                    hit: None,
                });
                Outcome::default()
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
                self.clear_time_range();
                self.audition = Some(Audition::own(self.audition_key(key)));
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
                self.clear_time_range();
                if let Some((id, _)) = hit
                    && let Some((layer, n)) = layer::find(&self.layers(project), id)
                {
                    self.audition = Some(Audition {
                        preview: Self::audition_note(n),
                        from: Some(layer.track),
                    });
                }
                self.gesture = Some(Gesture::Pending {
                    press: p,
                    area,
                    hit,
                });
                outcome_view()
            }
            Area::Velocity => {
                // The selected notes or, when none is, the current
                // instrument's: the stems of the others stay as they are.
                let layers = self.layers(project);
                let mut targets = layer::placed(&layers, |n| self.selection.contains(&n.id));
                if targets.is_empty() {
                    let current = self.current_of(&layers).copied();
                    targets = layer::placed(current.as_slice(), |_| true);
                }
                if targets.is_empty() {
                    return Outcome::default();
                }
                let (lx, _) = self.local(p.x, p.y);
                let (top, lane) = self.velocity_lane();
                let ly = p.y - top;
                let v = self.grid_view();
                let hit = lane.hit_test(&v, targets.iter().map(Placed::data), lx, STEM_TOLERANCE);
                // Every note on the pressed stem: a chord's stems coincide.
                let stem = hit.map(|i| v.note_rect(&targets[i].data()).x);
                let on_stem = targets
                    .iter()
                    .filter(|n| Some(v.note_rect(&n.data()).x) == stem);
                let drawn: HashMap<NoteUid, f64> = on_stem
                    .map(|n| (n.note.id, lane.y_to_velocity(ly)))
                    .collect();
                let mut step = DragStep::default();
                let out = step.replace(doc, |project| self.velocity_edit(project, &drawn));
                self.sync_own(doc.project());
                self.gesture = Some(Gesture::Velocity {
                    last: (lx, ly),
                    ids: targets.iter().map(|n| n.note.id).collect(),
                    grabbed: hit.map(|i| targets[i].note.id),
                    drawn,
                    step,
                });
                Outcome { view: true, ..out }
            }
            Area::Corner => Outcome::default(),
            Area::Lanes => unreachable!("handled by press_lane"),
        }
    }

    /// The edit that gives the notes of `drawn` the velocities drawn so
    /// far in a drag over the velocity lane.
    fn velocity_edit(
        &self,
        project: &Project,
        drawn: &HashMap<NoteUid, f64>,
    ) -> Option<Box<dyn Command>> {
        let before = layer::placed(&self.layers(project), |n| drawn.contains_key(&n.id));
        let mut after = before.clone();
        for n in &mut after {
            n.note.velocity = drawn[&n.note.id];
        }
        commands::change(&before, &after)
    }

    /// The edit that puts the notes of a drag where the pointer `p` now
    /// has them: a change of the notes that are in `project`, or the
    /// adding of the note the gesture drew where it is not.
    fn note_drag_edit(
        &self,
        project: &Project,
        d: &NoteDrag,
        p: Pointer,
    ) -> Option<Box<dyn Command>> {
        let layers = self.layers(project);
        let wanted: HashSet<NoteUid> = d.ids.iter().copied().collect();
        let before = layer::placed(&layers, |n| wanted.contains(&n.id));
        // The grid as the grabbed note's home sees it (or any dragged
        // note's, if that one is gone).
        let by_grabbed = before.iter().find(|n| n.note.id == d.grabbed);
        let origin = match (by_grabbed.or(before.first()), &d.drawn) {
            (Some(n), _) => n.origin,
            (None, Some((home, _))) => layers.iter().find(|l| l.home == *home)?.origin,
            (None, None) => return None,
        };
        let meter = self.meter(project);
        let grid = self.grid();
        let snap = match (&grid, p.alt) {
            (Some(g), false) => Some(NoteSnap::new(g, &meter, origin)),
            _ => None,
        };
        let (lx, ly) = self.local(p.x, p.y);
        let data = d.drag.update(&self.grid_view(), lx, ly, snap.as_ref());
        if before.is_empty() {
            let (home, note) = d.drawn.clone()?;
            let mut drawn = Placed { home, origin, note };
            drawn.set_data(*data.first()?);
            let notes = vec![drawn.note];
            return Some(Box::new(AddNotes { home, notes }));
        }
        let to: HashMap<NoteUid, _> = d.ids.iter().copied().zip(data).collect();
        let mut after = before.clone();
        for n in &mut after {
            n.note.set_data(to[&n.note.id]);
        }
        commands::change(&before, &after)
    }

    pub fn motion(&mut self, doc: &mut Document, p: Pointer) -> Outcome {
        if let Some(o) = self.drag_lane(doc, p) {
            return o;
        }
        let Some(g) = self.gesture.take() else {
            return Outcome::default();
        };
        match g {
            Gesture::Pending { press, area, hit } => {
                let dragged = self.reach.dragged((press.x, press.y), (p.x, p.y));
                self.gesture = Some(Gesture::Pending { press, area, hit });
                if !dragged {
                    return Outcome::default();
                }
                let project = doc.project();
                let (lx, ly) = self.local(press.x, press.y);
                let begun = match (area, hit) {
                    (Area::Notes, Some((id, part))) => self
                        .note_drag(project, id, None, |view, grabbed, sel| {
                            Drag::begin(part.into(), view, lx, ly, grabbed, sel)
                        })
                        .map(|drag| Gesture::Notes {
                            drag,
                            step: DragStep::default(),
                        }),
                    (Area::Notes, None) => Some(Gesture::Band {
                        x0: press.x,
                        y0: press.y,
                        x1: press.x,
                        y1: press.y,
                        base: self.selection.clone(),
                    }),
                    (Area::Ruler, _) => Some(self.begin_range_drag(project, press)),
                    _ => None,
                };
                let Some(begun) = begun else {
                    return Outcome::default();
                };
                self.gesture = Some(begun);
                self.motion(doc, p)
            }
            Gesture::Drawn { home, note, step } => {
                // The note keeps its length while the pointer is inside it,
                // however the hand wobbles; past its end, the end follows
                // the pointer.
                let project = doc.project();
                let layers = self.layers(project);
                let end = layer::find(&layers, note.id).map(|(l, n)| l.in_song(n).end());
                let past_end =
                    end.is_some_and(|end| self.view.x_to_tick(self.local(p.x, p.y).0) > end);
                let drag = match (past_end, end) {
                    (true, Some(end)) => {
                        let drawn = Some((home, note.clone()));
                        self.note_drag(project, note.id, drawn, |_, grabbed, sel| {
                            Drag::begin_at(DragKind::ResizeEnd, end, grabbed.key, grabbed, sel)
                        })
                    }
                    _ => None,
                };
                match drag {
                    Some(drag) => {
                        self.gesture = Some(Gesture::Notes { drag, step });
                        self.motion(doc, p)
                    }
                    None => {
                        self.gesture = Some(Gesture::Drawn { home, note, step });
                        Outcome::default()
                    }
                }
            }
            Gesture::Keys => {
                self.gesture = Some(Gesture::Keys);
                if self.layers(doc.project()).is_empty() {
                    return Outcome::default();
                }
                // Sliding along the keys plays each one, glissando.
                let key = self.grid_view().y_to_key(p.y - self.ruler_height);
                if self.audition.is_none_or(|a| a.preview.key != key) {
                    self.audition = Some(Audition::own(self.audition_key(key)));
                    return outcome_view();
                }
                Outcome::default()
            }
            Gesture::Notes { drag, mut step } => {
                let out = step.replace(doc, |project| self.note_drag_edit(project, &drag, p));
                self.sync_own(doc.project());
                // Follow the grabbed note to its new key; moving in time
                // alone keeps the note sounding as it is.
                if let Some((layer, n)) = layer::find(&self.layers(doc.project()), drag.grabbed)
                    && self.audition.is_some_and(|a| a.preview.key != n.key)
                {
                    self.audition = Some(Audition {
                        preview: Self::audition_note(n),
                        from: Some(layer.track),
                    });
                }
                self.gesture = Some(Gesture::Notes { drag, step });
                out
            }
            Gesture::Band { x0, y0, base, .. } => {
                let (ax, ay) = self.local(x0, y0);
                let (bx, by) = self.local(p.x, p.y);
                let band = Rect::spanning(ax, ay, bx, by);
                let v = self.grid_view();
                let (from, to) = (v.time.x_to_tick(band.x), v.time.x_to_tick(band.right()));
                self.selection = base.clone();
                for l in &self.layers(doc.project()) {
                    let l = l.cut(from, TickTime(to.0 + 1));
                    let touched = v.notes_in_rect(l.song_notes(), &band);
                    self.selection
                        .extend(touched.into_iter().map(|i| l.notes[i].id));
                }
                let (x1, y1) = (p.x, p.y);
                self.gesture = Some(Gesture::Band {
                    x0,
                    y0,
                    x1,
                    y1,
                    base,
                });
                outcome_view()
            }
            Gesture::Velocity {
                last,
                ids,
                grabbed,
                mut drawn,
                mut step,
            } => {
                let (lx, _) = self.local(p.x, p.y);
                let (top, lane) = self.velocity_lane();
                let ly = p.y - top;
                let v = self.grid_view();
                let before = layer::placed(&self.layers(doc.project()), |n| ids.contains(&n.id));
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
                let changed = before.iter().zip(&targets);
                let changed = changed.filter(|(b, t)| b.note.velocity != t.note.velocity);
                drawn.extend(changed.map(|(_, t)| (t.note.id, t.note.velocity)));
                let out = step.replace(doc, |project| self.velocity_edit(project, &drawn));
                self.sync_own(doc.project());
                self.gesture = Some(Gesture::Velocity {
                    last: (lx, ly),
                    ids,
                    grabbed: grabbed.filter(|_| stem.is_some()),
                    drawn,
                    step,
                });
                out
            }
            Gesture::Range(draw) => {
                let to = self.ruler_tick(doc.project(), p);
                let out = self.set_time_range(doc.project(), draw.anchor(), to);
                self.gesture = Some(Gesture::Range(draw));
                out
            }
            Gesture::RangeMove {
                grab,
                range,
                starts,
                mut step,
            } => {
                let project = doc.project();
                // The start of the stretch is what snaps; nothing goes
                // before the start of the song.
                let raw = self.view.x_to_tick(p.x - self.keyboard_width).0 - grab.0;
                let to = TickTime(range.0.0 + raw);
                let to = match self.grid() {
                    Some(g) if !p.alt => g.snap(to, &self.meter(project)),
                    _ => to,
                };
                let dt = to.max(TickTime(0)).0 - range.0.0;
                let out = step.replace(doc, |project| self.range_move_edit(project, &starts, dt));
                self.sync_own(doc.project());
                // A refused move left the notes where they were.
                let moved = if out.error.is_none() { dt } else { 0 };
                self.follow_time_range(Some(range), moved);
                self.gesture = Some(Gesture::RangeMove {
                    grab,
                    range,
                    starts,
                    step,
                });
                Outcome { view: true, ..out }
            }
        }
    }

    /// What a drag that began with `press` on the ruler becomes: a move of
    /// the time range when it takes hold of it, or else a new range.
    fn begin_range_drag(&self, project: &Project, press: Pointer) -> Gesture {
        let grab = self.view.x_to_tick(press.x - self.keyboard_width);
        match self.range {
            Some(range) if self.in_time_range(grab) && !press.shift && !press.ctrl => {
                let selected = self.selected_in_song(project);
                let starts = selected.iter().map(|n| (n.note.id, n.data().start));
                Gesture::RangeMove {
                    grab,
                    range,
                    starts: starts.collect(),
                    step: DragStep::default(),
                }
            }
            _ => {
                // A click puts the playhead on the grid here.
                let from = self.ruler_tick(project, press);
                Gesture::Range(RangeDraw::new(
                    from,
                    from,
                    (self.selection.clone(), self.range),
                ))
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
            // A click on the ruler moves the playhead there and ends the
            // time range.
            Some(Gesture::Pending {
                press,
                area: Area::Ruler,
                ..
            }) => {
                self.clear_time_range();
                Outcome {
                    locate: Some(self.ruler_tick(doc.project(), press)),
                    ..outcome_view()
                }
            }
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
            Some(Gesture::Range(draw)) => {
                let (locate, before) = draw.release(self.range);
                if let Some((selection, _)) = before {
                    self.selection = selection;
                }
                Outcome {
                    locate: Some(locate),
                    ..outcome_view()
                }
            }
            Some(
                g @ (Gesture::Notes { .. } | Gesture::Velocity { .. } | Gesture::RangeMove { .. }),
            ) => {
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

    /// A drag of the selection by note `id`, which `begin` starts from the
    /// view, that note and the selected notes (as they are stored). `None`
    /// if `id` is not a selected note. `drawn` is that note, if the
    /// gesture itself added it.
    fn note_drag(
        &self,
        project: &Project,
        id: NoteUid,
        drawn: Option<(NoteHome, Note)>,
        begin: impl FnOnce(&PianoRollView, &Note, &[Note]) -> Drag,
    ) -> Option<NoteDrag> {
        let sel: Vec<Note> = self
            .selected_in_song(project)
            .into_iter()
            .map(|p| p.note)
            .collect();
        let grabbed = sel.iter().find(|n| n.id == id)?;
        Some(NoteDrag {
            drag: begin(&self.grid_view(), grabbed, &sel),
            ids: sel.iter().map(|n| n.id).collect(),
            grabbed: id,
            drawn,
        })
    }

    /// Ends the gesture in progress, a note drag or a lane drag, keeping
    /// what it did, so another edit (an undo, a command from elsewhere)
    /// doesn't race it.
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

    /// Escape: ends the gesture and takes back what it did, a note it
    /// added included, like the arrange view.
    pub fn cancel(&mut self, doc: &mut Document) -> Outcome {
        self.audition = None;
        if let Some(o) = self.lanes.cancel(doc) {
            self.gesture = None;
            return o;
        }
        let out = match self.gesture.take() {
            Some(
                Gesture::Notes { step, .. }
                | Gesture::Velocity { step, .. }
                | Gesture::Drawn { step, .. },
            ) => step.cancel(doc),
            Some(Gesture::RangeMove { range, step, .. }) => {
                self.range = Some(range);
                step.cancel(doc)
            }
            Some(Gesture::Range(draw)) => {
                (self.selection, self.range) = draw.cancel();
                outcome_view()
            }
            _ => outcome_view(),
        };
        doc.seal();
        self.sync_own(doc.project());
        Outcome { view: true, ..out }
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
        // The step of the drag that may follow and set the note's length,
        // so the note and its length are one undo step.
        let home = target.home;
        let add = AddNotes {
            home,
            notes: vec![note.clone()],
        };
        let mut step = DragStep::default();
        let added = step.run(doc, Box::new(add));
        self.sync_own(doc.project());
        if let Err(e) = added {
            return Outcome::refused(daw_arrange::Refusal::Edit(e));
        }
        self.selection = BTreeSet::from([note.id]);
        self.clear_time_range();
        self.audition = Some(Audition::own(Self::audition_note(&note)));
        self.gesture = Some(Gesture::Drawn { home, note, step });
        crate::outcome_document()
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
