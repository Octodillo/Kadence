//! `Tracks`: the QML list model of the tracks beside the timeline, over
//! [`TrackRow`](daw_frontend::tracks::TrackRow)s.
//!
//! Each row is a track; a track header is its delegate and takes the roles
//! as required properties. The edits a header makes are invokables that
//! take the row. `sync` re-reads the rows after a change made elsewhere
//! (undo, the mixer, a new project) and signals only the rows that differ,
//! so a header is left alone unless its track changed.
//!
//! The master is not a row: it is the `master` property, over a
//! [`MasterRow`](daw_frontend::tracks::MasterRow), re-read with the rows.

use std::pin::Pin;

use cxx_qt::CxxQtType;
use cxx_qt_lib::{
    QHash, QHashPair_i32_QByteArray, QList, QMap, QMapPair_QString_QVariant, QModelIndex, QString,
    QUrl, QVariant, QVector,
};
use daw_model::MidiInput;
use daw_model::commands::TrackField;

use crate::automation_bridge::{lane_kind_value, lane_mode_value};
use crate::model_roles;
use crate::paint::to_qcolor;
use crate::qt_lists::{ModelRole, list, role_map, row, string_list};
use daw_frontend::instrument::EffectMove;
use daw_frontend::page::Page;
use daw_frontend::sampler::Slot;
use daw_frontend::state::{self, AppState};
use daw_frontend::tracks::status_name;
use daw_frontend::tracks::{HeaderRow, MasterRow, TrackKind, TrackRow, TrackSwitch};

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        // Declared once, in the Mixer's bridge; declaring it here too would
        // define its casts twice.
        include!(<QtCore/QAbstractListModel>);
        type QAbstractListModel = crate::mixer_bridge::qobject::QAbstractListModel;
        include!("cxx-qt-lib/qhash.h");
        type QHash_i32_QByteArray = cxx_qt_lib::QHash<cxx_qt_lib::QHashPair_i32_QByteArray>;
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;
        include!("cxx-qt-lib/qurl.h");
        type QUrl = cxx_qt_lib::QUrl;
        include!("cxx-qt-lib/qvariant.h");
        type QVariant = cxx_qt_lib::QVariant;
        include!("cxx-qt-lib/qmodelindex.h");
        type QModelIndex = cxx_qt_lib::QModelIndex;
        include!("cxx-qt-lib/qvector.h");
        type QVector_i32 = cxx_qt_lib::QVector<i32>;
        include!("cxx-qt-lib/qmap.h");
        type QMap_QString_QVariant = cxx_qt_lib::QMap<cxx_qt_lib::QMapPair_QString_QVariant>;
    }

    /// The `kind` role, and the `kind` argument of `add` and `nextNumber`.
    #[qenum(Tracks)]
    enum TrackKind {
        AudioTrack,
        InstrumentTrack,
        BusTrack,
    }

    #[auto_cxx_name]
    extern "RustQt" {
        #[qobject]
        #[base = QAbstractListModel]
        #[qml_element]
        #[qml_singleton]
        /// Hardware inputs the running audio engine has, for the audio
        /// tracks' input menus.
        #[qproperty(i32, input_count)]
        /// How many tracks the list holds, for code that is not a view.
        #[qproperty(i32, count)]
        /// The master, which is not in the list but has rows like a
        /// track's: its `trackId`, `strip`, `expanded` and `rows`, as the
        /// roles of those names.
        #[qproperty(QMap_QString_QVariant, master)]
        /// A built-in device's level at or below this many dB is silent.
        #[qproperty(f64, device_silent_db, READ = device_silent_db, CONSTANT)]
        type Tracks = super::TracksRust;

        fn device_silent_db(self: &Tracks) -> f64;

        /// Re-reads the tracks if anything about them changed elsewhere.
        #[qinvokable]
        fn sync(self: Pin<&mut Tracks>);
        /// The roles of the track at `row` by name, for code that is not a
        /// delegate (the self test); empty when there is no such row.
        #[qinvokable]
        fn get(self: &Tracks, row: i32) -> QMap_QString_QVariant;

        /// Adds a track of `kind` called `name` after the selected track;
        /// QML words the default name with `nextNumber`.
        #[qinvokable]
        fn add(self: Pin<&mut Tracks>, kind: TrackKind, name: &QString);
        /// The number for the next default track name of `kind`, as in
        /// "Audio 3".
        #[qinvokable]
        fn next_number(self: &Tracks, kind: TrackKind) -> i32;
        #[qinvokable]
        fn remove(self: Pin<&mut Tracks>, row: i32);
        /// Moves the track at `from` to row `to`, as one undo step. (Not
        /// `move`, a keyword in Rust and a function in C++.)
        #[qinvokable]
        #[cxx_name = "moveTrack"]
        fn move_track(self: Pin<&mut Tracks>, from: i32, to: i32);
        /// A blank name is ignored.
        #[qinvokable]
        fn rename(self: Pin<&mut Tracks>, row: i32, name: &QString);
        #[qinvokable]
        fn set_muted(self: Pin<&mut Tracks>, row: i32, muted: bool);
        /// Solo: while any track is soloed, the tracks that are not are
        /// silent, whatever their mute buttons say.
        #[qinvokable]
        fn set_soloed(self: Pin<&mut Tracks>, row: i32, soloed: bool);
        /// Arms the track for recording, or disarms it.
        #[qinvokable]
        fn set_armed(self: Pin<&mut Tracks>, row: i32, armed: bool);
        /// Mutes the selected track, or unmutes it: what a key does, on
        /// any page. Nothing with no track selected.
        #[qinvokable]
        fn toggle_selected_muted(self: Pin<&mut Tracks>);
        /// The same for solo.
        #[qinvokable]
        fn toggle_selected_soloed(self: Pin<&mut Tracks>);
        /// The same for arming; nothing for a bus, which does not record.
        #[qinvokable]
        fn toggle_selected_armed(self: Pin<&mut Tracks>);
        /// Sets the hardware input an audio track records: `first` (from
        /// 0) alone, or as a stereo pair with the one after it.
        #[qinvokable]
        fn set_input(self: Pin<&mut Tracks>, row: i32, first: i32, stereo: bool);
        /// Sets whether an audio track monitors its input while armed.
        #[qinvokable]
        fn set_monitor_auto(self: Pin<&mut Tracks>, row: i32, on: bool);
        /// Sets which live MIDI an instrument track takes: `device` empty
        /// for every input, `channel` -1 for every channel.
        #[qinvokable]
        fn set_midi_input(self: Pin<&mut Tracks>, row: i32, device: &QString, channel: i32);
        /// Swaps the track's instrument for row `choice` of `Instruments`
        /// at its `revision`.
        #[qinvokable]
        fn set_instrument(self: Pin<&mut Tracks>, row: i32, choice: i32, revision: i32);
        /// Switches a device on, or off (bypassed), by its id.
        #[qinvokable]
        fn set_device_enabled(self: Pin<&mut Tracks>, id: &QString, on: bool);
        /// Brings the rows of device `id` into sight: its track shows its
        /// rows, open down to the device's parameters, and is selected.
        /// Answers where they are: `besideNotes` (whether the page that
        /// lists the track with its rows is the one with the notes, not
        /// the arrangement), `row` (the track's, -1 for the master) and
        /// `heading` (the row of the device's heading among the rows
        /// under the track); empty for no such device.
        #[qinvokable]
        fn reveal_device(self: Pin<&mut Tracks>, id: &QString) -> QMap_QString_QVariant;
        /// Moves the effect `id` one place among its track's effects:
        /// earlier for a negative `step`, later for a positive one. One
        /// undo step; nothing where it cannot go.
        #[qinvokable]
        fn move_effect(self: Pin<&mut Tracks>, id: &QString, step: i32);
        /// Moves the effect `id` to the place of `onto`, another effect of
        /// its track. One undo step; nothing if `onto` is no such effect.
        #[qinvokable]
        fn move_effect_onto(self: Pin<&mut Tracks>, id: &QString, onto: &QString);
        /// Restarts a device's crashed plugin.
        #[qinvokable]
        fn reload_plugin(self: Pin<&mut Tracks>, id: &QString);
        /// Brings the audio file at `url` into the project as another
        /// sample on the list of the sampler `id`, which new notes then
        /// play. One undo step; a problem goes to `Project.status`.
        #[qinvokable]
        fn add_sample(self: Pin<&mut Tracks>, id: &QString, url: &QUrl);
        /// Like `addSample`, in place of the sample at place `at` on the
        /// list, counted from 0.
        #[qinvokable]
        fn replace_sample(self: Pin<&mut Tracks>, id: &QString, at: i32, url: &QUrl);
        /// Takes the sample at place `at` off the list of the sampler
        /// `id`, as one undo step.
        #[qinvokable]
        fn remove_sample(self: Pin<&mut Tracks>, id: &QString, at: i32);
    }

    extern "RustQt" {
        /// An edit was made through this model; whatever else shows the
        /// project is stale.
        #[qsignal]
        fn edited(self: Pin<&mut Tracks>);
    }

    unsafe extern "RustQt" {
        #[inherit]
        #[qsignal]
        #[cxx_name = "dataChanged"]
        fn data_changed(
            self: Pin<&mut Tracks>,
            top_left: &QModelIndex,
            bottom_right: &QModelIndex,
            roles: &QVector_i32,
        );

        #[inherit]
        #[cxx_name = "beginInsertRows"]
        fn begin_insert_rows(self: Pin<&mut Tracks>, parent: &QModelIndex, first: i32, last: i32);
        #[inherit]
        #[cxx_name = "endInsertRows"]
        fn end_insert_rows(self: Pin<&mut Tracks>);
        #[inherit]
        #[cxx_name = "beginRemoveRows"]
        fn begin_remove_rows(self: Pin<&mut Tracks>, parent: &QModelIndex, first: i32, last: i32);
        #[inherit]
        #[cxx_name = "endRemoveRows"]
        fn end_remove_rows(self: Pin<&mut Tracks>);

        #[inherit]
        fn index(self: &Tracks, row: i32, column: i32, parent: &QModelIndex) -> QModelIndex;
    }

    extern "RustQt" {
        #[qinvokable]
        #[cxx_override]
        fn data(self: &Tracks, index: &QModelIndex, role: i32) -> QVariant;

        #[qinvokable]
        #[cxx_override]
        #[cxx_name = "roleNames"]
        fn role_names(self: &Tracks) -> QHash_i32_QByteArray;

        #[qinvokable]
        #[cxx_override]
        #[cxx_name = "rowCount"]
        fn row_count(self: &Tracks, parent: &QModelIndex) -> i32;
    }

    impl cxx_qt::Initialize for Tracks {}
}

