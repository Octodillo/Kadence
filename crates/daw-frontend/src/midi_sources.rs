//! The MIDI sources a settings page lists, and the choice of which of them
//! the app listens to (see [`MidiSettings`](crate::settings::MidiSettings)).
//!
//! The edits take the front end's [`SettingsStore`] to save in: a settings
//! page can be used before a session, and its store, has started.

use crate::settings::{self, SettingsStore};
use crate::state::AppState;

/// What people call a MIDI source: the port's own name, without the
/// program's (`Midi-Bridge:Keys (capture)` is `Keys (capture)`).
pub fn label(name: &str) -> &str {
    name.split_once(':')
        .map(|(_, port)| port.trim())
        .filter(|p| !p.is_empty())
        .unwrap_or(name)
}

/// One row of the MIDI settings list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceRow {
    pub name: String,
    pub physical: bool,
    pub used: bool,
    pub present: bool,
}

impl AppState {
    /// The rows a settings page shows: sources there now, then sources with
    /// ports that are unplugged, so they can be turned off too.
    pub fn midi_source_rows(&self) -> Vec<SourceRow> {
        let inputs = self.engine.midi_inputs();
        let has_port = |n: &str| inputs.iter().any(|(i, _)| i == n);
        let mut rows: Vec<SourceRow> = self
            .engine
            .midi_sources()
            .into_iter()
            .map(|src| SourceRow {
                used: has_port(&src.name),
                physical: src.is_physical,
                present: true,
                name: src.name,
            })
            .collect();
        for (name, _) in &inputs {
            if !rows.iter().any(|r| &r.name == name) {
                rows.push(SourceRow {
                    name: name.clone(),
                    physical: true,
                    used: true,
                    present: false,
                });
            }
        }
        rows
    }

    /// Listens to the source `name`, or stops: saved in `store` and applied
    /// at once.
    pub fn set_midi_source_used(&mut self, store: &mut dyn SettingsStore, name: &str, used: bool) {
        self.midi.set_used(name, used);
        self.midi_settings_changed(store);
    }

    /// Whether devices plugged in later are listened to: saved in `store`
    /// and applied at once.
    pub fn set_use_new_midi_devices(&mut self, store: &mut dyn SettingsStore, on: bool) {
        self.midi.use_new_devices = on;
        self.midi_settings_changed(store);
    }

    fn midi_settings_changed(&mut self, store: &mut dyn SettingsStore) {
        settings::save_midi_settings(store, &self.midi);
        self.refresh_midi();
        self.touch();
    }

    /// Looks for MIDI devices plugged in or out (see
    /// [`refresh_midi`](Self::refresh_midi)) and returns the rows as they
    /// are now. The sources other programs offer can change without our
    /// ports changing (a program started), so a front end compares the
    /// rows with what it shows.
    pub fn poll_midi_sources(&mut self) -> Vec<SourceRow> {
        if self.refresh_midi() {
            self.touch();
        }
        self.midi_source_rows()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::StubEngine;
    use crate::settings::MemoryStore;

    #[test]
    fn labels_drop_the_program_name() {
        assert_eq!(label("Midi-Bridge:Keys (capture)"), "Keys (capture)");
        assert_eq!(
            label("a2j:Pads [24] (capture): Pads MIDI 1"),
            "Pads [24] (capture): Pads MIDI 1"
        );
        assert_eq!(label("nameless"), "nameless");
        assert_eq!(label("odd:"), "odd:");
    }

    #[test]
    fn a_source_turned_on_is_saved_and_stays_listed_while_unplugged() {
        let engine = StubEngine::default();
        let system = engine.system().clone();
        let mut s = AppState::with_engine(Box::new(engine));
        let mut store = MemoryStore::default();
        // Nothing is listened to until the settings say so.
        s.midi.use_new_devices = false;
        let rows = s.poll_midi_sources();
        assert!(!rows.is_empty());
        assert!(rows.iter().all(|r| r.present && !r.used), "{rows:?}");
        let name = rows[0].name.clone();
        let physical = rows[0].physical;

        // Nothing came or went: the views are left alone.
        let revision = s.view_revision;
        s.poll_midi_sources();
        assert_eq!(s.view_revision, revision);

        s.set_midi_source_used(&mut store, &name, true);
        assert!(s.view_revision > revision, "an edit shows at once");
        let revision = s.view_revision;
        let row = |s: &AppState| {
            let rows = s.midi_source_rows();
            let at = rows.iter().position(|r| r.name == name).unwrap();
            (at, rows.len(), rows[at].clone())
        };
        let on = SourceRow {
            name: name.clone(),
            physical,
            used: true,
            present: true,
        };
        assert_eq!(row(&s), (0, rows.len(), on));
        assert!(settings::load_midi_settings(&store).enabled.contains(&name));

        // Unplugged: listed last, as hardware that can be turned off.
        system.remove_port(&name);
        let unplugged = s.poll_midi_sources();
        assert!(s.view_revision > revision, "a device that went shows");
        let gone = SourceRow {
            name: name.clone(),
            physical: true,
            used: true,
            present: false,
        };
        assert_eq!(unplugged.last(), Some(&gone));
        assert_eq!(unplugged.len(), rows.len());

        s.set_midi_source_used(&mut store, &name, false);
        assert!(s.midi_source_rows().iter().all(|r| r.name != name));
        assert!(
            settings::load_midi_settings(&store)
                .disabled
                .contains(&name)
        );
    }

    #[test]
    fn new_devices_are_listened_to_when_the_setting_says_so() {
        let mut s = AppState::with_engine(Box::new(StubEngine::default()));
        let mut store = MemoryStore::default();
        s.set_use_new_midi_devices(&mut store, false);
        assert!(s.midi_source_rows().iter().all(|r| !r.used));
        assert!(!settings::load_midi_settings(&store).use_new_devices);

        s.set_use_new_midi_devices(&mut store, true);
        let rows = s.midi_source_rows();
        // Hardware gets a port; another program's output does not.
        assert!(rows.iter().any(|r| r.used));
        assert!(rows.iter().all(|r| r.used == r.physical), "{rows:?}");
        assert!(settings::load_midi_settings(&store).use_new_devices);
    }
}
