//! Glue between the editing code and the project model.
//!
//! The piano roll edits copies of a home's notes with the [`crate::edit`]
//! operations, then turns the result into one undoable command with
//! [`NoteEdit`]. Everything here runs off the audio thread.

use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};

use daw_core::time::{SegmentTempoMap, TempoMap, TickTime, Timeline};
use daw_model::commands::{AddNotes, Batch, EditNotes, RemoveNotes};
use daw_model::{Command, HeardNote, Lyric, Note, NoteHome, NoteUid, Project, TempoData, TrackId};

use crate::edit;
use crate::grid::{Meter, MeterPoint};
use crate::note::{EditNote, NoteData};
use crate::sequence::{Sequence, compile, uid_from_u128};

impl EditNote for Note {
    fn data(&self) -> NoteData {
        NoteData {
            start: self.start,
            length: self.length,
            key: self.key,
            channel: self.channel,
            velocity: self.velocity,
            muted: self.muted,
        }
    }

    fn set_data(&mut self, d: NoteData) {
        self.start = d.start;
        self.length = d.length;
        self.key = d.key;
        self.channel = d.channel;
        self.velocity = d.velocity;
        self.muted = d.muted;
    }
}

/// A new model note with a fresh ID.
pub fn new_note(d: NoteData) -> Note {
    let mut n = Note::new(d.start, d.length, d.key, d.velocity);
    n.set_data(d);
    n
}

/// The player's uid for a model note.
pub fn note_uid(id: NoteUid) -> u64 {
    uid_from_u128(id.0.as_u128())
}

/// The grid's meter for the project's time signatures.
pub fn meter(tempo: &TempoData) -> Meter {
    Meter::new(tempo.meters.iter().map(|m| MeterPoint {
        tick: m.tick,
        numerator: m.numerator,
        denominator: m.denominator,
    }))
}

/// The project's tempo map and time signatures, for
/// `EngineController::set_timeline` and anything else that needs bars and
/// beats to agree with the engine's.
pub fn timeline(tempo: &TempoData) -> Timeline {
    Timeline::new(tempo_map(tempo), meter(tempo))
}

/// The tempo map for the project's tempo changes. Invalid points (a bpm
/// that is not positive and finite) are skipped.
pub fn tempo_map(tempo: &TempoData) -> SegmentTempoMap {
    let valid = |bpm: f64| bpm.is_finite() && bpm > 0.0;
    let first = tempo
        .tempos
        .iter()
        .find(|p| valid(p.bpm))
        .map_or(120.0, |p| p.bpm);
    let mut map = SegmentTempoMap::new(first);
    for p in tempo.tempos.iter().filter(|p| valid(p.bpm)) {
        map.set_tempo(p.tick, p.bpm, p.ramp);
    }
    map
}

/// The notes a track plays, its own and those of linked regions, each
/// under the name its player knows it by
/// ([`SeqNote::uid`](crate::sequence::SeqNote::uid)).
#[derive(Clone, Debug)]
pub struct Played(Vec<HeardNote>);

impl Played {
    /// Reads the notes `track` plays. This copies and sorts them all:
    /// read once and ask the result for everything.
    pub fn by(project: &Project, track: TrackId) -> Self {
        Self(project.heard_notes(track))
    }

    /// The notes, compiled for the track's player.
    pub fn compile(&self, tempo: &dyn TempoMap, sample_rate: f64) -> Sequence {
        let notes = self.0.iter().map(|h| (note_uid(h.note.id), h.note.data()));
        compile(notes, tempo, sample_rate)
    }

    /// What is sung (in IPA) of each note that has such words.
    pub fn lyrics(&self) -> impl Iterator<Item = (u64, &str)> {
        let named = self
            .0
            .iter()
            .map(|h| (note_uid(h.note.id), h.note.lyric.ipa()));
        named.filter(|(_, ipa)| !ipa.is_empty())
    }
}

