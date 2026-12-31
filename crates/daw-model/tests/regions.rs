//! Linked regions: what is heard, the rules, the commands and undo.

use std::sync::Arc;

use daw_core::time::{PPQ, TickTime};
use daw_model::commands::linking::{link, resize_region, unlink};
use daw_model::commands::*;
use daw_model::regions::sounding_id;
use daw_model::*;

const BAR: i64 = 4 * PPQ;

fn note(start: i64, length: i64, key: u8) -> Note {
    Note::new(TickTime(start), TickTime(length), key, 0.5)
}

/// A document with two instrument tracks and an audio track.
struct Rig {
    doc: Document,
    /// The project before anything was added.
    start: Project,
    keys: TrackId,
    bass: TrackId,
    voice: TrackId,
}

impl Rig {
    fn new() -> Self {
        let mut doc = Document::default();
        let start = doc.project().clone();
        let mut add = |kind, name: &str| {
            let track = Track::new(kind, name);
            let id = track.id;
            let at = doc.project().tracks.len();
            doc.execute(AddTrack::new(at, track)).unwrap();
            doc.seal();
            id
        };
        let keys = add(TrackKind::Instrument, "Keys");
        let bass = add(TrackKind::Instrument, "Bass");
        let voice = add(TrackKind::Audio, "Voice");
        Self {
            doc,
            start,
            keys,
            bass,
            voice,
        }
    }

    fn project(&self) -> &Project {
        self.doc.project()
    }

    fn run(&mut self, command: impl Command) -> ChangeSet {
        let changes = self.doc.execute(command).unwrap();
        self.doc.seal();
        changes
    }

    fn edit(&mut self, edits: Vec<RegionEdit>) -> Result<ChangeSet, ModelError> {
        let done = self.doc.execute(EditRegions::new("Test", edits));
        self.doc.seal();
        done
    }

    /// A region of `bars` for `tracks` with `notes` on the first of them,
    /// and its first instance at `start`.
    fn region(
        &mut self,
        tracks: &[TrackId],
        bars: i64,
        notes: Vec<Note>,
        start: i64,
    ) -> (RegionId, InstanceId) {
        let mut region = Region::new(
            "Verse",
            Color(200, 80, 40),
            TickTime(bars * BAR),
            tracks.iter().copied(),
        );
        region.parts[0] = RegionPart::new(tracks[0], notes);
        let instance = Instance::new(region.id, TickTime(start));
        let ids = (region.id, instance.id);
        self.edit(vec![
            RegionEdit::AddRegion(Arc::new(region)),
            RegionEdit::AddInstance(instance),
        ])
        .unwrap();
        ids
    }

    fn instance(&mut self, region: RegionId, start: i64) -> InstanceId {
        let instance = Instance::new(region, TickTime(start));
        let id = instance.id;
        self.edit(vec![RegionEdit::AddInstance(instance)]).unwrap();
        id
    }

    /// `(start, length, key)` of what `track` plays.
    fn heard(&self, track: TrackId) -> Vec<(i64, i64, u8)> {
        spans(&self.project().heard_notes(track))
    }

    /// Undoes everything, checks nothing is left, and redoes it all.
    fn round_trip(&mut self) {
        let end = self.project().clone();
        let steps = self.doc.history().undo_len();
        while self.doc.undo().unwrap().is_some() {
            assert_eq!(self.project().validate(), Ok(()));
        }
        assert_eq!(self.project(), &self.start);
        for _ in 0..steps {
            self.doc.redo().unwrap().unwrap();
        }
        assert_eq!(self.project(), &end);
    }
}

fn spans(heard: &[HeardNote]) -> Vec<(i64, i64, u8)> {
    let span = |h: &HeardNote| (h.note.start.0, h.note.length.0, h.note.key);
    heard.iter().map(span).collect()
}

fn exception(start: i64, length: i64, keys: (u8, u8), tracks: &[TrackId]) -> Exception {
    Exception {
        id: ExceptionId::new(),
        start: TickTime(start),
        length: TickTime(length),
        low_key: keys.0,
        high_key: keys.1,
        tracks: tracks.to_vec(),
    }
}

#[test]
fn a_linked_note_sounds_in_every_instance_under_its_own_id() {
    let mut r = Rig::new();
    let stored = note(PPQ, 2 * PPQ, 60);
    let (region, first) = r.region(&[r.keys], 1, vec![stored.clone()], 0);
    let second = r.instance(region, 2 * BAR);
    r.run(AddNotes {
        home: NoteHome::Track(r.keys),
        notes: vec![note(BAR, PPQ, 72)],
    });

    let heard = r.project().heard_notes(r.keys);
    assert_eq!(
        spans(&heard),
        [
            (PPQ, 2 * PPQ, 60),
            (BAR, PPQ, 72),
            (2 * BAR + PPQ, 2 * PPQ, 60)
        ]
    );
    let (a, b) = (&heard[0], &heard[2]);
    assert_eq!(a.home, NoteHome::Region(region, r.keys));
    assert_eq!((a.stored, b.stored), (stored.id, stored.id));
    assert_eq!(a.note.id, sounding_id(first, &[], stored.id));
    assert_eq!(b.note.id, sounding_id(second, &[], stored.id));
    assert_ne!(a.note.id, b.note.id);
    assert_ne!(a.note.id, stored.id);
    let linked = b.linked.as_ref().unwrap();
    assert_eq!(
        (linked.instance, linked.origin),
        (second, TickTime(2 * BAR))
    );
    assert!(linked.path.is_empty());
    assert_eq!(heard[1].linked, None);
    // The same on every run.
    assert_eq!(r.project().heard_notes(r.keys), heard);
    // The other instrument and an unknown track play nothing.
    assert_eq!(r.heard(r.bass), []);
}

#[test]
fn a_linked_note_keeps_its_length_past_the_box() {
    let mut r = Rig::new();
    r.region(&[r.keys], 1, vec![note(3 * PPQ, 3 * BAR, 60)], BAR);
    assert_eq!(r.heard(r.keys), [(BAR + 3 * PPQ, 3 * BAR, 60)]);
    assert_eq!(r.project().content_end(), TickTime(BAR + 3 * PPQ + 3 * BAR));
}

#[test]
fn an_empty_box_is_content() {
    let mut r = Rig::new();
    r.region(&[r.keys], 2, vec![], 3 * BAR);
    assert_eq!(r.project().content_end(), TickTime(5 * BAR));
}

