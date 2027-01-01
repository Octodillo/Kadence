//! Several instruments in one piano roll: shown, faded and hidden notes,
//! edits over more than one instrument, the time range, and what a long
//! song costs to draw.

use std::time::Instant;

use daw_arrange::{Button, ClipFrame, Env, Pointer, Prim, Rect, Rgba, Scene, Snap};
use daw_core::time::{PPQ, SegmentTempoMap, TickTime};
use daw_midi::NoteData;
use daw_midi::grid::Grid;
use daw_midi::model::new_note;
use daw_model::commands::{AddNotes, AddTrack};
use daw_model::{
    Clip, ClipId, Document, Lyric, Note, NoteHome, NoteView, Project, Track, TrackId, TrackKind,
};
use daw_pianoroll::{Menu, PianoRoll};

const Q: i64 = PPQ;
const BAR: i64 = 4 * Q;

fn n(start: i64, len: i64, key: u8) -> Note {
    new_note(NoteData::new(start, len, key, 0.8))
}

struct Rig {
    doc: Document,
    pr: PianoRoll,
    keys: TrackId,
    bass: TrackId,
    pad: TrackId,
    tempo: SegmentTempoMap,
}

impl Rig {
    /// Three instruments, "keys" the current one: keys plays C4 on beat 2
    /// and E4 on beat 4, bass C3 on beat 2 and D3 on beat 6, pad G3 on
    /// beat 3. 96 px per beat from the start of the song, key 72 in the
    /// top row, sixteenth-note snapping.
    fn new() -> Self {
        Self::with(vec![
            ("keys", vec![n(Q, Q, 60), n(3 * Q, Q, 64)]),
            ("bass", vec![n(Q, Q, 48), n(5 * Q, Q, 50)]),
            ("pad", vec![n(2 * Q, Q, 55)]),
        ])
    }

    fn with(instruments: Vec<(&str, Vec<Note>)>) -> Self {
        let mut doc = Document::new(Project::new("t"));
        let mut ids = Vec::new();
        for (i, (name, notes)) in instruments.into_iter().enumerate() {
            let mut track = Track::new(TrackKind::Instrument, name);
            track.notes = notes.into();
            ids.push(track.id);
            doc.execute(AddTrack::new(i, track)).unwrap();
        }
        doc.seal();
        let mut pr = PianoRoll::new();
        pr.snap = Snap::Fixed(Grid::note(16));
        pr.resize(800.0, 600.0);
        pr.open(doc.project(), ids[0], TickTime(0));
        pr.key_height = PianoRoll::new().key_height;
        pr.view.scroll_x = 0.0;
        pr.scroll_y = (127.0 - 72.0) * pr.key_height;
        pr.sync(doc.project(), None);
        Self {
            doc,
            pr,
            keys: ids[0],
            bass: ids[1],
            pad: ids[2],
            tempo: SegmentTempoMap::new(120.0),
        }
    }

    fn env(&self) -> Env<'_> {
        Env {
            tempo: &self.tempo,
            sample_rate: 48_000.0,
            root: None,
            playhead: TickTime(0),
            loop_range: None,
        }
    }

    fn x(&self, t: i64) -> f64 {
        self.pr.keyboard_width + self.pr.view.tick_to_x(TickTime(t))
    }

    fn y(&self, key: u8) -> f64 {
        self.pr.ruler_height + (127.0 - key as f64) * self.pr.key_height - self.pr.scroll_y
            + self.pr.key_height / 2.0
    }

    /// The notes of `track` as (start, key, velocity).
    fn notes(&self, track: TrackId) -> Vec<(i64, u8, f64)> {
        let notes = self.doc.project().track(track).unwrap().notes.iter();
        notes.map(|n| (n.start.0, n.key, n.velocity)).collect()
    }

    fn starts(&self, track: TrackId) -> Vec<i64> {
        self.notes(track).iter().map(|n| n.0).collect()
    }

    fn press(&mut self, p: Pointer) {
        let tempo = self.tempo.clone();
        let env = Env {
            tempo: &tempo,
            sample_rate: 48_000.0,
            root: None,
            playhead: TickTime(0),
            loop_range: None,
        };
        self.pr.press(&mut self.doc, &env, p);
    }

    fn click(&mut self, x: f64, y: f64) {
        self.press(Pointer::left(x, y));
        self.pr.release(&mut self.doc, Pointer::left(x, y));
    }

    fn drag(&mut self, from: (f64, f64), to: (f64, f64)) {
        self.press(Pointer::left(from.0, from.1));
        for i in 1..=5 {
            let f = f64::from(i) / 5.0;
            let p = Pointer::left(from.0 + (to.0 - from.0) * f, from.1 + (to.1 - from.1) * f);
            self.pr.motion(&mut self.doc, p);
        }
        self.pr.release(&mut self.doc, Pointer::left(to.0, to.1));
    }

    fn undo_steps(&self) -> usize {
        self.doc.history().undo_len()
    }

    /// How many notes the picture draws with an outline, and how many
    /// flat ones in the note grid's rows (the faded ones).
    fn drawn(&self) -> (usize, usize) {
        let scene = self.pr.scene(self.doc.project(), &self.env());
        let outlined = |p: &&Prim| matches!(p, Prim::RoundRect { radius, .. } if *radius > 0.0);
        let rows = self.pr.notes_rect();
        let flat = |p: &&Prim| match p {
            Prim::Rect { r, .. } => r.h == self.pr.key_height - 1.0 && r.x >= rows.x && r.w < 200.0,
            _ => false,
        };
        (
            scene.prims.iter().filter(outlined).count(),
            scene.prims.iter().filter(flat).count(),
        )
    }
}

#[test]
fn every_shown_instrument_is_drawn_and_edited_and_the_current_one_takes_new_notes() {
    let mut r = Rig::new();
    assert_eq!(r.drawn(), (5, 0));
    r.pr.select_all(&mut r.doc);
    assert_eq!(r.pr.selection.len(), 5);

    // A click picks a note of any shown instrument, and says whose it is.
    let (x, y) = (r.x(Q + Q / 2), r.y(48));
    r.click(x, y);
    assert_eq!(r.pr.selected_data(r.doc.project())[0].key, 48);
    assert_eq!(r.pr.instrument_at(r.doc.project(), x, y), Some(r.bass));
    assert_eq!(r.pr.instrument_at(r.doc.project(), x, r.y(70)), None);
    // That does not change which instrument is the current one.
    assert_eq!(r.pr.track(r.doc.project()), Some(r.keys));
    let p = Pointer::left(r.x(6 * Q + 10), r.y(67));
    r.press(p);
    r.pr.double_click(&mut r.doc, p);
    r.pr.release(&mut r.doc, p);
    assert_eq!(r.starts(r.keys), [Q, 3 * Q, 6 * Q]);

    // Commands reach every instrument with selected notes, in one step.
    r.pr.select_all(&mut r.doc);
    let steps = r.undo_steps();
    r.pr.transpose(&mut r.doc, 1);
    assert_eq!(r.notes(r.bass)[0].1, 49);
    assert_eq!(r.notes(r.pad)[0].1, 56);
    assert_eq!(r.undo_steps(), steps + 1);
}

