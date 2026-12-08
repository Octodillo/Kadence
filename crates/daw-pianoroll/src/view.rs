//! Note-grid geometry: where notes are and what a pointer gesture on them
//! means.
//!
//! [`PianoRoll`](crate::PianoRoll) asks this module where things are; it
//! never does the arithmetic itself. Coordinates are relative to the note
//! grid's top-left corner. The horizontal axis is the piano roll's
//! [`TimelineView`], the one mapping between ticks and pixels that the
//! ruler, the grid lines, the playhead and the automation lanes use too, so
//! notes sit exactly on the lines drawn for their ticks. Keys run from 127
//! at the top to 0 at the bottom.
//!
//! The view works in song ticks: the notes it is asked about are given at
//! their song positions (see [`layer`](crate::layer) for how stored notes
//! get there).

use daw_arrange::{Reach, Rect, TimelineView};
use daw_core::time::{PPQ, TickTime};
use daw_midi::edit::{self, MIN_LENGTH, MIN_VELOCITY, Snap};
use daw_midi::{EditNote, NoteData};

/// The visible part of the note grid.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct PianoRollView {
    /// Horizontal zoom and scroll.
    pub time: TimelineView,
    /// Vertical scroll: pixels from the top of key 127's row to the top
    /// of the view.
    pub scroll_y: f64,
    /// Height of one key row.
    pub key_height: f64,
}

/// Which part of a note the pointer is over: dragging its start or its end
/// resizes it.
pub use daw_arrange::Part as NotePart;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    pub index: usize,
    pub part: NotePart,
}

impl PianoRollView {
    /// Top of `key`'s row.
    pub fn key_to_y(&self, key: u8) -> f64 {
        (127 - key.min(127)) as f64 * self.key_height - self.scroll_y
    }

    /// The key whose row contains `y`, clamped to 0..=127.
    pub fn y_to_key(&self, y: f64) -> u8 {
        let row = ((y + self.scroll_y) / self.key_height).floor();
        (127.0 - row).clamp(0.0, 127.0) as u8
    }

    /// Where a note is drawn.
    pub fn note_rect(&self, n: &NoteData) -> Rect {
        Rect::new(
            self.time.tick_to_x(n.start),
            self.key_to_y(n.key),
            n.length.0 as f64 * self.time.px_per_tick(),
            self.key_height,
        )
    }

    /// The visible keys, lowest first, for a view `height` pixels tall.
    pub fn visible_keys(&self, height: f64) -> std::ops::RangeInclusive<u8> {
        self.y_to_key(height)..=self.y_to_key(0.0)
    }

    /// The note under the pointer, and which part of it. Later notes are
    /// drawn on top, so they win. An end zone is never more than a third of
    /// a short note.
    pub fn hit_test<I>(&self, notes: I, x: f64, y: f64, reach: Reach) -> Option<Hit>
    where
        I: IntoIterator<Item = NoteData>,
        I::IntoIter: DoubleEndedIterator + ExactSizeIterator,
    {
        self.in_row(notes, y).find_map(|(index, left, right)| {
            let part = reach.part_inside(x, left, right, 1.0 / 3.0)?;
            Some(Hit { index, part })
        })
    }

    /// The note whose end is nearest to the pointer, of those whose end it
    /// reaches from just outside in the note's row (of equals, the one on
    /// top), and how far away that end is: for where
    /// [`hit_test`](Self::hit_test) finds no note.
    pub fn end_near<I>(&self, notes: I, x: f64, y: f64, reach: Reach) -> Option<(Hit, f64)>
    where
        I: IntoIterator<Item = NoteData>,
        I::IntoIter: DoubleEndedIterator + ExactSizeIterator,
    {
        let ends = self.in_row(notes, y).filter_map(|(index, left, right)| {
            let (part, distance) = reach.end_outside(x, left, right)?;
            Some((Hit { index, part }, distance))
        });
        ends.min_by(|a, b| a.1.total_cmp(&b.1))
    }