#[test]
fn an_edit_of_a_region_note_is_an_edit_of_every_instance() {
    let mut r = Rig::new();
    let stored = note(0, PPQ, 60);
    let (region, _) = r.region(&[r.keys, r.bass], 1, vec![stored.clone()], 0);
    r.instance(region, BAR);
    let home = NoteHome::Region(region, r.keys);

    let changes = r.run(EditNotes {
        home,
        notes: vec![Note {
            key: 64,
            ..stored.clone()
        }],
    });
    assert_eq!(changes, ChangeSet::one(Change::Notes(r.keys)));
    assert_eq!(r.heard(r.keys), [(0, PPQ, 64), (BAR, PPQ, 64)]);

    r.run(AddNotes {
        home: NoteHome::Region(region, r.bass),
        notes: vec![note(PPQ, PPQ, 36)],
    });
    assert_eq!(r.heard(r.bass), [(PPQ, PPQ, 36), (BAR + PPQ, PPQ, 36)]);

    r.run(RemoveNotes::new(home, vec![stored.id]));
    assert_eq!(r.heard(r.keys), []);
    r.doc.undo().unwrap();
    assert_eq!(r.heard(r.keys), [(0, PPQ, 64), (BAR, PPQ, 64)]);
    r.round_trip();
}

#[test]
fn a_linked_note_cannot_leave_its_region() {
    let mut r = Rig::new();
    let stored = note(0, PPQ, 60);
    let (region, _) = r.region(&[r.keys], 1, vec![stored.clone()], 0);
    let home = NoteHome::Region(region, r.keys);
    let before = r.project().clone();
    let past = |n: &Note| Note {
        start: TickTime(BAR),
        ..n.clone()
    };
    let moved = r.doc.execute(EditNotes {
        home,
        notes: vec![past(&stored)],
    });
    assert!(moved.is_err());
    let added = r.doc.execute(AddNotes {
        home,
        notes: vec![past(&note(0, PPQ, 61))],
    });
    assert!(added.is_err());
    // An instrument outside the region has no notes in it.
    let other = NoteHome::Region(region, r.bass);
    assert!(r.project().notes(other).is_err());
    let elsewhere = r.doc.execute(AddNotes {
        home: other,
        notes: vec![note(0, PPQ, 40)],
    });
    assert!(elsewhere.is_err());
    assert_eq!(r.project(), &before);
}

#[test]
fn muted_notes_and_instances_are_not_heard() {
    let mut r = Rig::new();
    let mut silent = note(PPQ, PPQ, 62);
    silent.muted = true;
    let (region, _) = r.region(&[r.keys], 1, vec![note(0, PPQ, 60), silent], 0);
    let second = r.instance(region, BAR);
    assert_eq!(r.heard(r.keys), [(0, PPQ, 60), (BAR, PPQ, 60)]);

    let muted = RegionEdit::SetInstance(second, InstanceField::Muted(true));
    assert_eq!(muted.label(), "Mute Instance");
    let changes = r.run(EditRegions::one(muted));
    assert!(changes.contains(&Change::InstanceList));
    assert!(changes.contains(&Change::Notes(r.keys)));
    assert_eq!(r.heard(r.keys), [(0, PPQ, 60)]);
    // Still there to see, with its muted note.
    let shown = r
        .project()
        .instance_notes(r.project().instance(second).unwrap(), r.keys);
    assert_eq!(shown.len(), 2);
    r.round_trip();
}

#[test]
fn an_exception_leaves_notes_out_of_one_instance_only() {
    let mut r = Rig::new();
    let notes = vec![note(0, PPQ, 60), note(PPQ, PPQ, 64), note(2 * PPQ, PPQ, 60)];
    let (region, first) = r.region(&[r.keys, r.bass], 1, notes, 0);
    r.instance(region, BAR);
    r.run(AddNotes {
        home: NoteHome::Region(region, r.bass),
        notes: vec![note(PPQ, PPQ, 60)],
    });

    // Beats 2 and 3, keys 60 to 62, on Keys only.
    let e = exception(PPQ, 2 * PPQ, (60, 62), &[r.keys]);
    r.edit(vec![RegionEdit::AddException(first, e.clone())])
        .unwrap();
    assert_eq!(
        r.heard(r.keys),
        [
            (0, PPQ, 60),
            (PPQ, PPQ, 64),
            (BAR, PPQ, 60),
            (BAR + PPQ, PPQ, 64),
            (BAR + 2 * PPQ, PPQ, 60)
        ]
    );
    assert_eq!(r.heard(r.bass).len(), 2, "the bass is not covered");

    // It stays where it is: a note moved into it is left out as well.
    let wider = Exception {
        high_key: 64,
        ..e.clone()
    };
    r.run(EditRegions::one(RegionEdit::SetException(wider)));
    assert_eq!(r.heard(r.keys).len(), 4);
    r.run(EditRegions::one(RegionEdit::RemoveException(e.id)));
    assert_eq!(r.heard(r.keys).len(), 6);

    // Gone, it is named as what is missing, as a region or an instance is.
    for edit in [
        RegionEdit::RemoveException(e.id),
        RegionEdit::SetException(e.clone()),
    ] {
        assert_eq!(r.edit(vec![edit]), Err(ModelError::ExceptionNotFound(e.id)));
    }
    r.round_trip();
}

#[test]
fn a_note_removed_from_one_instance_follows_the_note() {
    let mut r = Rig::new();
    let stored = note(0, PPQ, 60);
    let (region, first) = r.region(&[r.keys], 1, vec![stored.clone()], 0);
    r.instance(region, BAR);
    let removed = vec![RemovedNote {
        path: Vec::new(),
        note: stored.id,
    }];
    let edit = RegionEdit::SetInstance(first, InstanceField::Removed(removed));
    r.run(EditRegions::one(edit));
    assert_eq!(r.heard(r.keys), [(BAR, PPQ, 60)]);
    // Moved in the other instance, it does not come back in this one.
    r.run(EditNotes {
        home: NoteHome::Region(region, r.keys),
        notes: vec![Note {
            start: TickTime(2 * PPQ),
            key: 67,
            ..stored
        }],
    });
    assert_eq!(r.heard(r.keys), [(BAR + 2 * PPQ, PPQ, 67)]);
}

/// A fill nested at beat 3 of a one-bar chorus that is used twice.
fn nested(r: &mut Rig) -> (RegionId, [InstanceId; 2], NestedInstance, Note) {
    let inner_note = note(0, PPQ / 2, 72);
    let fill = Region {
        parts: vec![RegionPart::new(r.keys, vec![inner_note.clone()])],
        ..Region::new("Fill", Color(1, 2, 3), TickTime(PPQ), [r.keys])
    };
    let inside = NestedInstance::new(fill.id, TickTime(2 * PPQ));
    let chorus = Region {
        parts: vec![RegionPart::new(r.keys, vec![note(0, PPQ, 60)])],
        nested: vec![inside],
        ..Region::new("Chorus", Color(4, 5, 6), TickTime(BAR), [r.keys])
    };
    let first = Instance::new(chorus.id, TickTime(0));
    let second = Instance::new(chorus.id, TickTime(2 * BAR));
    let ids = (chorus.id, [first.id, second.id]);
    r.edit(vec![
        RegionEdit::AddRegion(Arc::new(fill)),
        RegionEdit::AddRegion(Arc::new(chorus)),
        RegionEdit::AddInstance(first),
        RegionEdit::AddInstance(second),
    ])
    .unwrap();
    (ids.0, ids.1, inside, inner_note)
}

