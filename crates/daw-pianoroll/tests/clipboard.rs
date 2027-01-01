//! Copy, cut and paste in the piano roll: notes of one instrument or
//! several, a time range, and points of the lanes under the notes.

use daw_arrange::{Outcome, PasteRefusal, Snap};
use daw_core::time::SampleTime;
use daw_core::time::{PPQ, TickTime};
use daw_midi::NoteData;
use daw_midi::grid::Grid;
use daw_midi::model::{NoteEdit, new_note};
use daw_model::clipboard::{Clipboard, Content};
use daw_model::commands::{AddLane, AddTrack, RemoveTrack, SetTrack, TrackField};
use daw_model::{
    AutomationLane, AutomationPoint, AutomationTarget, Clip, Document, LaneId, Note, NoteHome,
    NoteUid, NoteView, Project, Track, TrackId, TrackKind,
};
use daw_pianoroll::PianoRoll;

const Q: i64 = PPQ;

struct Rig {
    doc: Document,
    pr: PianoRoll,
    /// The current instrument, and another without notes.
    keys: TrackId,
    next: TrackId,
    pan: LaneId,
}

impl Rig {
    /// The current instrument holds `notes`, timed from beat 1 of the song
    /// as the tests count; it has a pan lane with `points`. Sixteenth-note
    /// snapping.
    fn new(notes: &[NoteData], points: &[(i64, f64)]) -> Self {
        let mut doc = Document::new(Project::new("t"));
        let mut notes: Vec<Note> = notes.iter().copied().map(new_note).collect();
        notes.sort_by_key(|n| (n.start, n.key, n.id));
        for n in &mut notes {
            n.start.0 += Q;
        }
        let mut keys = Track::new(TrackKind::Instrument, "keys");
        keys.notes = notes.into();
        let next = Track::new(TrackKind::Instrument, "bass");
        let (tid, next_id) = (keys.id, next.id);
        doc.execute(AddTrack::new(0, keys)).unwrap();
        doc.execute(AddTrack::new(1, next)).unwrap();
        let mut lane = AutomationLane::new(AutomationTarget::Pan);
        lane.points = points
            .iter()
            .map(|&(tick, value)| AutomationPoint::new(TickTime(tick), value))
            .collect();
        let pan = lane.id;
        doc.execute(AddLane { track: tid, lane }).unwrap();
        doc.seal();
        let mut pr = PianoRoll::new();
        pr.snap = Snap::Fixed(Grid::note(16));
        pr.resize(800.0, 600.0);
        pr.open(doc.project(), tid, TickTime(Q));
        pr.sync(doc.project(), None);
        Self {
            doc,
            pr,
            keys: tid,
            next: next_id,
            pan,
        }
    }

    /// The notes of `track` as (start, length, key), in stored order, with
    /// the start counted from beat 1.
    fn notes_of(&self, track: TrackId) -> Vec<(i64, i64, u8)> {
        let notes = self.doc.project().track(track).unwrap().notes.iter();
        notes.map(|n| (n.start.0 - Q, n.length.0, n.key)).collect()
    }

    fn notes(&self) -> Vec<(i64, i64, u8)> {
        self.notes_of(self.keys)
    }

    fn ids(&self) -> Vec<NoteUid> {
        self.pr
            .notes(self.doc.project())
            .iter()
            .map(|n| n.id)
            .collect()
    }

    fn select_all(&mut self) {
        self.pr.select_all(&mut self.doc);
    }

    fn points(&self) -> Vec<(i64, f64)> {
        let p = self.doc.project();
        let (track, index) = p.lane_location(self.pan).unwrap();
        let points = &p.track(track).unwrap().automation[index].points;
        points.iter().map(|p| (p.tick.0, p.value)).collect()
    }

    fn paste(&mut self, clipboard: &Clipboard, at: i64) -> Result<Outcome, PasteRefusal> {
        self.pr.paste(&mut self.doc, clipboard, TickTime(at))
    }

    fn undo_label(&self) -> Option<String> {
        self.doc.history().undo_label()
    }
}

fn two_notes() -> [NoteData; 2] {
    let mut soft = NoteData::new(Q / 2, Q / 4, 64, 0.3);
    soft.channel = 9;
    [NoteData::new(0, Q / 2, 60, 0.8), soft]
}

#[test]
fn copied_notes_paste_at_the_playhead() {
    let mut r = Rig::new(&two_notes(), &[]);
    r.select_all();
    let originals = r.ids();
    let clipboard = r.pr.copy(r.doc.project()).expect("notes are selected");
    assert_eq!(clipboard.span(), TickTime(3 * Q / 4));
    assert!(!r.doc.history().can_undo() || r.undo_label().is_some());
    let steps = r.doc.history().undo_len();

    // The clip starts at beat 1, so beat 3 on the timeline is two beats in.
    let at = 3 * Q;
    assert_eq!(
        r.pr.can_paste(r.doc.project(), &clipboard, TickTime(at)),
        Ok(())
    );
    let o = r.paste(&clipboard, at).unwrap();
    assert!(o.document);
    assert_eq!(o.locate, Some(TickTime(at + 3 * Q / 4)));
    assert_eq!(
        r.notes(),
        [
            (0, Q / 2, 60),
            (Q / 2, Q / 4, 64),
            (2 * Q, Q / 2, 60),
            (2 * Q + Q / 2, Q / 4, 64)
        ]
    );
    // The copies are selected, as new notes that kept everything else.
    assert_eq!(r.pr.selection.len(), 2);
    assert!(originals.iter().all(|id| !r.pr.selection.contains(id)));
    let pasted = r.pr.selected_data(r.doc.project());
    assert_eq!((pasted[1].channel, pasted[1].velocity), (9, 0.3));

    assert_eq!(r.doc.history().undo_len(), steps + 1);
    assert_eq!(r.undo_label().as_deref(), Some("Paste Notes"));
    r.doc.undo().unwrap();
    assert_eq!(r.notes().len(), 2);
    r.doc.redo().unwrap();
    assert_eq!(r.notes().len(), 4);
    r.doc.project().validate().unwrap();
}

