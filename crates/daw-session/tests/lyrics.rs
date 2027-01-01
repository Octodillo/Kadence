//! Written lyrics are sung: the session gives a Choir the words of its
//! track's notes, when the graph is built and whenever the notes change.

use daw_core::event::EventList;
use daw_core::time::{PPQ, TickTime};
use daw_engine::{EngineConfig, EngineProcessor};
use daw_model::commands::{AddDevice, AddNotes, AddTrack, EditNotes};
use daw_model::{
    Device, DeviceSource, Document, Lyric, Note, NoteHome, Project, ProjectSnapshot, Track,
    TrackId, TrackKind,
};
use daw_session::export::{Progress, RenderSettings, render};
use daw_session::{Session, SessionConfig};

const RATE: usize = 48_000;
/// Where the one note starts: at the third beat of 120 bpm.
const NOTE_AT: usize = RATE;

fn builtin(name: &str, kind: &str) -> Device {
    let kind = kind.into();
    Device::new(name, DeviceSource::Builtin { kind })
}

/// A song of one instrument track with one long note, sung on `ipa` if
/// that is not empty. The track's instrument is added by the test.
fn song(ipa: &str) -> (Document, TrackId, Note) {
    let mut doc = Document::new(Project::new("song"));
    let track = Track::new(TrackKind::Instrument, "Voices");
    let id = track.id;
    doc.execute(AddTrack::new(0, track)).unwrap();
    let mut note = Note::new(TickTime(2 * PPQ), TickTime(2 * PPQ), 57, 0.8);
    note.lyric = Lyric::new("", ipa);
    let (home, notes) = (NoteHome::Track(id), vec![note.clone()]);
    doc.execute(AddNotes { home, notes }).unwrap();
    (doc, id, note)
}

fn add_choir(doc: &mut Document, track: TrackId) {
    let device = builtin("Choir", "daw.choir");
    let index = 0;
    doc.execute(AddDevice {
        track,
        index,
        device,
    })
    .unwrap();
}

/// A session that plays to nowhere, and what runs its audio.
fn session() -> (Session, EngineProcessor) {
    Session::new(SessionConfig {
        engine: EngineConfig {
            sample_rate: RATE as f64,
            max_frames: 1024,
            ..Default::default()
        },
        inputs: 0,
        outputs: 2,
    })
}

/// Plays on until `until` frames have been played, and adds the left
/// channel to `out`.
fn play_on(session: &mut Session, proc: &mut EngineProcessor, out: &mut Vec<f32>, until: usize) {
    let events = EventList::with_capacity(0);
    let (mut l, mut r) = (vec![0.0; 256], vec![0.0; 256]);
    while out.len() < until {
        let n = 256.min(until - out.len());
        let mut outs: [&mut [f32]; 2] = [&mut l[..n], &mut r[..n]];
        proc.process(n, &[], &mut outs, &events);
        out.extend(&l[..n]);
        session.collect_garbage();
    }
}

/// The first two seconds of the song as an export renders them, left
/// channel.
fn exported(snapshot: &ProjectSnapshot) -> Vec<f32> {
    let settings = RenderSettings {
        start: TickTime(0),
        end: TickTime(4 * PPQ),
        tail_seconds: 0.0,
        sample_rate: RATE as u32,
    };
    let mut out = Vec::new();
    let progress = Progress::default();
    render(snapshot, None, None, &settings, &progress, |planes| {
        out.extend(planes[0]);
        Ok(())
    })
    .unwrap();
    out
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
}

/// How loud it is just before the note starts, where the "s" that leads
/// into a sung "sɑ" is and a note without words has nothing yet, next
/// to the note itself.
fn led_into(x: &[f32]) -> f32 {
    let lead = rms(&x[NOTE_AT - RATE / 12..NOTE_AT - RATE / 100]);
    lead / rms(&x[NOTE_AT + RATE / 2..NOTE_AT + RATE])
}

#[test]
fn a_note_with_a_lyric_is_sung_on_it_in_playback_and_in_an_export() {
    let (mut wordless, track, _) = song("");
    add_choir(&mut wordless, track);
    let (mut sung, track, _) = song("sɑ");
    add_choir(&mut sung, track);

    let plain = exported(&wordless.snapshot());
    assert_eq!(led_into(&plain), 0.0, "a note without words starts on time");
    let with_words = exported(&sung.snapshot());
    assert!(led_into(&with_words) > 0.05, "{}", led_into(&with_words));

    let (mut session, mut proc) = session();
    session.sync(&sung.snapshot()).unwrap();
    session.play().unwrap();
    let mut played = Vec::new();
    play_on(&mut session, &mut proc, &mut played, 2 * RATE);
    assert!(led_into(&played) > 0.05, "{}", led_into(&played));
}

/// Also when the choir was told of the note already, half a second
/// before it, as long as no singer has begun it.
#[test]
fn a_lyric_written_while_the_song_plays_is_sung_when_its_note_comes() {
    for written_at in [RATE / 20, RATE / 2] {
        let (mut doc, track, mut note) = song("");
        add_choir(&mut doc, track);
        let (mut session, mut proc) = session();
        session.sync(&doc.snapshot()).unwrap();
        session.play().unwrap();
        let mut played = Vec::new();
        play_on(&mut session, &mut proc, &mut played, written_at);

        note.lyric = Lyric::new("Sa", "sɑ");
        let (home, notes) = (NoteHome::Track(track), vec![note.clone()]);
        doc.execute(EditNotes { home, notes }).unwrap();
        session.sync(&doc.snapshot()).unwrap();
        assert!(!session.wants_sync());
        play_on(&mut session, &mut proc, &mut played, 2 * RATE);
        assert!(led_into(&played) > 0.05, "{}", led_into(&played));

        // And taken away again, the next time round the note has no words.
        note.lyric = Lyric::default();
        let (home, notes) = (NoteHome::Track(track), vec![note]);
        doc.execute(EditNotes { home, notes }).unwrap();
        session.sync(&doc.snapshot()).unwrap();
        session.locate(TickTime(0)).unwrap();
        let mut again = Vec::new();
        play_on(&mut session, &mut proc, &mut again, 2 * RATE);
        assert!(led_into(&again) < 0.001, "{}", led_into(&again));
    }
}