/// Collects removals, edits and additions to one home's notes and builds
/// the single undoable command for them.
///
/// The command is a [`Batch`] with the given label, so it never merges
/// with the command before it. (A drag is one undo step because each of
/// its steps replaces the one before, see `daw_arrange::DragStep`.)
#[derive(Debug)]
pub struct NoteEdit {
    home: NoteHome,
    label: String,
    remove: Vec<NoteUid>,
    edit: Vec<Note>,
    /// Where each edited note is in `edit`.
    edited: HashMap<NoteUid, usize>,
    add: Vec<Note>,
    any_changed: bool,
}

impl NoteEdit {
    pub fn new(home: NoteHome, label: impl Into<String>) -> Self {
        Self {
            home,
            label: label.into(),
            remove: Vec::new(),
            edit: Vec::new(),
            edited: HashMap::new(),
            add: Vec::new(),
            any_changed: false,
        }
    }

    /// Records every note in `after` that differs from the note with the
    /// same ID in `before`. Notes not in
    /// `before` are ignored, and a note recorded before gets its new value.
    pub fn changed(mut self, before: &[Note], after: &[Note]) -> Self {
        let old: HashMap<NoteUid, &Note> = before.iter().map(|n| (n.id, n)).collect();
        for n in after {
            let Some(o) = old.get(&n.id) else { continue };
            let differs = *o != n;
            self.any_changed |= differs;
            if differs {
                match self.edited.entry(n.id) {
                    Entry::Occupied(at) => self.edit[*at.get()] = n.clone(),
                    Entry::Vacant(at) => {
                        at.insert(self.edit.len());
                        self.edit.push(n.clone());
                    }
                }
            }
        }
        self
    }

    pub fn remove_notes(mut self, ids: impl IntoIterator<Item = NoteUid>) -> Self {
        self.remove.extend(ids);
        self
    }

    /// Adds new notes, each with a fresh ID.
    pub fn add_notes(mut self, notes: impl IntoIterator<Item = NoteData>) -> Self {
        self.add.extend(notes.into_iter().map(new_note));
        self
    }

    /// Adds a copy of each of `notes`, `offset` ticks later and under a
    /// fresh ID, with all else the note holds: its lyric too.
    pub fn add_copies(mut self, notes: &[Note], offset: i64) -> Self {
        self.add.extend(notes.iter().map(|n| Note {
            id: NoteUid::new(),
            start: TickTime((n.start.0 + offset).max(0)),
            ..n.clone()
        }));
        self
    }

    /// The IDs the added notes will have, in order.
    pub fn added_ids(&self) -> Vec<NoteUid> {
        self.add.iter().map(|n| n.id).collect()
    }

    pub fn is_empty(&self) -> bool {
        self.remove.is_empty() && !self.any_changed && self.add.is_empty()
    }

    /// The command, or `None` when nothing changes.
    pub fn into_command(mut self) -> Option<Box<dyn Command>> {
        // An edited note that is also removed only needs removing.
        self.remove.sort();
        self.remove.dedup();
        if self.is_empty() {
            return None;
        }
        let removed = &self.remove;
        self.edit.retain(|n| removed.binary_search(&n.id).is_err());
        let mut parts: Vec<Box<dyn Command>> = Vec::new();
        if !self.remove.is_empty() {
            parts.push(Box::new(RemoveNotes::new(self.home, self.remove)));
        }
        if !self.edit.is_empty() {
            parts.push(Box::new(EditNotes {
                home: self.home,
                notes: self.edit,
            }));
        }
        if !self.add.is_empty() {
            parts.push(Box::new(AddNotes {
                home: self.home,
                notes: self.add,
            }));
        }
        if parts.is_empty() {
            return None;
        }
        Some(Box::new(Batch::new(self.label, parts)))
    }
}

/// Copies of the `notes` whose IDs are in `selected`, in the order given
/// (a home's notes come sorted).
pub fn selected_notes(notes: &[Note], selected: &[NoteUid]) -> Vec<Note> {
    let selected: HashSet<NoteUid> = selected.iter().copied().collect();
    notes
        .iter()
        .filter(|n| selected.contains(&n.id))
        .cloned()
        .collect()
}