#[test]
fn notes_paste_onto_another_instrument_and_through_the_system_clipboard() {
    let mut r = Rig::new(&two_notes(), &[]);
    r.select_all();
    let copied = r.pr.copy(r.doc.project()).unwrap();
    let clipboard = Clipboard::from_json(&copied.to_json(None).unwrap()).unwrap();
    assert_eq!(clipboard, copied);

    r.pr.show(r.doc.project(), r.next);
    // Far along the song: the lane has no end.
    r.paste(&clipboard, 400 * Q).unwrap();
    let at = 399 * Q;
    assert_eq!(
        r.notes_of(r.next),
        [(at, Q / 2, 60), (at + Q / 2, Q / 4, 64)]
    );
    assert_eq!(r.notes_of(r.keys).len(), 2);
    r.doc.project().validate().unwrap();
}

#[test]
fn pasting_again_where_the_playhead_went_follows_on() {
    let mut r = Rig::new(&two_notes(), &[]);
    r.select_all();
    let clipboard = r.pr.copy(r.doc.project()).unwrap();
    let first = r.paste(&clipboard, 3 * Q).unwrap();
    let next = first.locate.unwrap();
    assert_eq!(next, TickTime(3 * Q + 3 * Q / 4));
    assert_eq!(r.pr.can_paste(r.doc.project(), &clipboard, next), Ok(()));
    r.paste(&clipboard, next.0).unwrap();
    assert_eq!(r.notes().len(), 6);
    assert_eq!(r.notes()[4], (2 * Q + 3 * Q / 4, Q / 2, 60));

    // Pasted over notes already there, the copies lie beside them: one
    // step that undo takes back whole.
    r.paste(&clipboard, Q).unwrap();
    assert_eq!(r.notes()[..2], [(0, Q / 2, 60), (0, Q / 2, 60)]);
    r.doc.project().validate().unwrap();
    r.doc.undo().unwrap();
    assert_eq!(r.notes().len(), 6);
}

#[test]
fn notes_need_an_instrument_and_a_place_in_the_song() {
    let mut r = Rig::new(&two_notes(), &[]);
    r.select_all();
    let clipboard = r.pr.copy(r.doc.project()).unwrap();
    let before = r.doc.project().clone();
    let steps = r.doc.history().undo_len();

    // Before the start of the song.
    assert_eq!(
        r.pr.can_paste(r.doc.project(), &clipboard, TickTime(-1)),
        Err(PasteRefusal::BeforeStart)
    );
    assert_eq!(r.paste(&clipboard, -1), Err(PasteRefusal::BeforeStart));
    // Clips belong in the arrange view.
    let clip = Clip::new("take", TickTime(0), TickTime(Q), "take.wav", SampleTime(0));
    let clips = Clipboard::clips([(0, clip)]).unwrap();
    assert_eq!(r.paste(&clips, 2 * Q), Err(PasteRefusal::NotForThisView));

    r.pr = PianoRoll::new();
    assert_eq!(r.paste(&clipboard, 2 * Q), Err(PasteRefusal::NoInstrument));
    assert_eq!(r.pr.copy(r.doc.project()), None);

    assert_eq!(*r.doc.project(), before);
    assert_eq!(r.doc.history().undo_len(), steps);
}

#[test]
fn cut_takes_the_notes_and_pastes_them_back() {
    let mut r = Rig::new(&two_notes(), &[]);
    let first = r.ids()[0];
    r.pr.selection.insert(first);
    let (clipboard, o) = r.pr.cut(&mut r.doc);
    let clipboard = clipboard.expect("a note was cut");
    assert!(o.document);
    assert_eq!(r.notes(), [(Q / 2, Q / 4, 64)]);
    assert!(r.pr.selection.is_empty());
    assert_eq!(r.undo_label().as_deref(), Some("Cut Notes"));

    // Nothing is selected now: nothing to cut or copy.
    let steps = r.doc.history().undo_len();
    assert_eq!(r.pr.cut(&mut r.doc), (None, Outcome::default()));
    assert_eq!(r.pr.copy(r.doc.project()), None);
    assert_eq!(r.doc.history().undo_len(), steps);

    r.paste(&clipboard, 4 * Q).unwrap();
    assert_eq!(r.notes(), [(Q / 2, Q / 4, 64), (3 * Q, Q / 2, 60)]);
    // The cut and the paste are a step each.
    r.doc.undo().unwrap();
    r.doc.undo().unwrap();
    assert_eq!(r.notes().len(), 2);
    assert_eq!(r.ids()[0], first);
}