use qobject::TrackKind as QmlKind;

model_roles!(
    /// What a track header reads.
    enum Role {
        /// The track's id, which stays with it when its row changes.
        TrackId => "trackId",
        /// Whether it is the selected track.
        Selected => "selected",
        Name => "name",
        /// A `Tracks.TrackKind`.
        Kind => "kind",
        Color => "color",
        Muted => "muted",
        Soloed => "soloed",
        Armed => "armed",
        /// Whether it can be armed: a bus does not record.
        CanRecord => "canRecord",
        /// Whether it holds notes: it then has a MIDI input, and the
        /// switches for how its notes show in the note editor.
        TakesNotes => "takesNotes",
        /// Whether the note editor lists it beside the notes.
        BesideNotes => "besideNotes",
        /// The first hardware input an audio track records, from 0.
        Input => "input",
        /// Whether it records a stereo pair from that input on.
        InputStereo => "inputStereo",
        /// Whether an audio track monitors its input while armed.
        MonitorAuto => "monitorAuto",
        /// The MIDI source port an instrument track listens to; empty for
        /// every input.
        MidiDevice => "midiDevice",
        /// The MIDI channel (0 to 15) it listens to; -1 for every channel.
        MidiChannel => "midiChannel",
        /// The instrument's name; empty when the track has none.
        Instrument => "instrument",
        /// The instrument's row in `Instruments`, or -1.
        InstrumentChoice => "instrumentChoice",
        /// The track's strip among the Mixer's rows, for the Mixer's
        /// actions on it; -1 for none.
        Strip => "strip",
        /// Whether the track shows the rows under it.
        Expanded => "expanded",
        /// The rows under the track while it is expanded: its controls,
        /// and the headings of the groups they fold into. Each is a map:
        /// `kind` (an `Automation.LaneKind`), `detail` (the bus a send
        /// goes to, or the device's name), `param` (a device parameter's
        /// name), `depth` (how many groups it is inside), `open` (a
        /// heading whose group is unfolded), `lane` (the control's lane as
        /// an index for `Automation`, or -1), `mode` (an
        /// `Automation.LaneMode`), `item` (an effect heading's insert or a
        /// send level's send, as the Mixer counts them on the track's
        /// strip, or -1) and, for device parameters, how
        /// `ValueText.param` words the value: `control`, `unit` and
        /// `choices`.
        Rows => "rows",
    }
);

