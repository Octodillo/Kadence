//! Gives a device that sings its track's lyrics (the Choir) the words of
//! the track's notes, and again whenever those notes change.

use std::sync::Arc;

use daw_devices::{Words, WordsFeed};
use daw_model::NoteSource;

/// A singing device's feed, and what the words it was sent came from.
pub(crate) struct Singing {
    feed: WordsFeed,
    /// Where the words the device has came from.
    has: Option<NoteSource>,
    /// Words the device had no room for yet, and where they came from.
    waiting: Option<(NoteSource, Arc<Words>)>,
}

impl Singing {
    pub fn new(feed: WordsFeed) -> Self {
        Self {
            feed,
            has: None,
            waiting: None,
        }
    }

    /// Whether the device has the words of the notes that come from
    /// `source`.
    pub fn has(&self, source: &NoteSource) -> bool {
        self.has.as_ref().is_some_and(|has| has.same(source))
    }

    /// Sends the device `words`, those of the notes that come from
    /// `source`, unless it has them, and says whether it has them now.
    ///
    /// Send them before the notes themselves go to the track's player, and
    /// hold the notes back while this says no: a note the device is told of
    /// with little time left is begun at once, on the words it has then.
    /// Words it had no room for are kept, so trying again costs little.
    pub fn follow(&mut self, source: &NoteSource, words: impl FnOnce() -> Words) -> bool {
        if self.has(source) {
            return true;
        }
        let kept = self.waiting.take().filter(|(from, _)| from.same(source));
        let words = kept.map_or_else(|| Arc::new(words()), |(_, w)| w);
        match self.feed.send(words) {
            Ok(()) => self.has = Some(source.clone()),
            Err(words) => self.waiting = Some((source.clone(), words)),
        }
        self.waiting.is_none()
    }

    /// Frees the words the device is done with.
    pub fn collect_garbage(&mut self) {
        self.feed.collect_garbage();
    }
}

#[cfg(test)]
mod tests {
    use daw_core::time::{PPQ, TickTime};
    use daw_devices::Device as _;
    use daw_midi::model::Played;
    use daw_model::commands::{AddDevice, AddNotes, AddTrack, EditNotes};
    use daw_model::{
        Device, DeviceSource, Document, Lyric, Note, NoteHome, Project, Track, TrackId, TrackKind,
    };

    use crate::build::{Structure, graph};

    use super::*;

    /// A track with one note that has a lyric, and the note.
    fn song() -> (Document, TrackId, Note) {
        let mut doc = Document::new(Project::new("song"));
        let track = Track::new(TrackKind::Instrument, "Voices");
        let id = track.id;
        doc.execute(AddTrack::new(0, track)).unwrap();
        let mut note = Note::new(TickTime(0), TickTime(PPQ), 60, 0.8);
        note.lyric = Lyric::new("la", "lɑ");
        let (home, notes) = (NoteHome::Track(id), vec![note.clone()]);
        doc.execute(AddNotes { home, notes }).unwrap();
        (doc, id, note)
    }

    fn rewrite(doc: &mut Document, track: TrackId, note: &mut Note, ipa: &str) {
        note.lyric = Lyric::new("", ipa);
        let (home, notes) = (NoteHome::Track(track), vec![note.clone()]);
        doc.execute(EditNotes { home, notes }).unwrap();
    }

    /// A graph that gives a singing device a track's notes comes with the
    /// words: a block may run between the graph and anything sent after
    /// it, and in that block the device is told of the next notes.
    #[test]
    fn a_graph_that_gives_a_device_the_notes_comes_with_their_words() {
        let (mut doc, track, _) = song();
        let builtin = |kind: &str| Device::new(kind, DeviceSource::Builtin { kind: kind.into() });
        let (mut session, _proc) = crate::Session::new(crate::SessionConfig::default());
        // The notes go to a synth first: a choir that comes later takes
        // over a player that has them already.
        for (at, kind) in [(0, "daw.synth"), (0, "daw.choir")] {
            let (index, device) = (at, builtin(kind));
            let add = AddDevice {
                track,
                index,
                device,
            };
            doc.execute(add).unwrap();
            let snapshot = doc.snapshot();
            let structure = Structure::of(&snapshot, &session.suspended, &session.midi_sources);
            let old = session.built.take().unwrap_or_default();
            let (_, build) = graph(&mut session, &snapshot, structure, old);
            session.built = Some(build.built);
        }
        let built = session.built.as_ref().unwrap();
        let source = doc.project().note_source(track).unwrap();
        let singing: Vec<_> = built.singing.values().collect();
        assert_eq!(singing.len(), 1);
        assert!(singing[0].has(&source));
    }

    /// Words a device has are not made or sent again, and words it had no
    /// room for are kept and not taken for sent.
    #[test]
    fn words_a_device_has_are_not_sent_twice_and_refused_words_wait() {
        let (mut doc, track, mut note) = song();
        // A choir that never plays takes nothing, so its feed fills up.
        let mut choir = daw_devices::Choir::new();
        let feed = choir.open_words_feed().expect("a choir sings words");
        let mut singing = Singing::new(feed);
        let mut read = 0;
        let mut sent = 0;
        loop {
            let source = doc.project().note_source(track).unwrap();
            let mut played = || {
                read += 1;
                Words::new(Played::by(doc.project(), track).lyrics())
            };
            if !singing.follow(&source, &mut played) {
                break;
            }
            // The same notes again: they are not read, so nothing is sent.
            for _ in 0..20 {
                assert!(singing.follow(&source, &mut played));
            }
            sent += 1;
            assert_eq!(read, sent);
            assert!(sent < 100, "the feed never filled");
            rewrite(&mut doc, track, &mut note, ["lɑ", "mi"][sent % 2]);
        }
        assert!(sent > 2, "{sent}");
        // What it had no room for is tried again without reading the
        // notes again, and is not what it has.
        let source = doc.project().note_source(track).unwrap();
        assert!(!singing.has(&source));
        assert!(!singing.follow(&source, || unreachable!("the words were kept")));
        // Newer notes take the place of those that waited.
        rewrite(&mut doc, track, &mut note, "so");
        let newer = doc.project().note_source(track).unwrap();
        let mut made = false;
        let played = || {
            made = true;
            Words::new(Played::by(doc.project(), track).lyrics())
        };
        assert!(!singing.follow(&newer, played));
        assert!(made);
        assert!(singing.waiting.is_some_and(|(from, _)| from.same(&newer)));
    }
}
