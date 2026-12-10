//! Cut, Copy and Paste for the app: one clipboard for the arrangement and
//! the note editor.
//!
//! The views make and take the [`Clipboard`] (`Arrange::copy`,
//! `PianoRoll::paste` and the like); this keeps it between the two and
//! gives the toolkit its text for the system clipboard, under
//! [`MIME_TYPE`](daw_model::clipboard::MIME_TYPE), so that another Kadence
//! window can paste it. The toolkit says what the system clipboard holds
//! whenever that changes ([`AppState::system_clipboard_changed`]), so that
//! what Paste takes is always what was copied last, here or there, and
//! nothing once something else was copied elsewhere.
//!
//! Paste puts things at the playhead and moves the playhead to their end,
//! so pasting again carries on from there.

use daw_arrange::PasteRefusal;
use daw_arrange::clipboard::Cut;
use daw_model::clipboard::Clipboard;

use crate::message::Message;
use crate::state::AppState;

/// The page a clipboard command is for: each has its own selection and
/// its own place for what is pasted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClipboardPage {
    /// Clips, and the automation points of the lanes there.
    Arrange,
    /// Notes, and the automation points of the lanes under them.
    Notes,
}

/// What Copy and Cut took, with the text of it that the system clipboard
/// was given.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Held {
    clipboard: Clipboard,
    text: String,
}

impl AppState {
    /// Copies the selection of `page`. Returns the text for the system
    /// clipboard, or `None` with nothing selected, when the clipboard is
    /// left as it is.
    pub fn copy(&mut self, page: ClipboardPage) -> Option<String> {
        let project = self.doc.project();
        let copied = match page {
            ClipboardPage::Arrange => self.arrange.copy(project),
            ClipboardPage::Notes => self.piano.copy(project),
        };
        self.hold(copied?)
    }

    /// Copies the selection of `page` and deletes it, as one undo step.
    /// Returns as [`copy`](Self::copy) does.
    pub fn cut(&mut self, page: ClipboardPage) -> Option<String> {
        let (cut, outcome): Cut = match page {
            ClipboardPage::Arrange => self.arrange.cut(&mut self.doc),
            ClipboardPage::Notes => self.piano.cut(&mut self.doc),
        };
        self.apply(outcome);
        self.hold(cut?)
    }

    /// Whether Paste on `page` has something to paste and somewhere to
    /// put it, for enabling the action.
    pub fn can_paste(&self, page: ClipboardPage) -> bool {
        self.clipboard.as_ref().is_some_and(|held| {
            let (project, at) = (self.doc.project(), self.playhead());
            match page {
                ClipboardPage::Arrange => self.arrange.can_paste(project, &held.clipboard, at),
                ClipboardPage::Notes => self.piano.can_paste(project, &held.clipboard, at),
            }
            .is_ok()
        })
    }

    /// Pastes the clipboard at the playhead on `page`, and reports why not
    /// if it has no place there. Does nothing with an empty clipboard.
    pub fn paste(&mut self, page: ClipboardPage) {
        let Some(held) = self.clipboard.clone() else {
            return;
        };
        let at = self.playhead();
        let pasted = match page {
            ClipboardPage::Arrange => self.arrange.paste(&mut self.doc, &held.clipboard, at),
            ClipboardPage::Notes => self.piano.paste(&mut self.doc, &held.clipboard, at),
        };
        match pasted {
            Ok(outcome) => self.apply(outcome),
            Err(refusal) => self.report_paste(refusal),
        }
    }

    /// The system clipboard changed: `text` is what it holds under
    /// Kadence's type, if anything. Text that is not a clipboard this
    /// build reads empties ours, like anything else copied elsewhere.
    pub fn system_clipboard_changed(&mut self, text: Option<&str>) {
        if self.clipboard.as_ref().map(|held| held.text.as_str()) == text {
            // Our own copy coming back.
            return;
        }
        let read = text.and_then(|text| Some((Clipboard::from_json(text).ok()?, text)));
        self.clipboard = read.map(|(clipboard, text)| Held {
            clipboard,
            text: text.to_owned(),
        });
        self.touch();
    }

    fn hold(&mut self, clipboard: Clipboard) -> Option<String> {
        // Whole paths: a relative one means its file only in this project.
        let text = clipboard.to_json(Some(&self.media_root()));
        self.clipboard = Some(Held {
            clipboard,
            text: text.clone(),
        });
        self.touch();
        Some(text)
    }