#[test]
fn a_faded_instrument_is_scenery_and_a_hidden_one_is_not_drawn() {
    let mut r = Rig::new();
    r.pr.select_all(&mut r.doc);
    r.pr.set_note_view(&mut r.doc, r.bass, NoteView::Faded);
    assert_eq!(r.pr.note_view(r.bass), NoteView::Faded);
    // Its notes leave the selection, and are drawn flat behind the rest.
    assert_eq!(r.pr.selection.len(), 3);
    assert_eq!(r.drawn(), (3, 2));

    // The pointer goes through them: a click selects nothing, a rubber
    // band and Select All pass them by, a double click adds a note of the
    // current instrument on top instead of deleting.
    let (x, y) = (r.x(Q + Q / 2), r.y(48));
    r.click(x, y);
    assert!(r.pr.selection.is_empty());
    assert!(r.pr.touch_pans(r.doc.project(), x, y));
    r.drag((r.x(Q / 2), r.y(40)), (r.x(7 * Q), r.y(70)));
    assert_eq!(r.pr.selection.len(), 3);
    r.pr.select_all(&mut r.doc);
    assert_eq!(r.pr.selection.len(), 3);
    r.pr.delete_selection(&mut r.doc);
    assert_eq!(r.starts(r.bass), [Q, 5 * Q]);
    assert!(r.starts(r.keys).is_empty());

    // But the roll can say whose note it is, for the status line and for
    // the menu that offers to show it.
    assert_eq!(r.pr.faded_at(r.doc.project(), x, y), Some(r.bass));
    assert_eq!(r.pr.instrument_at(r.doc.project(), x, y), Some(r.bass));
    assert_eq!(r.pr.faded_at(r.doc.project(), x, r.y(70)), None);
    let mut right = Pointer::left(x, y);
    right.button = Button::Right;
    r.press(right);
    assert_eq!(r.pr.take_menu_request(), Some(Menu::Notes));
    assert!(r.pr.selection.is_empty());

    assert_eq!(r.drawn(), (0, 2));
    r.pr.set_note_view(&mut r.doc, r.bass, NoteView::Hidden);
    assert_eq!(r.drawn(), (0, 0));
    assert_eq!(r.pr.instrument_at(r.doc.project(), x, y), None);

    // The current instrument always shows, and making a faded or hidden
    // instrument the current one shows it.
    r.pr.set_note_view(&mut r.doc, r.keys, NoteView::Faded);
    assert_eq!(r.pr.note_view(r.keys), NoteView::Shown);
    assert_eq!(r.pr.view_settings().set_view_of(r.keys), NoteView::Faded);
    r.pr.show(r.doc.project(), r.bass);
    assert_eq!(r.pr.note_view(r.bass), NoteView::Shown);
    assert_eq!(r.pr.view_settings().current, Some(r.bass));
}

#[test]
fn focus_fades_the_others_and_ending_it_brings_them_back() {
    let mut r = Rig::new();
    r.pr.set_note_view(&mut r.doc, r.pad, NoteView::Hidden);
    let views = |r: &Rig| [r.keys, r.bass, r.pad].map(|t| r.pr.note_view(t));
    r.pr.toggle_focus(&mut r.doc, r.bass);
    // A hidden one stays hidden; the current instrument shows.
    assert_eq!(
        views(&r),
        [NoteView::Shown, NoteView::Shown, NoteView::Hidden]
    );
    r.pr.show(r.doc.project(), r.keys);
    r.pr.show(r.doc.project(), r.bass);
    r.pr.toggle_focus(&mut r.doc, r.keys);
    r.pr.toggle_focus(&mut r.doc, r.bass);
    r.pr.show(r.doc.project(), r.pad);
    assert_eq!(
        views(&r),
        [NoteView::Shown, NoteView::Faded, NoteView::Shown]
    );
    // Changing how one is set does not touch the others.
    r.pr.set_note_view(&mut r.doc, r.bass, NoteView::Hidden);
    assert_eq!(r.pr.note_view(r.keys), NoteView::Shown);
    r.pr.toggle_focus(&mut r.doc, r.keys);
    assert_eq!(
        views(&r),
        [NoteView::Shown, NoteView::Hidden, NoteView::Shown]
    );
}

#[test]
fn a_faded_instrument_shows_while_it_is_the_current_one() {
    let mut r = Rig::new();
    r.pr.set_note_view(&mut r.doc, r.bass, NoteView::Faded);
    r.pr.show(r.doc.project(), r.bass);
    assert_eq!(r.pr.note_view(r.bass), NoteView::Shown);
    // Its own view is kept for when another is current again.
    r.pr.show(r.doc.project(), r.keys);
    assert_eq!(r.pr.note_view(r.bass), NoteView::Faded);
    assert_eq!(r.pr.note_view(r.keys), NoteView::Shown);
}

#[test]
fn saved_view_settings_are_taken_over_and_follow_the_tracks() {
    let mut r = Rig::new();
    r.pr.set_note_view(&mut r.doc, r.pad, NoteView::Faded);
    r.pr.show(r.doc.project(), r.bass);
    let saved = r.pr.view_settings().clone();

    let mut again = PianoRoll::new();
    again.set_view_settings(r.doc.project(), saved);
    assert_eq!(again.track(r.doc.project()), Some(r.bass));
    assert_eq!(again.note_view(r.pad), NoteView::Faded);

    // With the current instrument gone, a shown one takes over before a
    // faded one is brought out.
    let mut project = r.doc.project().clone();
    project.tracks.retain(|t| t.id != r.bass);
    project.tracks.reverse();
    again.sync(&project, None);
    assert_eq!(again.track(&project), Some(r.keys));
    assert_eq!(again.note_view(r.pad), NoteView::Faded);
}

#[test]
fn a_drag_over_two_instruments_is_one_undo_step() {
    let mut r = Rig::new();
    r.pr.select_all(&mut r.doc);
    let steps = r.undo_steps();
    // By the bass note, a beat later and two keys up.
    r.drag((r.x(Q + Q / 2), r.y(48)), (r.x(2 * Q + Q / 2), r.y(50)));
    assert_eq!(r.notes(r.keys)[0], (2 * Q, 62, 0.8));
    assert_eq!(r.notes(r.bass)[0], (2 * Q, 50, 0.8));
    assert_eq!(r.notes(r.pad)[0], (3 * Q, 57, 0.8));
    assert_eq!(r.undo_steps(), steps + 1);
    r.doc.undo().unwrap();
    assert_eq!(r.starts(r.keys), [Q, 3 * Q]);
    assert_eq!(r.starts(r.bass), [Q, 5 * Q]);
    assert_eq!(r.starts(r.pad), [2 * Q]);

    // Escape takes the whole of it back.
    r.pr.sync(r.doc.project(), None);
    r.pr.select_all(&mut r.doc);
    let steps = r.undo_steps();
    r.press(Pointer::left(r.x(Q + Q / 2), r.y(48)));
    let p = Pointer::left(r.x(3 * Q), r.y(50));
    r.pr.motion(&mut r.doc, p);
    assert_eq!(r.starts(r.pad), [2 * Q + Q + Q / 2]);
    r.pr.cancel(&mut r.doc);
    assert_eq!(r.starts(r.pad), [2 * Q]);
    assert_eq!(r.starts(r.bass), [Q, 5 * Q]);
    assert_eq!(r.undo_steps(), steps);
}

