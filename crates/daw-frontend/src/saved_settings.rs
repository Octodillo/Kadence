//! How the saved settings reach the state: all of them at start-up, and
//! the general ones again whenever a settings page changes one.
//!
//! The MIDI choices are edited in [`midi_sources`](crate::midi_sources),
//! the click in [`AppState::change_click`], the audio settings in
//! [`audio`](crate::audio).

use crate::settings::{self, GeneralSettings, SettingsStore};
use crate::state::AppState;

impl AppState {
    /// Takes the MIDI, general and click settings saved in `store`. The
    /// state [`with`](crate::state::with) creates has done this (see
    /// [`start_at_settings`](crate::state::start_at_settings)), so a front
    /// end's settings objects only show what is here.
    pub fn load_settings(&mut self, store: &dyn SettingsStore) {
        self.midi = settings::load_midi_settings(store);
        self.refresh_midi();
        self.apply_general(settings::load_general_settings(store));
        self.set_click(settings::load_click_settings(store));
    }

    /// The settings that are not about audio or MIDI, as in effect.
    pub fn general(&self) -> &GeneralSettings {
        &self.general
    }

    /// Changes the general settings with `change`: brought into range,
    /// saved in `store` and in effect at once.
    pub fn change_general(
        &mut self,
        store: &mut dyn SettingsStore,
        change: impl FnOnce(&mut GeneralSettings),
    ) {
        let mut general = self.general.clone();
        change(&mut general);
        let general = general.in_range();
        settings::save_general_settings(store, &general);
        self.apply_general(general);
    }

    fn apply_general(&mut self, general: GeneralSettings) {
        self.general = general;
        // A note being previewed stops with the preview setting.
        self.sync_audition();
    }
}

#[cfg(test)]
mod tests {
    use daw_session::MetronomeSettings;

    use daw_backend::{PortDirection, PortKind};

    use crate::engine::StubEngine;
    use crate::settings::{
        self, ClickSettings, GeneralSettings, MAX_AUTOSAVE_MINUTES, MemoryStore, MidiSettings,
    };
    use crate::state::AppState;

    fn state() -> AppState {
        AppState::with_engine(Box::new(StubEngine::default()))
    }

    /// Every saved setting is in effect after start-up, in the engine
    /// too: the MIDI source has its port and the session has the click.
    #[test]
    fn start_up_takes_every_saved_setting() {
        let mut store = MemoryStore::default();
        let general = GeneralSettings {
            autosave_minutes: 0,
            preview_notes: false,
            return_on_stop: false,
            follow_playhead: false,
            ..GeneralSettings::default()
        };
        settings::save_general_settings(&mut store, &general);
        let loud = ClickSettings {
            metronome: MetronomeSettings {
                enabled: true,
                volume_db: 100.0,
            },
            count_in_bars: 2,
        };
        settings::save_click_settings(&mut store, &loud);
        let mut midi = MidiSettings {
            use_new_devices: false,
            ..MidiSettings::default()
        };
        midi.set_used("keys:out", true);
        settings::save_midi_settings(&mut store, &midi);

        let (engine, system) = crate::engine::tests::on_pretend_server(None);
        system.add_port("keys:out", PortKind::Midi, PortDirection::Output, true);
        let mut s = AppState::with_engine(Box::new(engine));
        s.load_settings(&store);
        assert_eq!(*s.general(), general);
        assert_eq!(s.midi, midi);
        let inputs: Vec<String> = s.engine.midi_inputs().into_iter().map(|i| i.0).collect();
        assert_eq!(inputs, ["keys:out"]);
        // The click is in range, and the session has it.
        assert_eq!(s.click(), loud.clamped());
        assert_ne!(s.click(), loud);
        assert_eq!(s.engine.session().unwrap().metronome(), s.click().metronome);
    }

    #[test]
    fn a_changed_setting_is_saved_and_in_effect_at_once() {
        let mut store = MemoryStore::default();
        let mut s = state();
        s.change_general(&mut store, |g| g.return_on_stop = false);
        assert!(!settings::load_general_settings(&store).return_on_stop);
        assert!(!s.general().return_on_stop);
        // The interval is held to the longest one offered, off stays off.
        s.change_general(&mut store, |g| g.autosave_minutes = 9999);
        assert_eq!(s.general().autosave_minutes, MAX_AUTOSAVE_MINUTES);
        assert_eq!(
            settings::load_general_settings(&store).autosave_minutes,
            MAX_AUTOSAVE_MINUTES
        );
        s.change_general(&mut store, |g| g.autosave_minutes = 0);
        assert_eq!(s.general().autosave_every(), None);
        // One change leaves the others as they were.
        assert!(!s.general().return_on_stop);
        assert_eq!(settings::load_general_settings(&store), *s.general());
    }
}