#[test]
fn duplicate_still_follows_the_selection_on_the_grid() {
    let mut r = Rig::new(&two_notes(), &[]);
    r.select_all();
    let o = r.pr.duplicate(&mut r.doc);
    assert!(o.document);
    // The two notes span three quarters of a beat, which is on the grid.
    assert_eq!(
        r.notes()[2..],
        [(3 * Q / 4, Q / 2, 60), (5 * Q / 4, Q / 4, 64)]
    );
    assert_eq!(r.pr.selection.len(), 2);
    assert_eq!(r.undo_label().as_deref(), Some("Duplicate Notes"));
    r.doc.undo().unwrap();
    assert_eq!(r.notes().len(), 2);
}

#[test]
fn selected_points_come_before_the_notes() {
    let mut r = Rig::new(&two_notes(), &[(0, -1.0), (Q, 0.5), (4 * Q, 1.0)]);
    r.pr.lanes.select_point(r.doc.project(), r.pan, 1);
    let clipboard = r.pr.copy(r.doc.project()).expect("a point is selected");
    assert!(matches!(clipboard.content(), Content::Points(p) if p.points.len() == 1));

    // Pasted on the lane it came from, over the point already there.
    assert_eq!(
        r.pr.can_paste(r.doc.project(), &clipboard, TickTime(0)),
        Ok(())
    );
    let o = r.paste(&clipboard, 4 * Q).unwrap();
    // A grid step (a sixteenth) past the pasted point.
    assert_eq!(o.locate, Some(TickTime(4 * Q + Q / 4)));
    assert_eq!(r.points(), [(0, -1.0), (Q, 0.5), (4 * Q, 0.5)]);
    assert_eq!(r.undo_label().as_deref(), Some("Paste Automation"));
    assert_eq!(r.notes().len(), 2);

    // Cut takes the pasted point, which is the selected one.
    let (cut, _) = r.pr.cut(&mut r.doc);
    assert!(cut.is_some());
    assert_eq!(r.points(), [(0, -1.0), (Q, 0.5)]);

    // Duplicate repeats a point one grid step (a sixteenth) on.
    r.pr.lanes.select_point(r.doc.project(), r.pan, 1);
    r.pr.duplicate(&mut r.doc);
    assert_eq!(r.points(), [(0, -1.0), (Q, 0.5), (Q + Q / 4, 0.5)]);
    assert_eq!(r.notes().len(), 2);

    // With the lanes hidden there is no lane to paste on.
    r.pr.lanes_shown = false;
    assert_eq!(r.paste(&clipboard, 0), Err(PasteRefusal::NoLane));
    r.pr.lanes_shown = true;
    // Undoing what was done on the lane leaves it the paste target.
    r.doc.undo().unwrap();
    r.pr.sync(r.doc.project(), None);
    assert_eq!(
        r.pr.can_paste(r.doc.project(), &clipboard, TickTime(0)),
        Ok(())
    );
    assert_eq!(r.paste(&clipboard, -1), Err(PasteRefusal::BeforeStart));
}

#[test]
fn pasting_notes_leaves_the_points_and_pasting_points_the_notes() {
    let mut r = Rig::new(&two_notes(), &[(0, 0.0)]);
    r.select_all();
    let notes = r.pr.copy(r.doc.project()).unwrap();
    r.pr.lanes.select_point(r.doc.project(), r.pan, 0);
    let points = r.pr.copy(r.doc.project()).unwrap();

    r.paste(&notes, 3 * Q).unwrap();
    assert!(!r.pr.lanes.points_selected(r.doc.project()));
    assert_eq!(r.pr.selection.len(), 2);

    r.pr.lanes.focus(r.pan);
    r.paste(&points, 2 * Q).unwrap();
    assert!(r.pr.selection.is_empty());
    assert!(r.pr.lanes.points_selected(r.doc.project()));
}

/// Keys with a note on beats 2 and 3 of the song, and bass with one on
/// beat 3: all selected.
fn two_instruments() -> Rig {
    let mut r = Rig::new(
        &[NoteData::new(0, Q, 60, 0.8), NoteData::new(Q, Q, 64, 0.8)],
        &[],
    );
    let bass = NoteEdit::new(NoteHome::Track(r.next), "Add Note")
        .add_notes([NoteData::new(2 * Q, Q, 40, 0.8)])
        .into_command();
    r.doc.execute_boxed(bass.unwrap()).unwrap();
    r.doc.seal();
    r.pr.sync(r.doc.project(), None);
    r.select_all();
    assert_eq!(r.pr.selection.len(), 3);
    r
}