/// Runs an in-place edit (quantize, transpose, velocity and so on) on the
/// selected notes and returns the command, or `None` if nothing changed.
pub fn edit_selection(
    home: NoteHome,
    notes: &[Note],
    selected: &[NoteUid],
    label: &str,
    op: impl FnOnce(&mut [Note]),
) -> Option<Box<dyn Command>> {
    let before = selected_notes(notes, selected);
    let mut after = before.clone();
    op(&mut after);
    NoteEdit::new(home, label)
        .changed(&before, &after)
        .into_command()
}

/// Deletes the selected notes.
pub fn delete_selection(home: NoteHome, selected: &[NoteUid]) -> Option<Box<dyn Command>> {
    NoteEdit::new(home, "Delete Notes")
        .remove_notes(selected.iter().copied())
        .into_command()
}

/// Splits every selected note that `at` (counted as the home's notes are)
/// falls inside. The first part is the note as it was, with its lyric; the
/// second is a new note without one.
pub fn split_selection(
    home: NoteHome,
    notes: &[Note],
    selected: &[NoteUid],
    at: TickTime,
) -> Option<Box<dyn Command>> {
    let before = selected_notes(notes, selected);
    let mut after = before.clone();
    let mut right = Vec::new();
    for n in &mut after {
        if let Some((l, r)) = edit::split(n.data(), at) {
            n.set_data(l);
            right.push(r);
        }
    }
    NoteEdit::new(home, "Split Notes")
        .changed(&before, &after)
        .add_notes(right)
        .into_command()
}

/// Glues touching or overlapping selected notes on the same key. The
/// first note of each run stays, with its own lyric; the lyrics of the
/// notes it takes in go with them.
pub fn glue_selection(
    home: NoteHome,
    notes: &[Note],
    selected: &[NoteUid],
    gap: i64,
) -> Option<Box<dyn Command>> {
    let before = selected_notes(notes, selected);
    let plan = edit::glue(&before, gap);
    let mut after = before.clone();
    for (i, d) in &plan.keep {
        after[*i].set_data(*d);
    }
    NoteEdit::new(home, "Glue Notes")
        .changed(&before, &after)
        .remove_notes(plan.remove.iter().map(|&i| before[i].id))
        .into_command()
}

/// Cuts selected notes short where the next one on the same key starts,
/// deleting notes left with nothing to play.
pub fn trim_overlaps_selection(
    home: NoteHome,
    notes: &[Note],
    selected: &[NoteUid],
) -> Option<Box<dyn Command>> {
    let before = selected_notes(notes, selected);
    let mut after = before.clone();
    let dead = edit::trim_overlaps(&mut after);
    NoteEdit::new(home, "Fix Overlaps")
        .changed(&before, &after)
        .remove_notes(dead.iter().map(|&i| before[i].id))
        .into_command()
}

/// Adds copies of the selected notes `offset` ticks later. Returns the
/// command and the copies' IDs, so the UI can select them.
pub fn duplicate_selection(
    home: NoteHome,
    notes: &[Note],
    selected: &[NoteUid],
    offset: i64,
) -> Option<(Box<dyn Command>, Vec<NoteUid>)> {
    let copied = selected_notes(notes, selected);
    adding(NoteEdit::new(home, "Duplicate Notes").add_copies(&copied, offset))
}

/// Adds copies of `notes`, which count from tick 0 as a clipboard's do,
/// `at` ticks into the home. `over` holds notes of the home, each once,
/// with a lyric it takes in the same step. Returns the command and the
/// copies' IDs.
pub fn paste_notes(
    home: NoteHome,
    notes: &[Note],
    at: TickTime,
    over: &[(&Note, &Lyric)],
) -> Option<(Box<dyn Command>, Vec<NoteUid>)> {
    let before: Vec<Note> = over.iter().map(|&(note, _)| note.clone()).collect();
    let mut after = before.clone();
    for (note, &(_, lyric)) in after.iter_mut().zip(over) {
        note.lyric = lyric.clone();
    }
    let edit = NoteEdit::new(home, "Paste Notes").changed(&before, &after);
    adding(edit.add_copies(notes, at.0))
}

