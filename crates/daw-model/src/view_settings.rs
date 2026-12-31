//! How the note editor shows each instrument, and which of its automation
//! lanes have a row under the notes: view settings, kept beside the
//! project and not in it.
//!
//! Everything in a [`Project`] changes through an undoable command and
//! marks the project as modified. How an instrument's notes are drawn, and
//! whether a lane has its row, is neither an edit nor something to undo,
//! so it lives in a value of its own, saved as `view.json` in the bundle (see
//! [`Bundle::save_view`](crate::Bundle::save_view)). The file has no part
//! in the project's schema version: a missing or unreadable one means the
//! defaults, and what it says of tracks that are gone is dropped.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::id::{LaneId, TrackId};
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
    /// drawn in full while it is that.
    #[serde(default)]
    pub current: Option<TrackId>,
    /// The instruments set to be drawn other than `Shown`; the current
    /// one may be among them.
    #[serde(default)]
    views: BTreeMap<TrackId, NoteView>,
    /// The instruments in focus. While there are any, the instruments
    /// that are not, and are set to be shown, are drawn faded: nothing
    /// is changed in how those are set, so they come back as they were
    /// when the focus ends.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    focused: BTreeSet<TrackId>,
    /// The automation lanes kept out of the rows under the notes. They
    /// play all the same.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    hidden_lanes: BTreeSet<LaneId>,
}

impl ViewSettings {
    /// How `track` is drawn: the current instrument in full, others as
    /// they are set and the focus has it.
    pub fn view(&self, track: TrackId) -> NoteView {
        if self.current == Some(track) {
            return NoteView::Shown;
        }
        match self.set_view_of(track) {
            NoteView::Shown if self.is_out_of_focus(track) => NoteView::Faded,
            view => view,
        }
    }

    /// How `track` is set to be drawn, whatever is current or in focus.
    pub fn set_view_of(&self, track: TrackId) -> NoteView {
        self.views.get(&track).copied().unwrap_or_default()
    }

    /// Whether the automation lane `lane` has a row under the notes.
    pub fn lane_shown(&self, lane: LaneId) -> bool {
        !self.hidden_lanes.contains(&lane)
    }

    /// Gives the automation lane `lane` a row under the notes, or keeps
    /// it out.
    pub fn set_lane_shown(&mut self, lane: LaneId, shown: bool) {
        if shown {
            self.hidden_lanes.remove(&lane);
        } else {
            self.hidden_lanes.insert(lane);
        }
    }

    /// Whether `track` is one of the instruments in focus.
    pub fn is_focused(&self, track: TrackId) -> bool {
        self.focused.contains(&track)
    }

    /// Whether some instrument is in focus, and `track` is not. The
    /// current instrument is shown all the same.
    fn is_out_of_focus(&self, track: TrackId) -> bool {
        !self.focused.is_empty() && !self.focused.contains(&track) && self.current != Some(track)
    }

    /// Puts `track` in focus, or takes it out.
    pub fn toggle_focus(&mut self, track: TrackId) {
        if !self.focused.remove(&track) {
            // Focus replaces a fade or hiding: never both.
            self.views.remove(&track);
            self.focused.insert(track);
        }
    }

    /// What a click on the instrument's eye does: normal, faded, in focus
    /// and normal again. A hidden one goes back to normal.
    pub fn cycle_view(&mut self, track: TrackId) {
        if self.focused.remove(&track) {
            return;
        }
        match self.set_view_of(track) {
            NoteView::Shown => self.set_view(track, NoteView::Faded),
            NoteView::Faded => self.toggle_focus(track),
            NoteView::Hidden => self.set_view(track, NoteView::Shown),
        }
    }

    /// Has the notes of `track` drawn in full: shown, and in focus when
    /// there is a focus. For notes that were just put there.
    pub fn show_fully(&mut self, track: TrackId) {
        self.views.remove(&track);
        if self.is_out_of_focus(track) {
            self.focused.insert(track);
        }
    }