#[test]
fn notes_of_several_instruments_go_back_each_to_its_own() {
    let mut r = two_instruments();
    let clipboard = r.pr.copy(r.doc.project()).unwrap();
    let Content::Notes(set) = clipboard.content() else {
        panic!("notes");
    };
    let names: Vec<&str> = set.instruments.iter().map(|i| i.name.as_str()).collect();
    assert_eq!(names, ["keys", "bass"]);
    let steps = r.doc.history().undo_len();

    r.paste(&clipboard, 9 * Q).unwrap();
    assert_eq!(r.notes_of(r.keys)[2..], [(8 * Q, Q, 60), (9 * Q, Q, 64)]);
    assert_eq!(r.notes_of(r.next), [(Q, Q, 40), (9 * Q, Q, 40)]);
    assert_eq!(r.pr.selection.len(), 3);
    // One step, whatever the number of instruments.
    assert_eq!(r.doc.history().undo_len(), steps + 1);
    assert_eq!(r.undo_label().as_deref(), Some("Paste Notes"));
    r.doc.undo().unwrap();
    assert_eq!(r.notes_of(r.next).len(), 1);
    r.pr.sync(r.doc.project(), None);

    // A hidden instrument takes its notes too, and shows them.
    r.pr.set_note_view(&mut r.doc, r.next, NoteView::Hidden);
    r.paste(&clipboard, 9 * Q).unwrap();
    assert_eq!(r.pr.note_view(r.next), NoteView::Shown);
    assert_eq!(r.pr.selection.len(), 3);
    r.pr.sync(r.doc.project(), None);
    assert_eq!(r.pr.selection.len(), 3);
    r.doc.project().validate().unwrap();
}

#[test]
fn a_missing_instrument_refuses_the_whole_paste_unless_one_has_its_name() {
    let mut r = two_instruments();
    let clipboard = r.pr.copy(r.doc.project()).unwrap();
    let bass = r.doc.project().track(r.next).unwrap().clone();
    r.doc.execute(RemoveTrack::new(r.next)).unwrap();
    r.pr.sync(r.doc.project(), None);
    let before = r.notes_of(r.keys);
    let missing = PasteRefusal::NoSuchInstrument("bass".into());
    assert_eq!(
        r.pr.can_paste(r.doc.project(), &clipboard, TickTime(9 * Q)),
        Err(missing.clone())
    );
    assert_eq!(r.paste(&clipboard, 9 * Q), Err(missing));
    assert_eq!(r.notes_of(r.keys), before);

    // Another project's instrument of that name takes them.
    let mut namesake = Track::new(TrackKind::Instrument, "bass");
    namesake.notes = Default::default();
    let id = namesake.id;
    assert_ne!(id, bass.id);
    r.doc.execute(AddTrack::new(1, namesake)).unwrap();
    r.pr.sync(r.doc.project(), None);
    r.paste(&clipboard, 9 * Q).unwrap();
    assert_eq!(r.notes_of(id), [(9 * Q, Q, 40)]);
}

#[test]
fn a_time_range_is_copied_with_its_length_and_pasted_as_a_range() {
    let mut r = two_instruments();
    // The first bar of the song; keys' first note is a beat into it.
    let (from, to) = (TickTime(0), TickTime(4 * Q));
    r.pr.select_time_range(&mut r.doc, from, to);
    assert_eq!(r.pr.selection.len(), 3);
    let clipboard = r.pr.copy(r.doc.project()).unwrap();
    // As long as the stretch, not as the notes in it.
    assert_eq!(clipboard.span(), TickTime(4 * Q));

    let o = r.paste(&clipboard, 9 * Q).unwrap();
    // The notes keep their place in the stretch: keys' first is a beat
    // into it, bass' one two.
    assert_eq!(r.notes_of(r.keys)[2..], [(9 * Q, Q, 60), (10 * Q, Q, 64)]);
    assert_eq!(r.notes_of(r.next)[1], (10 * Q, Q, 40));
    assert_eq!(o.locate, Some(TickTime(13 * Q)));
    assert_eq!(r.pr.time_range(), Some((TickTime(9 * Q), TickTime(13 * Q))));
    assert_eq!(r.pr.selection.len(), 3);

    // Cut empties the stretch and keeps it.
    let (cut, o) = r.pr.cut(&mut r.doc);
    assert!(o.document);
    assert_eq!(cut.unwrap().span(), TickTime(4 * Q));
    assert_eq!(r.notes_of(r.keys).len(), 2);
    assert_eq!(r.pr.time_range(), Some((TickTime(9 * Q), TickTime(13 * Q))));
    assert_eq!(r.undo_label().as_deref(), Some("Cut Notes"));
}

/// Names need not be unique, and each copied instrument still gets a
/// track of its own.
#[test]
fn instruments_of_one_name_each_take_a_track_of_their_own() {
    let mut r = two_instruments();
    let rename = |r: &mut Rig, track: TrackId| {
        let name = TrackField::Name("pad".into());
        r.doc.execute(SetTrack::new(track, name)).unwrap();
    };
    let (keys, bass) = (r.keys, r.next);
    rename(&mut r, keys);
    rename(&mut r, bass);
    r.pr.sync(r.doc.project(), None);
    let copied = r.pr.copy(r.doc.project()).unwrap();
    // As another project reads it: two new instruments of that name.
    let clipboard = Clipboard::from_json(&copied.to_json(None).unwrap()).unwrap();
    let mut pads = Vec::new();
    for at in [2, 3] {
        let pad = Track::new(TrackKind::Instrument, "pad");
        pads.push(pad.id);
        r.doc.execute(AddTrack::new(at, pad)).unwrap();
    }
    for track in [r.keys, r.next] {
        r.doc.execute(RemoveTrack::new(track)).unwrap();
    }
    r.pr.sync(r.doc.project(), Some(pads[0]));
    r.paste(&clipboard, Q).unwrap();
    assert_eq!(r.notes_of(pads[0]), [(0, Q, 60), (Q, Q, 64)]);
    assert_eq!(r.notes_of(pads[1]), [(Q, Q, 40)]);

    // With one of them gone there is a track too few, not two on one.
    r.doc.execute(RemoveTrack::new(pads[1])).unwrap();
    r.pr.sync(r.doc.project(), Some(pads[0]));
    let missing = PasteRefusal::NoSuchInstrument("pad".into());
    assert_eq!(r.paste(&clipboard, 9 * Q), Err(missing));
    assert_eq!(r.notes_of(pads[0]).len(), 2);
}