    /// The notes in the row at `y`, topmost first: each one's index and
    /// its left and right edge.
    fn in_row<I>(&self, notes: I, y: f64) -> impl Iterator<Item = (usize, f64, f64)>
    where
        I: IntoIterator<Item = NoteData>,
        I::IntoIter: DoubleEndedIterator + ExactSizeIterator,
    {
        let rects = notes.into_iter().map(|n| self.note_rect(&n)).enumerate();
        rects
            .rev()
            .filter(move |(_, r)| y >= r.y && y < r.y + r.h)
            .map(|(index, r)| (index, r.x, r.x + r.w))
    }

    /// Indices of the notes a rubber band touches.
    pub fn notes_in_rect(
        &self,
        notes: impl IntoIterator<Item = NoteData>,
        band: &Rect,
    ) -> Vec<usize> {
        notes
            .into_iter()
            .enumerate()
            .filter(|(_, n)| self.note_rect(n).intersects(band))
            .map(|(i, _)| i)
            .collect()
    }

    /// The note a double-click makes in a home, timed as the home's notes
    /// are: on the key at `y`, starting at the grid line at or before `t`
    /// (the pointer's time in the home, the one place the view is not asked
    /// in song ticks: `snap` and the limit at 0 are the home's), `length` long (one grid step when
    /// `None`). `None` before the home's start, where it has no notes.
    pub fn new_note(
        &self,
        t: TickTime,
        y: f64,
        snap: Option<&Snap>,
        length: Option<i64>,
        velocity: f64,
    ) -> Option<NoteData> {
        if t.0 < 0 {
            return None;
        }
        let (start, step) = match snap {
            // The grid line may lie before a home that starts off the grid.
            Some(s) => (s.floor(t).max(TickTime(0)), s.step_at(t)),
            None => (t, PPQ / 4),
        };
        Some(NoteData {
            start,
            length: TickTime(length.unwrap_or(step).max(MIN_LENGTH)),
            key: self.y_to_key(y),
            channel: 0,
            velocity: edit::clamp_velocity(velocity),
            muted: false,
        })
    }
}

/// What a drag does to the selection.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum DragKind {
    Move,
    ResizeStart,
    ResizeEnd,
}

impl From<NotePart> for DragKind {
    fn from(p: NotePart) -> Self {
        match p {
            NotePart::Body => DragKind::Move,
            NotePart::Start => DragKind::ResizeStart,
            NotePart::End => DragKind::ResizeEnd,
        }
    }
}

/// A drag of the selected notes. Snapping follows the grabbed note: a move
/// puts its start on the grid, a resize puts the dragged edge on the grid,
/// and the rest of the selection moves by the same amount.
#[derive(Clone, Debug)]
pub struct Drag {
    pub kind: DragKind,
    anchor_tick: TickTime,
    anchor_key: u8,
    grabbed: NoteData,
    originals: Vec<NoteData>,
}

impl Drag {
    /// Starts a drag at the pointer. `grabbed` is the note under the
    /// pointer; `selection` is every note that moves, grabbed one included.
    pub fn begin<N: EditNote>(
        kind: DragKind,
        view: &PianoRollView,
        x: f64,
        y: f64,
        grabbed: &N,
        selection: &[N],
    ) -> Self {
        Self::begin_at(
            kind,
            view.time.x_to_tick(x),
            view.y_to_key(y),
            grabbed,
            selection,
        )
    }

    /// Starts a drag anchored at a timeline tick and a key rather than at
    /// the pointer: the pointer's distance from there is what it moves by.
    pub fn begin_at<N: EditNote>(
        kind: DragKind,
        anchor_tick: TickTime,
        anchor_key: u8,
        grabbed: &N,
        selection: &[N],
    ) -> Self {
        Self {
            kind,
            anchor_tick,
            anchor_key,
            grabbed: grabbed.data(),
            originals: selection.iter().map(|n| n.data()).collect(),
        }
    }

