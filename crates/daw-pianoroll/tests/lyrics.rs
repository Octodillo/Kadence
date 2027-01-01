//! Typing lyrics onto notes in the piano roll, and a whole verse at once.

use daw_arrange::{Env, Pointer, Prim, Rect, Snap};
use daw_core::time::{PPQ, SegmentTempoMap, TickTime};
use daw_midi::NoteData;
use daw_midi::grid::Grid;
use daw_midi::model::new_note;
use daw_model::commands::AddTrack;
use daw_model::{Document, Lyric, Note, Project, Track, TrackId, TrackKind};
use daw_pianoroll::{
    Begins, Caret, LYRIC_FIELD_ROOM, LyricField, LyricKey, PianoRoll, Syllable, syllables,
};

const Q: i64 = PPQ;

fn n(start: i64, len: i64, key: u8) -> Note {
    new_note(NoteData::new(start, len, key, 0.8))
}

struct Rig {
    doc: Document,
    pr: PianoRoll,
    track: TrackId,
}

impl Rig {
    /// A line of four stops a beat apart from beat 2, the second a chord,
    /// on the only instrument.
    fn new() -> Self {
        Self::with(vec![
            n(Q, Q, 60),
            n(2 * Q, Q, 62),
            n(2 * Q, Q, 65),
            n(3 * Q, Q, 64),
            n(4 * Q, Q, 60),
        ])
    }

    /// The instrument "choir" with `notes`, and the instrument "organ"
    /// under it with one note on beat 2, both shown, the choir current.
    fn with(notes: Vec<Note>) -> Self {
        let mut doc = Document::new(Project::new("t"));
        let mut track = Track::new(TrackKind::Instrument, "choir");
        track.notes = notes.into();
        let id = track.id;
        doc.execute(AddTrack::new(0, track)).unwrap();
        let mut organ = Track::new(TrackKind::Instrument, "organ");
        organ.notes = vec![n(Q, Q, 40)].into();
        doc.execute(AddTrack::new(1, organ)).unwrap();
        doc.seal();
        let mut pr = PianoRoll::new();
        pr.snap = Snap::Fixed(Grid::note(16));
        pr.resize(800.0, 600.0);
        pr.open(doc.project(), id, TickTime(0));
        pr.sync(doc.project(), None);
        let track = id;
        Self { doc, pr, track }
    }

    fn notes(&self) -> &[Note] {
        &self.doc.project().track(self.track).unwrap().notes
    }

    /// The lyrics of the notes, in stored order, as "spelling/ipa".
    fn lyrics(&self) -> Vec<String> {
        let words = |n: &Note| format!("{}/{}", n.lyric.text(), n.lyric.ipa());
        self.notes().iter().map(words).collect()
    }

    /// Selects the `i`th note and begins typing there.
    fn begin_at(&mut self, i: usize) {
        self.pr.selection = [self.notes()[i].id].into();
        assert!(self.pr.edit_lyrics(&mut self.doc).view);
    }

    /// A key that the roll takes and does not refuse.
    fn key(&mut self, text: &str, ipa: &str, key: LyricKey) {
        let out = self.pr.lyric_key(&mut self.doc, text, ipa, key);
        let out = out.unwrap_or_else(|| panic!("{key:?} was left to the field"));
        assert_eq!(out.error, None);
        assert!(out.view, "the fields have moved or gone: redraw");
    }

    fn field(&self) -> LyricField {
        self.pr.lyric_field(self.doc.project()).unwrap()
    }

    /// What the fields start from, as "spelling/ipa".
    fn shown(&self) -> String {
        let field = self.field();
        format!("{}/{}", field.text, field.ipa)
    }

    fn organ(&self) -> &Track {
        &self.doc.project().tracks[1]
    }

    /// The keys of the selected notes: where the fields are.
    fn stop(&self) -> Vec<u8> {
        let selected = |n: &&Note| self.pr.selection.contains(&n.id);
        self.notes()
            .iter()
            .filter(selected)
            .map(|n| n.key)
            .collect()
    }
}

/// Backspace pressed once, in fields that are empty.
const BACK: LyricKey = LyricKey::Backspace { repeating: false };

fn sung(start: i64, key: u8, text: &str, ipa: &str) -> Note {
    let mut note = n(start, Q, key);
    note.lyric = Lyric::new(text, ipa);
    note
}

#[test]
fn space_keeps_the_syllable_and_goes_to_the_next_stop_and_a_chord_is_one_stop() {
    let mut r = Rig::new();
    r.begin_at(0);
    assert_eq!(r.stop(), [60]);
    assert_eq!(r.shown(), "/");

    r.key(" Glo ", " glɔ ", LyricKey::Space);
    assert_eq!(r.stop(), [62, 65], "the chord is one stop");
    r.key("ri", "rɪ", LyricKey::Space);
    assert_eq!(r.stop(), [64]);
    assert_eq!(r.lyrics(), ["Glo/glɔ", "ri/rɪ", "ri/rɪ", "/", "/"]);
    // Back on the chord, the fields show what it has.
    r.key("", "", BACK);
    assert_eq!(r.stop(), [62, 65]);
    assert_eq!(r.shown(), "ri/rɪ");
}