#[test]
fn a_nested_region_repeats_with_each_outer_instance() {
    let mut r = Rig::new();
    let (_, [first, second], inside, inner_note) = nested(&mut r);
    let heard = r.project().heard_notes(r.keys);
    assert_eq!(
        spans(&heard),
        [
            (0, PPQ, 60),
            (2 * PPQ, PPQ / 2, 72),
            (2 * BAR, PPQ, 60),
            (2 * BAR + 2 * PPQ, PPQ / 2, 72)
        ]
    );
    // One nested instance, two soundings, two IDs.
    assert_eq!(
        heard[1].note.id,
        sounding_id(first, &[inside.id], inner_note.id)
    );
    assert_eq!(
        heard[3].note.id,
        sounding_id(second, &[inside.id], inner_note.id)
    );
    assert_ne!(heard[1].note.id, heard[3].note.id);
    let linked = heard[3].linked.as_ref().unwrap();
    assert_eq!(linked.instance, second);
    assert_eq!(&*linked.path, &[inside.id]);
    assert_eq!(linked.origin, TickTime(2 * BAR + 2 * PPQ));
    let mut ids: Vec<NoteUid> = heard.iter().map(|h| h.note.id).collect();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), 4);
}

#[test]
fn what_one_place_leaves_out_of_a_nested_region_is_on_the_outer_instance() {
    let mut r = Rig::new();
    let (_, [first, second], inside, inner_note) = nested(&mut r);
    // An exception over the fill, in the second chorus only.
    let e = exception(2 * PPQ, PPQ, (0, 127), &[r.keys]);
    r.edit(vec![RegionEdit::AddException(second, e)]).unwrap();
    assert_eq!(
        r.heard(r.keys),
        [(0, PPQ, 60), (2 * PPQ, PPQ / 2, 72), (2 * BAR, PPQ, 60)]
    );
    // And the fill's note alone, in the first.
    let removed = vec![RemovedNote {
        path: vec![inside.id],
        note: inner_note.id,
    }];
    r.edit(vec![RegionEdit::SetInstance(
        first,
        InstanceField::Removed(removed),
    )])
    .unwrap();
    assert_eq!(r.heard(r.keys), [(0, PPQ, 60), (2 * BAR, PPQ, 60)]);
    r.round_trip();
}

#[test]
fn the_rules_of_boxes_are_kept() {
    let mut r = Rig::new();
    let (verse, first) = r.region(&[r.keys], 2, vec![note(PPQ, PPQ, 60)], 0);
    let before = r.project().clone();
    let (keys, bass, voice) = (r.keys, r.bass, r.voice);
    let add = |region, start| RegionEdit::AddInstance(Instance::new(region, TickTime(start)));
    let mut refused = |edits: Vec<RegionEdit>, why: &str| {
        let err = r.edit(edits).expect_err(why);
        assert_eq!(r.project(), &before, "{why}: {err}");
    };

    refused(vec![add(verse, BAR)], "overlaps the first instance");
    refused(vec![add(verse, -BAR)], "starts before the song");
    refused(vec![add(RegionId::new(), 4 * BAR)], "of no region");
    refused(
        vec![RegionEdit::MoveInstance(InstanceId::new(), TickTime(0))],
        "no such instance",
    );
    refused(
        vec![RegionEdit::SetRegion(
            verse,
            RegionField::Length(TickTime(0)),
        )],
        "no length",
    );
    refused(
        vec![RegionEdit::SetRegion(
            verse,
            RegionField::Length(TickTime(PPQ / 2)),
        )],
        "the box must still hold where its notes start",
    );
    refused(
        vec![RegionEdit::SetRegion(verse, RegionField::Parts(Vec::new()))],
        "no instruments",
    );
    refused(
        vec![RegionEdit::SetRegion(
            verse,
            RegionField::Parts(vec![RegionPart::new(voice, Vec::new())]),
        )],
        "an audio track",
    );
    refused(
        vec![RegionEdit::AddException(
            first,
            exception(BAR, 2 * BAR, (0, 127), &[keys]),
        )],
        "an exception out of the box",
    );
    refused(
        vec![RegionEdit::AddException(
            first,
            exception(0, BAR, (0, 127), &[bass]),
        )],
        "an exception for an instrument outside the region",
    );
    refused(
        vec![RegionEdit::AddException(
            first,
            exception(0, BAR, (70, 60), &[keys]),
        )],
        "keys upside down",
    );
    // A second region over the same instrument and time.
    let other = Region::new("Other", Color(0, 0, 0), TickTime(BAR), [keys]);
    let over = add(other.id, BAR);
    refused(
        vec![RegionEdit::AddRegion(Arc::new(other.clone())), over],
        "overlap on a shared instrument",
    );
    // A region with an ID that is in use.
    let twin = Region {
        id: verse,
        ..other.clone()
    };
    let at = add(verse, 8 * BAR);
    refused(vec![RegionEdit::AddRegion(Arc::new(twin)), at], "a used ID");
    let reused = Region {
        parts: vec![RegionPart::new(
            keys,
            before.regions[0].parts[0].notes.to_vec(),
        )],
        ..other.clone()
    };
    let at = add(reused.id, 8 * BAR);
    refused(
        vec![RegionEdit::AddRegion(Arc::new(reused)), at],
        "a used note ID",
    );
}

#[test]
fn regions_on_different_instruments_may_overlap() {
    let mut r = Rig::new();
    r.region(&[r.keys], 2, vec![], 0);
    r.region(&[r.bass], 2, vec![], BAR);
    assert_eq!(r.project().validate(), Ok(()));
}