#[test]
fn the_velocity_lane_draws_on_the_selection_or_else_the_current_instrument() {
    let mut r = Rig::new();
    let lane = r.pr.velocity_rect();
    let (top, bottom) = (lane.y + 6.0, lane.bottom() - 2.0);
    let steps = r.undo_steps();
    // Nothing selected: a line across everything changes only the keys.
    r.drag((r.x(0), bottom), (r.x(7 * Q), bottom));
    assert!(r.notes(r.keys).iter().all(|n| n.2 < 0.2));
    assert!(r.notes(r.bass).iter().all(|n| n.2 == 0.8));
    assert!(r.notes(r.pad).iter().all(|n| n.2 == 0.8));
    assert_eq!(r.undo_steps(), steps + 1);

    // With notes of two instruments selected, it changes those, in one
    // undo step.
    let keep: Vec<_> = {
        let project = r.doc.project();
        let of = |t: TrackId| project.track(t).unwrap().notes.iter().map(|n| n.id);
        of(r.bass).chain(of(r.pad)).collect()
    };
    r.pr.selection = keep.into_iter().collect();
    r.drag((r.x(0), top), (r.x(7 * Q), top));
    assert!(r.notes(r.keys).iter().all(|n| n.2 < 0.2));
    assert!(r.notes(r.bass).iter().all(|n| n.2 > 0.9));
    assert!(r.notes(r.pad).iter().all(|n| n.2 > 0.9));
    assert_eq!(r.undo_steps(), steps + 2);
    r.doc.undo().unwrap();
    assert!(r.notes(r.bass).iter().all(|n| n.2 == 0.8));
    assert!(r.notes(r.pad).iter().all(|n| n.2 == 0.8));

    // Escape takes back what a line has drawn so far.
    r.pr.sync(r.doc.project(), None);
    r.press(Pointer::left(r.x(0), top));
    let p = Pointer::left(r.x(7 * Q), top);
    r.pr.motion(&mut r.doc, p);
    assert!(r.notes(r.bass).iter().all(|n| n.2 > 0.9));
    r.pr.cancel(&mut r.doc);
    assert!(r.notes(r.bass).iter().all(|n| n.2 == 0.8));
    assert_eq!(r.undo_steps(), steps + 1);
}

#[test]
fn dragging_in_the_ruler_selects_a_stretch_of_time_with_its_notes() {
    let mut r = Rig::new();
    r.pr.set_note_view(&mut r.doc, r.pad, NoteView::Faded);
    // From a little after beat 2 back to beat 1: on the grid, either way
    // round, and the notes that start in it, whatever their key.
    r.press(Pointer::left(r.x(3 * Q + 5), 5.0));
    let p = Pointer::left(r.x(Q + 3), 5.0);
    r.pr.motion(&mut r.doc, p);
    let out = r.pr.release(&mut r.doc, p);
    assert_eq!(r.pr.time_range(), Some((TickTime(Q), TickTime(3 * Q))));
    assert_eq!(out.locate, Some(TickTime(Q)));
    let keys: Vec<u8> =
        r.pr.selected_data(r.doc.project())
            .iter()
            .map(|n| n.key)
            .collect();
    // Keys' C4 and bass' C3; not the faded pad, nor keys' E4 on beat 4,
    // which starts where the stretch ends.
    assert_eq!(keys, [48, 60]);
    // The stretch is in the picture, on the ruler and behind the notes.
    let scene = r.pr.scene(r.doc.project(), &r.env());
    let wide = 2.0 * 96.0;
    let bands = scene
        .prims
        .iter()
        .filter(|p| matches!(p, Prim::Rect { r, .. } if r.w == wide));
    assert_eq!(bands.count(), 2);

    // The commands act on those notes.
    r.pr.transpose(&mut r.doc, 12);
    assert_eq!(r.notes(r.keys)[0].1, 72);
    assert_eq!(r.notes(r.bass)[0].1, 60);
    assert_eq!(r.pr.time_range(), Some((TickTime(Q), TickTime(3 * Q))));

    // A click in the ruler ends the range and moves the playhead; the
    // notes stay selected. So does picking notes another way.
    r.press(Pointer::left(r.x(5 * Q), 5.0));
    let p = Pointer::left(r.x(5 * Q), 5.0);
    let out = r.pr.release(&mut r.doc, p);
    assert_eq!(out.locate, Some(TickTime(5 * Q)));
    assert_eq!(r.pr.time_range(), None);
    assert_eq!(r.pr.selection.len(), 2);
    r.pr.select_time_range(&mut r.doc, TickTime(0), TickTime(BAR));
    assert_eq!(r.pr.selection.len(), 3);
    r.click(r.x(3 * Q + 10), r.y(64));
    assert_eq!(r.pr.time_range(), None);
    assert_eq!(r.pr.selection.len(), 1);
    // An empty stretch is none.
    r.pr.select_time_range(&mut r.doc, TickTime(Q), TickTime(Q));
    assert_eq!(r.pr.time_range(), None);
    assert!(r.pr.selection.is_empty());
}

#[test]
fn dragging_the_time_range_moves_its_notes_in_one_undo_step() {
    let mut r = Rig::new();
    r.pr.select_time_range(&mut r.doc, TickTime(Q), TickTime(3 * Q));
    let steps = r.undo_steps();
    // Two beats and a bit later: the start of the stretch snaps.
    r.drag((r.x(2 * Q), 5.0), (r.x(4 * Q + 7), 5.0));
    assert_eq!(r.pr.time_range(), Some((TickTime(3 * Q), TickTime(5 * Q))));
    assert_eq!(r.starts(r.keys), [3 * Q, 3 * Q]);
    assert_eq!(r.starts(r.bass), [3 * Q, 5 * Q]);
    assert_eq!(r.starts(r.pad), [4 * Q]);
    assert_eq!(r.undo_steps(), steps + 1);
    // The notes that came along are the ones it took, not the ones that
    // now happen to be in the stretch.
    assert_eq!(r.pr.selection.len(), 3);

    // It stops at the start of the song, as one.
    r.drag((r.x(4 * Q), 5.0), (r.x(-8 * Q), 5.0));
    assert_eq!(r.pr.time_range(), Some((TickTime(0), TickTime(2 * Q))));
    assert_eq!(r.starts(r.pad), [Q]);
    assert_eq!(r.starts(r.bass), [0, 5 * Q]);

    // Escape puts the notes and the stretch back.
    let steps = r.undo_steps();
    r.press(Pointer::left(r.x(Q), 5.0));
    let p = Pointer::left(r.x(3 * Q), 5.0);
    r.pr.motion(&mut r.doc, p);
    assert_eq!(r.starts(r.pad), [3 * Q]);
    r.pr.cancel(&mut r.doc);
    assert_eq!(r.starts(r.pad), [Q]);
    assert_eq!(r.pr.time_range(), Some((TickTime(0), TickTime(2 * Q))));
    assert_eq!(r.undo_steps(), steps);
}