#[test]
fn a_hyphen_goes_on_and_marks_that_the_word_does() {
    let mut r = Rig::new();
    r.begin_at(0);
    r.key("Glo", "glɔ", LyricKey::Hyphen);
    // Said once, and not of nothing.
    r.key("ri-", "ri", LyricKey::Hyphen);
    r.key("", "ɑ", LyricKey::Hyphen);
    assert_eq!(r.lyrics(), ["Glo-/glɔ", "ri-/ri", "ri-/ri", "/ɑ", "/"]);
}

#[test]
fn an_empty_field_skips_its_note_or_takes_its_words_away() {
    let mut r = Rig::new();
    r.begin_at(0);
    r.key("Glo", "glɔ", LyricKey::Space);
    r.key("", "", LyricKey::Space);
    r.key("a", "ɑ", LyricKey::Enter);
    assert_eq!(r.lyrics(), ["Glo/glɔ", "/", "/", "a/ɑ", "/"]);
    assert!(!r.pr.typing_lyrics());
    // Emptied, the first note has no words again. Escape keeps as Enter
    // does.
    r.begin_at(0);
    r.key("", "", LyricKey::Escape);
    assert_eq!(r.lyrics()[0], "/");
    assert!(!r.pr.typing_lyrics());
    r.begin_at(0);
    r.key("O", "", LyricKey::Escape);
    assert_eq!(r.lyrics()[0], "O/");
}

/// Passing over a stop leaves it as it is: the fields show only the
/// highest note's words, and writing them back would put them on the
/// other notes of a chord, or take those notes' words away.
#[test]
fn a_stop_whose_fields_were_not_changed_is_not_written() {
    let chord = |high: (&str, &str)| {
        Rig::with(vec![
            n(Q, Q, 60),
            sung(2 * Q, 62, "low", "lo"),
            sung(2 * Q, 65, high.0, high.1),
            n(3 * Q, Q, 64),
        ])
    };
    let mut r = chord(("high", "hi"));
    let before = r.doc.history().undo_len();
    r.begin_at(0);
    r.key("", "", LyricKey::Space);
    assert_eq!(r.shown(), "high/hi", "the highest note's");
    r.key("high", "hi", LyricKey::Space);
    assert_eq!(r.lyrics(), ["/", "low/lo", "high/hi", "/"]);
    // Nor by going back to it and ending there.
    r.key("", "", BACK);
    r.key("high", "hi", LyricKey::Enter);
    assert_eq!(r.lyrics(), ["/", "low/lo", "high/hi", "/"]);
    assert_eq!(r.doc.history().undo_len(), before, "nothing was done");

    // The highest note without words: what looks like skipping a note
    // takes nothing from the one under it.
    let mut r = chord(("", ""));
    r.begin_at(1);
    assert_eq!(r.shown(), "/");
    r.key("", "", LyricKey::Space);
    assert_eq!(r.lyrics(), ["/", "low/lo", "/", "/"]);

    // Changed fields are written on every note of the stop.
    let mut r = chord(("high", "hi"));
    r.begin_at(1);
    r.key("all", "ɔl", LyricKey::Space);
    assert_eq!(r.lyrics(), ["/", "all/ɔl", "all/ɔl", "/"]);
    // Put back to what the fields were given, the stop is as it was,
    // the note under the highest too.
    r.key("", "", BACK);
    r.key("high", "hi", LyricKey::Enter);
    assert_eq!(r.lyrics(), ["/", "low/lo", "high/hi", "/"]);
    assert_eq!(r.doc.history().undo_len(), before, "and nothing was done");
}

/// A field takes all the words a note can have: were they cut in it,
/// passing over the note would write the cut words.
#[test]
fn the_longest_lyric_a_note_can_have_is_passed_over_whole() {
    let long = "ɔ".repeat(daw_model::MAX_LYRIC_BYTES / 2);
    let units = long
        .encode_utf16()
        .count()
        .max("o".repeat(daw_model::MAX_LYRIC_BYTES).len());
    assert!(LYRIC_FIELD_ROOM >= units);
    let mut r = Rig::with(vec![sung(Q, 60, &long, &long), n(2 * Q, Q, 62)]);
    let before = r.doc.history().undo_len();
    r.begin_at(0);
    let field = r.field();
    r.key(&field.text, &field.ipa, LyricKey::Space);
    r.key("", "", LyricKey::Enter);
    assert_eq!(r.lyrics()[0], format!("{long}/{long}"));
    assert_eq!(r.doc.history().undo_len(), before);
}