/// Deletes the selected notes, as the edit a cut is.
pub fn cut_selection(home: NoteHome, selected: &[NoteUid]) -> Option<Box<dyn Command>> {
    NoteEdit::new(home, "Cut Notes")
        .remove_notes(selected.iter().copied())
        .into_command()
}

/// The command of an edit that adds notes, and the IDs they will have.
fn adding(edit: NoteEdit) -> Option<(Box<dyn Command>, Vec<NoteUid>)> {
    let ids = edit.added_ids();
    edit.into_command().map(|c| (c, ids))
}

/// Adds a recorded take, timed as the home's notes are (see
/// [`take_notes`](crate::record::take_notes)), beside the notes the home
/// already has.
pub fn take_command(home: NoteHome, take: Vec<NoteData>) -> Option<Box<dyn Command>> {
    NoteEdit::new(home, "Record Notes")
        .add_notes(take)
        .into_command()
}

#[cfg(test)]
mod tests {
    use super::*;
    use daw_core::time::PPQ;
    use daw_model::commands::AddTrack;
    use daw_model::{Document, Lyric, Project, TrackKind};

    use crate::edit::{Quantize, Snap};
    use crate::grid::Grid;

    fn doc_with_track(mut notes: Vec<Note>) -> (Document, NoteHome) {
        notes.sort_by_key(|n| (n.start, n.key, n.id));
        let mut doc = Document::new(Project::new("test"));
        let mut track = daw_model::Track::new(TrackKind::Instrument, "keys");
        track.notes = notes.into();
        let home = NoteHome::Track(track.id);
        doc.execute(AddTrack::new(0, track)).unwrap();
        (doc, home)
    }

    fn stored(doc: &Document, home: NoteHome) -> Vec<Note> {
        doc.project().notes(home).unwrap().to_vec()
    }

    fn notes(doc: &Document, home: NoteHome) -> Vec<NoteData> {
        stored(doc, home).iter().map(|n| n.data()).collect()
    }

    fn n(start: i64, len: i64, key: u8) -> Note {
        new_note(NoteData::new(start, len, key, 0.8))
    }

    #[test]
    fn timeline_has_the_project_tempo_and_meter() {
        let mut data = TempoData::default();
        data.tempos[0].bpm = 90.0;
        data.meters[0].numerator = 7;
        data.meters[0].denominator = 8;
        let tl = timeline(&data);
        let p = tl.position(daw_core::time::SampleTime(48_000), 48_000.0);
        assert_eq!(p.beats, 1.5);
        assert_eq!((p.numerator, p.denominator), (7, 8));
        assert_eq!(tl.bpm_at(daw_core::time::SampleTime(0), 48_000.0), 90.0);
    }

    #[test]
    fn quantize_is_one_undo_step() {
        let a = n(10, 100, 60);
        let b = n(250, 100, 62);
        let ids = [a.id, b.id];
        let (mut doc, home) = doc_with_track(vec![a, b]);
        let before = notes(&doc, home);
        let grid = Grid::note(16);
        let meter = meter(&doc.project().tempo);
        let snap = Snap::new(&grid, &meter, TickTime(PPQ));
        let now = stored(&doc, home);
        let cmd = edit_selection(home, &now, &ids, "Quantize", |ns| {
            edit::quantize(ns, &snap, Quantize::default())
        })
        .unwrap();
        doc.execute_boxed(cmd).unwrap();
        let starts: Vec<i64> = notes(&doc, home).iter().map(|n| n.start.0).collect();
        assert_eq!(starts, [0, 240]);
        doc.undo().unwrap();
        assert_eq!(notes(&doc, home), before);
        // Nothing to change: no command.
        let now = stored(&doc, home);
        assert!(edit_selection(home, &now, &ids, "Nothing", |_| {}).is_none());
    }