#[derive(Default)]
pub struct TracksRust {
    input_count: i32,
    count: i32,
    rows: Vec<TrackRow>,
    master: QMap<QMapPair_QString_QVariant>,
    /// What `master` was made from.
    master_row: Option<MasterRow>,
}

/// The master as its property holds it (see `master`).
fn master_map(m: &MasterRow) -> QMap<QMapPair_QString_QVariant> {
    let mut map = QMap::<QMapPair_QString_QVariant>::default();
    let mut put = |key: &str, value: QVariant| map.insert(QString::from(key), value);
    put("trackId", text(&m.id.to_string()));
    put("strip", QVariant::from(&index_or_none(m.strip)));
    put("expanded", QVariant::from(&m.expanded));
    put("rows", QVariant::from(&row_list(&m.rows)));
    map
}

fn qml_kind(kind: TrackKind) -> QmlKind {
    match kind {
        TrackKind::Audio => QmlKind::AudioTrack,
        TrackKind::Instrument => QmlKind::InstrumentTrack,
        TrackKind::Bus => QmlKind::BusTrack,
    }
}

/// `None` for a value QML made up.
fn track_kind(kind: QmlKind) -> Option<TrackKind> {
    match kind {
        QmlKind::AudioTrack => Some(TrackKind::Audio),
        QmlKind::InstrumentTrack => Some(TrackKind::Instrument),
        QmlKind::BusTrack => Some(TrackKind::Bus),
        _ => None,
    }
}

