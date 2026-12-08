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