    #[test]
    fn separate_edits_undo_separately_with_their_label() {
        let a = n(0, 100, 60);
        let id = a.id;
        let (mut doc, home) = doc_with_track(vec![a]);
        let now = stored(&doc, home);
        let cmd = edit_selection(home, &now, &[id], "Transpose", |ns| {
            edit::transpose(ns, 2);
        });
        doc.execute_boxed(cmd.unwrap()).unwrap();
        assert_eq!(doc.history().undo_label().as_deref(), Some("Transpose"));
        let now = stored(&doc, home);
        let cmd = edit_selection(home, &now, &[id], "Velocity", |ns| {
            edit::set_velocity(ns, 0.3)
        });
        doc.execute_boxed(cmd.unwrap()).unwrap();
        doc.undo().unwrap();
        let after = &notes(&doc, home)[0];
        assert_eq!((after.key, after.velocity), (62, 0.8));
    }

    #[test]
    fn split_glue_duplicate_delete() {
        let a = n(0, 200, 60);
        let id = a.id;
        let (mut doc, home) = doc_with_track(vec![a]);
        let now = stored(&doc, home);
        doc.execute_boxed(split_selection(home, &now, &[id], TickTime(50)).unwrap())
            .unwrap();
        let spans: Vec<(i64, i64)> = notes(&doc, home)
            .iter()
            .map(|n| (n.start.0, n.length.0))
            .collect();
        assert_eq!(spans, [(0, 50), (50, 150)]);

        let now = stored(&doc, home);
        let all: Vec<NoteUid> = now.iter().map(|n| n.id).collect();
        doc.execute_boxed(glue_selection(home, &now, &all, 0).unwrap())
            .unwrap();
        let now = stored(&doc, home);
        assert_eq!(now.len(), 1);
        assert_eq!((now[0].id, now[0].length.0), (id, 200));

        let (cmd, copies) = duplicate_selection(home, &now, &[id], 200).unwrap();
        doc.execute_boxed(cmd).unwrap();
        assert_eq!(notes(&doc, home).len(), 2);
        assert_eq!(copies.len(), 1);
        doc.execute_boxed(delete_selection(home, &copies).unwrap())
            .unwrap();
        assert_eq!(notes(&doc, home).len(), 1);
        // Undo all four edits.
        for _ in 0..4 {
            doc.undo().unwrap();
        }
        assert_eq!(notes(&doc, home), [NoteData::new(0, 200, 60, 0.8)]);
    }

    /// The lyrics of the stored notes, in their order.
    fn lyrics(doc: &Document, home: NoteHome) -> Vec<Lyric> {
        stored(doc, home).into_iter().map(|n| n.lyric).collect()
    }

    fn sung(start: i64, len: i64, key: u8, text: &str) -> Note {
        Note {
            lyric: Lyric::new(text, text),
            ..n(start, len, key)
        }
    }

    #[test]
    fn copies_of_a_note_have_its_lyric_and_all_else_it_holds() {
        let mut a = sung(100, 100, 60, "Glo");
        a.muted = true;
        a.channel = 3;
        let id = a.id;
        let (mut doc, home) = doc_with_track(vec![a.clone()]);
        let now = stored(&doc, home);
        let (cmd, copies) = duplicate_selection(home, &now, &[id], 200).unwrap();
        doc.execute_boxed(cmd).unwrap();
        // What a clipboard holds counts from tick 0.
        let held = Note {
            start: TickTime(0),
            ..a.clone()
        };
        let (cmd, pasted) = paste_notes(home, &[held], TickTime(700), &[]).unwrap();
        doc.execute_boxed(cmd).unwrap();
        let expected = [(id, 100), (copies[0], 300), (pasted[0], 700)].map(|(id, start)| Note {
            id,
            start: TickTime(start),
            ..a.clone()
        });
        assert_eq!(stored(&doc, home), expected);
        assert!(id != copies[0] && id != pasted[0] && copies[0] != pasted[0]);
    }