fn text(s: &str) -> QVariant {
    QVariant::from(&QString::from(s))
}

/// An index for QML: -1 for none.
fn index_or_none(index: Option<usize>) -> i32 {
    index.and_then(|i| i32::try_from(i).ok()).unwrap_or(-1)
}

fn row_map(lane: &HeaderRow) -> QVariant {
    let param = lane.param.as_ref();
    let mut map = QMap::<QMapPair_QString_QVariant>::default();
    let mut put = |key: &str, value: QVariant| map.insert(QString::from(key), value);
    put("kind", QVariant::from(&lane_kind_value(lane.name.kind)));
    put("detail", text(&lane.name.detail));
    put("param", text(&lane.name.param));
    put("depth", QVariant::from(&i32::from(lane.depth)));
    put("open", QVariant::from(&lane.open));
    let device = lane.device.as_ref();
    put(
        "device",
        text(&device.map_or_else(String::new, |d| d.id.to_string())),
    );
    put("enabled", QVariant::from(&device.is_none_or(|d| d.enabled)));
    put(
        "earlier",
        QVariant::from(&device.is_some_and(|d| d.earlier)),
    );
    put("later", QVariant::from(&device.is_some_and(|d| d.later)));
    let status = device.and_then(|d| d.status.as_ref());
    put("status", text(status_name(status)));
    let error = match status {
        Some(daw_session::PluginStatus::Failed(e)) => e.as_str(),
        _ => "",
    };
    put("error", text(error));
    put(
        "notRealtime",
        QVariant::from(&device.is_some_and(|d| d.not_realtime)),
    );
    let sample = lane.sample.as_ref();
    put(
        "sampler",
        text(&sample.map_or_else(String::new, |s| s.device.to_string())),
    );
    // The places on its list of the samples that cannot be found.
    let missing = sample.map_or(&[][..], |s| &s.missing);
    let missing = missing
        .iter()
        .map(|at| QVariant::from(&index_or_none(Some(*at))));
    put("sampleMissing", QVariant::from(&list(missing)));
    put("count", QVariant::from(&index_or_none(lane.count)));
    put("on", QVariant::from(&index_or_none(lane.on)));
    put("lane", QVariant::from(&index_or_none(lane.lane)));
    put("mode", QVariant::from(&lane_mode_value(lane.mode)));
    // Whether the row has an eye (its lane can show under the notes), and
    // whether the lane shows there.
    put("underNotes", QVariant::from(&lane.under_notes));
    put("shown", QVariant::from(&lane.shown.unwrap_or(true)));
    put("item", QVariant::from(&index_or_none(lane.item)));
    put("control", text(param.map_or("", |p| p.control_name())));
    put("unit", text(param.map_or("", |p| p.unit_name())));
    // Whether a lane may automate it.
    put(
        "automatable",
        QVariant::from(&param.is_none_or(|p| p.automatable)),
    );
    let choices = param.map_or(&[][..], |p| p.choices());
    put("choices", QVariant::from(&string_list(choices)));
    let steps = param.map_or(0, |p| p.step_count());
    put(
        "stepCount",
        QVariant::from(&i32::try_from(steps).unwrap_or(i32::MAX)),
    );
    put("minimum", QVariant::from(&param.map_or(0.0, |p| p.min)));
    put("maximum", QVariant::from(&param.map_or(1.0, |p| p.max)));
    QVariant::from(&map)
}