#[test]
fn the_time_range_ends_when_it_no_longer_says_what_is_selected() {
    let range = Some((TickTime(Q), TickTime(3 * Q)));
    let ranged = || {
        let mut r = Rig::new();
        r.pr.select_time_range(&mut r.doc, TickTime(Q), TickTime(3 * Q));
        r
    };

    // An undo puts the notes back where the stretch is not: it ends, and
    // the next drag in the ruler starts a new one.
    let mut r = ranged();
    r.drag((r.x(2 * Q), 5.0), (r.x(4 * Q), 5.0));
    assert_eq!(r.starts(r.pad), [4 * Q]);
    r.pr.end_drag(&mut r.doc);
    r.doc.undo().unwrap();
    r.pr.sync(r.doc.project(), None);
    assert_eq!(r.starts(r.pad), [2 * Q]);
    assert_eq!(r.pr.time_range(), None);
    assert_eq!(r.pr.selection.len(), 3);

    // The same after a nudge and after Duplicate.
    let mut r = ranged();
    r.pr.nudge(&mut r.doc, 1);
    assert!(r.pr.time_range().is_some());
    r.doc.undo().unwrap();
    r.pr.sync(r.doc.project(), None);
    assert_eq!(r.pr.time_range(), None);
    let mut r = ranged();
    r.pr.duplicate(&mut r.doc);
    r.doc.undo().unwrap();
    r.pr.sync(r.doc.project(), None);
    assert_eq!(r.pr.time_range(), None);

    // Edits of the roll's own that leave the notes in the stretch keep it.
    let mut r = ranged();
    r.pr.transpose(&mut r.doc, 1);
    r.pr.set_velocity(&mut r.doc, 0.5);
    assert_eq!(r.pr.time_range(), range);

    // Showing an instrument brings notes the stretch did not pick; fading
    // one takes some away.
    let mut r = Rig::new();
    r.pr.set_note_view(&mut r.doc, r.pad, NoteView::Faded);
    r.pr.select_time_range(&mut r.doc, TickTime(Q), TickTime(3 * Q));
    assert_eq!(r.pr.selection.len(), 2);
    r.pr.set_note_view(&mut r.doc, r.pad, NoteView::Shown);
    assert_eq!(r.pr.time_range(), None);
    assert_eq!(r.pr.selection.len(), 2);
    let mut r = ranged();
    r.pr.toggle_focus(&mut r.doc, r.bass);
    assert_eq!(r.pr.time_range(), None);
    // Choosing another instrument that shows already changes nothing.
    let mut r = ranged();
    r.pr.show(r.doc.project(), r.bass);
    assert_eq!(r.pr.time_range(), range);

    // Another project's settings come without the stretch of this one.
    let mut r = ranged();
    let settings = r.pr.view_settings().clone();
    r.pr.set_view_settings(r.doc.project(), settings);
    assert_eq!(r.pr.time_range(), None);
}

#[test]
fn a_new_time_range_can_be_taken_back_and_a_refused_move_leaves_the_old_one() {
    let mut r = Rig::new();
    r.pr.select_time_range(&mut r.doc, TickTime(Q), TickTime(3 * Q));
    let selected = r.pr.selection.clone();

    // Escape while dragging out another stretch: the first is back, with
    // its notes.
    r.press(Pointer::left(r.x(5 * Q), 5.0));
    let p = Pointer::left(r.x(7 * Q), 5.0);
    r.pr.motion(&mut r.doc, p);
    assert_eq!(r.pr.time_range(), Some((TickTime(5 * Q), TickTime(7 * Q))));
    assert_eq!(r.pr.selection.len(), 1);
    r.pr.cancel(&mut r.doc);
    assert_eq!(r.pr.time_range(), Some((TickTime(Q), TickTime(3 * Q))));
    assert_eq!(r.pr.selection, selected);

    // A drag that comes back to where it began is a click: the playhead
    // goes to the grid line by the press, as a click's does, the stretch
    // ends and the notes stay selected.
    r.press(Pointer::left(r.x(5 * Q) + 2.0, 5.0));
    let p = Pointer::left(r.x(7 * Q), 5.0);
    r.pr.motion(&mut r.doc, p);
    let p = Pointer::left(r.x(5 * Q) + 2.0, 5.0);
    r.pr.motion(&mut r.doc, p);
    let out = r.pr.release(&mut r.doc, p);
    assert_eq!(out.locate, Some(TickTime(5 * Q)));
    assert_eq!(r.pr.time_range(), None);
    assert_eq!(r.pr.selection, selected);
}

#[test]
fn duplicate_and_nudge_take_the_time_range_along() {
    let mut r = Rig::new();
    // One bar from the start: every note but bass' D3 on beat 6.
    r.pr.select_time_range(&mut r.doc, TickTime(0), TickTime(BAR));
    assert_eq!(r.pr.selection.len(), 4);
    let steps = r.undo_steps();
    r.pr.duplicate(&mut r.doc);
    // The copies are a bar later, not right after the last note, and the
    // stretch is on them: duplicating again carries on.
    assert_eq!(r.starts(r.keys), [Q, 3 * Q, BAR + Q, BAR + 3 * Q]);
    assert_eq!(r.starts(r.bass), [Q, BAR + Q, 5 * Q]);
    assert_eq!(r.starts(r.pad), [2 * Q, BAR + 2 * Q]);
    assert_eq!(r.pr.time_range(), Some((TickTime(BAR), TickTime(2 * BAR))));
    assert_eq!(r.pr.selection.len(), 4);
    assert_eq!(r.undo_steps(), steps + 1);
    r.pr.duplicate(&mut r.doc);
    assert_eq!(r.starts(r.pad), [2 * Q, BAR + 2 * Q, 2 * BAR + 2 * Q]);

    r.pr.nudge(&mut r.doc, -1);
    let step = Q / 4;
    assert_eq!(r.starts(r.pad)[2], 2 * BAR + 2 * Q - step);
    assert_eq!(
        r.pr.time_range(),
        Some((TickTime(2 * BAR - step), TickTime(3 * BAR - step)))
    );

    // Delete empties the stretch and leaves it where it is.
    r.pr.delete_selection(&mut r.doc);
    assert_eq!(r.starts(r.pad), [2 * Q, BAR + 2 * Q]);
    assert!(r.pr.time_range().is_some());
}

#[test]
fn nudging_several_instruments_stops_them_together_at_the_start_of_the_song() {
    let mut r = Rig::with(vec![
        ("keys", vec![n(Q / 8, Q, 60)]),
        ("bass", vec![n(Q, Q, 48)]),
        ("pad", vec![]),
    ]);
    r.pr.select_all(&mut r.doc);
    r.pr.nudge(&mut r.doc, -1);
    assert_eq!(r.starts(r.keys), [0]);
    assert_eq!(r.starts(r.bass), [Q - Q / 8]);
}

#[test]
fn reverse_mirrors_the_instruments_together_and_legato_joins_each_ones_own_notes() {
    let mut r = Rig::new();
    r.pr.select_all(&mut r.doc);
    let steps = r.undo_steps();
    // The selection spans beats 2 to 7: bass' first note, at its start,
    // goes to its end, and the pad from beat 3 to 5.
    r.pr.reverse(&mut r.doc);
    assert_eq!(r.starts(r.keys), [3 * Q, 5 * Q]);
    assert_eq!(r.starts(r.bass), [Q, 5 * Q]);
    assert_eq!(r.starts(r.pad), [4 * Q]);
    assert_eq!(r.undo_steps(), steps + 1);
    assert_eq!(r.doc.history().undo_label().as_deref(), Some("Reverse"));

    // Legato: keys' first note reaches keys' next one, not the pad's
    // note that starts between them.
    r.pr.legato(&mut r.doc);
    let lengths = |r: &Rig, t: TrackId| -> Vec<i64> {
        let notes = r.doc.project().track(t).unwrap().notes.iter();
        notes.map(|n| n.length.0).collect()
    };
    assert_eq!(lengths(&r, r.keys), [2 * Q, Q]);
    assert_eq!(lengths(&r, r.bass), [4 * Q, Q]);

    // Humanize moves the notes of every instrument, each its own way.
    r.pr.humanize(&mut r.doc, 7);
    let moved = [r.starts(r.keys), r.starts(r.bass), r.starts(r.pad)].concat();
    let from = [3 * Q, 5 * Q, Q, 5 * Q, 4 * Q];
    let shifts: Vec<i64> = moved.iter().zip(from).map(|(a, b)| a - b).collect();
    assert!(shifts.iter().any(|d| *d != shifts[0]), "{shifts:?}");
    assert_eq!(r.doc.history().undo_label().as_deref(), Some("Humanize"));
}

