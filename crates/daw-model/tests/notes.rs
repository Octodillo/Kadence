//! Note commands and how they share undo steps.

use daw_core::time::TickTime;
use daw_model::commands::{AddNotes, AddTrack, EditNotes};
use daw_model::{Document, Note, NoteHome, Project, Track, TrackKind};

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
fn edits_of_added_notes_join_the_step_that_added_them() {
    let old = note(0, 10, 60);
    let (mut doc, home) = doc_with_track(vec![old.clone()]);
    let (a, b) = (note(100, 10, 64), note(100, 10, 67));
    let add = AddNotes {
        home,
        notes: vec![a.clone(), b.clone()],
    };
    doc.execute(add).unwrap();
    // A drag of one of them, in two moves.
    for length in [50, 80] {
        let notes = vec![resized(&a, length)];
        doc.execute(EditNotes { home, notes }).unwrap();
    }
    let after = vec![old.clone(), resized(&a, 80), b];
    assert_eq!(notes_of(&doc, home), after);
    assert_eq!(doc.history().undo_len(), 1);

    doc.undo().unwrap();
    assert_eq!(notes_of(&doc, home), [old]);
    doc.redo().unwrap();
    assert_eq!(
        notes_of(&doc, home),
        after,
        "redo adds them as they ended up"
    );
    doc.undo().unwrap();
    doc.redo().unwrap();
    assert_eq!(notes_of(&doc, home), after, "and again");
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
