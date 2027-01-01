//! Note commands: each is an undo step of its own (a drag is one step
//! because it replaces its step, see `daw_arrange::DragStep`).

use daw_core::time::TickTime;
use daw_model::commands::{AddNotes, AddTrack, EditNotes};
use daw_model::{
    Document, Lyric, MAX_LYRIC_BYTES, ModelError, Note, NoteHome, Project, Track, TrackKind,
};

fn note(start: i64, length: i64, key: u8) -> Note {
    Note::new(TickTime(start), TickTime(length), key, 0.8)
}

/// An instrument track holding `notes`.
fn track(notes: Vec<Note>) -> Track {
    let mut track = Track::new(TrackKind::Instrument, "keys");
    track.notes = notes.into();
    track
}

/// A document with one instrument track holding `notes`.
fn doc_with_track(notes: Vec<Note>) -> (Document, NoteHome) {
    let track = track(notes);
    let home = NoteHome::Track(track.id);
    let mut project = Project::new("N");
    project.tracks.push(track.into());
    (Document::new(project), home)
}

fn notes_of(doc: &Document, home: NoteHome) -> Vec<Note> {
    doc.project().notes(home).unwrap().to_vec()
}

fn resized(n: &Note, length: i64) -> Note {
    Note {
        length: TickTime(length),
        ..n.clone()
    }
}

#[test]
fn edits_that_reach_other_notes_are_their_own_step() {
    let old = note(0, 10, 60);
    let (mut doc, home) = doc_with_track(vec![old.clone()]);
    let a = note(100, 10, 64);
    let add = AddNotes {
        home,
        notes: vec![a.clone()],
    };
    doc.execute(add).unwrap();
    let both = vec![resized(&a, 50), resized(&old, 50)];
    doc.execute(EditNotes { home, notes: both }).unwrap();
    assert_eq!(doc.history().undo_len(), 2);
    doc.undo().unwrap();
    assert_eq!(notes_of(&doc, home), [old.clone(), a.clone()]);

    // After the gesture ends, an edit of the added note is its own step too.
    doc.seal();
    let notes = vec![resized(&a, 50)];
    doc.execute(EditNotes { home, notes }).unwrap();
    assert_eq!(doc.history().undo_len(), 2);
}

#[test]
fn edits_on_another_track_are_their_own_step() {
    let other_note = note(0, 10, 60);
    let (mut doc, home) = doc_with_track(vec![]);
    let other = track(vec![other_note.clone()]);
    let other_home = NoteHome::Track(other.id);
    doc.execute(AddTrack::new(1, other)).unwrap();
    doc.seal();

    let notes = vec![note(100, 10, 64)];
    doc.execute(AddNotes { home, notes }).unwrap();
    let edit = EditNotes {
        home: other_home,
        notes: vec![resized(&other_note, 50)],
    };
    doc.execute(edit).unwrap();
    assert_eq!(doc.history().undo_len(), 3);
    doc.undo().unwrap();
    assert_eq!(notes_of(&doc, other_home), [other_note]);
    assert_eq!(notes_of(&doc, home).len(), 1);
}

#[test]
fn the_document_knows_where_its_content_ends_after_every_change() {
    let (mut doc, home) = doc_with_track(vec![note(0, 10, 60)]);
    assert_eq!(doc.content_end(), TickTime(10));
    let notes = vec![note(100, 10, 64)];
    doc.execute(AddNotes { home, notes }).unwrap();
    assert_eq!(doc.content_end(), TickTime(110));
    doc.undo().unwrap();
    assert_eq!(doc.content_end(), TickTime(10));
    doc.redo().unwrap();
    assert_eq!(doc.content_end(), doc.project().content_end());
}

/// What is typed or pasted as a lyric is made to fit a note instead of
/// being refused.
#[test]
fn a_fitting_lyric_is_one_short_line_without_space_around_it() {
    let fitting = |text: &str| {
        let lyric = Lyric::fitting(text, text);
        lyric.check().unwrap();
        assert_eq!(lyric.text(), lyric.ipa());
        lyric.text().to_owned()
    };
    assert_eq!(fitting("Glo"), "Glo");
    assert_eq!(fitting("  a men \t"), "a men");
    assert_eq!(fitting("a\tb\nc\u{2028}d"), "a b c d");
    assert_eq!(fitting(" \n "), "");
    assert!(Lyric::fitting("\t", "").is_empty());
    assert_eq!(fitting(&"o".repeat(300)), "o".repeat(MAX_LYRIC_BYTES));
    // Cut between characters, and not to end in a space.
    let wide = fitting(&"ɔ".repeat(200));
    assert_eq!(wide, "ɔ".repeat(MAX_LYRIC_BYTES / 2));
    let odd = fitting(&format!("a{}", "ɔ".repeat(200)));
    assert_eq!(odd.len(), MAX_LYRIC_BYTES - 1);
    let spaced = fitting(&format!(
        "{} {}",
        "o".repeat(MAX_LYRIC_BYTES - 1),
        "o".repeat(9)
    ));
    assert_eq!(spaced, "o".repeat(MAX_LYRIC_BYTES - 1));
}

#[test]
fn a_lyric_is_edited_like_any_other_value_of_a_note() {
    let (mut doc, home) = doc_with_track(vec![note(0, 100, 60), note(200, 100, 62)]);
    let before = notes_of(&doc, home);
    let sung = Note {
        lyric: Lyric::new("Glo", "glɔ"),
        ..before[0].clone()
    };
    doc.execute(EditNotes {
        home,
        notes: vec![sung.clone()],
    })
    .unwrap();
    assert_eq!(notes_of(&doc, home), [sung.clone(), before[1].clone()]);
    doc.undo().unwrap();
    assert_eq!(notes_of(&doc, home), before);

    let long = Note {
        lyric: Lyric::new("o".repeat(MAX_LYRIC_BYTES + 1), ""),
        ..before[0].clone()
    };
    let refused = doc.execute(EditNotes {
        home,
        notes: vec![long],
    });
    assert!(refused.is_err());
    assert_eq!(notes_of(&doc, home), before);
}

/// What a file may say: notes in the order they are kept in, by start,
/// then key, then id.
#[test]
fn stored_notes_out_of_order_are_refused() {
    let project_of = |notes: Vec<Note>| {
        let mut project = Project::new("N");
        project.tracks.push(track(notes).into());
        project
    };
    // Two ids in their order: in each pair the note that comes first has
    // the larger one where something before the id decides.
    let mut ids = [note(0, 1, 0).id, note(0, 1, 0).id];
    ids.sort();
    let [small, large] = ids;
    let with = |id, start, key| Note {
        id,
        ..note(start, 10, key)
    };
    for (sorted, why) in [
        ([with(large, 0, 60), with(small, 5, 60)], "by start"),
        (
            [with(large, 0, 62), with(small, 5, 60)],
            "by start before key",
        ),
        ([with(large, 0, 60), with(small, 0, 62)], "then by key"),
        ([with(small, 0, 60), with(large, 0, 60)], "then by id"),
    ] {
        assert_eq!(project_of(sorted.to_vec()).validate(), Ok(()), "{why}");
        let [a, b] = sorted;
        let swapped = project_of(vec![b, a]);
        let refusal = format!("notes on track {} are not sorted", swapped.tracks[0].id);
        assert_eq!(
            swapped.validate(),
            Err(ModelError::Invalid(refusal)),
            "{why}"
        );
    }
}