/// The notes were there first and do not change: the choir that comes to
/// the track later is given their words all the same.
#[test]
fn a_choir_put_on_a_track_that_has_lyrics_sings_them() {
    let (mut doc, track, _) = song("sɑ");
    let synth = builtin("Synth", "daw.synth");
    let index = 0;
    doc.execute(AddDevice {
        track,
        index,
        device: synth,
    })
    .unwrap();
    let (mut session, mut proc) = session();
    session.sync(&doc.snapshot()).unwrap();
    session.play().unwrap();
    let mut played = Vec::new();
    play_on(&mut session, &mut proc, &mut played, RATE / 20);

    add_choir(&mut doc, track);
    session.sync(&doc.snapshot()).unwrap();
    play_on(&mut session, &mut proc, &mut played, 2 * RATE);
    assert!(led_into(&played) > 0.05, "{}", led_into(&played));
}

/// The graph is built anew for something else: the choir that plays on
/// in it still gets the words written after.
#[test]
fn a_choir_kept_through_a_new_graph_still_gets_new_words() {
    let (mut doc, track, mut note) = song("");
    add_choir(&mut doc, track);
    let (mut session, mut proc) = session();
    session.sync(&doc.snapshot()).unwrap();
    session.play().unwrap();
    let mut played = Vec::new();
    play_on(&mut session, &mut proc, &mut played, RATE / 20);

    let other = Track::new(TrackKind::Audio, "Other");
    doc.execute(AddTrack::new(1, other)).unwrap();
    session.sync(&doc.snapshot()).unwrap();
    play_on(&mut session, &mut proc, &mut played, RATE / 10);

    note.lyric = Lyric::new("Sa", "sɑ");
    let (home, notes) = (NoteHome::Track(track), vec![note]);
    doc.execute(EditNotes { home, notes }).unwrap();
    session.sync(&doc.snapshot()).unwrap();
    play_on(&mut session, &mut proc, &mut played, 2 * RATE);
    assert!(led_into(&played) > 0.05, "{}", led_into(&played));
}

fn rewrite(doc: &mut Document, track: TrackId, note: &mut Note, ipa: &str) {
    note.lyric = Lyric::new("", ipa);
    let (home, notes) = (NoteHome::Track(track), vec![note.clone()]);
    doc.execute(EditNotes { home, notes }).unwrap();
}

/// More edits than a choir takes between two blocks (the audio stalls, or
/// a drag edits faster than it runs): the session says it has more to
/// send, holds the notes back with the words, and the last words written
/// are the ones sung.
#[test]
fn words_written_faster_than_the_choir_takes_them_are_sent_when_it_has_room() {
    let (mut doc, track, mut note) = song("");
    add_choir(&mut doc, track);
    let (mut session, mut proc) = session();
    session.sync(&doc.snapshot()).unwrap();
    session.play().unwrap();
    let mut played = Vec::new();
    play_on(&mut session, &mut proc, &mut played, RATE / 20);

    // No block runs meanwhile.
    let mut edits = 0;
    while !session.wants_sync() {
        rewrite(&mut doc, track, &mut note, ["mɑ", "nɑ"][edits % 2]);
        session.sync(&doc.snapshot()).unwrap();
        edits += 1;
        assert!(edits < 100, "the choir never fell behind");
    }
    rewrite(&mut doc, track, &mut note, "sɑ");
    session.sync(&doc.snapshot()).unwrap();
    assert!(session.wants_sync());
    assert!(session.warnings().is_empty(), "{:?}", session.warnings());

    play_on(&mut session, &mut proc, &mut played, RATE / 10);
    session.sync(&doc.snapshot()).unwrap();
    assert!(!session.wants_sync());
    play_on(&mut session, &mut proc, &mut played, 2 * RATE);
    assert!(led_into(&played) > 0.05, "{}", led_into(&played));
}

/// A graph the engine could not take leaves the choir that plays on with
/// its way to be sent words.
#[test]
fn a_choir_still_gets_words_after_a_graph_the_engine_refused() {
    let (mut doc, track, mut note) = song("");
    add_choir(&mut doc, track);
    let (mut session, mut proc) = session();
    session.sync(&doc.snapshot()).unwrap();
    session.play().unwrap();
    let mut played = Vec::new();
    play_on(&mut session, &mut proc, &mut played, RATE / 20);

    // The engine's queue is full when a new graph comes.
    let other = Track::new(TrackKind::Audio, "Other");
    doc.execute(AddTrack::new(1, other)).unwrap();
    let mut refused = false;
    for _ in 0..10_000 {
        if session.locate(TickTime(0)).is_err() {
            refused = session.sync(&doc.snapshot()).is_err();
            break;
        }
    }
    assert!(refused, "the queue never filled");
    played.clear();
    play_on(&mut session, &mut proc, &mut played, RATE / 20);

    rewrite(&mut doc, track, &mut note, "sɑ");
    session.sync(&doc.snapshot()).unwrap();
    play_on(&mut session, &mut proc, &mut played, 2 * RATE);
    assert!(led_into(&played) > 0.05, "{}", led_into(&played));
}