#[test]
fn nesting_has_rules() {
    let mut r = Rig::new();
    let (outer, _) = r.region(&[r.keys], 4, vec![], 0);
    let before = r.project().clone();
    let nest = |region: &Region, start: i64| {
        let nested = vec![NestedInstance::new(region.id, TickTime(start))];
        vec![
            RegionEdit::AddRegion(Arc::new(region.clone())),
            RegionEdit::SetRegion(outer, RegionField::Nested(nested)),
        ]
    };
    let inner = Region::new("In", Color(0, 0, 0), TickTime(2 * BAR), [r.keys]);
    assert!(
        r.edit(nest(&inner, 3 * BAR)).is_err(),
        "reaches out of the outer box"
    );
    let wide = Region::new("Wide", Color(0, 0, 0), TickTime(BAR), [r.keys, r.bass]);
    assert!(
        r.edit(nest(&wide, 0)).is_err(),
        "an instrument the outer region lacks"
    );
    // Itself.
    let own = vec![NestedInstance::new(outer, TickTime(0))];
    assert!(
        r.edit(vec![RegionEdit::SetRegion(outer, RegionField::Nested(own))])
            .is_err()
    );
    assert_eq!(r.project(), &before);

    // Two nested boxes on one instrument must be apart.
    let both = vec![
        NestedInstance::new(inner.id, TickTime(BAR)),
        NestedInstance::new(inner.id, TickTime(0)),
    ];
    let twice = |nested: Vec<NestedInstance>| {
        vec![
            RegionEdit::AddRegion(Arc::new(inner.clone())),
            RegionEdit::SetRegion(outer, RegionField::Nested(nested)),
        ]
    };
    assert!(r.edit(twice(both.clone())).is_err());
    let apart = vec![both[1], NestedInstance::new(inner.id, TickTime(2 * BAR))];
    // Given out of order, kept sorted.
    r.edit(twice(vec![apart[1], apart[0]])).unwrap();
    assert_eq!(r.project().region(outer).unwrap().nested, apart);
    r.round_trip();
}

#[test]
fn nesting_stops_at_four_deep() {
    let mut r = Rig::new();
    let mut chain: Vec<Region> = Vec::new();
    for depth in 0..5 {
        let length = TickTime((8 - depth) * BAR);
        let mut region = Region::new(format!("R{depth}"), Color(0, 0, 0), length, [r.keys]);
        region.parts[0] = RegionPart::new(r.keys, vec![note(0, PPQ, 60 + depth as u8)]);
        chain.push(region);
    }
    let build = |levels: usize| {
        let mut chain = chain[..levels].to_vec();
        for i in 0..levels - 1 {
            chain[i].nested = vec![NestedInstance::new(chain[i + 1].id, TickTime(0))];
        }
        let top = Instance::new(chain[0].id, TickTime(0));
        let mut edits: Vec<RegionEdit> = chain
            .into_iter()
            .map(|r| RegionEdit::AddRegion(Arc::new(r)))
            .collect();
        edits.push(RegionEdit::AddInstance(top));
        edits
    };
    assert!(r.edit(build(5)).is_err());
    r.edit(build(4)).unwrap();
    assert_eq!(r.heard(r.keys).len(), 4, "every level is heard");
    assert_eq!(r.project().regions.len(), 4);
}

#[test]
fn a_region_goes_with_its_last_use_and_comes_back_with_undo() {
    let mut r = Rig::new();
    let (chorus, [first, second], ..) = nested(&mut r);
    assert_eq!(r.project().regions.len(), 2);
    r.run(EditRegions::one(RegionEdit::RemoveInstance(first)));
    assert_eq!(r.project().regions.len(), 2);
    let changes = r.run(EditRegions::one(RegionEdit::RemoveInstance(second)));
    assert!(
        r.project().regions.is_empty(),
        "the fill goes with the chorus"
    );
    assert!(changes.contains(&Change::Region(chorus)));
    assert_eq!(r.heard(r.keys), []);
    r.doc.undo().unwrap();
    assert_eq!(r.project().regions.len(), 2);
    assert_eq!(r.heard(r.keys).len(), 2);
    r.round_trip();
}

#[test]
fn removing_a_region_takes_its_instances_and_nested_uses() {
    let mut r = Rig::new();
    let (chorus, _, inside, _) = nested(&mut r);
    r.run(EditRegions::one(RegionEdit::RemoveRegion(inside.region)));
    assert!(r.project().region(chorus).unwrap().nested.is_empty());
    assert_eq!(r.heard(r.keys).len(), 2);
    r.run(EditRegions::one(RegionEdit::RemoveRegion(chorus)));
    assert!(r.project().instances.is_empty() && r.project().regions.is_empty());
    assert!(r.edit(vec![RegionEdit::RemoveRegion(chorus)]).is_err());
    r.round_trip();
}

#[test]
fn a_drag_of_a_box_is_one_undo_step() {
    let mut r = Rig::new();
    let (region, id) = r.region(&[r.keys], 1, vec![note(0, PPQ, 60)], 0);
    let other = r.instance(region, 4 * BAR);
    let steps = r.doc.history().undo_len();
    for start in [PPQ, 2 * PPQ, BAR] {
        let moved = RegionEdit::MoveInstance(id, TickTime(start));
        r.doc.execute(EditRegions::one(moved)).unwrap();
    }
    assert_eq!(r.doc.history().undo_len(), steps + 1);
    assert_eq!(
        r.doc.history().undo_label().as_deref(),
        Some("Move Instance")
    );
    // Past the other one: the list stays sorted.
    r.doc
        .execute(EditRegions::one(RegionEdit::MoveInstance(
            id,
            TickTime(6 * BAR),
        )))
        .unwrap();
    let order: Vec<InstanceId> = r.project().instances.iter().map(|i| i.id).collect();
    assert_eq!(order, [other, id]);
    // Another instance's move is another step.
    r.doc
        .execute(EditRegions::one(RegionEdit::MoveInstance(
            other,
            TickTime(2 * BAR),
        )))
        .unwrap();
    assert_eq!(r.doc.history().undo_len(), steps + 2);
    r.doc.undo().unwrap();
    r.doc.undo().unwrap();
    assert_eq!(r.project().instance(id).unwrap().start, TickTime(0));
    r.doc.redo().unwrap();
    assert_eq!(r.project().instance(id).unwrap().start, TickTime(6 * BAR));
    r.round_trip();
}

#[test]
fn removing_a_track_takes_it_out_of_regions() {
    let mut r = Rig::new();
    let (both, first) = r.region(&[r.keys, r.bass], 1, vec![note(0, PPQ, 60)], 0);
    let (solo, _) = r.region(&[r.bass], 1, vec![note(0, PPQ, 36)], 2 * BAR);
    let e = exception(0, PPQ, (0, 127), &[r.bass]);
    let mixed = exception(0, PPQ, (0, 127), &[r.keys, r.bass]);
    r.edit(vec![
        RegionEdit::AddException(first, e),
        RegionEdit::AddException(first, mixed.clone()),
    ])
    .unwrap();
    let before = r.project().clone();

    let changes = r.run(RemoveTrack::new(r.bass));
    assert_eq!(r.project().validate(), Ok(()));
    assert!(
        r.project().region(solo).is_none(),
        "left without instruments"
    );
    assert_eq!(r.project().instances.len(), 1);
    let left = r.project().region(both).unwrap();
    assert_eq!(left.tracks().collect::<Vec<_>>(), [r.keys]);
    let kept = &r.project().instances[0].exceptions;
    assert_eq!(kept.len(), 1);
    assert_eq!(
        (kept[0].id, kept[0].tracks.as_slice()),
        (mixed.id, &[r.keys][..])
    );
    for change in [
        Change::Region(both),
        Change::Region(solo),
        Change::InstanceList,
    ] {
        assert!(changes.contains(&change), "{change:?}");
    }

    r.doc.undo().unwrap();
    assert_eq!(r.project(), &before);
    // A track in no region leaves them alone.
    r.run(RemoveTrack::new(r.voice));
    assert_eq!(r.project().regions, before.regions);
    r.round_trip();
}