#[test]
fn backspace_goes_back_only_from_empty_fields_and_never_while_it_repeats() {
    let mut r = Rig::new();
    r.begin_at(0);
    r.key("Glo", "", LyricKey::Space);
    r.key("ri", "", LyricKey::Space);
    assert_eq!(r.stop(), [64]);
    let held = LyricKey::Backspace { repeating: true };
    // It is the field's own while either field holds something, white
    // space too.
    for (text, ipa) in [("a", ""), ("", "ɑ"), (" ", "")] {
        assert_eq!(r.pr.lyric_key(&mut r.doc, text, ipa, BACK), None);
    }
    // A key held down to clear a field stops there.
    assert_eq!(r.pr.lyric_key(&mut r.doc, "", "", held), None);
    assert_eq!(r.stop(), [64]);
    assert_eq!(r.lyrics()[3], "/", "nothing is kept by it");

    r.key("", "", BACK);
    assert_eq!(r.stop(), [62, 65]);
    // On the way back the words are not marked, so that Backspace mends
    // their end; on the way on they are, so that typing replaces them.
    assert_eq!(r.field().caret, Caret::AtEnd);
    assert_eq!(r.shown(), "ri/");
    assert_eq!(r.pr.lyric_key(&mut r.doc, "r", "", held), None);
    assert_eq!(r.pr.lyric_key(&mut r.doc, "", "", held), None);
    assert_eq!(r.stop(), [62, 65]);
    assert_eq!(r.lyrics(), ["Glo/", "ri/", "ri/", "/", "/"]);
    // Pressed again in the fields now empty, it takes the stop's words
    // away and goes back.
    r.key("", "", BACK);
    assert_eq!(r.stop(), [60]);
    assert_eq!(r.lyrics(), ["Glo/", "/", "/", "/", "/"]);
    // There is no note before the first.
    r.key("", "", BACK);
    assert_eq!(r.stop(), [60]);
    assert!(r.pr.typing_lyrics());
    assert_eq!(r.lyrics()[0], "/");
    r.key("Glo", "", LyricKey::Space);
    assert_eq!(r.field().caret, Caret::Selected);
}

#[test]
fn the_fields_come_to_a_stop_anew_and_begin_where_the_last_syllable_was_typed() {
    let mut r = Rig::new();
    r.begin_at(0);
    let first = r.field();
    assert_eq!(
        (first.begins, first.caret),
        (Begins::InSpelling, Caret::Selected)
    );
    // Only what is sung was typed: the next stop begins in that field,
    // with what it has there marked.
    r.key("", "glɔ", LyricKey::Space);
    let second = r.field();
    assert_ne!(second.arrival, first.arrival);
    assert_eq!(
        (second.begins, second.caret),
        (Begins::InIpa, Caret::Selected)
    );
    // And going back to such a stop lands where its text is, to mend it.
    r.key("", "", BACK);
    let back = r.field();
    assert_eq!((back.begins, back.caret), (Begins::InIpa, Caret::AtEnd));
    assert_eq!(r.shown(), "/glɔ");
    r.key("", "glɔ", LyricKey::Space);
    r.key("ri", "ri", LyricKey::Space);
    assert_eq!(r.field().begins, Begins::InSpelling);
    r.key("", "", BACK);
    assert_eq!(
        r.field().begins,
        Begins::InSpelling,
        "a stop with a spelling"
    );
    r.key("ri", "ri", LyricKey::Space);
    // A view that moves is no arrival: the fields stay as typed.
    let third = r.field();
    r.pr.view.scroll_x += 10.0;
    assert_eq!(r.field().arrival, third.arrival);
    // Staying on the first note for want of one before it is one.
    r.key("", "", BACK);
    r.key("", "", BACK);
    let at_first = r.field().arrival;
    r.key("", "", BACK);
    assert_eq!(r.stop(), [60]);
    assert_ne!(r.field().arrival, at_first);
}

#[test]
fn typing_ends_after_the_last_note_and_all_of_it_is_one_undo_step() {
    let mut r = Rig::new();
    let before = r.doc.history().undo_len();
    r.begin_at(2);
    r.key("a", "ɑ", LyricKey::Space);
    // A stop typed on twice has what was typed last.
    r.key("", "", BACK);
    r.key("A", "ɑ", LyricKey::Space);
    r.key("a", "ɑ", LyricKey::Space);
    r.key("men", "mɛn", LyricKey::Space);
    assert!(!r.pr.typing_lyrics(), "no note follows the last");
    assert_eq!(r.pr.lyric_field(r.doc.project()), None);
    assert_eq!(r.lyrics(), ["/", "A/ɑ", "A/ɑ", "a/ɑ", "men/mɛn"]);
    assert_eq!(r.doc.history().undo_len(), before + 1);
    assert_eq!(r.doc.history().undo_label().as_deref(), Some("Edit Lyrics"));
    r.doc.undo().unwrap();
    assert!(r.lyrics().iter().all(|l| l == "/"), "{:?}", r.lyrics());

    // Typing that changes nothing leaves no step.
    let before = r.doc.history().undo_len();
    r.begin_at(0);
    r.key("", "", LyricKey::Space);
    r.key("", "", LyricKey::Enter);
    assert_eq!(r.doc.history().undo_len(), before);
    // A key after typing has ended is nobody's.
    assert_eq!(r.pr.lyric_key(&mut r.doc, "x", "", LyricKey::Space), None);
    assert_eq!(r.lyrics()[0], "/");
}

