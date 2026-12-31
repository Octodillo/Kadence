//! Tests of how the arrange view and the piano roll stay together: the
//! place in the song they show, and the instrument the roll shows.

use daw_arrange::Outcome;
use daw_core::{PPQ, TickTime};
use daw_model::commands::AddTrack;
use daw_model::{Track, TrackKind};

use super::*;
use crate::engine::StubEngine;

fn state() -> AppState {
    AppState::with_engine(Box::new(StubEngine::default()))
}

fn add_instrument(s: &mut AppState, name: &str) -> TrackId {
    let track = Track::new(TrackKind::Instrument, name);
    let id = track.id;
    let at = s.doc.project().tracks.len();
    s.doc.execute(AddTrack::new(at, track)).unwrap();
    id
}

/// The song position at a view's left edge, in beats.
fn left_beat(view: &TimelineView) -> f64 {
    view.scroll_x / view.px_per_beat
}

#[test]
fn the_view_that_scrolled_takes_the_other_along_at_its_own_zoom() {
    let mut s = state();
    s.arrange.view.px_per_beat = 20.0;
    s.piano.view.px_per_beat = 80.0;
    s.share_position();

    s.arrange.view.scroll_x = 20.0 * 8.0;
    s.share_position();
    assert_eq!(left_beat(&s.piano.view), 8.0);
    assert_eq!(s.piano.view.px_per_beat, 80.0, "each keeps its zoom");

    s.piano.view.scroll_x = 80.0 * 3.0;
    s.share_position();
    assert_eq!(left_beat(&s.arrange.view), 3.0);

    // Nothing moved: nothing changes, however often it is asked.
    let before = (s.arrange.view, s.piano.view);
    s.share_position();
    assert_eq!((s.arrange.view, s.piano.view), before);
}

#[test]
fn zooming_one_view_about_its_left_edge_leaves_the_other_alone() {
    let mut s = state();
    s.arrange.view.scroll_x = 64.0;
    s.share_position();
    let piano = s.piano.view;

    // Twice the zoom with the same beat at the left edge.
    s.arrange.view.px_per_beat *= 2.0;
    s.arrange.view.scroll_x *= 2.0;
    s.share_position();
    assert_eq!(s.piano.view, piano);
}

#[test]
fn the_roll_shows_the_selected_instrument() {
    let mut s = state();
    let keys = add_instrument(&mut s, "Keys");
    let bass = add_instrument(&mut s, "Bass");

    s.sync_piano();
    assert_eq!(s.piano.track(s.doc.project()), Some(keys), "the first one");

    s.arrange.selected_track = Some(bass);
    s.sync_piano();
    assert_eq!(s.piano.track(s.doc.project()), Some(bass));
}

#[test]
fn opening_notes_from_arrange_selects_their_instrument() {
    let mut s = state();
    let _keys = add_instrument(&mut s, "Keys");
    let bass = add_instrument(&mut s, "Bass");
    s.sync_piano();

    s.apply(Outcome {
        open_notes: Some((bass, TickTime(8 * PPQ))),
        ..Outcome::default()
    });
    assert_eq!(s.arrange.selected_track, Some(bass));
    s.sync_piano();
    assert_eq!(s.piano.track(s.doc.project()), Some(bass));
}

#[test]
fn each_view_follows_the_playhead_by_its_own_pages() {
    let mut s = state();
    s.arrange.resize(&s.doc.project().clone(), 800.0, 400.0);
    s.piano.resize(800.0, 400.0);
    s.arrange.view.px_per_beat = 20.0;
    s.piano.view.px_per_beat = 100.0;
    s.share_position();

    // Beat 20 is on Arrange's first page, and pages on in the roll.
    let at = TickTime(20 * PPQ);
    assert!(s.follow_in_views(at));
    assert_eq!(s.arrange.view.scroll_x, 0.0, "Arrange has it in view");
    let x = s.piano.view.tick_to_x(at);
    assert!((0.0..100.0).contains(&x), "the roll turned its page ({x})");
    // The roll's page is not taken for a scroll by the user.
    s.share_position();
    assert_eq!(s.arrange.view.scroll_x, 0.0);

    // A scroll by the user is shared before the pages turn: both views
    // go there, and come back to the playhead.
    s.piano.view.scroll_x = 100.0 * 60.0;
    assert!(s.follow_in_views(at));
    assert!((0.0..800.0).contains(&s.arrange.view.tick_to_x(at)));
    assert!((0.0..100.0).contains(&s.piano.view.tick_to_x(at)));
}