#[test]
fn linking_moves_the_notes_of_a_stretch_into_a_region() {
    let mut r = Rig::new();
    let mut silent = note(BAR + PPQ, PPQ, 65);
    silent.muted = true;
    let on_keys = vec![
        note(0, 2 * BAR, 48), // starts before the box: stays plain
        Note {
            lyric: Lyric::new("Glo", "glɔ"),
            ..note(BAR, PPQ, 60)
        },
        silent,
        note(2 * BAR - 1, BAR, 62), // runs past the box: goes in whole
        note(2 * BAR, PPQ, 64),     // starts at the box's end: stays plain
    ];
    let ids: Vec<NoteUid> = on_keys.iter().map(|n| n.id).collect();
    r.run(AddNotes {
        home: NoteHome::Track(r.keys),
        notes: on_keys,
    });
    let heard = r.heard(r.keys);

    let region = Region::new("Verse", Color(9, 9, 9), TickTime(BAR), [r.keys, r.bass]);
    let instance = Instance::new(region.id, TickTime(BAR));
    let (region_id, instance_id) = (region.id, instance.id);
    let steps = r.doc.history().undo_len();
    r.run(link(r.project(), region, instance).unwrap());
    assert_eq!(r.doc.history().undo_len(), steps + 1);
    assert_eq!(
        r.doc.history().undo_label().as_deref(),
        Some("Create Linked Region")
    );

    assert_eq!(r.heard(r.keys), heard, "nothing sounds different");
    let plain: Vec<NoteUid> = r.project().tracks[0].notes.iter().map(|n| n.id).collect();
    assert_eq!(plain, [ids[0], ids[4]]);
    let stored = r
        .project()
        .notes(NoteHome::Region(region_id, r.keys))
        .unwrap();
    let stored: Vec<(NoteUid, i64, bool)> =
        stored.iter().map(|n| (n.id, n.start.0, n.muted)).collect();
    assert_eq!(
        stored,
        [
            (ids[1], 0, false),
            (ids[2], PPQ, true),
            (ids[3], BAR - 1, false)
        ]
    );

    let lyrics = |r: &Rig| -> Vec<Lyric> {
        let heard = r.project().heard_notes(r.keys);
        heard.iter().map(|h| h.note.lyric.clone()).collect()
    };
    let sung = [1].map(|at| (at, Lyric::new("Glo", "glɔ")));
    let with_words = |lyrics: Vec<Lyric>| -> Vec<(usize, Lyric)> {
        let words = lyrics.into_iter().enumerate();
        words.filter(|(_, lyric)| !lyric.is_empty()).collect()
    };
    assert_eq!(with_words(lyrics(&r)), sung, "the linked note is sung");

    // And back to plain notes, under the IDs they sounded with.
    r.run(unlink(r.project(), instance_id).unwrap());
    assert_eq!(r.doc.history().undo_label().as_deref(), Some("Unlink"));
    assert_eq!(r.heard(r.keys), heard);
    assert_eq!(with_words(lyrics(&r)), sung, "and so is the plain one");
    assert!(r.project().regions.is_empty() && r.project().instances.is_empty());
    let notes = &r.project().tracks[0].notes;
    assert_eq!(notes.len(), 5);
    assert!(
        notes
            .iter()
            .any(|n| n.id == sounding_id(instance_id, &[], ids[1]))
    );
    assert_eq!(notes.iter().filter(|n| n.muted).count(), 1);
    r.round_trip();
}

#[test]
fn linking_the_wrong_things_is_refused() {
    let r = Rig::new();
    let region = Region::new("Verse", Color(9, 9, 9), TickTime(BAR), [r.keys]);
    let stray = Instance::new(RegionId::new(), TickTime(0));
    assert!(link(r.project(), region, stray).is_err());
    let audio = Region::new("Verse", Color(9, 9, 9), TickTime(BAR), [r.voice]);
    let instance = Instance::new(audio.id, TickTime(0));
    assert!(link(r.project(), audio, instance).is_err());
    assert!(unlink(r.project(), InstanceId::new()).is_err());
    assert!(resize_region(r.project(), RegionId::new(), TickTime(BAR)).is_err());
}

#[test]
fn unlinking_one_instance_keeps_what_it_left_out_and_the_others_linked() {
    let mut r = Rig::new();
    let (chorus, [first, second], inside, inner_note) = nested(&mut r);
    let e = exception(0, PPQ, (0, 127), &[r.keys]);
    r.edit(vec![
        RegionEdit::AddException(first, e),
        RegionEdit::SetInstance(second, InstanceField::Muted(true)),
    ])
    .unwrap();
    let heard = r.project().heard_notes(r.keys);
    assert_eq!(spans(&heard), [(2 * PPQ, PPQ / 2, 72)]);

    r.run(unlink(r.project(), first).unwrap());
    let after = r.project().heard_notes(r.keys);
    assert_eq!(spans(&after), spans(&heard));
    assert_eq!(
        after[0].note.id, heard[0].note.id,
        "the sounding keeps its ID"
    );
    assert_eq!(
        after[0].note.id,
        sounding_id(first, &[inside.id], inner_note.id)
    );
    assert_eq!(after[0].home, NoteHome::Track(r.keys));
    assert!(r.project().region(chorus).is_some());

    // A muted instance becomes muted notes.
    r.run(unlink(r.project(), second).unwrap());
    assert_eq!(spans(&r.project().heard_notes(r.keys)), spans(&heard));
    assert_eq!(
        r.project().tracks[0]
            .notes
            .iter()
            .filter(|n| n.muted)
            .count(),
        2
    );
    assert!(r.project().regions.is_empty());
    r.round_trip();
}