    #[test]
    fn a_paste_can_give_notes_of_the_home_a_lyric_in_its_step() {
        let (a, b) = (sung(0, 100, 60, "Glo"), sung(100, 100, 62, "ri"));
        let (mut doc, home) = doc_with_track(vec![a.clone(), b.clone()]);
        let lyric = Lyric::new("a", "ɑ");
        let held = sung(0, 100, 64, "");
        let (cmd, pasted) = paste_notes(home, &[held], TickTime(300), &[(&b, &lyric)]).unwrap();
        doc.execute_boxed(cmd).unwrap();
        let now = stored(&doc, home);
        assert_eq!(now.len(), 3);
        assert_eq!(now[0], a);
        assert_eq!(now[1], Note { lyric, ..b.clone() });
        assert_eq!(now[2].id, pasted[0]);
        doc.undo().unwrap();
        assert_eq!(stored(&doc, home), [a, b.clone()]);
        // A lyric the note has already is no edit.
        assert!(paste_notes(home, &[], TickTime(0), &[(&b, &b.lyric)]).is_none());
    }

    #[test]
    fn a_syllable_starts_once_when_notes_are_split_and_glued() {
        let a = sung(0, 200, 60, "Glo");
        let b = sung(200, 100, 60, "ri");
        let (mut doc, home) = doc_with_track(vec![a.clone(), b.clone()]);
        let now = stored(&doc, home);
        doc.execute_boxed(split_selection(home, &now, &[a.id], TickTime(50)).unwrap())
            .unwrap();
        let glo = Lyric::new("Glo", "Glo");
        let ri = Lyric::new("ri", "ri");
        assert_eq!(lyrics(&doc, home), [glo.clone(), Lyric::default(), ri]);

        let now = stored(&doc, home);
        let all: Vec<NoteUid> = now.iter().map(|n| n.id).collect();
        doc.execute_boxed(glue_selection(home, &now, &all, 0).unwrap())
            .unwrap();
        assert_eq!(lyrics(&doc, home), [glo]);
        assert_eq!(stored(&doc, home)[0].length.0, 300);
    }