    /// The selection's notes, in `selection` order, for the pointer at
    /// `x`, `y`. Pass `None` to drag without snapping.
    pub fn update(
        &self,
        view: &PianoRollView,
        x: f64,
        y: f64,
        snap: Option<&Snap>,
    ) -> Vec<NoteData> {
        // The anchor is a tick, so scrolling or zooming mid-drag keeps the
        // note under the pointer.
        let raw = view.time.x_to_tick(x).0 - self.anchor_tick.0;
        let g = self.grabbed;
        let mut notes = self.originals.clone();
        match self.kind {
            DragKind::Move => {
                let dt = match snap {
                    Some(s) => s.snap(TickTime(g.start.0 + raw)).0 - g.start.0,
                    None => raw,
                };
                let dkey = view.y_to_key(y) as i32 - self.anchor_key as i32;
                edit::shift(&mut notes, dt, dkey);
            }
            DragKind::ResizeEnd => {
                let end = g.end().0 + raw;
                let end = match snap {
                    Some(s) => {
                        let e = s.snap(TickTime(end)).0;
                        if e <= g.start.0 { s.next(g.start).0 } else { e }
                    }
                    None => end,
                };
                edit::resize_end(&mut notes, end - g.end().0);
            }
            DragKind::ResizeStart => {
                let start = g.start.0 + raw;
                let start = match snap {
                    Some(s) => {
                        let st = s.snap(TickTime(start)).0;
                        if st >= g.end().0 {
                            s.floor(TickTime(g.end().0 - 1)).0
                        } else {
                            st
                        }
                    }
                    None => start,
                };
                edit::resize_start(&mut notes, start - g.start.0);
            }
        }
        notes
    }
}

/// The velocity lane under the piano roll: velocity 1 at the top, 0 at
/// the bottom, one stem per note at its start. The lowest velocity it
/// sets is [`MIN_VELOCITY`], at the bottom and below.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct VelocityLane {
    pub height: f64,
}

impl VelocityLane {
    pub fn velocity_to_y(&self, v: f64) -> f64 {
        (1.0 - v.clamp(0.0, 1.0)) * self.height
    }

    pub fn y_to_velocity(&self, y: f64) -> f64 {
        if self.height <= 0.0 {
            return MIN_VELOCITY;
        }
        (1.0 - y / self.height).clamp(MIN_VELOCITY, 1.0)
    }

    /// The stem nearest to `x`, within `tolerance_px`. Among stems at the
    /// same x (a chord), the last drawn wins.
    pub fn hit_test(
        &self,
        view: &PianoRollView,
        notes: impl IntoIterator<Item = NoteData>,
        x: f64,
        tolerance_px: f64,
    ) -> Option<usize> {
        let mut best: Option<(usize, f64)> = None;
        for (i, n) in notes.into_iter().enumerate() {
            let sx = view.note_rect(&n).x;
            let d = (sx - x).abs();
            if d <= tolerance_px && best.is_none_or(|(_, bd)| d <= bd) {
                best = Some((i, d));
            }
        }
        best.map(|(i, _)| i)
    }