/// A name finds a track only when no copied instrument is that track.
#[test]
fn a_namesake_of_a_missing_instrument_keeps_its_own_notes_only() {
    let mut r = two_instruments();
    let clipboard = r.pr.copy(r.doc.project()).unwrap();
    let name = TrackField::Name("keys".into());
    let keys = r.doc.project().track(r.keys).unwrap().name.clone();
    assert_eq!(keys, "keys", "the rig's first instrument");
    // Bass is gone, and nothing else is called bass: keys must not get
    // both.
    r.doc.execute(RemoveTrack::new(r.next)).unwrap();
    let other = Track::new(TrackKind::Instrument, "other");
    let id = other.id;
    r.doc.execute(AddTrack::new(1, other)).unwrap();
    r.doc.execute(SetTrack::new(id, name)).unwrap();
    r.pr.sync(r.doc.project(), None);
    let missing = PasteRefusal::NoSuchInstrument("bass".into());
    assert_eq!(r.paste(&clipboard, 9 * Q), Err(missing));
}

/// What a paste shows it shows once the notes are in.
#[test]
fn a_refused_paste_leaves_the_instruments_as_they_showed() {
    let mut r = two_instruments();
    let clipboard = r.pr.copy(r.doc.project()).unwrap();
    r.pr.set_note_view(&mut r.doc, r.next, NoteView::Hidden);
    let steps = r.doc.history().undo_len();
    // The last tick of a song: the notes' ends have no room.
    let at = daw_model::MAX_PROJECT_TICK.0;
    assert!(r.paste(&clipboard, at).is_err());
    assert_eq!(r.pr.note_view(r.next), NoteView::Hidden);
    assert_eq!(r.doc.history().undo_len(), steps);

    r.paste(&clipboard, 9 * Q).unwrap();
    assert_eq!(r.pr.note_view(r.next), NoteView::Shown);
}

/// A pasted time range is a range again, of the pasted notes: the notes
/// it lands on are not its own, as for a range that is moved onto notes.
#[test]
fn a_range_pasted_over_notes_leaves_them_out() {
    let mut r = two_instruments();
    r.pr.select_time_range(&mut r.doc, TickTime(0), TickTime(4 * Q));
    let clipboard = r.pr.copy(r.doc.project()).unwrap();
    // Half a bar on: over keys' second note and bass' one.
    r.paste(&clipboard, 2 * Q).unwrap();
    let range = Some((TickTime(2 * Q), TickTime(6 * Q)));
    assert_eq!(r.pr.time_range(), range);
    assert_eq!(r.pr.selection.len(), 3, "the three pasted");
    r.pr.transpose(&mut r.doc, 1);
    assert_eq!(r.pr.time_range(), range, "an edit of the range keeps it");
    // Duplicate repeats the pasted notes alone, however often.
    let notes = r.notes_of(r.keys).len() + r.notes_of(r.next).len();
    r.pr.duplicate(&mut r.doc);
    r.pr.duplicate(&mut r.doc);
    let now = r.notes_of(r.keys).len() + r.notes_of(r.next).len();
    assert_eq!(now, notes + 6);
    r.doc.undo().unwrap();
    r.doc.undo().unwrap();

    // Undo takes the paste back and ends the range.
    r.doc.undo().unwrap();
    r.doc.undo().unwrap();
    r.pr.sync(r.doc.project(), None);
    assert_eq!(r.pr.time_range(), None);
    assert_eq!(r.notes_of(r.keys).len(), 2);
}

impl Rig {
    /// Copies every note, then puts the pointer a little into the cell of
    /// `tick` (from beat 1) on the row of `key`.
    fn copy_and_point(&mut self, tick: i64, key: u8) -> Clipboard {
        self.pr.select_all(&mut self.doc);
        let copied = self.pr.copy(self.doc.project()).unwrap();
        let x = self.pr.keyboard_width + self.pr.view.tick_to_x(TickTime(Q + tick)) + 1.0;
        let y = self.pr.ruler_height + (f64::from(127 - key) + 0.5) * self.pr.key_height
            - self.pr.scroll_y;
        self.pr.pointer = Some((x, y));
        copied
    }
}

/// An E above a later C: the E is the lowest note of the earliest moment.
fn phrase() -> [NoteData; 3] {
    let note = |start, key| NoteData {
        start: TickTime(start),
        length: TickTime(Q),
        key,
        velocity: 0.8,
        channel: 0,
        muted: false,
    };
    [note(0, 64), note(0, 67), note(Q, 60)]
}

