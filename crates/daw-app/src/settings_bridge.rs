//! `AppSettings`: the MIDI and General settings pages, over
//! [`daw_frontend::settings`] and [`daw_frontend::state`]. Audio settings are on
//! `Engine` (see [`crate::bridge`]).

use std::pin::Pin;

use cxx_qt_lib::{QList, QString, QStringList, QUrl};

use crate::kconfig::KConfigStore;
use crate::qt_lists::{list, string_list};
use daw_frontend::midi_sources;
use daw_frontend::settings::{self, GeneralSettings, MAX_AUTOSAVE_MINUTES};
use daw_frontend::state::{self, AppState};

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;
        include!("cxx-qt-lib/qstringlist.h");
        type QStringList = cxx_qt_lib::QStringList;
        include!("cxx-qt-lib/qlist.h");
        type QList_bool = cxx_qt_lib::QList<bool>;
        include!("cxx-qt-lib/qurl.h");
        type QUrl = cxx_qt_lib::QUrl;
    }

    #[auto_cxx_name]
    extern "RustQt" {
        #[qobject]
        #[qml_element]
        #[qml_singleton]
        /// Every MIDI source the settings page lists, by port name: the
        /// ones there now, then ones in use but unplugged.
        #[qproperty(QStringList, midi_source_names)]
        /// Their names for people (the part after the program's name).
        #[qproperty(QStringList, midi_source_labels)]
        /// Hardware rather than a program.
        #[qproperty(QList_bool, midi_source_physical)]
        /// Given a port of its own.
        #[qproperty(QList_bool, midi_source_used)]
        /// There now.
        #[qproperty(QList_bool, midi_source_present)]
        /// Hardware nobody decided about is used.
        #[qproperty(bool, use_new_midi_devices)]
        /// The sources with ports, which a track can listen to alone.
        #[qproperty(QStringList, midi_input_names)]
        #[qproperty(QStringList, midi_input_labels)]
        /// Where Open and Save As start, as a local path; empty for the
        /// dialogs' own choice.
        #[qproperty(QString, project_folder)]
        /// As a URL, for the file dialogs.
        #[qproperty(QUrl, project_folder_url)]
        /// 0 turns autosave off.
        #[qproperty(i32, autosave_minutes)]
        #[qproperty(i32, max_autosave_minutes)]
        /// The piano roll plays the keys and notes pressed in it.
        #[qproperty(bool, preview_notes)]
        /// The piano roll names the black keys as flats, not sharps.
        #[qproperty(bool, flat_note_names)]
        /// The Edit page shows the list of instruments.
        #[qproperty(bool, edit_instruments_shown)]
        /// That list is collapsed to a narrow strip.
        #[qproperty(bool, edit_instruments_collapsed)]
        /// The Edit page shows the current instrument's automation lanes.
        #[qproperty(bool, edit_lanes_shown)]
        /// The Edit page writes the notes' lyrics on them.
        #[qproperty(bool, edit_lyrics_shown)]
        /// Stopping puts the playhead back where playback started.
        #[qproperty(bool, return_on_stop)]
        /// The timeline scrolls to keep the playhead in view while playing.
        #[qproperty(bool, follow_playhead)]
        type AppSettings = super::AppSettingsRust;

        /// Uses `name` or stops using it, and remembers the choice.
        #[qinvokable]
        fn use_midi_source(self: Pin<&mut AppSettings>, name: &QString, used: bool);
        #[qinvokable]
        fn choose_use_new_midi_devices(self: Pin<&mut AppSettings>, on: bool);
        /// Called by a timer: notices MIDI devices plugged in or out.
        #[qinvokable]
        fn refresh_midi(self: Pin<&mut AppSettings>);
        /// The label for a source port name, also for one not listed.
        #[qinvokable]
        fn midi_label(self: &AppSettings, name: &QString) -> QString;

        /// Takes a folder URL from a FolderDialog; an empty URL clears it.
        #[qinvokable]
        fn choose_project_folder(self: Pin<&mut AppSettings>, url: &QUrl);
        #[qinvokable]
        fn choose_autosave_minutes(self: Pin<&mut AppSettings>, minutes: i32);
        #[qinvokable]
        fn choose_preview_notes(self: Pin<&mut AppSettings>, on: bool);
        #[qinvokable]
        fn choose_flat_note_names(self: Pin<&mut AppSettings>, on: bool);
        #[qinvokable]
        fn choose_edit_instruments_shown(self: Pin<&mut AppSettings>, on: bool);
        #[qinvokable]
        fn choose_edit_instruments_collapsed(self: Pin<&mut AppSettings>, on: bool);
        /// Shows the Edit page's list of tracks with their rows:
        /// not hidden, and not collapsed to a strip.
        #[qinvokable]
        fn show_edit_instrument_rows(self: Pin<&mut AppSettings>);
        #[qinvokable]
        fn choose_edit_lanes_shown(self: Pin<&mut AppSettings>, on: bool);
        #[qinvokable]
        fn choose_edit_lyrics_shown(self: Pin<&mut AppSettings>, on: bool);
        #[qinvokable]
        fn choose_return_on_stop(self: Pin<&mut AppSettings>, on: bool);
        #[qinvokable]
        fn choose_follow_playhead(self: Pin<&mut AppSettings>, on: bool);

        /// A size the user gave part of the window under `key`, or
        /// `fallback`. Sizes are in grid units, so they suit any scale.
        #[qinvokable]
        fn layout_value(self: &AppSettings, key: &QString, fallback: f64) -> f64;
        #[qinvokable]
        fn set_layout_value(self: &AppSettings, key: &QString, value: f64);
    }

    impl cxx_qt::Initialize for AppSettings {}
}