    #[test]
    fn an_edit_of_notes_in_place_leaves_their_lyrics() {
        let a = sung(10, 100, 60, "Glo");
        let b = sung(250, 100, 62, "ri");
        let ids = [a.id, b.id];
        let (mut doc, home) = doc_with_track(vec![a, b]);
        let before = lyrics(&doc, home);
        let grid = Grid::note(16);
        let meter = meter(&doc.project().tempo);
        let snap = Snap::new(&grid, &meter, TickTime(PPQ));
        let mut step = |label: &'static str, op: &dyn Fn(&mut [Note])| {
            let now = stored(&doc, home);
            let cmd = edit_selection(home, &now, &ids, label, |ns| op(ns)).unwrap();
            doc.execute_boxed(cmd).unwrap();
        };
        step("Quantize", &|ns| {
            edit::quantize(ns, &snap, Quantize::default())
        });
        step("Transpose", &|ns| {
            edit::transpose(ns, 2);
        });
        step("Reverse", &|ns| edit::reverse(ns));
        // Reversed in time, each note still has its own syllable.
        let mut after = stored(&doc, home);
        after.sort_by_key(|n| ids.iter().position(|id| *id == n.id));
        let after: Vec<Lyric> = after.into_iter().map(|n| n.lyric).collect();
        assert_eq!(after, before);
        assert_eq!(stored(&doc, home)[0].key, 64);
    }

    #[test]
    fn overlaps_and_takes() {
        let a = n(0, 300, 60);
        let b = n(100, 100, 60);
        let c = n(100, 50, 60);
        let ids = [a.id, b.id, c.id];
        let (mut doc, home) = doc_with_track(vec![a, b, c]);
        let now = stored(&doc, home);
        doc.execute_boxed(trim_overlaps_selection(home, &now, &ids).unwrap())
            .unwrap();
        assert_eq!(notes(&doc, home).len(), 2);
        assert!(
            notes(&doc, home)
                .iter()
                .all(|n| n.end().0 <= 100 || n.start.0 >= 100)
        );

        // A take is added to what the track has, in one undo step.
        let take = vec![NoteData::new(120, 30, 64, 0.5)];
        doc.execute_boxed(take_command(home, take).unwrap())
            .unwrap();
        let keys: Vec<u8> = notes(&doc, home).iter().map(|n| n.key).collect();
        assert_eq!(keys, [60, 60, 64]);
        doc.undo().unwrap();
        assert_eq!(notes(&doc, home).len(), 2);
        assert!(take_command(home, Vec::new()).is_none());
    }

    #[test]
    fn a_note_changed_twice_is_edited_once_with_its_last_value() {
        let (a, b) = (n(0, 100, 60), n(200, 100, 62));
        let (mut doc, home) = doc_with_track(vec![a.clone(), b.clone()]);
        let before = [a, b];
        let mut first = before.clone();
        edit::nudge(&mut first, 10);
        let mut second = before.clone();
        edit::nudge(&mut second[..1], 30);
        let cmd = NoteEdit::new(home, "x")
            .changed(&before, &first)
            .changed(&before, &second)
            .into_command()
            .unwrap();
        doc.execute_boxed(cmd).unwrap();
        let starts: Vec<i64> = notes(&doc, home).iter().map(|n| n.start.0).collect();
        assert_eq!(starts, [30, 210]);
    }

    #[test]
    fn selected_notes_come_in_stored_order() {
        let (doc, home) = doc_with_track(vec![n(0, 10, 60), n(100, 10, 62), n(200, 10, 64)]);
        let now = stored(&doc, home);
        let ids = [now[2].id, now[0].id, NoteUid::new()];
        let keys: Vec<u8> = selected_notes(&now, &ids).iter().map(|n| n.key).collect();
        assert_eq!(keys, [60, 64]);
    }

    #[test]
    fn edit_and_remove_of_the_same_note_only_removes() {
        let a = n(0, 100, 60);
        let (mut doc, home) = doc_with_track(vec![a.clone()]);
        let mut moved = a.clone();
        moved.start = TickTime(10);
        let cmd = NoteEdit::new(home, "x")
            .changed(std::slice::from_ref(&a), &[moved])
            .remove_notes([a.id])
            .into_command()
            .unwrap();
        doc.execute_boxed(cmd).unwrap();
        assert!(notes(&doc, home).is_empty());
    }

    #[test]
    fn the_lyrics_of_a_track_are_those_that_are_sung_under_the_names_its_player_uses() {
        let mut sung = n(0, PPQ, 60);
        sung.lyric = Lyric::new("Glo", "glɔ");
        let mut shown = n(PPQ, PPQ, 62);
        shown.lyric = Lyric::new("ri", "");
        let plain = n(2 * PPQ, PPQ, 64);
        let (mut doc, _) = doc_with_track(vec![sung.clone(), shown, plain]);
        let snap = doc.snapshot();
        let track = snap.project().tracks[0].id;
        let played = Played::by(snap.project(), track);
        let lyrics: Vec<_> = played.lyrics().collect();
        assert_eq!(lyrics, [(note_uid(sung.id), "glɔ")]);
        // The name is the one the compiled note is announced with.
        let seq = played.compile(&tempo_map(&snap.tempo), 48_000.0);
        assert_eq!(seq.notes()[0].uid, lyrics[0].0);
    }

    #[test]
    fn compile_and_tempo_from_the_model() {
        let (mut doc, home) = doc_with_track(vec![n(PPQ, PPQ, 60)]);
        let mut tempo = doc.project().tempo.clone();
        tempo.tempos[0].bpm = 60.0;
        let map = tempo_map(&tempo);
        let snap = doc.snapshot();
        let track = snap.project().tracks[0].id;
        let seq = Played::by(snap.project(), track).compile(&map, 48_000.0);
        // The note starts on beat 2: one second at 60 bpm.
        assert_eq!(seq.notes()[0].start.0, 48_000);
        assert_eq!(seq.notes()[0].end.0, 96_000);
        let id = stored(&doc, home)[0].id;
        assert_eq!(seq.notes()[0].uid, note_uid(id));
        assert_eq!(meter(&tempo).bar_at(TickTime(4 * PPQ)).index, 1);
    }
}