    fn report_paste(&mut self, refusal: PasteRefusal) {
        let track = match &refusal {
            PasteRefusal::WrongTrackKind(id) => self.doc.project().track(*id),
            _ => None,
        };
        let track = track.map(|t| t.name.clone()).unwrap_or_default();
        self.report(Message::Paste { refusal, track });
    }
}

#[cfg(test)]
mod tests {
    use daw_core::time::{PPQ, TickTime};
    use daw_model::commands::AddTrack;
    use daw_model::{Note, Track, TrackId, TrackKind};

    use super::ClipboardPage::{Arrange, Notes};
    use crate::engine::StubEngine;
    use crate::message::{Context, Reason};
    use crate::state::AppState;

    /// Two instruments with a note each on beat 2, keys the current one.
    fn state() -> (AppState, TrackId, TrackId) {
        let mut s = AppState::with_engine(Box::new(StubEngine::default()));
        let mut ids = Vec::new();
        for (i, name) in ["keys", "bass"].into_iter().enumerate() {
            let mut track = Track::new(TrackKind::Instrument, name);
            track.notes = vec![Note::new(TickTime(PPQ), TickTime(PPQ), 60, 0.8)].into();
            ids.push(track.id);
            s.doc.execute(AddTrack::new(i, track)).unwrap();
        }
        s.sync();
        s.arrange.selected_track = Some(ids[0]);
        s.sync_piano();
        (s, ids[0], ids[1])
    }

    fn starts(s: &AppState, track: TrackId) -> Vec<i64> {
        let notes = s.doc.project().track(track).unwrap().notes.iter();
        notes.map(|n| n.start.0).collect()
    }

    #[test]
    fn paste_puts_the_copy_at_the_playhead_and_moves_on() {
        let (mut s, keys, bass) = state();
        assert!(!s.can_paste(Notes));
        assert_eq!(s.copy(Notes), None, "nothing is selected");
        s.piano.select_all(s.doc.project());
        let text = s.copy(Notes).expect("two notes are selected");
        assert!(s.can_paste(Notes));
        assert!(!s.can_paste(Arrange), "notes have no place there");

        s.locate(TickTime(8 * PPQ));
        s.paste(Notes);
        assert_eq!(starts(&s, keys), [PPQ, 8 * PPQ]);
        assert_eq!(starts(&s, bass), [PPQ, 8 * PPQ]);
        assert_eq!(s.playhead(), TickTime(9 * PPQ));
        s.paste(Notes);
        assert_eq!(starts(&s, keys), [PPQ, 8 * PPQ, 9 * PPQ]);
        assert_eq!(s.doc.history().undo_len(), 4, "two tracks, two pastes");

        // The system clipboard giving our own text back changes nothing;
        // anything else copied elsewhere empties the clipboard.
        s.system_clipboard_changed(Some(&text));
        assert!(s.can_paste(Notes));
        s.system_clipboard_changed(None);
        assert!(!s.can_paste(Notes));
        s.paste(Notes);
        assert_eq!(starts(&s, keys).len(), 3);
        // Another window's copy arrives as text.
        s.system_clipboard_changed(Some("not a clipboard"));
        assert!(!s.can_paste(Notes));
        s.system_clipboard_changed(Some(&text));
        assert!(s.can_paste(Notes));
    }

    #[test]
    fn cut_is_one_undo_step_and_a_paste_without_a_place_says_why() {
        let (mut s, keys, bass) = state();
        s.piano.select_all(s.doc.project());
        let steps = s.doc.history().undo_len();
        assert!(s.cut(Notes).is_some());
        assert_eq!(starts(&s, keys), [] as [i64; 0]);
        assert_eq!(s.doc.history().undo_len(), steps + 1);

        s.status = None;
        s.paste(Arrange);
        let said = s.status.take().expect("a message");
        assert_eq!(
            (said.context, said.reason),
            (Context::Paste, Reason::PasteElsewhere)
        );

        // Notes of two instruments, and one of them is gone.
        s.doc
            .execute(daw_model::commands::RemoveTrack::new(bass))
            .unwrap();
        s.sync();
        s.sync_piano();
        assert!(!s.can_paste(Notes));
        s.paste(Notes);
        let said = s.status.take().expect("a message");
        assert_eq!(
            (said.context, said.reason, said.name.as_str()),
            (Context::Paste, Reason::PasteInstrumentGone, "bass")
        );
        assert_eq!(starts(&s, keys), [] as [i64; 0]);
    }
}