/// Rows as the `rows` role holds them: a list of maps (see [`Role::Rows`]).
pub(crate) fn row_list(rows: &[HeaderRow]) -> QList<QVariant> {
    let mut list = QList::default();
    for row in rows {
        list.append(row_map(row));
    }
    list
}

fn value(t: &TrackRow, role: Role) -> QVariant {
    let instrument = t.instrument.as_ref();
    match role {
        Role::TrackId => text(&t.id.to_string()),
        Role::Selected => QVariant::from(&t.selected),
        Role::Name => text(&t.name),
        Role::Kind => QVariant::from(&qml_kind(t.kind).repr),
        Role::Color => QVariant::from(&to_qcolor(t.color)),
        Role::Muted => QVariant::from(&t.muted),
        Role::Soloed => QVariant::from(&t.soloed),
        Role::Armed => QVariant::from(&t.armed),
        Role::CanRecord => QVariant::from(&t.kind.model().records()),
        Role::TakesNotes => QVariant::from(&t.kind.model().takes_notes()),
        Role::BesideNotes => QVariant::from(&daw_frontend::page::beside_notes(t.kind.model())),
        Role::Input => QVariant::from(&i32::from(t.audio_input.channels.first())),
        Role::InputStereo => QVariant::from(&matches!(
            t.audio_input.channels,
            daw_model::InputChannels::Stereo(_)
        )),
        Role::MonitorAuto => {
            QVariant::from(&(t.audio_input.monitor == daw_model::Monitoring::Auto))
        }
        Role::MidiDevice => text(t.midi_input.device.as_deref().unwrap_or_default()),
        Role::MidiChannel => QVariant::from(&t.midi_input.channel.map_or(-1, i32::from)),
        Role::Instrument => text(instrument.map_or("", |i| i.name.as_str())),
        Role::InstrumentChoice => QVariant::from(&index_or_none(instrument.and_then(|i| i.choice))),
        Role::Strip => QVariant::from(&index_or_none(t.strip)),
        Role::Expanded => QVariant::from(&t.expanded),
        Role::Rows => QVariant::from(&row_list(&t.rows)),
    }
}

impl cxx_qt::Initialize for qobject::Tracks {
    fn initialize(self: Pin<&mut Self>) {
        self.reload();
    }
}

impl qobject::Tracks {
    fn device_silent_db(&self) -> f64 {
        daw_devices::dsp::DEVICE_FLOOR_DB
    }

    /// Runs an edit of the track at `row` on the state, then shows it.
    fn edit(self: Pin<&mut Self>, row: i32, f: impl FnOnce(&mut AppState, usize)) {
        if let Ok(row) = usize::try_from(row) {
            self.edit_all(|s| f(s, row));
        }
    }

    /// Runs an edit on the state, then shows it.
    fn edit_all(mut self: Pin<&mut Self>, f: impl FnOnce(&mut AppState)) {
        state::with(|s| s.edit(f));
        self.as_mut().reload();
        self.edited();
    }

    fn sync(self: Pin<&mut Self>) {
        self.reload();
    }

