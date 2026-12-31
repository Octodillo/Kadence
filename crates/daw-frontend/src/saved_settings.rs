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

    use crate::engine::StubEngine;
    use crate::settings::{
        self, ClickSettings, GeneralSettings, MAX_AUTOSAVE_MINUTES, MemoryStore, MidiSettings,
    };
    use crate::state::AppState;

    fn state() -> AppState {
        AppState::with_engine(Box::new(StubEngine::default()))
    }

    fn saved() -> MemoryStore {
        let mut store = MemoryStore::default();
        settings::save_general_settings(
            &mut store,
            &GeneralSettings {
                autosave_minutes: 0,
                preview_notes: false,
                return_on_stop: false,
                follow_playhead: false,
                ..GeneralSettings::default()
            },
        );
        settings::save_click_settings(
            &mut store,
            &ClickSettings {
                metronome: MetronomeSettings {
                    enabled: true,
                    ..MetronomeSettings::default()
                },
                count_in_bars: 2,
            },
        );
        let mut midi = MidiSettings::default();
        midi.use_new_devices = !midi.use_new_devices;
        settings::save_midi_settings(&mut store, &midi);
        store
    }

    #[test]
    fn start_up_takes_every_saved_setting() {
        let store = saved();
        let mut s = state();
        s.load_settings(&store);
        assert_eq!(*s.general(), settings::load_general_settings(&store));
        assert_eq!(s.click(), settings::load_click_settings(&store));
        assert!(s.click().metronome.enabled);
        assert_eq!(s.midi, settings::load_midi_settings(&store));
        assert_ne!(s.midi, MidiSettings::default());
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