#[test]
fn a_long_song_costs_no_more_to_draw_or_to_point_at_than_what_is_in_view() {
    // Eight instruments with 25 000 notes each, 3 000 bars: more than any
    // song has. Drawing and the pointer visit the notes on screen only.
    let instrument = |i: usize| {
        let key = 50 + i as u8 * 2;
        let notes = (0..25_000i64).map(|k| n(k * Q / 2, Q / 2, key + (k % 5) as u8));
        notes.collect::<Vec<_>>()
    };
    let names = ["a", "b", "c", "d", "e", "f", "g", "h"];
    let instruments = names
        .iter()
        .enumerate()
        .map(|(i, name)| (*name, instrument(i)));
    let mut r = Rig::with(instruments.collect());
    r.pr.resize(1280.0, 800.0);
    r.pr.view.scroll_x = 96.0 * 4.0 * 1_500.0;
    r.pr.set_note_view(&mut r.doc, r.bass, NoteView::Faded);
    r.pr.set_note_view(&mut r.doc, r.pad, NoteView::Hidden);
    r.pr.select_time_range(&mut r.doc, TickTime(1_500 * BAR), TickTime(1_502 * BAR));

    let start = Instant::now();
    let mut prims = 0;
    for _ in 0..60 {
        r.pr.view.scroll_x += 5.0;
        prims = r.pr.scene(r.doc.project(), &r.env()).prims.len();
    }
    let per_frame = start.elapsed() / 60;
    let start = Instant::now();
    for i in 0..600 {
        let (x, y) = (100.0 + f64::from(i), 100.0 + f64::from(i % 400));
        std::hint::black_box(r.pr.cursor(r.doc.project(), x, y));
    }
    let per_move = start.elapsed() / 600;
    // The front end brings the roll in line with the project once a
    // frame, also with notes selected.
    let selected = r.doc.project().tracks[0].notes[0].id;
    r.pr.selection.insert(selected);
    let start = Instant::now();
    for _ in 0..60 {
        r.pr.sync(r.doc.project(), None);
    }
    let per_sync = start.elapsed() / 60;
    assert!(r.pr.selection.contains(&selected));
    eprintln!(
        "{prims} primitives, {per_frame:?} per frame, {per_move:?} per pointer move, {per_sync:?} per sync"
    );
    // About 26 notes a row of beats for each of seven instruments.
    assert!(prims < 2_500, "{prims} primitives for one screen");
    // Generous for debug builds on slow CI (some forty times what it
    // takes), and still less than visiting all 200 000 notes would.
    assert!(per_frame.as_millis() < 3, "{per_frame:?} per frame");
    assert!(per_move.as_micros() < 500, "{per_move:?} per pointer move");
    assert!(per_sync.as_micros() < 500, "{per_sync:?} per sync");
}

#[test]
fn a_pressed_note_sounds_on_the_instrument_that_owns_it() {
    let mut r = Rig::new();
    let at = |r: &Rig, t, key| Pointer {
        x: r.x(t) + 8.0,
        y: r.y(key),
        button: Button::Left,
        shift: false,
        ctrl: false,
        alt: false,
    };
    let heard = |r: &Rig| r.pr.audition_track(r.doc.project());
    // Another instrument's note, while keys is current.
    let p = at(&r, Q, 48);
    r.press(p);
    assert_eq!(r.pr.audition().map(|a| a.key), Some(48));
    assert_eq!(heard(&r), Some(r.bass));

    // Then one of the current instrument's own.
    let mut r = Rig::new();
    let p = at(&r, 3 * Q, 64);
    r.press(p);
    assert_eq!(heard(&r), Some(r.keys));
}

#[test]
fn a_note_that_goes_during_a_rubber_band_leaves_the_selection() {
    let mut r = Rig::new();
    let added = n(4 * Q, Q, 67);
    let (home, id) = (NoteHome::Track(r.keys), added.id);
    let notes = vec![added];
    r.doc.execute(AddNotes { home, notes }).unwrap();
    r.pr.sync(r.doc.project(), None);
    r.click(r.x(4 * Q + Q / 2), r.y(67));
    assert_eq!(r.pr.selection.iter().collect::<Vec<_>>(), [&id]);

    // A band that adds to the selection, over nothing, and an undo while
    // the button is held: the band puts back what was selected when it
    // began, and the note is no longer there.
    let shift = |x, y| Pointer {
        shift: true,
        ..Pointer::left(x, y)
    };
    r.press(shift(r.x(5 * Q + Q / 2), r.y(70)));
    let on = shift(r.x(6 * Q), r.y(69));
    r.pr.motion(&mut r.doc, on);
    r.pr.motion(&mut r.doc, on);
    r.doc.undo().unwrap();
    r.pr.sync(r.doc.project(), None);
    let to = shift(r.x(6 * Q + Q / 2), r.y(69));
    r.pr.motion(&mut r.doc, to);
    r.pr.release(&mut r.doc, to);
    r.pr.sync(r.doc.project(), None);
    assert!(r.pr.selection.is_empty());

    // The same for a stretch of time dragged out in the ruler and taken
    // back with Escape.
    r.doc.redo().unwrap();
    r.pr.sync(r.doc.project(), None);
    r.click(r.x(4 * Q + Q / 2), r.y(67));
    assert_eq!(r.pr.selection.iter().collect::<Vec<_>>(), [&id]);
    r.press(Pointer::left(r.x(Q), 5.0));
    let on = Pointer::left(r.x(2 * Q), 5.0);
    r.pr.motion(&mut r.doc, on);
    r.doc.undo().unwrap();
    r.pr.sync(r.doc.project(), None);
    r.pr.cancel(&mut r.doc);
    r.pr.sync(r.doc.project(), None);
    assert!(r.pr.selection.is_empty());
}

#[test]
fn a_time_range_moved_onto_notes_stays_and_leaves_them() {
    // Keys' C4 and bass' C3 on beat 2, dragged two beats on: onto keys'
    // E4 on beat 4, which is not taken along.
    let moved = || {
        let mut r = Rig::new();
        r.pr.select_time_range(&mut r.doc, TickTime(Q), TickTime(2 * Q));
        r.drag((r.x(Q + Q / 2), 5.0), (r.x(3 * Q + Q / 2), 5.0));
        assert_eq!(r.pr.time_range(), Some((TickTime(3 * Q), TickTime(4 * Q))));
        assert_eq!(r.pr.selection.len(), 2);
        r
    };

    // An edit of the notes that came along keeps the stretch, so that
    // Duplicate still repeats the stretch and not the notes' own span.
    let mut r = moved();
    r.pr.transpose(&mut r.doc, 1);
    assert_eq!(r.pr.time_range(), Some((TickTime(3 * Q), TickTime(4 * Q))));
    r.pr.duplicate(&mut r.doc);
    assert_eq!(r.starts(r.keys), [3 * Q, 3 * Q, 4 * Q]);
    assert_eq!(r.starts(r.bass), [3 * Q, 4 * Q, 5 * Q]);

    // Moved again, it leaves the note it lay on where it is.
    let mut r = moved();
    r.drag((r.x(3 * Q + Q / 2), 5.0), (r.x(5 * Q + Q / 2), 5.0));
    assert_eq!(r.starts(r.keys), [3 * Q, 5 * Q]);
    // So does a nudge, however often.
    let mut r = moved();
    for _ in 0..8 {
        r.pr.nudge(&mut r.doc, -1);
    }
    assert_eq!(r.starts(r.keys), [Q, 3 * Q]);
    assert_eq!(r.pr.time_range(), Some((TickTime(Q), TickTime(2 * Q))));
    assert_eq!(r.pr.selection.len(), 2);

    // Delete removes the notes that came along, and the stretch stays.
    let mut r = moved();
    r.pr.delete_selection(&mut r.doc);
    assert_eq!(r.starts(r.keys), [3 * Q]);
    assert_eq!(r.starts(r.bass), [5 * Q]);
    assert_eq!(r.pr.time_range(), Some((TickTime(3 * Q), TickTime(4 * Q))));
}