#[derive(Default)]
pub struct AppSettingsRust {
    midi_source_names: QStringList,
    midi_source_labels: QStringList,
    midi_source_physical: QList<bool>,
    midi_source_used: QList<bool>,
    midi_source_present: QList<bool>,
    use_new_midi_devices: bool,
    midi_input_names: QStringList,
    midi_input_labels: QStringList,
    project_folder: QString,
    project_folder_url: QUrl,
    autosave_minutes: i32,
    max_autosave_minutes: i32,
    preview_notes: bool,
    flat_note_names: bool,
    edit_instruments_shown: bool,
    edit_instruments_collapsed: bool,
    edit_lanes_shown: bool,
    edit_lyrics_shown: bool,
    return_on_stop: bool,
    follow_playhead: bool,
}

impl cxx_qt::Initialize for qobject::AppSettings {
    fn initialize(mut self: Pin<&mut Self>) {
        // The state took the saved settings when it was created.
        self.as_mut()
            .set_max_autosave_minutes(MAX_AUTOSAVE_MINUTES as i32);
        self.as_mut().sync_general();
        self.sync_midi();
    }
}

impl qobject::AppSettings {
    fn use_midi_source(mut self: Pin<&mut Self>, name: &QString, used: bool) {
        state::with(|s| s.set_midi_source_used(&mut KConfigStore, &name.to_string(), used));
        self.as_mut().sync_midi();
    }

    fn choose_use_new_midi_devices(mut self: Pin<&mut Self>, on: bool) {
        state::with(|s| s.set_use_new_midi_devices(&mut KConfigStore, on));
        self.as_mut().sync_midi();
    }

    fn refresh_midi(mut self: Pin<&mut Self>) {
        let rows = state::with(AppState::poll_midi_sources);
        // Compared as shown: see `poll_midi_sources`.
        if self.midi_source_names != string_list(rows.iter().map(|r| r.name.as_str()))
            || self.midi_source_used != list(rows.iter().map(|r| r.used))
            || self.midi_source_present != list(rows.iter().map(|r| r.present))
        {
            self.as_mut().sync_midi();
        }
    }

    fn midi_label(&self, name: &QString) -> QString {
        QString::from(midi_sources::label(&name.to_string()))
    }

    /// Copies the MIDI state into the properties.
    fn sync_midi(mut self: Pin<&mut Self>) {
        let (rows, inputs, use_new) = state::with(|s| {
            let inputs: Vec<String> = s.engine.midi_inputs().into_iter().map(|i| i.0).collect();
            (s.midi_source_rows(), inputs, s.midi.use_new_devices)
        });
        self.as_mut()
            .set_midi_source_names(string_list(rows.iter().map(|r| r.name.as_str())));
        self.as_mut().set_midi_source_labels(string_list(
            rows.iter().map(|r| midi_sources::label(&r.name)),
        ));
        self.as_mut()
            .set_midi_source_physical(list(rows.iter().map(|r| r.physical)));
        self.as_mut()
            .set_midi_source_used(list(rows.iter().map(|r| r.used)));
        self.as_mut()
            .set_midi_source_present(list(rows.iter().map(|r| r.present)));
        self.as_mut().set_use_new_midi_devices(use_new);
        self.as_mut()
            .set_midi_input_names(string_list(inputs.iter().map(String::as_str)));
        self.as_mut()
            .set_midi_input_labels(string_list(inputs.iter().map(|n| midi_sources::label(n))));
    }