/// What a note cannot hold of a lyric (too long, a pasted tab) is left
/// out where it is typed, and costs nothing of what was typed before.
#[test]
fn what_a_note_cannot_hold_of_a_lyric_is_left_out() {
    let mut r = Rig::new();
    r.begin_at(0);
    r.key("Glo", "glɔ", LyricKey::Space);
    r.key(&"x".repeat(300), "a\tb\u{2028}c", LyricKey::Hyphen);
    assert_eq!(r.stop(), [64]);
    r.key("a", "ɑ", LyricKey::Enter);
    let long = format!("{}/a b c", "x".repeat(daw_model::MAX_LYRIC_BYTES));
    assert_eq!(r.lyrics(), ["Glo/glɔ", &long, &long, "a/ɑ", "/"]);
    // A hyphen where there is room for it.
    r.begin_at(3);
    r.key(&"x".repeat(255), "", LyricKey::Hyphen);
    assert_eq!(r.lyrics()[3], format!("{}-/", "x".repeat(255)));
    r.doc.undo().unwrap();
    r.doc.undo().unwrap();
    assert!(r.lyrics().iter().all(|l| l == "/"), "{:?}", r.lyrics());
}

/// An undo, or an edit from elsewhere, while lyrics are typed: what is
/// typed afterwards does not bring back or take back anything else.
#[test]
fn what_is_typed_after_the_project_changed_otherwise_is_a_step_of_its_own() {
    let mut r = Rig::new();
    r.begin_at(0);
    r.key("Glo", "", LyricKey::Space);
    r.key("ri", "", LyricKey::Space);
    r.doc.undo().unwrap();
    r.pr.sync(r.doc.project(), None);
    assert!(r.pr.typing_lyrics());
    r.key("a", "", LyricKey::Space);
    assert_eq!(
        r.lyrics(),
        ["/", "/", "/", "a/", "/"],
        "undone stays undone"
    );

    // Someone else edits: a track is added.
    let before = r.doc.history().undo_len();
    let extra = Track::new(TrackKind::Instrument, "extra");
    r.doc.execute(AddTrack::new(2, extra)).unwrap();
    r.pr.sync(r.doc.project(), None);
    r.key("men", "", LyricKey::Enter);
    assert_eq!(r.lyrics(), ["/", "/", "/", "a/", "men/"]);
    assert_eq!(r.doc.history().undo_len(), before + 2);
    r.doc.undo().unwrap();
    assert_eq!(r.lyrics(), ["/", "/", "/", "a/", "/"]);
    assert_eq!(r.doc.project().tracks.len(), 3, "the track stays");
}

#[test]
fn typing_begins_at_the_first_selected_note_and_needs_one() {
    let mut r = Rig::new();
    r.pr.selection.clear();
    assert!(!r.pr.edit_lyrics(&mut r.doc).view);
    assert!(!r.pr.typing_lyrics());
    r.pr.selection = [r.notes()[4].id, r.notes()[1].id].into();
    r.pr.edit_lyrics(&mut r.doc);
    assert_eq!(r.stop(), [62, 65]);
}

/// Notes of two instruments that start together are selected: the words
/// go to the instrument being worked on, wherever it is among the tracks.
#[test]
fn of_notes_that_start_together_the_current_instruments_is_typed_on() {
    let mut r = Rig::new();
    let organ = r.organ().id;
    for current in [r.track, organ] {
        r.pr.show(r.doc.project(), current);
        r.pr.sync(r.doc.project(), None);
        r.pr.selection = [r.notes()[0].id, r.organ().notes[0].id].into();
        r.pr.edit_lyrics(&mut r.doc);
        r.key("x", "", LyricKey::Enter);
        let words = [
            r.lyrics()[0].clone(),
            r.organ().notes[0].lyric.text().to_owned(),
        ];
        let wanted = if current == organ {
            ["/", "x"]
        } else {
            ["x/", ""]
        };
        assert_eq!(words, wanted);
        r.doc.undo().unwrap();
    }
}