    /// Draws a straight line of velocities from (`x0`, `y0`) to (`x1`,
    /// `y1`): every note whose stem lies between the two x positions gets
    /// the velocity of the line at its stem. Returns the indices changed.
    pub fn draw_line<N: EditNote>(
        &self,
        view: &PianoRollView,
        notes: &mut [N],
        (x0, y0): (f64, f64),
        (x1, y1): (f64, f64),
    ) -> Vec<usize> {
        let (lo, hi) = if x0 <= x1 { (x0, x1) } else { (x1, x0) };
        let mut changed = Vec::new();
        for (i, n) in notes.iter_mut().enumerate() {
            let mut d = n.data();
            let sx = view.note_rect(&d).x;
            if sx < lo || sx > hi {
                continue;
            }
            let y = if hi > lo {
                y0 + (y1 - y0) * (sx - x0) / (x1 - x0)
            } else {
                y1
            };
            d.velocity = self.y_to_velocity(y);
            n.set_data(d);
            changed.push(i);
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use daw_midi::grid::{Grid, Meter};

    const Q: i64 = PPQ;

    fn view() -> PianoRollView {
        PianoRollView {
            time: TimelineView {
                px_per_beat: 96.0,
                scroll_x: 0.0,
            },
            scroll_y: 0.0,
            key_height: 10.0,
        }
    }

    #[test]
    fn coordinates_round_trip() {
        let v = view();
        assert_eq!(v.key_to_y(127), 0.0);
        assert_eq!(v.key_to_y(60), 670.0);
        assert_eq!(v.y_to_key(675.0), 60);
        assert_eq!(v.y_to_key(-50.0), 127);
        assert_eq!(v.y_to_key(1e9), 0);
        for key in 0..=127u8 {
            assert_eq!(v.y_to_key(v.key_to_y(key) + 1.0), key);
        }
        let r = v.note_rect(&NoteData::new(2 * Q, Q / 2, 60, 1.0));
        assert_eq!(r, Rect::new(192.0, 670.0, 48.0, 10.0));
        assert_eq!(v.visible_keys(100.0), 117..=127);
    }

    #[test]
    fn hit_test_parts_and_order() {
        let v = view();
        let reach = Reach::MOUSE;
        // Both notes start on beat 2, x = 96.
        let notes = [
            NoteData::new(Q, Q, 60, 1.0),
            NoteData::new(Q, Q / 4, 60, 1.0),
        ];
        // The short note (drawn last) is on top.
        assert_eq!(
            v.hit_test(notes, 108.0, 675.0, reach),
            Some(Hit {
                index: 1,
                part: NotePart::Body
            })
        );
        assert_eq!(
            v.hit_test(notes, 97.0, 675.0, reach).unwrap().part,
            NotePart::Start
        );
        assert_eq!(
            v.hit_test(notes, 190.0, 675.0, reach),
            Some(Hit {
                index: 0,
                part: NotePart::End
            })
        );
        assert_eq!(
            v.hit_test(notes, 150.0, 675.0, reach),
            Some(Hit {
                index: 0,
                part: NotePart::Body
            })
        );
        assert_eq!(v.hit_test(notes, 150.0, 665.0, reach), None);
        let band = Rect::spanning(200.0, 600.0, 150.0, 700.0);
        assert_eq!(v.notes_in_rect(notes, &band), [0]);
    }

    #[test]
    fn between_two_notes_a_finger_takes_the_nearer_end() {
        let v = view();
        let finger = Reach::finger(8.4);
        // One ends at x = 96, the next starts at x = 128.
        let notes = [
            NoteData::new(0, Q, 60, 1.0),
            NoteData::new(Q + Q / 3, Q, 60, 1.0),
        ];
        let end = |x| v.end_near(notes, x, 675.0, finger).map(|(hit, _)| hit);
        let first_end = Hit {
            index: 0,
            part: NotePart::End,
        };
        let second_start = Hit {
            index: 1,
            part: NotePart::Start,
        };
        assert_eq!(end(104.0), Some(first_end));
        assert_eq!(end(120.0), Some(second_start));
        // In the middle, the one on top.
        assert_eq!(end(112.0), Some(second_start));
        assert_eq!(v.end_near(notes, 104.0, 675.0, Reach::MOUSE), None);
        assert_eq!(v.end_near(notes, 104.0, 665.0, finger), None);
    }

    #[test]
    fn drag_move_snaps_grabbed_note() {
        let v = view();
        let grid = Grid::note(16);
        let meter = Meter::default();
        let snap = Snap::new(&grid, &meter, TickTime(Q));
        let sel = [
            NoteData::new(10, 100, 60, 1.0),
            NoteData::new(300, 100, 64, 1.0),
        ];
        let d = Drag::begin(DragKind::Move, &v, 100.0, 675.0, &sel[0], &sel);
        // About 130 ticks right and two rows up.
        let out = d.update(&v, 113.0, 655.0, Some(&snap));
        assert_eq!(out[0].start.0, 240);
        assert_eq!(out[1].start.0, 530);
        assert_eq!((out[0].key, out[1].key), (62, 66));
        let free = d.update(&v, 113.0, 675.0, None);
        assert_eq!(free[0].start.0, 140);
        // Dragging far left clamps the group at 0.
        let out = d.update(&v, -500.0, 675.0, Some(&snap));
        assert_eq!(out[0].start.0, 0);
        assert_eq!(out[1].start.0, 290);
    }

    #[test]
    fn drag_resize_snaps_edges() {
        let v = view();
        let grid = Grid::note(16);
        let meter = Meter::default();
        let snap = Snap::new(&grid, &meter, TickTime(0));
        let sel = [
            NoteData::new(0, 240, 60, 1.0),
            NoteData::new(240, 240, 62, 1.0),
        ];
        let d = Drag::begin(DragKind::ResizeEnd, &v, 120.0, 675.0, &sel[0], &sel);
        let out = d.update(&v, 140.0, 675.0, Some(&snap));
        assert_eq!((out[0].length.0, out[1].length.0), (480, 480));
        // Dragging the end before the start keeps one grid step.
        let out = d.update(&v, -1000.0, 675.0, Some(&snap));
        assert_eq!(out[0].length.0, 240);
        assert_eq!(out[1].length.0, 240);

        let d = Drag::begin(DragKind::ResizeStart, &v, 96.0, 675.0, &sel[1], &sel);
        // 200 ticks earlier snaps the start to 0; the end stays.
        let out = d.update(&v, 76.0, 675.0, Some(&snap));
        assert_eq!((out[1].start.0, out[1].end().0), (0, 480));
        assert_eq!((out[0].start.0, out[0].end().0), (0, 240));
        // Past the end keeps the start one step before it.
        let out = d.update(&v, 500.0, 675.0, Some(&snap));
        assert_eq!((out[1].start.0, out[1].end().0), (240, 480));
    }

    #[test]
    fn draw_tool_note() {
        let v = view();
        let grid = Grid::note(8);
        let meter = Meter::default();
        // A home that starts on beat 2.
        let snap = Snap::new(&grid, &meter, TickTime(Q));
        let n = v.new_note(TickTime(600), 675.0, Some(&snap), None, 0.7);
        let n = n.unwrap();
        assert_eq!((n.start.0, n.length.0, n.key), (Q / 2, Q / 2, 60));
        // Before the home's start there is no note to make.
        let before = TickTime(-860);
        assert_eq!(v.new_note(before, 675.0, Some(&snap), Some(10), 0.7), None);
        assert_eq!(v.new_note(TickTime(-10), 675.0, None, None, 0.7), None);
        // In a home that starts off the grid, a click before its first
        // grid line makes a note at its start.
        let snap = Snap::new(&grid, &meter, TickTime(Q + 100));
        let n = v.new_note(TickTime(50), 675.0, Some(&snap), None, 0.7);
        assert_eq!(n.unwrap().start.0, 0);
    }

    #[test]
    fn velocity_lane() {
        let v = view();
        let lane = VelocityLane { height: 100.0 };
        assert_eq!(lane.velocity_to_y(1.0), 0.0);
        assert_eq!(lane.y_to_velocity(75.0), 0.25);
        let mut notes = [
            NoteData::new(Q, 10, 60, 0.5),
            NoteData::new(2 * Q, 10, 60, 0.5),
            NoteData::new(3 * Q, 10, 60, 0.5),
        ];
        assert_eq!(lane.hit_test(&v, notes, 190.0, 4.0), Some(1));
        assert_eq!(lane.hit_test(&v, notes, 150.0, 4.0), None);
        let changed = lane.draw_line(&v, &mut notes, (96.0, 100.0), (288.0, 0.0));
        assert_eq!(changed, [0, 1, 2]);
        let vel: Vec<f64> = notes.iter().map(|n| n.velocity).collect();
        assert_eq!(vel, [MIN_VELOCITY, 0.5, 1.0]);
        assert_eq!(lane.y_to_velocity(1e9), MIN_VELOCITY);
        assert_eq!(
            VelocityLane { height: 0.0 }.y_to_velocity(0.0),
            MIN_VELOCITY
        );
    }

    #[test]
    fn drag_follows_content_when_the_view_scrolls() {
        let mut v = view();
        let sel = [NoteData::new(0, 100, 60, 1.0)];
        let d = Drag::begin(DragKind::Move, &v, 100.0, 675.0, &sel[0], &sel);
        // Autoscroll one beat to the right while the pointer stays put.
        v.time.scroll_x = 96.0;
        assert_eq!(d.update(&v, 100.0, 675.0, None)[0].start.0, Q);
        // Zoom in 2x around the left edge: the same x is now half as far.
        v.time.scroll_x = 0.0;
        v.time.px_per_beat *= 2.0;
        assert_eq!(d.update(&v, 200.0, 675.0, None)[0].start.0, 0);
    }
}