#[test]
fn a_command_from_a_key_ends_the_drag_of_a_new_note() {
    let mut r = Rig::new();
    let (notes, steps) = (r.starts(r.keys).len(), r.undo_steps());
    // A double click adds a note; the button stays down and sizes it.
    let at = Pointer::left(r.x(6 * Q) + 2.0, r.y(62));
    r.press(at);
    r.pr.double_click(&mut r.doc, at);
    let on = Pointer::left(r.x(7 * Q) + 5.0, at.y);
    r.pr.motion(&mut r.doc, on);
    assert_eq!(r.starts(r.keys).len(), notes + 1);

    // Delete, and the pointer moves on: the note stays deleted, and the
    // history holds the adding and the deleting.
    r.pr.delete_selection(&mut r.doc);
    assert_eq!(r.starts(r.keys).len(), notes);
    let on = Pointer::left(r.x(8 * Q) + 5.0, at.y);
    r.pr.motion(&mut r.doc, on);
    r.pr.release(&mut r.doc, on);
    assert_eq!(r.starts(r.keys).len(), notes);
    assert_eq!(r.undo_steps(), steps + 2);
}

/// Adds an audio track at the end with one clip per `(name, file, start,
/// length, muted)`, and answers the track and its clips.
fn audio_track(r: &mut Rig, clips: &[(&str, &str, i64, i64, bool)]) -> (TrackId, Vec<ClipId>) {
    let mut t = Track::new(TrackKind::Audio, "audio");
    let mut ids = Vec::new();
    for &(name, file, start, length, muted) in clips {
        let from = daw_core::time::SampleTime(0);
        let mut clip = Clip::new(name, TickTime(start), TickTime(length), file, from);
        clip.muted = muted;
        ids.push(clip.id);
        t.clips.push(clip.into());
    }
    let at = r.doc.project().tracks.len();
    let id = t.id;
    r.doc.execute(AddTrack::new(at, t)).unwrap();
    (id, ids)
}

/// The box a clip is drawn with: its rectangle, fill and outline.
fn drawn_box(scene: &Scene, rect: Rect) -> (Rgba, Rgba) {
    let found = scene.prims.iter().find_map(|p| match p {
        Prim::RoundRect {
            r, fill, stroke, ..
        } if *r == rect => Some((*fill, *stroke)),
        _ => None,
    });
    found.expect("the clip is drawn")
}

/// Where a text is written.
fn text_rect(scene: &Scene, says: &str) -> Option<Rect> {
    scene.prims.iter().find_map(|p| match p {
        Prim::Text { r, text, .. } if text == says => Some(*r),
        _ => None,
    })
}

/// Audio clips show behind the notes, each at its time, as tall as six
/// keys, a track's clips at one height and the next track's below, in
/// the order of their tracks and named with their file.
#[test]
fn audio_clips_show_behind_the_notes_at_their_time_and_named() {
    let mut r = Rig::new();
    let (vox, vox_clips) = audio_track(&mut r, &[("Chorus", "audio/take 1.wav", Q, 2 * Q, false)]);
    // A track without clips takes no height.
    audio_track(&mut r, &[]);
    let (hits, hit_clips) = audio_track(&mut r, &[("kick", "audio/kick.wav", Q, 2 * Q, true)]);

    let boxes = r.pr.clip_boxes(r.doc.project());
    assert_eq!(
        boxes.iter().map(|b| (b.track, b.clip)).collect::<Vec<_>>(),
        [(vox, vox_clips[0]), (hits, hit_clips[0])]
    );
    let tall = f64::from(daw_pianoroll::clips::CLIP_KEYS) * r.pr.key_height;
    for b in &boxes {
        assert!((b.rect.x - r.x(Q)).abs() < 0.5 && (b.rect.right() - r.x(3 * Q)).abs() < 0.5);
        assert!((b.rect.h - tall).abs() < 1e-9);
    }
    assert_eq!(
        boxes[1].rect.y - boxes[0].rect.bottom(),
        r.pr.key_height,
        "the next track with clips is a key below, whatever lies between"
    );
    assert_eq!(
        (boxes[0].label.as_str(), boxes[1].label.as_str()),
        ("Chorus · take 1.wav", "kick.wav")
    );
    assert!(!boxes[0].muted && boxes[1].muted);

    // Drawn before the first note, framed as the arrange view frames a
    // clip: in the track's colour, a muted one grey.
    let env = r.env();
    let scene = r.pr.scene(r.doc.project(), &env);
    let at = |rect: Rect| {
        let is = |p: &Prim| matches!(p, Prim::RoundRect { r, .. } if *r == rect);
        scene.prims.iter().position(is)
    };
    let first_note = {
        let h = r.pr.key_height - 1.0;
        let is = |p: &Prim| matches!(p, Prim::RoundRect { r, .. } if r.h == h);
        scene.prims.iter().position(is).expect("a note is drawn")
    };
    assert!(at(boxes[0].rect).unwrap() < first_note, "behind the notes");
    let pal = r.pr.palette;
    let color = daw_arrange::track_colors(r.doc.project())
        .find(|(t, _)| t.id == vox)
        .unwrap()
        .1;
    let (fill, stroke) = drawn_box(&scene, boxes[0].rect);
    assert_eq!(stroke, ClipFrame::of(&pal, color, false).stroke);
    assert!(fill.a() < 128, "the grid shows through");
    let (muted_fill, muted_stroke) = drawn_box(&scene, boxes[1].rect);
    assert_eq!(muted_stroke, ClipFrame::of(&pal, color, true).stroke);
    assert_eq!(
        muted_fill.with_alpha(1.0),
        pal.disabled_text.with_alpha(1.0)
    );
    let written = scene.prims.iter().find_map(|p| match p {
        Prim::Text { text, color, .. } if text == "Chorus · take 1.wav" => Some(*color),
        _ => None,
    });
    assert_eq!(written, Some(pal.text), "named, in the text colour");

    // Out of view in time: not listed.
    r.pr.view.scroll_by(r.x(40 * Q));
    assert!(r.pr.clip_boxes(r.doc.project()).is_empty());
}

/// A clip's name stays readable: on a line of its own height however
/// small the keys are, in sight while any of the clip is, and left out
/// where the clip is too narrow for it.
#[test]
fn a_clips_name_is_written_where_it_can_be_read() {
    let mut r = Rig::new();
    audio_track(
        &mut r,
        &[
            ("Verse", "audio/long.wav", Q, 30 * Q, false),
            ("Hit", "audio/short.wav", 40 * Q, Q / 16, false),
        ],
    );
    let notes = r.pr.notes_rect();

    // Small keys: the line is as tall as on big ones.
    let line = |r: &Rig| text_rect(&r.pr.scene(r.doc.project(), &r.env()), "Verse · long.wav");
    let big = line(&r).expect("named").h;
    r.pr.key_height = daw_pianoroll::MIN_KEY_HEIGHT;
    r.pr.scroll_y = (127.0 - 72.0) * r.pr.key_height;
    assert_eq!(line(&r).expect("named with small keys").h, big);
    assert!(big > 2.0 * daw_pianoroll::MIN_KEY_HEIGHT);

    // The clip starts off the left and ends off the right: the name is
    // inside the view.
    r.pr.view.scroll_by(10.0 * 96.0);
    let b = r.pr.clip_boxes(r.doc.project());
    assert!(b[0].rect.x < notes.x && b[0].rect.right() > notes.right());
    let at = line(&r).expect("named while partly in view");
    assert!(at.x > notes.x && at.right() < notes.right(), "{at:?}");

    // A clip a few pixels wide is drawn, at least a pixel wide, unnamed.
    r.pr.view.scroll_by(25.0 * 96.0);
    let b = r.pr.clip_boxes(r.doc.project());
    let short = b.iter().find(|b| b.label == "Hit · short.wav").unwrap();
    assert!(short.rect.w >= 1.0 && short.rect.w < 12.0);
    let scene = r.pr.scene(r.doc.project(), &r.env());
    drawn_box(&scene, short.rect);
    assert_eq!(text_rect(&scene, "Hit · short.wav"), None);
    r.pr.view.px_per_beat = 0.5;
    r.pr.view.scroll_x = 0.0;
    let b = r.pr.clip_boxes(r.doc.project());
    assert_eq!(b[1].rect.w, 1.0, "a short clip does not vanish zoomed out");
}