#[test]
fn the_pointer_gives_the_time_on_the_grid_and_the_pitches_stay() {
    let mut rig = Rig::new(&phrase(), &[]);
    let copied = rig.copy_and_point(4 * Q, 72);
    let pointer = rig.pr.pointer.unwrap();
    let (at, semitones) = rig
        .pr
        .place_at(rig.doc.project(), &copied, pointer, false)
        .unwrap();
    assert_eq!((at, semitones), (TickTime(5 * Q), 0));
}

#[test]
fn to_the_row_moves_the_lowest_of_the_earliest_notes_under_the_pointer() {
    let mut rig = Rig::new(&phrase(), &[]);
    let copied = rig.copy_and_point(4 * Q, 66);
    let pointer = rig.pr.pointer.unwrap();
    let (at, semitones) = rig
        .pr
        .place_at(rig.doc.project(), &copied, pointer, true)
        .unwrap();
    assert_eq!((at, semitones), (TickTime(5 * Q), 2));
    rig.pr
        .paste_at_pointer(&mut rig.doc, &copied, at, semitones)
        .unwrap();
    let pasted: Vec<_> = rig.notes().into_iter().filter(|n| n.0 >= 4 * Q).collect();
    assert_eq!(pasted, [(4 * Q, Q, 66), (4 * Q, Q, 69), (5 * Q, Q, 62)]);
}

#[test]
fn a_transposed_paste_keeps_its_intervals_at_the_end_of_the_keyboard() {
    let mut rig = Rig::new(&phrase(), &[]);
    let copied = rig.copy_and_point(4 * Q, 66);
    rig.pr
        .paste_at_pointer(&mut rig.doc, &copied, TickTime(5 * Q), 100)
        .unwrap();
    let pasted: Vec<_> = rig.notes().into_iter().filter(|n| n.0 >= 4 * Q).collect();
    assert_eq!(pasted, [(4 * Q, Q, 124), (4 * Q, Q, 127), (5 * Q, Q, 120)]);
}

#[test]
fn a_point_over_the_keyboard_is_no_place() {
    let mut rig = Rig::new(&phrase(), &[]);
    let copied = rig.copy_and_point(4 * Q, 66);
    let y = rig.pr.pointer.unwrap().1;
    assert_eq!(
        rig.pr.place_at(rig.doc.project(), &copied, (1.0, y), false),
        None
    );
}

#[test]
fn pasting_twice_in_one_place_stacks_nothing() {
    let mut rig = Rig::new(&phrase(), &[]);
    let copied = rig.copy_and_point(4 * Q, 66);
    let at = TickTime(5 * Q);
    rig.pr
        .paste_at_pointer(&mut rig.doc, &copied, at, 0)
        .unwrap();
    let (notes, undo) = (rig.notes(), rig.doc.history().undo_len());
    rig.pr
        .paste_at_pointer(&mut rig.doc, &copied, at, 0)
        .unwrap();
    assert_eq!(rig.notes(), notes);
    assert_eq!(rig.doc.history().undo_len(), undo);
}

#[test]
fn lyrics_go_with_notes_that_are_duplicated_or_copied_and_pasted() {
    use daw_model::Lyric;
    let mut r = Rig::new(&two_notes(), &[]);
    let home = NoteHome::Track(r.keys);
    let mut notes = r.doc.project().track(r.keys).unwrap().notes.to_vec();
    for (note, text) in notes.iter_mut().zip(["Glo", "ri"]) {
        note.lyric = Lyric::new(text, text);
    }
    r.doc
        .execute(daw_model::commands::EditNotes { home, notes })
        .unwrap();
    let lyrics = |r: &Rig, track: TrackId| -> Vec<String> {
        let notes = r.doc.project().track(track).unwrap().notes.iter();
        notes.map(|n| n.lyric.text().to_owned()).collect()
    };

    r.select_all();
    // Through the system clipboard, as text.
    let copied = r.pr.copy(r.doc.project()).unwrap();
    let clipboard = Clipboard::from_json(&copied.to_json(None).unwrap()).unwrap();
    assert!(r.pr.duplicate(&mut r.doc).document);
    assert_eq!(lyrics(&r, r.keys), ["Glo", "ri", "Glo", "ri"]);

    r.pr.show(r.doc.project(), r.next);
    r.paste(&clipboard, 400 * Q).unwrap();
    assert_eq!(lyrics(&r, r.next), ["Glo", "ri"]);
    r.doc.project().validate().unwrap();
}

/// The spelling and the IPA of each note of `track`, in stored order.
fn words(r: &Rig, track: TrackId) -> Vec<(String, String)> {
    let notes = r.doc.project().track(track).unwrap().notes.iter();
    notes
        .map(|n| (n.lyric.text().to_owned(), n.lyric.ipa().to_owned()))
        .collect()
}

fn word(text: &str, ipa: &str) -> (String, String) {
    (text.to_owned(), ipa.to_owned())
}