#[test]
fn no_view_follows_while_the_pointer_is_held_in_the_roll() {
    let mut s = state();
    add_instrument(&mut s, "Keys");
    s.piano.resize(800.0, 400.0);
    s.sync_piano();
    // Down on the keyboard strip at the left.
    let press = daw_arrange::Pointer::left(10.0, 200.0);
    s.with_view(|roll: &mut daw_pianoroll::PianoRoll, doc, env| roll.press(doc, env, press));
    assert!(s.piano.dragging());
    assert!(!s.follow_in_views(TickTime(500 * PPQ)));
    assert_eq!(s.piano.view.scroll_x, 0.0);
}

#[test]
fn live_notes_go_to_the_selected_instrument_before_the_roll_has_caught_up() {
    let mut s = state();
    let _keys = add_instrument(&mut s, "Keys");
    let bass = add_instrument(&mut s, "Bass");
    s.sync_piano();
    // Selected in Arrange; the hidden Edit page has not been refreshed.
    s.arrange.selected_track = Some(bass);
    assert_eq!(crate::recording::input_focus(&s), Some(bass));
}

/// An instrument with one note on `key`, a beat into the song.
fn add_instrument_playing(s: &mut AppState, name: &str, key: u8) -> TrackId {
    let mut track = Track::new(TrackKind::Instrument, name);
    track.notes = vec![daw_model::Note::new(TickTime(PPQ), TickTime(PPQ), key, 0.8)].into();
    let id = track.id;
    let at = s.doc.project().tracks.len();
    s.doc.execute(AddTrack::new(at, track)).unwrap();
    id
}

/// The song position at a view's left edge, in ticks.
fn left(view: &TimelineView) -> i64 {
    view.x_to_tick(0.0).0
}

fn assert_views_together(s: &AppState) {
    let apart = left(&s.piano.view) - left(&s.arrange.view);
    assert!(apart.abs() <= 1, "{apart} ticks apart");
}

#[test]
fn preparing_the_notes_view_follows_the_selected_track_and_the_arrangement() {
    let mut s = state();
    add_instrument_playing(&mut s, "keys", 60);
    let bass = add_instrument_playing(&mut s, "bass", 60);
    s.sync();
    s.piano.resize(800.0, 400.0);
    s.prepare_notes_view();
    s.arrange.selected_track = Some(bass);
    s.arrange.view.scroll_x = 700.0;
    s.prepare_notes_view();
    assert_eq!(s.piano.track(s.doc.project()), Some(bass));
    assert!(left(&s.arrange.view) > 0);
    assert_views_together(&s);
}

/// The order matters. Notes opened before the editor has a size are fitted
/// once it has one: after the sync, so that the keys fitted are those of
/// the instruments that show by then (the selected one always does), and
/// before the place is shared, so that the arrangement comes along to
/// where the fit put the notes in the same go.
#[test]
fn preparing_syncs_then_fits_then_shares_the_place() {
    let mut s = state();
    let keys = add_instrument_playing(&mut s, "keys", 60);
    let bass = add_instrument_playing(&mut s, "bass", 30);
    s.sync();
    s.sync_piano();
    s.set_note_view(bass, daw_model::NoteView::Hidden);
    let at = TickTime(64 * PPQ);
    s.piano.open(s.doc.project(), keys, at);
    assert_eq!(left(&s.piano.view), 0, "no size yet: the fit waits");
    // The hidden bass is selected meanwhile, which shows it.
    s.arrange.selected_track = Some(bass);
    s.piano.resize(800.0, 400.0);
    s.prepare_notes_view();

    // The fit took in both instruments: 31 keys and a row of room each
    // side do not fit at the usual row height.
    assert!(s.piano.key_height < daw_pianoroll::DEFAULT_KEY_HEIGHT);
    // A little room before the place, as a fit leaves.
    let before = at.0 - left(&s.piano.view);
    assert!((0..PPQ).contains(&before), "{before} ticks before it");
    assert_views_together(&s);
}