#[test]
fn a_shorter_box_leaves_its_notes_behind_as_plain_notes() {
    let mut r = Rig::new();
    let notes = vec![
        note(0, PPQ, 60),
        note(BAR, PPQ, 62),
        note(BAR + PPQ, PPQ, 64),
    ];
    let gone = notes[2].id;
    let (region, first) = r.region(&[r.keys], 2, notes, 0);
    let second = r.instance(region, 4 * BAR);
    let cut = exception(PPQ, 2 * BAR - PPQ, (64, 64), &[r.keys]);
    let late = exception(BAR + PPQ, PPQ, (0, 10), &[r.keys]);
    r.edit(vec![
        RegionEdit::AddException(second, cut.clone()),
        RegionEdit::AddException(second, late),
    ])
    .unwrap();
    let heard = r.project().heard_notes(r.keys);
    assert_eq!(heard.len(), 5);

    r.run(resize_region(r.project(), region, TickTime(BAR)).unwrap());
    assert_eq!(
        r.doc.history().undo_label().as_deref(),
        Some("Resize Linked Region")
    );
    assert_eq!(r.project().region(region).unwrap().length, TickTime(BAR));
    let after = r.project().heard_notes(r.keys);
    assert_eq!(
        after.iter().map(|h| &h.note).collect::<Vec<_>>(),
        heard.iter().map(|h| &h.note).collect::<Vec<_>>()
    );
    let plain: Vec<NoteUid> = r.project().tracks[0].notes.iter().map(|n| n.id).collect();
    assert_eq!(
        plain.len(),
        3,
        "two in the first instance, one in the second"
    );
    assert!(plain.contains(&sounding_id(first, &[], gone)));
    assert!(
        !plain.contains(&sounding_id(second, &[], gone)),
        "left out there"
    );
    // The exceptions fit the box again.
    let kept = &r.project().instance(second).unwrap().exceptions;
    assert_eq!(kept.len(), 1);
    assert_eq!((kept[0].id, kept[0].length), (cut.id, TickTime(BAR - PPQ)));

    // Longer again: the plain notes stay plain.
    r.run(resize_region(r.project(), region, TickTime(3 * BAR)).unwrap());
    assert_eq!(r.project().tracks[0].notes.len(), 3);
    // Into the next box: refused, and nothing changes.
    let before = r.project().clone();
    let into = resize_region(r.project(), region, TickTime(5 * BAR)).unwrap();
    assert!(r.doc.execute(into).is_err());
    assert_eq!(r.project(), &before);
    r.round_trip();
}

#[test]
fn a_note_source_tells_when_a_tracks_notes_may_have_changed() {
    let mut r = Rig::new();
    let (region, id) = r.region(&[r.keys, r.bass], 1, vec![note(0, PPQ, 60)], 0);
    let source = |r: &Rig, track| r.project().note_source(track).unwrap();
    let (keys, bass, voice) = (source(&r, r.keys), source(&r, r.bass), source(&r, r.voice));
    assert!(keys.same(&source(&r, r.keys)));
    assert!(r.project().note_source(TrackId::new()).is_none());
    // Asked of all tracks at once, the answers are the same.
    let sources = r.project().note_sources();
    assert!(keys.same(&sources.of(r.keys).unwrap()));
    assert!(bass.same(&sources.of(r.bass).unwrap()));
    assert!(sources.of(TrackId::new()).is_none());

    // A note for the bass: only the bass plays differently.
    r.run(AddNotes {
        home: NoteHome::Region(region, r.bass),
        notes: vec![note(0, PPQ, 36)],
    });
    assert!(keys.same(&source(&r, r.keys)));
    assert!(!bass.same(&source(&r, r.bass)));
    // A new name changes no notes.
    r.run(EditRegions::one(RegionEdit::SetRegion(
        region,
        RegionField::Name("Bridge".into()),
    )));
    assert!(keys.same(&source(&r, r.keys)));
    // A moved box does, on its instruments.
    r.run(EditRegions::one(RegionEdit::MoveInstance(
        id,
        TickTime(BAR),
    )));
    assert!(!keys.same(&source(&r, r.keys)));
    assert!(voice.same(&source(&r, r.voice)));
    // A note left out of one instance: only on the note's instrument.
    let (keys, bass) = (source(&r, r.keys), source(&r, r.bass));
    let stored = r.project().region(region).unwrap().parts[0].notes[0].id;
    let removed = vec![RemovedNote {
        path: vec![],
        note: stored,
    }];
    let changes = r.run(EditRegions::one(RegionEdit::SetInstance(
        id,
        InstanceField::Removed(removed),
    )));
    assert!(!keys.same(&source(&r, r.keys)));
    assert!(bass.same(&source(&r, r.bass)));
    assert!(changes.contains(&Change::Notes(r.keys)));
    assert!(!changes.contains(&Change::Notes(r.bass)));
    // A plain note.
    let keys = source(&r, r.keys);
    r.run(AddNotes {
        home: NoteHome::Track(r.keys),
        notes: vec![note(0, PPQ, 50)],
    });
    assert!(!keys.same(&source(&r, r.keys)));
}

#[test]
fn regions_are_saved_and_loaded() {
    let mut r = Rig::new();
    let (_, [first, _], inside, inner_note) = nested(&mut r);
    r.edit(vec![
        RegionEdit::AddException(first, exception(0, PPQ, (10, 20), &[r.keys])),
        RegionEdit::SetInstance(first, InstanceField::Muted(true)),
        RegionEdit::SetInstance(
            first,
            InstanceField::Removed(vec![RemovedNote {
                path: vec![inside.id],
                note: inner_note.id,
            }]),
        ),
    ])
    .unwrap();
    let json = bundle::to_json(r.project()).unwrap();
    let back = bundle::from_json(&json).unwrap();
    assert_eq!(&back, r.project());
    assert_eq!(back.heard_notes(r.keys), r.project().heard_notes(r.keys));

    // A file that breaks a rule does not load.
    let mut file: serde_json::Value = serde_json::from_str(&json).unwrap();
    file["project"]["instances"][1]["start"] = 1.into();
    assert!(matches!(
        bundle::from_json(&file.to_string()),
        Err(FormatError::Model(_))
    ));
}

#[test]
fn a_version_5_file_has_no_regions() {
    let mut r = Rig::new();
    r.run(AddNotes {
        home: NoteHome::Track(r.keys),
        notes: vec![note(0, PPQ, 60)],
    });
    let mut file: serde_json::Value =
        serde_json::from_str(&bundle::to_json(r.project()).unwrap()).unwrap();
    file["version"] = 5.into();
    let project = file["project"].as_object_mut().unwrap();
    assert!(project.remove("regions").is_some());
    assert!(project.remove("instances").is_some());
    let back = bundle::from_json(&file.to_string()).unwrap();
    assert_eq!(&back, r.project());
}

