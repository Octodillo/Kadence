//! How the note editor shows each instrument: view settings, kept beside
//! the project and not in it.
//!
//! Everything in a [`Project`] changes through an undoable command and
//! marks the project as modified. How an instrument's notes are drawn is
//! neither an edit nor something to undo, so it lives in a value of its
//! own, saved as `view.json` in the bundle (see
//! [`Bundle::save_view`](crate::Bundle::save_view)). The file has no part
//! in the project's schema version: a missing or unreadable one means the
//! defaults, and what it says of tracks that are gone is dropped.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::id::TrackId;
use crate::model::Project;

/// How the note editor draws one instrument's notes. It changes nothing
/// that is heard: that is what mute and solo are for.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoteView {
    /// In full colour; its notes can be selected and edited.
    #[default]
    Shown,
    /// Faint, behind the others, as scenery: its notes cannot be picked.
    Faded,
    /// Not drawn.
    Hidden,
}

/// The note editor's view settings of one project.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ViewSettings {
    /// The instrument that takes new, recorded and pasted notes. It is
    /// [`NoteView::Shown`] while it is that.
    #[serde(default)]
    pub current: Option<TrackId>,
    /// The instruments set to be drawn other than `Shown`; the current
    /// one may be among them.
    #[serde(default)]
    views: BTreeMap<TrackId, NoteView>,
}

impl ViewSettings {
    pub fn view(&self, track: TrackId) -> NoteView {
        if self.current == Some(track) {
            return NoteView::Shown;
        }
        self.views.get(&track).copied().unwrap_or_default()
    }

    /// Sets how `track` is drawn. The current instrument stays `Shown`:
    /// returns whether the view is now `view`.
    pub fn set_view(&mut self, track: TrackId, view: NoteView) -> bool {
        if self.current == Some(track) && view != NoteView::Shown {
            return false;
        }
        match view {
            NoteView::Shown => self.views.remove(&track),
            other => self.views.insert(track, other),
        };
        true
    }

    /// Makes `track` the current instrument, which shows while it is. How
    /// it was set to be drawn is kept for when another one takes over, so
    /// that passing through an instrument does not bring its notes out
    /// for good.
    pub fn set_current(&mut self, track: TrackId) {
        self.current = Some(track);
    }

    /// Forgets what is said of tracks `project` does not have, or that
    /// hold no notes.
    pub fn prune(&mut self, project: &Project) {
        let holds_notes = |id: &TrackId| project.track(*id).is_some_and(|t| t.kind.takes_notes());
        self.views.retain(|id, _| holds_notes(id));
        self.current = self.current.filter(holds_notes);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Track, TrackKind};

    #[test]
    fn the_current_instrument_is_always_shown() {
        let (a, b) = (TrackId::new(), TrackId::new());
        let mut v = ViewSettings::default();
        assert_eq!(v.view(a), NoteView::Shown, "the default");
        assert!(v.set_view(a, NoteView::Hidden));
        assert!(v.set_view(b, NoteView::Faded));
        v.set_current(a);
        assert_eq!(v.view(a), NoteView::Shown);
        assert!(!v.set_view(a, NoteView::Faded), "refused while current");
        assert!(
            v.set_view(b, NoteView::Shown),
            "a current one may be set to show"
        );
        v.set_current(b);
        assert_eq!(v.view(a), NoteView::Hidden, "as it was set before");
        v.set_current(a);
        v.set_current(b);
        assert_eq!(v.view(b), NoteView::Shown);
    }

    #[test]
    fn settings_of_tracks_that_are_gone_are_dropped() {
        let mut project = Project::new("p");
        let keys = Track::new(TrackKind::Instrument, "Keys");
        let voice = Track::new(TrackKind::Audio, "Voice");
        let (keys_id, voice_id, gone) = (keys.id, voice.id, TrackId::new());
        project.tracks.push(keys.into());
        project.tracks.push(voice.into());
        let mut v = ViewSettings::default();
        for id in [keys_id, voice_id, gone] {
            v.set_view(id, NoteView::Faded);
        }
        v.current = Some(gone);
        v.prune(&project);
        assert_eq!(v.current, None);
        assert_eq!(v.view(keys_id), NoteView::Faded);
        assert_eq!(v.view(voice_id), NoteView::Shown);
        assert_eq!(v.view(gone), NoteView::Shown);
    }

    #[test]
    fn the_file_holds_only_what_differs_from_the_defaults() {
        let mut v = ViewSettings::default();
        assert_eq!(
            serde_json::to_string(&v).unwrap(),
            r#"{"current":null,"views":{}}"#
        );
        let track = TrackId::new();
        v.set_view(track, NoteView::Faded);
        let back: ViewSettings = serde_json::from_str(&serde_json::to_string(&v).unwrap()).unwrap();
        assert_eq!(back, v);
        // A file from a later Kadence may say more; one that says less is
        // the defaults.
        let sparse: ViewSettings = serde_json::from_str("{}").unwrap();
        assert_eq!(sparse, ViewSettings::default());
    }
}