    /// Sets how `track` is drawn. On the current instrument it takes
    /// effect once another one is current.
    pub fn set_view(&mut self, track: TrackId, view: NoteView) {
        if view != NoteView::Shown {
            self.focused.remove(&track);
        }
        match view {
            NoteView::Shown => self.views.remove(&track),
            other => self.views.insert(track, other),
        };
    }

    /// Makes `track` the current instrument, which shows while it is. How
    /// it was set to be drawn is kept for when another one takes over, so
    /// that passing through an instrument does not bring its notes out
    /// for good.
    pub fn set_current(&mut self, track: TrackId) {
        self.current = Some(track);
    }

    /// Forgets what is said of tracks `project` does not have, or that
    /// hold no notes. What is said of lanes stays: see
    /// [`forget_lost_lanes`](Self::forget_lost_lanes).
    pub fn prune(&mut self, project: &Project) {
        let holds_notes = |id: &TrackId| project.track(*id).is_some_and(|t| t.kind.takes_notes());
        self.views.retain(|id, _| holds_notes(id));
        self.focused.retain(holds_notes);
        self.current = self.current.filter(holds_notes);
    }

    /// Forgets the lanes kept out that `project` does not have, or has on
    /// a track that holds no notes: for settings just read. Not while a
    /// project is worked on, where a lane that an edit removed comes back
    /// with Undo and is then kept out as it was.
    pub fn forget_lost_lanes(&mut self, project: &Project) {
        self.hidden_lanes.retain(|lane| {
            let track = project.lane_location(*lane).map(|(track, _)| track);
            track
                .and_then(|id| project.track(id))
                .is_some_and(|t| t.kind.takes_notes())
        });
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
        v.set_view(a, NoteView::Hidden);
        v.set_view(b, NoteView::Faded);
        v.set_current(a);
        assert_eq!(v.view(a), NoteView::Shown);
        v.set_view(a, NoteView::Faded);
        assert_eq!(v.view(a), NoteView::Shown, "drawn in full while current");
        assert_eq!(v.set_view_of(a), NoteView::Faded, "but set as asked");
        v.set_view(b, NoteView::Shown);
        v.set_current(b);
        assert_eq!(v.view(a), NoteView::Faded, "as it was set meanwhile");
        v.set_current(a);
        v.set_current(b);
        assert_eq!(v.view(b), NoteView::Shown);
    }

    #[test]
    fn instruments_out_of_focus_fade_without_changing_how_they_are_set() {
        let (a, b, c) = (TrackId::new(), TrackId::new(), TrackId::new());
        let mut v = ViewSettings::default();
        v.set_view(c, NoteView::Hidden);
        v.toggle_focus(a);
        assert_eq!(v.view(a), NoteView::Shown);
        assert_eq!(v.view(b), NoteView::Faded);
        assert_eq!(v.view(c), NoteView::Hidden, "hidden stays hidden");
        assert_eq!(v.set_view_of(b), NoteView::Shown);
        // The current instrument shows all the same.
        v.set_current(b);
        assert_eq!(v.view(b), NoteView::Shown);
        // Focusing a second one, and ending the focus.
        v.set_current(a);
        v.toggle_focus(b);
        assert_eq!(v.view(b), NoteView::Shown);
        v.toggle_focus(a);
        v.toggle_focus(b);
        assert_eq!(v.view(a), NoteView::Shown);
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
        v.toggle_focus(gone);
        v.prune(&project);
        assert_eq!(v.current, None);
        assert!(!v.is_focused(gone));
        assert_eq!(v.view(keys_id), NoteView::Faded, "nothing is in focus");
        assert_eq!(v.view(keys_id), NoteView::Faded);
        assert_eq!(v.view(voice_id), NoteView::Shown);
        assert_eq!(v.view(gone), NoteView::Shown);
    }