    fn choose_project_folder(self: Pin<&mut Self>, url: &QUrl) {
        let folder = (!url.is_empty())
            .then(|| url.to_local_file().map(|p| p.to_string()))
            .flatten()
            .filter(|p| !p.is_empty());
        self.change_general(|g| g.project_folder = folder);
    }

    fn choose_autosave_minutes(self: Pin<&mut Self>, minutes: i32) {
        // Only QML's `int` made a number: the range is `change_general`'s.
        let minutes = u32::try_from(minutes).unwrap_or(0);
        self.change_general(|g| g.autosave_minutes = minutes);
    }

    fn layout_value(&self, key: &QString, fallback: f64) -> f64 {
        settings::load_layout_value(&KConfigStore, &key.to_string(), fallback)
    }

    fn set_layout_value(&self, key: &QString, value: f64) {
        settings::save_layout_value(&mut KConfigStore, &key.to_string(), value);
    }

    fn choose_preview_notes(self: Pin<&mut Self>, on: bool) {
        self.change_general(|g| g.preview_notes = on);
    }

    fn choose_flat_note_names(self: Pin<&mut Self>, on: bool) {
        self.change_general(|g| g.flat_note_names = on);
    }

    fn choose_edit_instruments_shown(self: Pin<&mut Self>, on: bool) {
        self.change_general(|g| g.edit_instruments_shown = on);
    }

    fn choose_edit_instruments_collapsed(self: Pin<&mut Self>, on: bool) {
        self.change_general(|g| g.edit_instruments_collapsed = on);
    }

    fn show_edit_instrument_rows(self: Pin<&mut Self>) {
        self.change_general(GeneralSettings::show_instrument_rows);
    }

    fn choose_edit_lanes_shown(self: Pin<&mut Self>, on: bool) {
        self.change_general(|g| g.edit_lanes_shown = on);
    }

    fn choose_edit_lyrics_shown(self: Pin<&mut Self>, on: bool) {
        self.change_general(|g| g.edit_lyrics_shown = on);
    }

    fn choose_return_on_stop(self: Pin<&mut Self>, on: bool) {
        self.change_general(|g| g.return_on_stop = on);
    }

    fn choose_follow_playhead(self: Pin<&mut Self>, on: bool) {
        self.change_general(|g| g.follow_playhead = on);
    }

    /// Changes the general settings with `change` and shows them.
    fn change_general(mut self: Pin<&mut Self>, change: impl FnOnce(&mut GeneralSettings)) {
        state::with(|s| s.change_general(&mut KConfigStore, change));
        self.as_mut().sync_general();
    }

    /// Copies the general settings into the properties.
    fn sync_general(mut self: Pin<&mut Self>) {
        let general = state::with(|s| s.general().clone());
        self.as_mut().set_preview_notes(general.preview_notes);
        self.as_mut().set_flat_note_names(general.flat_note_names);
        self.as_mut()
            .set_edit_instruments_shown(general.edit_instruments_shown);
        self.as_mut()
            .set_edit_instruments_collapsed(general.edit_instruments_collapsed);
        self.as_mut().set_edit_lanes_shown(general.edit_lanes_shown);
        self.as_mut()
            .set_edit_lyrics_shown(general.edit_lyrics_shown);
        self.as_mut().set_return_on_stop(general.return_on_stop);
        self.as_mut().set_follow_playhead(general.follow_playhead);
        let folder = general.project_folder.clone().unwrap_or_default();
        let url = if folder.is_empty() {
            QUrl::default()
        } else {
            QUrl::from_local_file(&QString::from(folder.as_str()))
        };
        self.as_mut()
            .set_project_folder(QString::from(folder.as_str()));
        self.as_mut().set_project_folder_url(url);
        self.as_mut()
            .set_autosave_minutes(general.autosave_minutes as i32);
    }
}