    /// Re-reads the tracks and the master. Rows are tracks by position, as the timeline
    /// lays them out: tracks that came or went change the row count at the
    /// end, and every row whose track is now different, or differently
    /// set, is signalled.
    fn reload(mut self: Pin<&mut Self>) {
        let (rows, inputs, master) =
            state::with(|s| (s.track_rows(), i32::from(s.input_count()), s.master_row()));
        self.as_mut().set_input_count(inputs);
        if self.master_row.as_ref() != Some(&master) {
            self.as_mut().set_master(master_map(&master));
            self.as_mut().rust_mut().master_row = Some(master);
        }
        if rows == self.rows {
            return;
        }
        let (before, after) = (self.rows.len(), rows.len());
        let changed: Vec<i32> = (0..before.min(after))
            .filter(|&i| rows[i] != self.rows[i])
            .map(|i| i as i32)
            .collect();
        let root = QModelIndex::default();
        if after > before {
            self.as_mut()
                .begin_insert_rows(&root, before as i32, after as i32 - 1);
            self.as_mut().rust_mut().rows = rows;
            self.as_mut().end_insert_rows();
        } else if after < before {
            self.as_mut()
                .begin_remove_rows(&root, after as i32, before as i32 - 1);
            self.as_mut().rust_mut().rows = rows;
            self.as_mut().end_remove_rows();
        } else {
            self.as_mut().rust_mut().rows = rows;
        }
        self.as_mut().set_count(after as i32);
        for row in changed {
            let index = self.index(row, 0, &root);
            self.as_mut()
                .data_changed(&index, &index, &QVector::default());
        }
    }

    fn get(&self, row: i32) -> QMap<QMapPair_QString_QVariant> {
        match usize::try_from(row).ok().and_then(|r| self.rows.get(r)) {
            Some(t) => role_map(|role| value(t, role)),
            None => QMap::default(),
        }
    }

    fn add(self: Pin<&mut Self>, kind: QmlKind, name: &QString) {
        let name = name.to_string();
        if let Some(kind) = track_kind(kind) {
            self.edit_all(|s| s.add_track(kind, name));
        }
    }

    fn next_number(&self, kind: QmlKind) -> i32 {
        let number = track_kind(kind).map(|k| state::with(|s| s.next_track_number(k)));
        number.and_then(|n| i32::try_from(n).ok()).unwrap_or(1)
    }

    fn remove(self: Pin<&mut Self>, row: i32) {
        self.edit(row, |s, row| s.remove_track(row));
    }

    fn move_track(self: Pin<&mut Self>, from: i32, to: i32) {
        if let Ok(to) = usize::try_from(to) {
            self.edit(from, |s, from| s.move_track(from, to));
        }
    }

    fn rename(self: Pin<&mut Self>, row: i32, name: &QString) {
        let name = name.to_string();
        self.edit(row, |s, row| s.rename_track(row, name));
    }

    fn set_muted(self: Pin<&mut Self>, row: i32, muted: bool) {
        self.edit(row, |s, row| {
            s.set_track_field(row, TrackField::Mute(muted))
        });
    }

    fn set_soloed(self: Pin<&mut Self>, row: i32, soloed: bool) {
        self.edit(row, |s, row| {
            s.set_track_field(row, TrackField::Solo(soloed))
        });
    }

    fn set_armed(self: Pin<&mut Self>, row: i32, armed: bool) {
        self.edit(row, |s, row| {
            s.set_track_field(row, TrackField::Armed(armed))
        });
    }

    fn set_device_enabled(self: Pin<&mut Self>, id: &QString, on: bool) {
        let id = id.to_string();
        self.edit_all(|s| {
            if let Some(id) = s.device_by_id(&id) {
                s.set_device_enabled(id, on);
            }
        });
    }

    fn move_effect(self: Pin<&mut Self>, id: &QString, step: i32) {
        let to = match step.signum() {
            -1 => EffectMove::Earlier,
            1 => EffectMove::Later,
            _ => return,
        };
        let id = id.to_string();
        self.edit_all(|s| {
            if let Some(id) = s.device_by_id(&id) {
                s.move_effect(id, to);
            }
        });
    }

    fn reveal_device(self: Pin<&mut Self>, id: &QString) -> QMap<QMapPair_QString_QVariant> {
        let id = id.to_string();
        let mut revealed = None;
        self.edit_all(|s| revealed = s.device_by_id(&id).and_then(|id| s.reveal_device(id)));
        let mut map = QMap::<QMapPair_QString_QVariant>::default();
        if let Some(r) = revealed {
            let beside_notes = QVariant::from(&(r.page == Page::Notes));
            map.insert(QString::from("besideNotes"), beside_notes);
            let row = QVariant::from(&index_or_none(r.row));
            map.insert(QString::from("row"), row);
            let heading = QVariant::from(&index_or_none(Some(r.heading)));
            map.insert(QString::from("heading"), heading);
        }
        map
    }