/// Clips above or below the keys in view are not listed, and past the
/// last height that fits, tracks start over at the top.
#[test]
fn clips_out_of_sight_are_skipped_and_many_tracks_start_over() {
    let mut r = Rig::new();
    for _ in 0..10 {
        audio_track(&mut r, &[("", "audio/a.wav", Q, Q, false)]);
    }
    r.pr.resize(800.0, 4000.0);
    r.pr.scroll_y = 0.0;
    let b = r.pr.clip_boxes(r.doc.project());
    assert_eq!(b.len(), 10);
    assert!(b[1].rect.y > b[0].rect.y && b[8].rect.y > b[7].rect.y);
    assert_eq!(b[9].rect, b[0].rect, "the tenth track starts over");

    // Only the top keys in view: the first track's clips are below them.
    r.pr.resize(800.0, 300.0);
    r.pr.scroll_y = 0.0;
    assert!(r.pr.clip_boxes(r.doc.project()).is_empty());
}

/// A change made by a key or a click elsewhere while the button is held
/// on the ruler ends the drag: the pointer's next move does not bring the
/// time range back, or select over what the change selected.
#[test]
fn a_view_change_or_a_selection_made_during_a_ruler_drag_ends_the_drag() {
    let drag = |r: &mut Rig| {
        r.press(Pointer::left(r.x(Q), 5.0));
        let p = Pointer::left(r.x(3 * Q), 5.0);
        r.pr.motion(&mut r.doc, p);
        assert_eq!(r.pr.time_range(), Some((TickTime(Q), TickTime(3 * Q))));
        assert!(r.pr.dragging());
    };
    let on = Pointer::left(0.0, 5.0);
    type Change = fn(&mut Rig);
    let changes: [Change; 7] = [
        |r| drop(r.pr.select_none(&mut r.doc)),
        |r| drop(r.pr.set_note_view(&mut r.doc, r.pad, NoteView::Hidden)),
        |r| drop(r.pr.cycle_note_view(&mut r.doc, r.pad)),
        |r| drop(r.pr.toggle_focus(&mut r.doc, r.bass)),
        |r| drop(r.pr.show_notes_of(&mut r.doc, r.pad)),
        |r| drop(r.pr.select_all(&mut r.doc)),
        |r| drop(r.pr.select_time_range(&mut r.doc, TickTime(4 * Q), TickTime(6 * Q))),
    ];
    for change in changes {
        let mut r = Rig::new();
        drag(&mut r);
        change(&mut r);
        assert!(!r.pr.dragging());
        let (range, selection) = (r.pr.time_range(), r.pr.selection.clone());
        let p = Pointer {
            x: r.x(5 * Q),
            ..on
        };
        r.pr.motion(&mut r.doc, p);
        assert_eq!(r.pr.time_range(), range);
        assert_eq!(r.pr.selection, selection);
    }
}

/// The same during a drag that edits: what it did so far stays as one undo
/// step, the note it sounded stops, and the pointer's later moves and its
/// release change nothing.
#[test]
fn a_view_change_during_a_note_drag_keeps_the_move_as_one_undo_step() {
    let mut r = Rig::new();
    let steps = r.undo_steps();
    // Keys' C4 on beat 1, two beats later.
    r.press(Pointer::left(r.x(Q) + 4.0, r.y(60) + 2.0));
    let p = Pointer::left(r.x(3 * Q) + 4.0, r.y(60) + 2.0);
    r.pr.motion(&mut r.doc, p);
    assert!(r.pr.dragging());
    let moved = r.notes(r.keys);
    assert_eq!(r.undo_steps(), steps + 1);

    r.pr.set_note_view(&mut r.doc, r.pad, NoteView::Hidden);
    assert!(!r.pr.dragging());
    assert!(r.pr.audition().is_none());
    let p = Pointer::left(r.x(6 * Q) + 4.0, r.y(64) + 2.0);
    r.pr.motion(&mut r.doc, p);
    r.pr.release(&mut r.doc, p);
    assert_eq!(r.notes(r.keys), moved);
    assert_eq!(r.undo_steps(), steps + 1);
    // The next edit is a step of its own (it would be without the drag
    // having closed its step: a command closes the step before it).
    r.pr.transpose(&mut r.doc, 1);
    assert_eq!(r.undo_steps(), steps + 2);
    r.doc.undo().unwrap();
    assert_eq!(r.notes(r.keys), moved);
}

/// A note written on `text` and sung on `ipa`.
fn sung(start: i64, len: i64, key: u8, text: &str, ipa: &str) -> Note {
    let mut note = n(start, len, key);
    note.lyric = Lyric::new(text, ipa);
    note
}

fn scene(r: &Rig) -> Scene {
    r.pr.scene(r.doc.project(), &r.env())
}

/// The colour a text of the scene is written in.
fn written(scene: &Scene, wanted: &str) -> Option<Rgba> {
    scene.prims.iter().find_map(|p| match p {
        Prim::Text { text, color, .. } if text == wanted => Some(*color),
        _ => None,
    })
}

/// A lyric that its track's instrument cannot sing whole has a star
/// before what is sung: beside a bar in the palette's negative colour,
/// inside one in the bar's own text colour, on a muted note as grey as
/// any muted note's words, and fainter with a faded instrument. Another
/// track's same words are as ever, whichever instruments are faded.
#[test]
fn words_the_instrument_cannot_sing_are_marked_on_the_note() {
    let mut muted = sung(7 * Q, Q / 4, 64, "", "muq");
    muted.muted = true;
    let mut r = Rig::with(vec![
        ("keys", vec![sung(3 * Q, Q / 4, 48, "", "riq")]),
        (
            "choir",
            vec![
                sung(Q, 2 * Q, 61, "Glo", "glɔq"),
                sung(3 * Q, Q / 4, 64, "", "riq"),
                sung(5 * Q, Q / 4, 64, "", "ri"),
                muted,
            ],
        ),
        ("pad", vec![sung(5 * Q, Q / 4, 48, "", "paq")]),
    ]);
    // Words are as ever until the front end says what cannot be sung.
    assert!(written(&scene(&r), "/riq/").is_some());
    assert_eq!(written(&scene(&r), "*/riq/"), None);
    r.pr.unsung = |track| (track.name == "choir").then_some(|ipa| ipa.contains('q'));
    let picture = scene(&r);
    let plain = written(&picture, "/ri/").unwrap();
    let negative = r.pr.palette.negative;
    assert_ne!(plain, negative);
    assert_eq!(written(&picture, "*/riq/"), Some(negative));
    assert_eq!(
        written(&picture, "/riq/"),
        Some(plain),
        "the keys sing nothing"
    );
    assert_eq!(written(&picture, "/paq/"), Some(plain));
    assert_eq!(
        written(&picture, "*/muq/"),
        Some(r.pr.palette.disabled_text)
    );
    let inside = written(&picture, "Glo */glɔq/").expect("the long bar holds its words");
    assert_ne!(inside, negative);
    assert_eq!(written(&picture, "Glo /glɔq/"), None);

    // A faded instrument comes before the shown ones in the picture:
    // each is still asked about its own track.
    let (choir, pad) = (r.bass, r.pad);
    r.pr.set_note_view(&mut r.doc, pad, NoteView::Faded);
    let picture = scene(&r);
    assert_eq!(written(&picture, "*/riq/"), Some(negative));
    assert_eq!(written(&picture, "/riq/"), Some(plain));
    assert!(written(&picture, "/paq/").is_some_and(|faint| faint != plain));
    assert_eq!(written(&picture, "*/paq/"), None);

    r.pr.set_note_view(&mut r.doc, pad, NoteView::Shown);
    r.pr.set_note_view(&mut r.doc, choir, NoteView::Faded);
    let picture = scene(&r);
    let faded = written(&picture, "*/riq/").expect("a faded note keeps its words");
    assert!(faded != negative && faded != plain);
    assert_eq!(written(&picture, "/riq/"), Some(plain));
    assert_eq!(written(&picture, "/paq/"), Some(plain));
}

