//! Gives a device that sings its track's lyrics (the Choir) the words of
//! the track's notes, and again whenever those notes change.

use std::sync::Arc;

use daw_devices::{Words, WordsFeed};
use daw_model::{NoteSource, Project, TrackId};

/// A singing device's feed, and what the words it last took came from.
pub(crate) struct Singing {
    feed: WordsFeed,
    sung: Option<(TrackId, NoteSource)>,
    behind: bool,
}

impl Singing {
    pub fn new(feed: WordsFeed) -> Self {
        Self {
            feed,
            sung: None,
            behind: false,
        }
    }

    /// Sends the device the words of the notes `track` plays, which come
    /// from `source`, unless it has them. Send them before the notes
    /// themselves go to the track's player: the device is told of a note
    /// by that player, and sings it on the words it has by then.
    pub fn follow(&mut self, project: &Project, track: TrackId, source: &NoteSource) {
        let sung = self.sung.as_ref();
        if sung.is_some_and(|(of, from)| *of == track && from.same(source)) {
            return;
        }
        let lyrics = daw_midi::model::track_lyrics(project, track);
        let words = Words::new(lyrics.iter().map(|(note, ipa)| (*note, ipa.as_str())));
        self.behind = self.feed.send(Arc::new(words)).is_err();
        if !self.behind {
            self.sung = Some((track, source.clone()));
        }
    }

    /// Whether the device had not taken the last few words yet when newer
    /// ones were to be sent, so that they wait for the next try.
    pub fn is_behind(&self) -> bool {
        self.behind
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
    use daw_model::commands::{AddNotes, AddTrack, EditNotes};
    use daw_model::{Document, Lyric, Note, NoteHome, Track, TrackKind};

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

    /// Words that a device had no room for are not taken for sent: they
    /// are sent again, and the same words are not sent twice.
    #[test]
    fn words_a_device_had_no_room_for_are_sent_again_and_words_it_has_are_not() {
        let (mut doc, track, mut note) = song();
        // A choir that never plays takes nothing, so its feed fills up.
        let mut choir = daw_devices::Choir::new();
        let mut singing = Singing::new(choir.words_feed().expect("a choir sings words"));
        let mut sent = 0;
        while !singing.is_behind() {
            let source = doc.project().note_source(track).unwrap();
            singing.follow(doc.project(), track, &source);
            // The same notes again: nothing more is sent, so nothing fills.
            for _ in 0..8 {
                singing.follow(doc.project(), track, &source);
            }
            sent += 1;
            assert!(sent < 100, "the feed never filled");
            rewrite(
                &mut doc,
                track,
                &mut note,
                if sent % 2 == 0 { "lɑ" } else { "mi" },
            );
        }
        assert!(sent > 2, "{sent}");
        // What it is behind with is tried again, and still has no room.
        let (_, refused) = singing.sung.clone().expect("the first went through");
        let source = doc.project().note_source(track).unwrap();
        assert!(!refused.same(&source));
        singing.follow(doc.project(), track, &source);
        assert!(singing.is_behind());
        assert!(
            singing
                .sung
                .as_ref()
                .is_some_and(|(_, at)| at.same(&refused))
        );
    }

    /// The same notes on another track are another track's words.
    #[test]
    fn words_are_sent_anew_for_another_track() {
        let (doc, track, _) = song();
        let mut choir = daw_devices::Choir::new();
        let mut singing = Singing::new(choir.words_feed().unwrap());
        let source = doc.project().note_source(track).unwrap();
        singing.follow(doc.project(), track, &source);
        let other = TrackId::new();
        singing.follow(doc.project(), other, &source);
        assert!(singing.sung.is_some_and(|(of, _)| of == other));
    }
}