#[test]
fn every_place_a_linked_note_sounds_has_its_lyric() {
    let mut r = Rig::new();
    let mut sung = note(0, PPQ, 60);
    sung.lyric = Lyric::new("Glo", "glɔ");
    let (region, _) = r.region(&[r.keys], 1, vec![sung], 0);
    r.run(EditRegions::one(RegionEdit::AddInstance(Instance::new(
        region,
        TickTime(4 * PPQ),
    ))));
    let heard = r.project().heard_notes(r.keys);
    let lyrics: Vec<_> = heard.iter().map(|h| h.note.lyric.clone()).collect();
    assert_eq!(lyrics, [Lyric::new("Glo", "glɔ"), Lyric::new("Glo", "glɔ")]);
}

#[test]
fn a_step_reports_notes_only_where_they_may_sound_differently() {
    let mut r = Rig::new();
    let (region, id) = r.region(&[r.keys, r.bass], 1, vec![note(0, PPQ, 60)], 0);
    let (keys, bass) = (Change::Notes(r.keys), Change::Notes(r.bass));

    let renamed = r.run(EditRegions::one(RegionEdit::SetRegion(
        region,
        RegionField::Name("Bridge".into()),
    )));
    assert!(renamed.contains(&Change::Region(region)));
    assert!(!renamed.contains(&keys) && !renamed.contains(&bass));

    let only_keys = exception(0, PPQ, (0, 127), &[r.keys]);
    let left_out = r.run(EditRegions::one(RegionEdit::AddException(id, only_keys)));
    assert!(left_out.contains(&Change::InstanceList));
    assert!(left_out.contains(&keys) && !left_out.contains(&bass));

    let moved = r.run(EditRegions::one(RegionEdit::MoveInstance(
        id,
        TickTime(BAR),
    )));
    assert!(moved.contains(&keys) && moved.contains(&bass));
}

/// Regions nested as deep as allowed, outermost first, with one instance
/// of the outermost at the start of the song.
fn four_deep(r: &mut Rig) -> Vec<RegionId> {
    let mut chain: Vec<Region> = (0..MAX_REGION_DEPTH as i64)
        .map(|depth| {
            let length = TickTime((8 - depth) * BAR);
            let mut region = Region::new(format!("R{depth}"), Color(0, 0, 0), length, [r.keys]);
            region.parts[0] = RegionPart::new(r.keys, vec![note(0, PPQ, 60 + depth as u8)]);
            region
        })
        .collect();
    for i in 0..chain.len() - 1 {
        chain[i].nested = vec![NestedInstance::new(chain[i + 1].id, TickTime(0))];
    }
    let ids = chain.iter().map(|r| r.id).collect();
    let top = Instance::new(chain[0].id, TickTime(0));
    let regions = chain
        .into_iter()
        .map(|r| RegionEdit::AddRegion(Arc::new(r)));
    let mut edits: Vec<RegionEdit> = regions.collect();
    edits.push(RegionEdit::AddInstance(top));
    r.edit(edits).unwrap();
    ids
}

#[test]
fn a_note_source_sees_the_innermost_region() {
    let mut r = Rig::new();
    let chain = four_deep(&mut r);
    let innermost = *chain.last().unwrap();
    let source = |r: &Rig| r.project().note_source(r.keys).unwrap();
    let before = source(&r);
    r.run(EditRegions::one(RegionEdit::SetRegion(
        innermost,
        RegionField::Name("Deep".into()),
    )));
    assert!(before.same(&source(&r)), "a name changes no notes");
    let added = r.run(AddNotes {
        home: NoteHome::Region(innermost, r.keys),
        notes: vec![note(PPQ, PPQ, 90)],
    });
    assert!(added.contains(&Change::Notes(r.keys)));
    assert!(!before.same(&source(&r)));
    assert_eq!(r.heard(r.keys).len(), 5);
}

#[test]
fn only_a_drag_merges() {
    let mut r = Rig::new();
    let (region, id) = r.region(&[r.keys], 2, vec![note(0, PPQ, 60)], 0);
    let e = exception(0, PPQ, (0, 127), &[r.keys]);
    r.edit(vec![RegionEdit::AddException(id, e.clone())])
        .unwrap();
    let steps = |r: &Rig| r.doc.history().undo_len();
    let run = |r: &mut Rig, command: EditRegions| r.doc.execute(command).unwrap();
    let one = EditRegions::one;

    // Each of these set the same thing twice: one step.
    let drags = [
        |_, at| RegionEdit::SetRegion(at, RegionField::Length(TickTime(3 * BAR))),
        |_, at| RegionEdit::SetRegion(at, RegionField::Color(Color(7, 7, 7))),
    ];
    for drag in drags {
        let before = steps(&r);
        run(&mut r, one(drag(id, region)));
        run(&mut r, one(drag(id, region)));
        assert_eq!(steps(&r), before + 1);
        r.doc.seal();
    }
    let before = steps(&r);
    for length in [2 * PPQ, 3 * PPQ] {
        let longer = Exception {
            length: TickTime(length),
            ..e.clone()
        };
        run(&mut r, one(RegionEdit::SetException(longer)));
    }
    assert_eq!(steps(&r), before + 1);
    r.doc.seal();

    // A name typed twice is two steps, and so is muting twice.
    let before = steps(&r);
    for name in ["A", "B"] {
        let field = RegionField::Name(name.into());
        run(&mut r, one(RegionEdit::SetRegion(region, field)));
    }
    for muted in [true, false] {
        let field = InstanceField::Muted(muted);
        run(&mut r, one(RegionEdit::SetInstance(id, field)));
    }
    assert_eq!(steps(&r), before + 4);
    r.doc.seal();

    // A move under another name is not part of a drag that follows.
    let before = steps(&r);
    let moved = |at| vec![RegionEdit::MoveInstance(id, TickTime(at))];
    run(&mut r, EditRegions::new("Nudge", moved(BAR)));
    run(&mut r, one(moved(2 * BAR).remove(0)));
    assert_eq!(steps(&r), before + 2);
    r.round_trip();
}

#[test]
fn a_new_region_needs_an_instance() {
    let mut r = Rig::new();
    let region = Region::new("Verse", Color(1, 1, 1), TickTime(BAR), [r.keys]);
    let steps = r.doc.history().undo_len();
    assert!(
        r.edit(vec![RegionEdit::AddRegion(Arc::new(region))])
            .is_err()
    );
    assert_eq!(r.doc.history().undo_len(), steps);
    assert!(r.project().regions.is_empty());
}