/// Gives the notes of `track` these lyrics, in stored order.
fn set_words(r: &mut Rig, track: TrackId, words: &[(&str, &str)]) {
    let mut notes = r.doc.project().track(track).unwrap().notes.to_vec();
    for (note, (text, ipa)) in notes.iter_mut().zip(words) {
        note.lyric = daw_model::Lyric::new(*text, *ipa);
    }
    let home = NoteHome::Track(track);
    r.doc
        .execute(daw_model::commands::EditNotes { home, notes })
        .unwrap();
}

fn note_ids(r: &Rig, track: TrackId) -> Vec<NoteUid> {
    let notes = r.doc.project().track(track).unwrap().notes.iter();
    notes.map(|n| n.id).collect()
}

/// Pasted at the pointer over the same notes, a copy is not stacked on
/// its twin, and the twin takes the copy's lyric: in the same undo step
/// as the notes that are pasted beside it, and only where the copy has a
/// lyric.
#[test]
fn a_note_pasted_over_its_twin_gives_it_its_lyric() {
    let mut r = Rig::new(&two_notes(), &[]);
    // The next instrument gets the same two notes, without words, and a
    // third of its own that has some.
    r.select_all();
    let plain = r.pr.copy(r.doc.project()).unwrap();
    r.pr.show(r.doc.project(), r.next);
    let first = r.doc.project().track(r.keys).unwrap().notes[0].start;
    r.pr.paste_at_pointer(&mut r.doc, &plain, first, 0).unwrap();
    assert_eq!(words(&r, r.next), [word("", ""), word("", "")]);
    let (keys, next) = (r.keys, r.next);
    set_words(&mut r, next, &[("", ""), ("old", "ɔld")]);

    // The first instrument's notes: one with words, one without.
    // Only they are copied, so they go to the instrument in front.
    set_words(&mut r, keys, &[("Glo", "glɔ"), ("", "")]);
    r.pr.show(r.doc.project(), r.keys);
    r.pr.selection = note_ids(&r, keys).into_iter().collect();
    let sung = r.pr.copy(r.doc.project()).unwrap();
    r.pr.show(r.doc.project(), r.next);
    let (count, undo) = (
        r.doc.project().track(r.next).unwrap().notes.len(),
        r.doc.history().undo_len(),
    );
    let out = r.pr.paste_at_pointer(&mut r.doc, &sung, first, 0).unwrap();
    assert!(out.document);
    // No note more; the twin has the words, and a copy without words
    // leaves its twin's.
    assert_eq!(words(&r, r.next), [word("Glo", "glɔ"), word("old", "ɔld")]);
    assert_eq!(r.doc.project().track(r.next).unwrap().notes.len(), count);
    assert_eq!(r.doc.history().undo_len(), undo + 1);
    assert_eq!(r.doc.history().undo_label().as_deref(), Some("Paste Notes"));
    // Both twins are selected, as after any paste.
    let there: std::collections::BTreeSet<NoteUid> = note_ids(&r, r.next).into_iter().collect();
    assert_eq!(r.pr.selection, there);

    // Again changes nothing and is no step.
    r.pr.paste_at_pointer(&mut r.doc, &sung, first, 0).unwrap();
    assert_eq!(r.doc.history().undo_len(), undo + 1);

    // Beside a twin, a note that is pasted and a lyric that is given are
    // one step.
    r.doc.undo().unwrap();
    assert_eq!(words(&r, r.next), [word("", ""), word("old", "ɔld")]);
    let second = r.doc.project().track(r.next).unwrap().notes[1].clone();
    let home = NoteHome::Track(r.next);
    r.doc
        .execute(daw_model::commands::RemoveNotes::new(home, vec![second.id]))
        .unwrap();
    let undo = r.doc.history().undo_len();
    r.pr.paste_at_pointer(&mut r.doc, &sung, first, 0).unwrap();
    assert_eq!(words(&r, r.next), [word("Glo", "glɔ"), word("", "")]);
    assert_eq!(r.doc.history().undo_len(), undo + 1);
    r.doc.undo().unwrap();
    assert_eq!(words(&r, r.next), [word("", "")]);

    // At the playhead the copies are stacked on what is there, which
    // keeps its lyrics.
    set_words(&mut r, next, &[("own", "oʊn")]);
    let twin = note_ids(&r, next)[0];
    r.paste(&sung, first.0).unwrap();
    let notes = &r.doc.project().track(next).unwrap().notes;
    assert_eq!(notes.len(), 3);
    let twin = notes.iter().find(|n| n.id == twin).unwrap();
    assert_eq!(twin.lyric.text(), "own");
    r.doc.project().validate().unwrap();
}

