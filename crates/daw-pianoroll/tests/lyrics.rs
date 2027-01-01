//! Typing lyrics onto notes in the piano roll.

use daw_arrange::{Env, Pointer, Snap};
use daw_core::time::{PPQ, SegmentTempoMap, TickTime};
use daw_midi::NoteData;
use daw_midi::grid::Grid;
use daw_midi::model::new_note;
use daw_model::commands::AddTrack;
use daw_model::{Document, Note, Project, Track, TrackId, TrackKind};
use daw_pianoroll::{LyricKey, PianoRoll};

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
        let notes = vec![
            n(Q, Q, 60),
            n(2 * Q, Q, 62),
            n(2 * Q, Q, 65),
            n(3 * Q, Q, 64),
            n(4 * Q, Q, 60),
        ];
        let mut doc = Document::new(Project::new("t"));
        let mut track = Track::new(TrackKind::Instrument, "choir");
        track.notes = notes.into();
        let id = track.id;
        doc.execute(AddTrack::new(0, track)).unwrap();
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

    fn key(&mut self, text: &str, ipa: &str, key: LyricKey) {
        let out = self.pr.lyric_key(&mut self.doc, text, ipa, key);
        assert!(out.is_some(), "{key:?} was left to the field");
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

#[test]
fn space_keeps_the_syllable_and_goes_to_the_next_stop_and_a_chord_is_one_stop() {
    let mut r = Rig::new();
    r.begin_at(0);
    assert_eq!(r.stop(), [60]);
    let field = r.pr.lyric_field(r.doc.project()).unwrap();
    assert_eq!((field.text.as_str(), field.ipa.as_str()), ("", ""));

    r.key(" Glo ", "glɔ", LyricKey::Space);
    assert_eq!(r.stop(), [62, 65], "the chord is one stop");
    r.key("ri", "ri", LyricKey::Space);
    assert_eq!(r.stop(), [64]);
    assert_eq!(r.lyrics(), ["Glo/glɔ", "ri/ri", "ri/ri", "/", "/"]);
    // The fields are over the highest note of the stop, and show what
    // the stop has.
    r.key(
        "a",
        "ɑ",
        LyricKey::Backspace {
            in_empty_field: true,
        },
    );
    assert_eq!(r.stop(), [62, 65]);
    let field = r.pr.lyric_field(r.doc.project()).unwrap();
    assert_eq!((field.text.as_str(), field.ipa.as_str()), ("ri", "ri"));
    let over =
        r.pr.instrument_at(r.doc.project(), field.bar.x + 1.0, field.bar.y + 1.0);
    assert_eq!(over, Some(r.track));
    assert_eq!(r.lyrics()[3], "a/ɑ", "going back keeps what was typed too");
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
    // Emptied, the first note has no words again.
    r.begin_at(0);
    r.key("", "", LyricKey::Escape);
    assert_eq!(r.lyrics()[0], "/");
}

#[test]
fn backspace_is_the_fields_own_until_the_field_is_empty_and_stays_on_the_first_note() {
    let mut r = Rig::new();
    r.begin_at(0);
    let own = LyricKey::Backspace {
        in_empty_field: false,
    };
    assert_eq!(r.pr.lyric_key(&mut r.doc, "Gl", "", own), None);
    assert_eq!(r.lyrics()[0], "/", "nothing is kept by it");
    r.key(
        "",
        "",
        LyricKey::Backspace {
            in_empty_field: true,
        },
    );
    assert_eq!(r.stop(), [60], "there is no note before the first");
    assert!(r.pr.typing_lyrics());
}

#[test]
fn typing_ends_after_the_last_note_and_all_of_it_is_one_undo_step() {
    let mut r = Rig::new();
    let before = r.doc.history().undo_len();
    r.begin_at(3);
    r.key("a", "ɑ", LyricKey::Space);
    r.key("men", "mɛn", LyricKey::Space);
    assert!(!r.pr.typing_lyrics(), "no note follows the last");
    assert_eq!(r.pr.lyric_field(r.doc.project()), None);
    assert_eq!(r.lyrics()[3..], ["a/ɑ", "men/mɛn"]);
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

#[test]
fn the_stop_typed_on_is_brought_into_view() {
    let mut r = Rig::new();
    r.begin_at(0);
    // The view is moved far to the right while typing.
    r.pr.view.scroll_x = 40_000.0;
    r.key("Glo", "glɔ", LyricKey::Space);
    let field = r.pr.lyric_field(r.doc.project()).unwrap();
    let grid = r.pr.notes_rect();
    assert!(
        field.bar.x >= grid.x && field.bar.x + 100.0 < grid.right(),
        "{field:?}"
    );
    assert!(
        field.bar.y >= grid.y && field.bar.bottom() < grid.bottom(),
        "{field:?}"
    );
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