    fn move_effect_onto(self: Pin<&mut Self>, id: &QString, onto: &QString) {
        let (id, onto) = (id.to_string(), onto.to_string());
        self.edit_all(|s| {
            if let (Some(id), Some(onto)) = (s.device_by_id(&id), s.device_by_id(&onto)) {
                s.move_effect(id, EffectMove::Onto(onto));
            }
        });
    }

    fn reload_plugin(self: Pin<&mut Self>, id: &QString) {
        let id = id.to_string();
        self.edit_all(|s| {
            if let Some(id) = s.device_by_id(&id) {
                s.reload_plugin(id);
            }
        });
    }

    fn add_sample(self: Pin<&mut Self>, id: &QString, url: &QUrl) {
        self.load_sample(id, url, Slot::New);
    }

    fn replace_sample(self: Pin<&mut Self>, id: &QString, at: i32, url: &QUrl) {
        if let Ok(at) = usize::try_from(at) {
            self.load_sample(id, url, Slot::At(at));
        }
    }

    fn load_sample(self: Pin<&mut Self>, id: &QString, url: &QUrl, slot: Slot) {
        let id = id.to_string();
        // Read before `edit_all`, which holds the state.
        match crate::project::local_file(url, daw_frontend::message::Context::Import) {
            Ok(path) => self.edit_all(|s| {
                let Some(id) = s.device_by_id(&id) else {
                    return;
                };
                if let Err(e) = s.load_sample(id, &path, slot) {
                    s.report(e);
                }
            }),
            Err(e) => state::with(|s| s.report(e)),
        }
    }

    fn remove_sample(self: Pin<&mut Self>, id: &QString, at: i32) {
        let id = id.to_string();
        self.edit_all(|s| {
            if let (Some(id), Ok(at)) = (s.device_by_id(&id), usize::try_from(at)) {
                s.remove_sample(id, at);
            }
        });
    }

    fn toggle_selected_muted(self: Pin<&mut Self>) {
        self.edit_all(|s| s.toggle_selected_track(TrackSwitch::Mute));
    }

    fn toggle_selected_soloed(self: Pin<&mut Self>) {
        self.edit_all(|s| s.toggle_selected_track(TrackSwitch::Solo));
    }

    fn toggle_selected_armed(self: Pin<&mut Self>) {
        self.edit_all(|s| s.toggle_selected_track(TrackSwitch::Arm));
    }

    fn set_input(self: Pin<&mut Self>, row: i32, first: i32, stereo: bool) {
        if let Ok(first) = u16::try_from(first) {
            self.edit(row, |s, row| s.set_track_input(row, first, stereo));
        }
    }

    fn set_monitor_auto(self: Pin<&mut Self>, row: i32, on: bool) {
        self.edit(row, |s, row| s.set_track_monitor_auto(row, on));
    }

    fn set_midi_input(self: Pin<&mut Self>, row: i32, device: &QString, channel: i32) {
        let device = device.to_string();
        let input = MidiInput {
            device: (!device.is_empty()).then_some(device),
            channel: u8::try_from(channel).ok().filter(|&c| c < 16),
        };
        self.edit(row, |s, row| s.set_track_midi_input(row, input));
    }

    fn set_instrument(self: Pin<&mut Self>, row: i32, choice: i32, revision: i32) {
        // Read before `edit`, which holds the state.
        if let Some(choice) = crate::instruments_bridge::choice_at(choice, revision) {
            self.edit(row, |s, row| s.set_track_instrument(row, &choice));
        }
    }

    fn data(&self, index: &QModelIndex, role: i32) -> QVariant {
        match (row(&self.rows, index), Role::from_qt(role)) {
            (Some(track), Some(role)) => value(track, role),
            _ => QVariant::default(),
        }
    }

    fn role_names(&self) -> QHash<QHashPair_i32_QByteArray> {
        Role::names()
    }

    fn row_count(&self, _parent: &QModelIndex) -> i32 {
        i32::try_from(self.rows.len()).unwrap_or(i32::MAX)
    }
}