    #[test]
    fn a_hidden_lane_is_remembered_while_the_project_has_it() {
        use crate::model::{AutomationLane, AutomationTarget};
        let mut project = Project::new("p");
        let mut keys = Track::new(TrackKind::Instrument, "Keys");
        let lane = AutomationLane::new(AutomationTarget::Volume);
        let (here, gone) = (lane.id, LaneId::new());
        keys.automation.push(lane);
        project.tracks.push(keys.into());
        let mut voice = Track::new(TrackKind::Audio, "Voice");
        let lane = AutomationLane::new(AutomationTarget::Volume);
        let no_notes = lane.id;
        voice.automation.push(lane);
        project.tracks.push(voice.into());
        let mut v = ViewSettings::default();
        assert!(v.lane_shown(here), "the default");
        v.set_lane_shown(here, false);
        v.set_lane_shown(gone, false);
        v.set_lane_shown(no_notes, false);
        let text = serde_json::to_string(&v).unwrap();
        assert!(text.contains(r#""hidden_lanes":["#), "{text}");
        let back: ViewSettings = serde_json::from_str(&text).unwrap();
        assert_eq!(back, v);

        v.prune(&project);
        assert!(!v.lane_shown(gone), "kept while the project is worked on");
        v.forget_lost_lanes(&project);
        assert!(!v.lane_shown(here));
        assert!(v.lane_shown(gone), "a lane that is gone is forgotten");
        assert!(v.lane_shown(no_notes), "and one with no notes over it");
        v.set_lane_shown(here, true);
        assert_eq!(v, ViewSettings::default(), "and nothing is written for it");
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
        // The focus is written only while there is one.
        let other = TrackId::new();
        v.toggle_focus(other);
        let text = serde_json::to_string(&v).unwrap();
        assert!(text.contains(r#""focused":["#), "{text}");
        let back: ViewSettings = serde_json::from_str(&text).unwrap();
        assert!(back.is_focused(other));
        assert_eq!(back, v);
        // A file from a later Kadence may say more; one that says less is
        // the defaults.
        let sparse: ViewSettings = serde_json::from_str("{}").unwrap();
        assert_eq!(sparse, ViewSettings::default());
    }

    #[test]
    fn the_eye_goes_round_normal_fade_focus() {
        let (a, b) = (TrackId::new(), TrackId::new());
        let mut v = ViewSettings::default();
        let state = |v: &ViewSettings| (v.set_view_of(a), v.is_focused(a));
        v.cycle_view(a);
        assert_eq!(state(&v), (NoteView::Faded, false));
        v.cycle_view(a);
        assert_eq!(state(&v), (NoteView::Shown, true), "focus replaces fade");
        assert_eq!(v.view(a), NoteView::Shown);
        v.cycle_view(a);
        assert_eq!(state(&v), (NoteView::Shown, false));
        // Hidden, from the menu, leads back to normal.
        v.set_view(a, NoteView::Hidden);
        v.cycle_view(a);
        assert_eq!(state(&v), (NoteView::Shown, false));
        // Never both, however they are set.
        v.toggle_focus(a);
        v.set_view(a, NoteView::Faded);
        assert_eq!(state(&v), (NoteView::Faded, false));
        v.toggle_focus(a);
        assert_eq!(state(&v), (NoteView::Shown, true));
        assert_eq!(v.view(b), NoteView::Faded, "the others fade");
    }

    #[test]
    fn showing_fully_ends_a_fade_and_joins_the_focus() {
        let (a, b) = (TrackId::new(), TrackId::new());
        let mut v = ViewSettings::default();
        v.set_view(a, NoteView::Hidden);
        v.show_fully(a);
        assert_eq!(v.view(a), NoteView::Shown);
        assert!(!v.is_focused(a), "no focus to join");
        v.toggle_focus(b);
        v.set_view(a, NoteView::Faded);
        v.show_fully(a);
        assert_eq!(v.view(a), NoteView::Shown);
        assert!(v.is_focused(a) && v.is_focused(b));
    }
}
