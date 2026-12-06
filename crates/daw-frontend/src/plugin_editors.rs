//! Which plugin devices have an editor window of their own and whose is
//! open, for the views that offer to show one. The windows themselves are
//! opened by [`AppState::open_plugin_editor`].

use daw_model::DeviceId;

use crate::state::AppState;

/// The plugin devices with an editor, and those whose editor is open.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Editors {
    pub open: Vec<DeviceId>,
    pub with_editor: Vec<DeviceId>,
}

impl Editors {
    /// Whether an editor that was open in `shown` no longer is.
    fn closed_since(&self, shown: &Editors) -> bool {
        shown.open.iter().any(|d| !self.open.contains(d))
    }
}

impl AppState {
    /// The editors as they are now, if that differs from `shown`, what the
    /// front end last showed. Call it now and then while a view shows
    /// editor state: the user closes these windows themselves.
    ///
    /// It also acts on what it finds: when an editor open in `shown` has
    /// closed, the device panel is told to read the plugin's values again
    /// (`plugin_values_epoch`). So one caller polls, with what it showed
    /// last.
    pub fn poll_plugin_editors(&mut self, shown: &Editors) -> Option<Editors> {
        let plugins: Vec<DeviceId> = self.plugin_devices().collect();
        let those = |keep: fn(&Self, DeviceId) -> bool| -> Vec<DeviceId> {
            plugins.iter().copied().filter(|&d| keep(self, d)).collect()
        };
        let editors = Editors {
            open: those(Self::plugin_editor_open),
            with_editor: those(Self::plugin_has_editor),
        };
        // The user closed a window: what they set there shows in the
        // device panel.
        if editors.closed_since(shown) {
            self.plugin_values_epoch += 1;
        }
        (editors != *shown).then_some(editors)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::StubEngine;

    #[test]
    fn an_editor_has_closed_when_one_shown_as_open_is_missing() {
        let (a, b) = (DeviceId::new(), DeviceId::new());
        let editors = |open: &[DeviceId]| Editors {
            open: open.to_vec(),
            with_editor: vec![a, b],
        };
        assert!(editors(&[a]).closed_since(&editors(&[a, b])));
        assert!(editors(&[]).closed_since(&editors(&[b])));
        // Opening one, or nothing changing, closes none.
        assert!(!editors(&[a, b]).closed_since(&editors(&[a])));
        assert!(!editors(&[a]).closed_since(&editors(&[a])));
        assert!(!editors(&[a]).closed_since(&Editors::default()));
    }

    #[test]
    fn nothing_changes_while_no_plugin_has_an_editor() {
        let mut s = AppState::with_engine(Box::new(StubEngine::default()));
        s.replace_document(crate::demo::build().unwrap());
        assert_eq!(s.poll_plugin_editors(&Editors::default()), None);
        assert_eq!(s.plugin_values_epoch, 0);
    }

    #[test]
    fn an_editor_that_is_no_longer_open_makes_the_panel_read_again() {
        let mut s = AppState::with_engine(Box::new(StubEngine::default()));
        s.replace_document(crate::demo::build().unwrap());
        let was_open = Editors {
            open: vec![DeviceId::new()],
            with_editor: Vec::new(),
        };
        // No editor is open now: the one shown as open was closed.
        assert_eq!(s.poll_plugin_editors(&was_open), Some(Editors::default()));
        assert_eq!(s.plugin_values_epoch, 1);
    }
}