#[test]
fn an_id_in_use_is_refused() {
    let mut r = Rig::new();
    let taken = note(0, PPQ, 60);
    r.run(AddNotes {
        home: NoteHome::Track(r.bass),
        notes: vec![taken.clone()],
    });
    let (region, id) = r.region(&[r.keys], 1, vec![note(0, PPQ, 60)], 0);
    // A new region with a note that is already on a track.
    let mut again = Region::new("Verse", Color(1, 1, 1), TickTime(BAR), [r.keys]);
    again.parts[0] = RegionPart::new(r.keys, vec![taken.clone()]);
    let instance = Instance::new(again.id, TickTime(4 * BAR));
    let edits = vec![
        RegionEdit::AddRegion(Arc::new(again)),
        RegionEdit::AddInstance(instance),
    ];
    assert!(r.edit(edits).is_err());
    // The same through a replaced list of parts.
    let parts = vec![RegionPart::new(r.keys, vec![taken])];
    let field = RegionField::Parts(parts);
    assert!(r.edit(vec![RegionEdit::SetRegion(region, field)]).is_err());
    // An instance may be taken out and put back in one step.
    let back = r.project().instance(id).unwrap().clone();
    r.edit(vec![
        RegionEdit::RemoveInstance(id),
        RegionEdit::AddInstance(back),
    ])
    .unwrap();
    r.round_trip();
}

#[test]
fn nesting_cannot_multiply_without_end() {
    // Each level holds 64 of the next: one instance is 64 * 64 * 64 boxes
    // of the innermost region, about half of what a project may hold.
    let mut r = Rig::new();
    let mut inner = Region::new("R3", Color(0, 0, 0), TickTime(1), [r.keys]);
    inner.parts[0] = RegionPart::new(r.keys, vec![note(0, 1, 60)]);
    let mut edits = Vec::new();
    for level in 0..3 {
        let length = inner.length.0 * 64;
        let mut outer = Region::new(
            format!("R{level}"),
            Color(0, 0, 0),
            TickTime(length),
            [r.keys],
        );
        let starts = (0..64).map(|i| TickTime(i * inner.length.0));
        outer.nested = starts.map(|s| NestedInstance::new(inner.id, s)).collect();
        edits.push(RegionEdit::AddRegion(Arc::new(inner)));
        inner = outer;
    }
    let (top, length) = (inner.id, inner.length.0);
    edits.push(RegionEdit::AddRegion(Arc::new(inner)));
    edits.push(RegionEdit::AddInstance(Instance::new(top, TickTime(0))));
    r.edit(edits).unwrap();
    assert_eq!(r.heard(r.keys).len(), 64 * 64 * 64);

    let second = Instance::new(top, TickTime(length));
    let refused = r.edit(vec![RegionEdit::AddInstance(second.clone())]);
    assert!(refused.is_err());
    // Nor does a note in the innermost region, which sounds in each of
    // its boxes: two more would pass the limit, and the saved project
    // would not open again.
    let named = |r: &&Arc<Region>| r.name == "R3";
    let innermost = r.project().regions.iter().find(named).unwrap().id;
    let before = r.project().clone();
    let add = |notes| AddNotes {
        home: NoteHome::Region(innermost, r.keys),
        notes,
    };
    let two = vec![note(0, 1, 61), note(0, 1, 62)];
    assert!(r.doc.execute(add(two)).is_err());
    assert_eq!(r.project(), &before);
    // One fits.
    r.doc.execute(add(vec![note(0, 1, 61)])).unwrap();
    assert_eq!(r.project().validate(), Ok(()));
    r.doc.undo().unwrap();
    // A file made by hand is held to the same.
    let mut project = r.project().clone();
    project.instances.push(second);
    assert!(project.validate().is_err());
}

#[test]
fn lengths_out_of_range_are_refused_cleanly() {
    let mut r = Rig::new();
    let (outer, _) = r.region(&[r.keys], 2, vec![note(0, PPQ, 60)], 0);
    let endless = Region::new("Endless", Color(0, 0, 0), TickTime(i64::MAX), [r.keys]);
    let nested = vec![NestedInstance::new(endless.id, TickTime(PPQ))];
    let edits = vec![
        RegionEdit::AddRegion(Arc::new(endless.clone())),
        RegionEdit::SetRegion(outer, RegionField::Nested(nested)),
    ];
    assert!(r.edit(edits).is_err());
    let far = Instance::new(endless.id, TickTime(i64::MAX));
    let edits = vec![
        RegionEdit::AddRegion(Arc::new(endless.clone())),
        RegionEdit::AddInstance(far.clone()),
    ];
    assert!(r.edit(edits).is_err());
    assert!(link(r.project(), endless.clone(), far).is_err());
    let first = Instance::new(endless.id, TickTime(4 * BAR));
    assert!(link(r.project(), endless, first).is_err());
}

#[test]
fn a_region_starts_with_an_instance_that_plays_all_of_it() {
    let mut r = Rig::new();
    r.run(AddNotes {
        home: NoteHome::Track(r.keys),
        notes: vec![note(0, PPQ, 60)],
    });
    let region = Region::new("Verse", Color(9, 9, 9), TickTime(BAR), [r.keys]);
    let plain = Instance::new(region.id, TickTime(0));
    let muted = Instance {
        muted: true,
        ..plain.clone()
    };
    assert!(link(r.project(), region.clone(), muted).is_err());
    let with_exception = Instance {
        exceptions: vec![exception(0, PPQ, (0, 127), &[r.keys])],
        ..plain.clone()
    };
    assert!(link(r.project(), region.clone(), with_exception).is_err());
    assert!(link(r.project(), region, plain).is_ok());
}

/// What a file may say of a region's notes: what a track's notes are held
/// to, and each starts inside the region.
#[test]
fn a_regions_stored_notes_are_checked_like_a_tracks() {
    let mut r = Rig::new();
    let (region, _) = r.region(&[r.keys], 1, vec![note(0, PPQ, 60), note(PPQ, PPQ, 62)], 0);
    let crafted = |change: &dyn Fn(&mut Vec<Note>)| {
        let mut project = r.project().clone();
        let stored = project.regions.iter_mut().find(|x| x.id == region);
        let part = &mut Arc::make_mut(stored.unwrap()).parts[0];
        change(Arc::make_mut(&mut part.notes));
        project.validate()
    };
    let refused = |why: &str| Err(ModelError::Invalid(why.into()));
    assert_eq!(crafted(&|_| ()), Ok(()));
    assert_eq!(
        crafted(&|notes| notes.swap(0, 1)),
        refused(&format!("notes of region {region} are not sorted"))
    );
    assert_eq!(
        crafted(&|notes| notes[1].start = TickTime(BAR)),
        refused("a linked note must start inside its region")
    );
    // Of several faults a note's own comes first, and the order last.
    let outside = |notes: &mut Vec<Note>| notes[0].start = TickTime(BAR);
    assert_eq!(
        crafted(&|notes| {
            outside(notes);
            notes[1].length = TickTime(0);
        }),
        refused("note length must be positive")
    );
    assert_eq!(
        crafted(&outside),
        refused("a linked note must start inside its region"),
        "it is out of order there too"
    );
}