/// The fields go under the bar of the stop's highest note, or over it
/// when the line goes down from there or there is no room under, and
/// stay in the note grid when the view moves.
#[test]
fn the_fields_are_placed_at_the_bar_and_always_within_the_grid() {
    // A line that rises to a chord and falls from it.
    let mut r = Rig::with(vec![
        n(Q, Q, 60),
        n(2 * Q, Q, 62),
        n(2 * Q, Q, 65),
        n(3 * Q, Q, 64),
        n(4 * Q, Q, 61),
        n(4 * Q, Q, 66),
    ]);
    r.pr.lyric_fields = (200.0, 30.0);
    let grid = r.pr.notes_rect();
    // The next stop is lower (its highest note counts): over the bar,
    // clear of the notes to come. The last stop: under.
    r.begin_at(1);
    let (falling, row) = (r.field().place, r.pr.key_height);
    r.key("", "", LyricKey::Space);
    let rising = r.field().place;
    assert_eq!(
        rising.y - falling.bottom(),
        2.0 * row + 2.0 * 4.0,
        "over 65, under 64"
    );
    r.key("", "", LyricKey::Space);
    assert_eq!(
        r.field().place.bottom() + 2.0 * row,
        rising.bottom(),
        "under 66"
    );

    r.begin_at(1);
    r.key("", "", BACK);
    let place = r.field().place;
    assert_eq!((place.w, place.h), (200.0, 30.0));
    // Under the first note (key 60), at its start: the line rises.
    let (x, under) = (place.x, place.y);
    let track_at = |r: &Rig, x: f64, y: f64| r.pr.instrument_at(r.doc.project(), x, y);
    assert_eq!(track_at(&r, x + 1.0, under - 4.0 - 1.0), Some(r.track));
    assert_eq!(track_at(&r, x - 1.0, under - 4.0 - 1.0), None);
    assert_eq!(track_at(&r, x + 1.0, under - 4.0 + 1.0), None);
    let key_60_top = under - 4.0 - r.pr.key_height;
    assert_eq!(track_at(&r, x + 1.0, key_60_top + 1.0), Some(r.track));

    // The bar at the bottom of the grid: over it.
    r.pr.scroll_y -= grid.bottom() - (under - 4.0);
    let over = r.field().place;
    assert_eq!(over.bottom(), grid.bottom() - r.pr.key_height - 4.0);
    // And a falling line's bar at the top of the grid: under it.
    r.key("", "", LyricKey::Space);
    r.pr.scroll_y = (127.0 - 65.0) * r.pr.key_height;
    assert_eq!(r.field().place.y, grid.y + r.pr.key_height + 4.0);
    // The view leaves the bar behind, every way: the fields stay in sight.
    let (sx, sy) = (r.pr.view.scroll_x, r.pr.scroll_y);
    for (dx, dy) in [(5000.0, 0.0), (-150.0, 0.0), (0.0, 400.0), (0.0, -400.0)] {
        r.pr.view.scroll_x = sx + dx;
        r.pr.scroll_y = sy + dy;
        let p = r.field().place;
        assert!(p.x >= grid.x && p.right() <= grid.right(), "{p:?}");
        assert!(p.y >= grid.y && p.bottom() <= grid.bottom(), "{p:?}");
    }
    // A grid smaller than the fields has them at its start.
    r.pr.resize(grid.x + 100.0, 600.0);
    assert_eq!(r.field().place.x, grid.x);
}