/// Of notes stacked in one place, each copy has a note of its own: what
/// is pasted onto itself stays as it is, all of a stack or one note of
/// it, and one note under two copies takes the first one's lyric once.
#[test]
fn stacked_notes_each_take_the_lyric_of_their_own_copy() {
    let note = NoteData::new(0, Q / 2, 60, 0.8);
    let mut r = Rig::new(&[note, note], &[]);
    let (keys, next) = (r.keys, r.next);
    set_words(&mut r, keys, &[("A", "ɑ"), ("B", "bi")]);
    let first = r.doc.project().track(keys).unwrap().notes[0].start;
    r.select_all();
    let stack = r.pr.copy(r.doc.project()).unwrap();
    let undo = r.doc.history().undo_len();
    r.pr.paste_at_pointer(&mut r.doc, &stack, first, 0).unwrap();
    assert_eq!(words(&r, keys), [word("A", "ɑ"), word("B", "bi")]);
    assert_eq!(r.doc.history().undo_len(), undo);
    // So does one note of the stack, whichever: it is its own twin.
    for id in note_ids(&r, keys) {
        r.pr.selection = [id].into_iter().collect();
        let one = r.pr.copy(r.doc.project()).unwrap();
        r.pr.paste_at_pointer(&mut r.doc, &one, first, 0).unwrap();
        assert_eq!(words(&r, keys), [word("A", "ɑ"), word("B", "bi")]);
        assert_eq!(r.doc.history().undo_len(), undo);
        assert_eq!(r.pr.selection, [id].into_iter().collect());
    }

    // The next instrument has one such note, without words.
    r.pr.show(r.doc.project(), next);
    r.pr.paste_at_pointer(&mut r.doc, &stack, first, 0).unwrap();
    let second = note_ids(&r, next)[1];
    let home = NoteHome::Track(next);
    r.doc
        .execute(daw_model::commands::RemoveNotes::new(home, vec![second]))
        .unwrap();
    set_words(&mut r, next, &[("", "")]);
    let undo = r.doc.history().undo_len();
    for _ in 0..2 {
        r.pr.paste_at_pointer(&mut r.doc, &stack, first, 0).unwrap();
        assert_eq!(words(&r, next), [word("A", "ɑ")]);
        assert_eq!(r.doc.history().undo_len(), undo + 1);
    }
}

/// A stack pasted over another instrument's stack gives its lyrics in
/// stored order: the first copy to the first note there.
#[test]
fn a_stack_over_another_stack_gives_its_lyrics_in_order() {
    let note = NoteData::new(0, Q / 2, 60, 0.8);
    let mut r = Rig::new(&[note, note], &[]);
    let (keys, next) = (r.keys, r.next);
    let first = r.doc.project().track(keys).unwrap().notes[0].start;
    r.select_all();
    let plain = r.pr.copy(r.doc.project()).unwrap();
    r.pr.show(r.doc.project(), next);
    // At the playhead both land, stacked.
    r.paste(&plain, first.0).unwrap();
    set_words(&mut r, keys, &[("A", "ɑ"), ("B", "bi")]);
    r.pr.show(r.doc.project(), keys);
    r.pr.selection = note_ids(&r, keys).into_iter().collect();
    let stack = r.pr.copy(r.doc.project()).unwrap();
    r.pr.show(r.doc.project(), next);
    r.pr.paste_at_pointer(&mut r.doc, &stack, first, 0).unwrap();
    assert_eq!(words(&r, next), [word("A", "ɑ"), word("B", "bi")]);
}

/// Where a copy of a note there and a copy of another land in one place,
/// the note's own copy has it, whichever comes first; the other copy has
/// the note that is left.
#[test]
fn a_notes_own_copy_has_it_before_any_other_copy() {
    let note = NoteData::new(0, Q / 2, 60, 0.8);
    let mut r = Rig::new(&[note, note], &[]);
    let keys = r.keys;
    let first = r.doc.project().track(keys).unwrap().notes[0].start;
    set_words(&mut r, keys, &[("A", "ɑ"), ("B", "bi")]);
    let ids = note_ids(&r, keys);
    let (a, b) = (ids[0], ids[1]);
    r.select_all();
    let both = r.pr.copy(r.doc.project()).unwrap();
    let home = NoteHome::Track(keys);
    r.doc
        .execute(daw_model::commands::RemoveNotes::new(home, vec![a]))
        .unwrap();
    // A note stored after `b`, so that the copy of `a` meets `b` first.
    let other = loop {
        let mut other = new_note(note);
        other.start = first;
        if other.id > b {
            break other;
        }
    };
    let notes = vec![other];
    r.doc
        .execute(daw_model::commands::AddNotes { home, notes })
        .unwrap();
    let undo = r.doc.history().undo_len();
    for _ in 0..2 {
        r.pr.paste_at_pointer(&mut r.doc, &both, first, 0).unwrap();
        assert_eq!(words(&r, keys), [word("B", "bi"), word("A", "ɑ")]);
        assert_eq!(r.doc.history().undo_len(), undo + 1);
    }
}

/// A copy moved in pitch finds its twin where it lands, not where it was
/// copied from.
#[test]
fn a_copy_moved_in_pitch_gives_its_lyric_to_the_note_it_lands_on() {
    let notes = [
        NoteData::new(0, Q / 2, 60, 0.8),
        NoteData::new(0, Q / 2, 63, 0.8),
    ];
    let mut r = Rig::new(&notes, &[]);
    let keys = r.keys;
    set_words(&mut r, keys, &[("A", "ɑ"), ("", "")]);
    let low = r.doc.project().track(keys).unwrap().notes[0].clone();
    r.pr.selection = [low.id].into_iter().collect();
    let copied = r.pr.copy(r.doc.project()).unwrap();
    r.pr.paste_at_pointer(&mut r.doc, &copied, low.start, 3)
        .unwrap();
    assert_eq!(r.notes(), [(0, Q / 2, 60), (0, Q / 2, 63)]);
    assert_eq!(words(&r, keys), [word("A", "ɑ"), word("A", "ɑ")]);
}