/// Lyrics are written on the notes of every instrument in sight, a faded
/// one's fainter, and on none of a hidden one. A bar with room shows its
/// words where its name would be.
#[test]
fn lyrics_are_written_on_shown_and_faded_notes() {
    let mut r = Rig::with(vec![
        (
            "choir",
            vec![
                sung(Q, 2 * Q, 61, "Glo", "glɔ"),
                sung(3 * Q, Q / 4, 64, "", "ri"),
                n(4 * Q, Q, 62),
            ],
        ),
        ("altos", vec![sung(Q, Q / 4, 48, "A", "ɑ")]),
        ("pad", vec![]),
    ]);
    let texts = |r: &Rig| -> Vec<String> { scene(r).texts().map(String::from).collect() };
    let shown = texts(&r);
    for words in ["Glo /glɔ/", "/ri/", "A /ɑ/"] {
        assert!(shown.iter().any(|t| t == words), "{words}: {shown:?}");
    }
    // The long bar shows its words for its name; the bar without words
    // keeps its name.
    assert!(!shown.iter().any(|t| t == "C♯4"), "{shown:?}");
    assert!(shown.iter().any(|t| t == "D4"), "{shown:?}");

    let altos = r.bass;
    let plain = written(&scene(&r), "A /ɑ/").unwrap();
    r.pr.set_note_view(&mut r.doc, altos, NoteView::Faded);
    let faded = written(&scene(&r), "A /ɑ/").expect("a faded note keeps its words");
    assert_ne!(faded, plain);
    assert_eq!(written(&scene(&r), "/ri/"), Some(plain));
    r.pr.set_note_view(&mut r.doc, altos, NoteView::Hidden);
    assert_eq!(written(&scene(&r), "A /ɑ/"), None);

    // Words beside a bar are written once every bar is drawn, so that
    // none covers them; a muted note's are as grey as its bar, and words
    // inside a bar read on its colour.
    let picture = scene(&r);
    let is_bar = |p: &Prim| matches!(p, Prim::RoundRect { radius, .. } if *radius > 0.0);
    let is_words = |p: &Prim| matches!(p, Prim::Text { text, .. } if text == "/ri/");
    let last_bar = picture.prims.iter().rposition(is_bar).unwrap();
    assert!(picture.prims.iter().position(is_words).unwrap() > last_bar);
    let pal = r.pr.palette;
    assert_eq!(plain, pal.text);
    assert_eq!(written(&picture, "Glo /glɔ/"), written(&picture, "D4"));
    r.pr.selection = r.pr.notes(r.doc.project())[1..2]
        .iter()
        .map(|n| n.id)
        .collect();
    r.pr.toggle_mute(&mut r.doc);
    r.pr.selection.clear();
    assert_eq!(written(&scene(&r), "/ri/"), Some(pal.disabled_text));

    // Switched off, no note shows words, and each has its name again.
    r.pr.lyrics_shown = false;
    let names = texts(&r);
    assert!(!names.iter().any(|t| t.contains('/')), "{names:?}");
    assert!(names.iter().any(|t| t == "C♯4"), "{names:?}");
}

/// A faded note's words inside its bar are scenery with the bar: a shown
/// note over it covers them.
#[test]
fn a_faded_notes_words_inside_its_bar_stay_behind_the_shown_notes() {
    let mut r = Rig::with(vec![
        ("choir", vec![sung(Q, 2 * Q, 61, "Glo", "glɔ")]),
        ("altos", vec![sung(Q, 2 * Q, 61, "Ky", "ki")]),
        ("pad", vec![]),
    ]);
    let altos = r.bass;
    r.pr.set_note_view(&mut r.doc, altos, NoteView::Faded);
    let picture = scene(&r);
    let at = |wanted: &str| {
        let is = |p: &Prim| matches!(p, Prim::Text { text, .. } if text == wanted);
        picture.prims.iter().position(is).expect(wanted)
    };
    let is_bar = |p: &Prim| matches!(p, Prim::RoundRect { radius, .. } if *radius > 0.0);
    let bar = picture.prims.iter().position(is_bar).unwrap();
    assert!(at("Ky /ki/") < bar && bar < at("Glo /glɔ/"));
    // Fainter than a shown note's, as the words beside a faded bar are.
    let faint = written(&picture, "Ky /ki/").unwrap();
    assert_ne!(faint, r.pr.palette.text);
    assert_ne!(Some(faint), written(&picture, "Glo /glɔ/"));
}

/// A note's name stays in sight while its bar leaves on the left, for as
/// long as what shows of the bar has room for it.
#[test]
fn a_notes_name_keeps_to_what_shows_of_its_bar() {
    let mut r = Rig::with(vec![
        ("choir", vec![n(Q, 2 * Q, 62)]),
        ("altos", vec![]),
        ("pad", vec![]),
    ]);
    let name = |r: &Rig| {
        scene(r).prims.into_iter().find_map(|p| match p {
            Prim::Text { text, r, .. } if text == "D4" => Some(r),
            _ => None,
        })
    };
    let whole = name(&r).unwrap();
    assert_eq!(whole.x, r.x(Q) + 3.0);
    // Half of the bar is off the edge: the name is where the grid begins.
    let (middle, end) = (r.x(2 * Q) - r.x(0), r.x(3 * Q) - r.x(0));
    r.pr.view.scroll_x = middle;
    let half = name(&r).unwrap();
    assert_eq!(half.x, r.pr.keyboard_width + 3.0);
    assert_eq!(half.right(), whole.right() - middle);
    // The last of the bar has no room for it.
    r.pr.view.scroll_x = end - 20.0;
    assert_eq!(name(&r), None);
}

/// Words beside a short note do not go out the moment its bar has left
/// on the left: they leave with it.
#[test]
fn the_words_of_a_note_just_out_of_sight_are_still_written() {
    let mut r = Rig::with(vec![
        ("choir", vec![sung(Q, Q / 4, 62, "Glo", "glɔ")]),
        ("altos", vec![]),
        ("pad", vec![]),
    ]);
    let end = r.x(Q + Q / 4) - r.x(0);
    r.pr.view.scroll_x = end + 10.0;
    assert!(written(&scene(&r), "Glo /glɔ/").is_some());
    // Far off, the note is not looked at.
    r.pr.view.scroll_x = end + 500.0;
    assert_eq!(written(&scene(&r), "Glo /glɔ/"), None);
}