/// The palette of sounds goes past the fields, away from the bar; where
/// the grid ends there, past the bar; else beside the two; else out of
/// the grid into the room the front end has around it; and only where
/// that is too small over the fields, as little as can be. The fields
/// are where they are without it.
#[test]
fn the_palette_goes_by_the_fields_where_it_covers_the_least() {
    let mut r = Rig::with(vec![n(Q, Q, 60), n(2 * Q, Q, 64), n(3 * Q, Q, 62)]);
    r.pr.lyric_fields = (200.0, 30.0);
    r.begin_at(0);
    let without = r.field().place;
    r.pr.lyric_palette = (280.0, 140.0);
    let grid = r.pr.notes_rect();
    let row = r.pr.key_height;

    // A rising line: the fields under the bar, the palette under them.
    let f = r.field();
    assert_eq!(f.place, without, "the palette does not move the fields");
    assert_eq!((f.palette.w, f.palette.h), (280.0, 140.0));
    assert_eq!(
        (f.palette.x, f.palette.y),
        (f.place.x, f.place.bottom() + 4.0)
    );
    // A falling line: the fields over the bar, the palette over them.
    r.key("", "", LyricKey::Space);
    r.pr.scroll_y = (127.0 - 64.0) * row - 300.0;
    let f = r.field();
    assert_eq!(f.place.bottom(), grid.y + 300.0 - 4.0, "over the bar");
    assert_eq!(f.palette.bottom(), f.place.y - 4.0);
    // No room over the fields: under the bar, which stays clear.
    r.pr.scroll_y = (127.0 - 64.0) * row - 100.0;
    let f = r.field();
    assert_eq!(f.palette.y, f.place.bottom() + 4.0 + row + 4.0);

    // The same for a rising line's fields near the bottom: over the bar.
    r.begin_at(0);
    r.pr.scroll_y = (127.0 - 60.0) * row - (grid.h - 100.0 - 30.0 - 4.0 - row);
    let f = r.field();
    assert_eq!(f.place.bottom(), grid.bottom() - 100.0, "under the bar");
    assert_eq!(f.palette.bottom(), f.place.y - 4.0 - row - 4.0);

    // The first stop's bar at `y` under the grid's top, and its fields.
    let bar_at = |r: &mut Rig, y: f64| {
        r.begin_at(0);
        r.pr.scroll_y = (127.0 - 60.0) * row - y;
        r.field()
    };
    let shared = |a: Rect, b: Rect| a.intersects(&b);
    // The roll `wide`, its grid 200 high.
    let low = |r: &mut Rig, wide: f64| {
        let spare = r.pr.notes_rect().h - 200.0;
        r.pr.resize(wide, r.pr.height - spare);
    };

    // A grid too low for it over or under: after the fields, as low as
    // the grid lets it.
    low(&mut r, 800.0);
    let grid = r.pr.notes_rect();
    let f = bar_at(&mut r, 90.0);
    let bar = Rect::new(f.place.x, grid.y + 90.0, 1.0, row);
    assert_eq!(f.place.y, bar.bottom() + 4.0, "the fields under the bar");
    assert_eq!(
        (f.palette.x, f.palette.y),
        (f.place.right() + 4.0, grid.bottom() - 140.0)
    );
    // Where the grid ends after the fields: before them.
    r.pr.lyric_palette = (90.0, 140.0);
    low(&mut r, f.place.right() + 20.0);
    let grid = r.pr.notes_rect();
    let f = bar_at(&mut r, 90.0);
    assert_eq!(
        (f.palette.right(), f.palette.y),
        (f.place.x - 4.0, grid.bottom() - 140.0)
    );

    // No room in the grid at all: over the fields, and the least where
    // only their end is covered.
    r.pr.lyric_palette = (280.0, 140.0);
    let f = bar_at(&mut r, 90.0);
    assert_eq!((f.palette.x, f.palette.y), (grid.x, grid.bottom() - 140.0));
    // With room around the grid it leaves the grid instead, as little
    // as can be: over the bar here.
    r.pr.lyric_surround = Rect::new(-300.0, -100.0, 1000.0, 600.0);
    let f = bar_at(&mut r, 90.0);
    assert_eq!((f.palette.x, f.palette.bottom()), (f.place.x, bar.y - 4.0));
    assert!(!shared(f.palette, f.place) && !shared(f.palette, bar));
    // And it stays in that room: from its top here, which leaves some
    // of the fields in sight.
    r.pr.lyric_surround = Rect::new(grid.x - 10.0, grid.y - 10.0, grid.w + 20.0, grid.h + 20.0);
    let f = bar_at(&mut r, 90.0);
    assert_eq!(
        (f.palette.right(), f.palette.y),
        (grid.right() + 10.0, grid.y - 10.0)
    );
    assert!(f.palette.bottom() < f.place.bottom());

    // It lines up with the fields, which the grid's end has moved from
    // the bar's start.
    r.pr.lyric_surround = Rect::default();
    r.pr.lyric_palette = (90.0, 140.0);
    r.pr.resize(bar.x + 150.0, 600.0);
    let f = bar_at(&mut r, 90.0);
    assert_eq!(f.place.right(), bar.x + 150.0);
    assert_eq!(
        (f.palette.x, f.palette.y),
        (f.place.x, f.place.bottom() + 4.0)
    );
}

#[test]
fn the_stop_typed_on_is_brought_into_view_with_room_for_the_fields() {
    let mut r = Rig::new();
    r.pr.lyric_fields = (200.0, 30.0);
    let grid = r.pr.notes_rect();
    // The bar of the stop typed on, from where the fields are.
    let bar_x = |r: &Rig| r.field().place.x;
    r.begin_at(0);
    // Far to the right and far down: the next stop is brought in, a
    // little way from the left edge, its bar within the grid's height.
    r.pr.view.scroll_x = 40_000.0;
    r.pr.scroll_y = 127.0 * r.pr.key_height;
    r.key("Glo", "glɔ", LyricKey::Space);
    assert_eq!(bar_x(&r), grid.x + 16.0);
    let place = r.field().place;
    assert!(
        place.y > grid.y + 4.0 && place.bottom() <= grid.bottom(),
        "{place:?}"
    );
    // Far up: brought down, with the fields under its bar.
    r.pr.scroll_y = 0.0;
    r.key("ri", "ri", LyricKey::Space);
    let place = r.field().place;
    assert_eq!(
        place.bottom(),
        grid.bottom() - r.pr.key_height - 4.0,
        "over the bar"
    );

    // A stop with no room for the fields before the right edge is moved
    // left until there is, and no further than the left edge allows.
    let mut r = Rig::new();
    r.pr.lyric_fields = (200.0, 30.0);
    r.pr.view.px_per_beat = 500.0;
    r.begin_at(0);
    // The next stop, on beat 3, is 100 px before the right edge.
    r.pr.view.scroll_x = 1000.0 - (grid.w - 100.0);
    r.key("", "", LyricKey::Space);
    assert_eq!(bar_x(&r), grid.right() - 200.0);
    r.pr.lyric_fields = (5000.0, 30.0);
    r.key("", "", LyricKey::Space);
    assert_eq!(r.pr.view.tick_to_x(TickTime(3 * Q)), 16.0);
    // A stop in sight with room is left where it is.
    let mut r = Rig::new();
    let before = (r.pr.view.scroll_x, r.pr.scroll_y);
    r.begin_at(0);
    r.key("", "", LyricKey::Space);
    assert_eq!((r.pr.view.scroll_x, r.pr.scroll_y), before);
}

/// Words are written as they are typed, also while lyrics are put away.
#[test]
fn lyrics_show_while_they_are_typed_whatever_the_setting() {
    let mut r = Rig::new();
    let tempo = SegmentTempoMap::new(120.0);
    let env = Env {
        tempo: &tempo,
        sample_rate: 48_000.0,
        root: None,
        playhead: TickTime(0),
        loop_range: None,
    };
    let written = |r: &Rig| {
        let scene = r.pr.scene(r.doc.project(), &env);
        let is = |p: &Prim| matches!(p, Prim::Text { text, .. } if text == "Glo");
        scene.prims.iter().any(is)
    };
    r.pr.lyrics_shown = false;
    r.begin_at(0);
    r.key("Glo", "", LyricKey::Space);
    assert!(written(&r));
    r.key("", "", LyricKey::Enter);
    assert!(!written(&r));
}

#[test]
fn typing_ends_when_the_roll_is_pressed_or_its_notes_go() {
    let mut r = Rig::new();
    let tempo = SegmentTempoMap::new(120.0);
    let env = Env {
        tempo: &tempo,
        sample_rate: 48_000.0,
        root: None,
        playhead: TickTime(0),
        loop_range: None,
    };
    r.begin_at(0);
    r.pr.press(&mut r.doc, &env, Pointer::left(300.0, 300.0));
    r.pr.release(&mut r.doc, Pointer::left(300.0, 300.0));
    assert!(!r.pr.typing_lyrics());

    r.begin_at(0);
    r.pr.select_all(&mut r.doc);
    r.pr.delete_selection(&mut r.doc);
    assert!(!r.pr.typing_lyrics());
}

/// The syllables as the text would write them: a stop without a word of
/// its own as "_".
fn parted(text: &str) -> Vec<String> {
    let written = |syllable: Syllable| match syllable {
        Syllable::Spelt(text) => text,
        Syllable::Held => "_".to_owned(),
    };
    syllables(text).into_iter().map(written).collect()
}

#[test]
fn a_verse_is_parted_at_white_space_and_hyphens_and_a_word_that_goes_on_says_so() {
    assert_eq!(
        parted("Glo-ri-a in  ex-\ncel-sis\tDe\u{2010}o"),
        ["Glo-", "ri-", "a", "in", "ex-", "cel-", "sis", "De-", "o"]
    );
    // The non-breaking hyphen, and the soft one that shows nowhere.
    assert_eq!(parted("Glo\u{2011}ri\u{ad}a"), ["Glo-", "ri-", "a"]);
    // Hyphens with nothing to part are no syllables, and part nothing
    // twice.
    assert_eq!(parted(" - a--b -c -- "), ["a-", "b", "c"]);
    assert_eq!(parted(" \n "), [""; 0]);
    // The spaces of other scripts and of pasted text part words too.
    assert_eq!(parted("a\u{a0}b\u{3000}c\u{2028}d"), ["a", "b", "c", "d"]);
    // A line broken in a word, by any of the hyphens.
    assert_eq!(
        parted("ex\u{ad}\ncel\u{2010} sis\u{2011} a\u{ff0d}b"),
        ["ex-", "cel-", "sis-", "a-", "b"]
    );
}

#[test]
fn an_underscore_holds_alone_or_between_the_hyphens_of_a_word() {
    assert_eq!(parted("la _ __ la"), ["la", "_", "_", "_", "la"]);
    // The word goes on over the held notes, and ends where it ends.
    assert_eq!(parted("Glo-_-ri-a"), ["Glo-", "_", "ri-", "a"]);
    assert_eq!(parted("la-_ a-__-"), ["la", "_", "a-", "_", "_"]);
    assert_eq!(parted("_-a"), ["_", "a"]);
    // In a word it is a character of the spelling.
    assert_eq!(parted("la_ _a"), ["la_", "_a"]);
    // The marks of its phrase on it do not take the hold away.
    assert_eq!(
        parted("oh, _ _ _! la-_, (__) la"),
        ["oh,", "_", "_", "_", "la", "_", "_", "_", "la"]
    );
}

#[test]
fn a_syllable_has_a_letter_or_a_digit() {
    // A dash or a mark alone, and what does not show, take no note.
    assert_eq!(parted("word — word ... 2"), ["word", "word", "2"]);
    assert_eq!(
        parted("ri-\u{200b} \u{200f} ri-\u{1}-a"),
        ["ri", "ri-", "a"]
    );
    // With a letter they are part of its spelling.
    assert_eq!(
        parted("men. “A-men!” שָׁלוֹם"),
        ["men.", "“A-", "men!”", "שָׁלוֹם"]
    );
}

#[test]
fn a_syllable_is_made_to_fit_a_note_like_one_that_is_typed() {
    let long = "é".repeat(200);
    let [Syllable::Spelt(first), Syllable::Spelt(second)] = &syllables(&format!("{long}-a"))[..]
    else {
        panic!("two syllables");
    };
    // Cut between characters; at that length there is no room for the
    // hyphen.
    assert_eq!(first, &"é".repeat(128));
    assert_eq!(second, "a");
    assert_eq!(parted(&format!("{}-a", "e".repeat(255)))[0].len(), 256);
    // What breaks a line is a space on a note.
    assert_eq!(parted("a\u{1}b"), ["a b"]);

    let mut r = Rig::with(vec![n(Q, Q, 60)]);
    r.pr.selection = r.notes().iter().map(|n| n.id).collect();
    assert!(r.pr.lyrics_from_text(&mut r.doc, &long).document);
    assert_eq!(r.notes()[0].lyric.text(), "é".repeat(128));
    assert!(r.notes()[0].lyric.check().is_ok());
}

#[test]
fn a_verse_goes_on_the_selected_stops_in_turn_as_their_spelling() {
    // Two notes on one key, a chord on it and another key, then three
    // more: six stops on three keys.
    let mut r = Rig::with(vec![
        sung(Q, 60, "old", "ɔ"),
        sung(2 * Q, 60, "", "ri"),
        sung(2 * Q, 65, "low", ""),
        sung(3 * Q, 64, "gone", "o"),
        sung(4 * Q, 60, "stays", "a"),
        sung(5 * Q, 60, "kept", "e"),
        sung(6 * Q, 60, "last", "u"),
    ]);
    let all: Vec<_> = r.notes().iter().map(|n| n.id).collect();
    // All but the fifth note.
    r.pr.selection = all.iter().copied().filter(|id| *id != all[4]).collect();
    assert_eq!(r.pr.verse_stops(r.doc.project()), 5);

    let out = r.pr.lyrics_from_text(&mut r.doc, "Glo-ri _ a");
    assert!(out.document);
    assert_eq!(out.error, None);
    // The chord is one stop, what is sung stays, the underscore takes a
    // spelling away, the note that is not selected is passed by, and the
    // stop the text does not reach is as it was.
    assert_eq!(
        r.lyrics(),
        ["Glo-/ɔ", "ri/ri", "ri/", "/o", "stays/a", "a/e", "last/u"]
    );
    assert_eq!(
        r.doc.history().undo_label().as_deref(),
        Some("Lyrics from Text")
    );
    assert!(r.doc.undo().unwrap().is_some());
    assert_eq!(
        r.lyrics(),
        [
            "old/ɔ", "/ri", "low/", "gone/o", "stays/a", "kept/e", "last/u"
        ]
    );
}

#[test]
fn a_verse_too_short_leaves_the_rest_and_one_too_long_is_cut_off() {
    let mut r = Rig::with(vec![
        sung(Q, 60, "one", ""),
        sung(2 * Q, 60, "two", ""),
        sung(3 * Q, 60, "three", ""),
    ]);
    r.pr.selection = r.notes().iter().map(|n| n.id).collect();
    r.pr.lyrics_from_text(&mut r.doc, "a");
    assert_eq!(r.lyrics(), ["a/", "two/", "three/"]);
    r.pr.lyrics_from_text(&mut r.doc, "b c d e f");
    assert_eq!(r.lyrics(), ["b/", "c/", "d/"]);

    // Nothing to write is no undo step: no text, the same text, no notes.
    let steps = r.doc.history().position();
    for text in ["", " \n", "b c d"] {
        let out = r.pr.lyrics_from_text(&mut r.doc, text);
        assert!(!out.document, "{text:?}");
    }
    r.pr.selection.clear();
    assert_eq!(r.pr.verse_stops(r.doc.project()), 0);
    assert!(!r.pr.lyrics_from_text(&mut r.doc, "x").document);
    assert_eq!(r.doc.history().position(), steps);
    assert_eq!(r.lyrics(), ["b/", "c/", "d/"]);
}

#[test]
fn each_instruments_selected_notes_get_the_verse_from_its_start() {
    let mut r = Rig::with(vec![n(Q, Q, 60), n(2 * Q, Q, 62), n(3 * Q, Q, 64)]);
    let organ = r.organ().notes[0].id;
    r.pr.selection = r.notes().iter().map(|n| n.id).chain([organ]).collect();
    assert_eq!(r.pr.verse_stops(r.doc.project()), 3, "of the longest line");

    r.pr.lyrics_from_text(&mut r.doc, "A-men.");
    assert_eq!(r.lyrics(), ["A-/", "men./", "/"]);
    assert_eq!(r.organ().notes[0].lyric.text(), "A-");
    // One step for both instruments.
    assert!(r.doc.undo().unwrap().is_some());
    assert_eq!(r.lyrics(), ["/", "/", "/"]);
    assert_eq!(r.organ().notes[0].lyric.text(), "");
}

#[test]
fn a_verse_ends_typing_under_way() {
    let mut r = Rig::new();
    r.begin_at(0);
    r.pr.lyrics_from_text(&mut r.doc, "la");
    assert!(!r.pr.typing_lyrics());
    assert_eq!(r.lyrics()[0], "la/");
}
