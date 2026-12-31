//! `Mixer`: the QML list model of channel strips, over the app's mixer ([`AppMixer`]).
//!
//! Each row is a strip. `tick` advances the meters and signals only the
//! meter roles, so a strip's controls are left alone while its meters move.
//! Meter roles are positions from 0 to 1 (see [`MeterDisplay`]); gain
//! reduction is in dB, -1 when the strip has no dynamics insert.

use std::pin::Pin;

use cxx_qt::CxxQtType;
use cxx_qt_lib::{
    QHash, QHashPair_i32_QByteArray, QList, QMap, QMapPair_QString_QVariant, QModelIndex, QString,
    QStringList, QVariant, QVector,
};
use daw_core::plugin::PluginFormatKind;

use crate::model_roles;
use crate::qt_lists::{ModelRole, list, role_map, role_numbers, row, string_list};
use daw_frontend::mixer::{Control, MeterBallistics, MeterDisplay, StripId, StripInfo, StripKind};
use daw_frontend::session_mixer::AppMixer;
use daw_model::SendId;

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++Qt" {
        include!(<QtCore/QAbstractListModel>);
        #[qobject]
        type QAbstractListModel;
    }

    unsafe extern "C++" {
        include!("cxx-qt-lib/qhash.h");
        type QHash_i32_QByteArray = cxx_qt_lib::QHash<cxx_qt_lib::QHashPair_i32_QByteArray>;
        include!("cxx-qt-lib/qvariant.h");
        type QVariant = cxx_qt_lib::QVariant;
        include!("cxx-qt-lib/qmodelindex.h");
        type QModelIndex = cxx_qt_lib::QModelIndex;
        include!("cxx-qt-lib/qvector.h");
        type QVector_i32 = cxx_qt_lib::QVector<i32>;
        include!("cxx-qt-lib/qlist.h");
        type QList_f64 = cxx_qt_lib::QList<f64>;
        type QList_bool = cxx_qt_lib::QList<bool>;
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;
        include!("cxx-qt-lib/qstringlist.h");
        type QStringList = cxx_qt_lib::QStringList;
        include!("cxx-qt-lib/qmap.h");
        type QMap_QString_QVariant = cxx_qt_lib::QMap<cxx_qt_lib::QMapPair_QString_QVariant>;
    }

    /// The `kind` role.
    #[qenum(Mixer)]
    enum StripKind {
        TrackStrip,
        BusStrip,
        MasterStrip,
    }

    /// A strip control that can be automated, for `touch` and `reset`.
    #[qenum(Mixer)]
    enum StripControl {
        VolumeControl,
        PanControl,
        /// A send's level; `send` says which.
        SendControl,
    }

    #[auto_cxx_name]
    extern "RustQt" {
        #[qobject]
        #[base = QAbstractListModel]
        #[qml_element]
        #[qml_singleton]
        /// Names of the effects `add_insert` can add, in catalog order.
        #[qproperty(QStringList, effect_names)]
        #[qproperty(bool, any_soloed)]
        /// Touch writing: controls moved during playback are recorded as
        /// automation.
        #[qproperty(bool, write_automation, READ, NOTIFY)]
        /// A fader or send at or below this many dB is silent.
        #[qproperty(f64, silent_db, READ = silent_db, CONSTANT)]
        /// The top of the fader, send and meter range, in dB.
        #[qproperty(f64, max_db, READ = max_db, CONSTANT)]
        type Mixer = super::MixerRust;

        fn silent_db(self: &Mixer) -> f64;
        fn max_db(self: &Mixer) -> f64;

        #[qinvokable]
        fn set_volume(self: Pin<&mut Mixer>, row: i32, db: f64);
        #[qinvokable]
        fn set_pan(self: Pin<&mut Mixer>, row: i32, pan: f64);
        #[qinvokable]
        fn set_muted(self: Pin<&mut Mixer>, row: i32, muted: bool);
        #[qinvokable]
        fn set_soloed(self: Pin<&mut Mixer>, row: i32, soloed: bool);
        #[qinvokable]
        fn set_send_level(self: Pin<&mut Mixer>, row: i32, send: i32, db: f64);
        /// Adds a send to the bus at `choice` in the row's `sendChoices`.
        #[qinvokable]
        fn add_send(self: Pin<&mut Mixer>, row: i32, choice: i32) -> bool;
        #[qinvokable]
        fn remove_send(self: Pin<&mut Mixer>, row: i32, send: i32);
        #[qinvokable]
        fn set_send_pre_fader(self: Pin<&mut Mixer>, row: i32, send: i32, pre_fader: bool);
        /// Routes the row's output to `choice` in its `outputChoices`.
        #[qinvokable]
        fn set_output(self: Pin<&mut Mixer>, row: i32, choice: i32);
        /// Appends the effect at `effect` in `effect_names` to the strip.
        #[qinvokable]
        fn add_insert(self: Pin<&mut Mixer>, row: i32, effect: i32) -> bool;
        /// Appends plugin `plugin` (a plugin id) of `format` (a `formatId`
        /// of `Plugins`, see `PluginFormatKind::as_str`) to the strip, as a
        /// device called `name`.
        #[qinvokable]
        fn add_plugin_insert(
            self: Pin<&mut Mixer>,
            row: i32,
            format: &QString,
            plugin: &QString,
            name: &QString,
        ) -> bool;
        #[qinvokable]
        fn remove_insert(self: Pin<&mut Mixer>, row: i32, insert: i32);
        /// Moves an insert to place `to` among the strip's inserts; a
        /// place past the end is the last.
        #[qinvokable]
        fn move_insert(self: Pin<&mut Mixer>, row: i32, insert: i32, to: i32);
        /// The id of an insert's device, for `DevicePanel.open`; empty if
        /// there is none.
        #[qinvokable]
        fn insert_device(self: &Mixer, row: i32, insert: i32) -> QString;
        /// The id of the strip's instrument device; empty if it has none.
        #[qinvokable]
        fn instrument_device(self: &Mixer, row: i32) -> QString;
        /// Swaps the strip's instrument for row `choice` of `Instruments`
        /// at its `revision`.
        #[qinvokable]
        fn set_instrument(self: Pin<&mut Mixer>, row: i32, choice: i32, revision: i32);
        /// Turns touch writing on or off.
        #[qinvokable]
        fn set_writing(self: Pin<&mut Mixer>, on: bool);
        /// The user grabbed (`pressed`) or let go of a control; `send` is
        /// the send's index for `SendControl`.
        #[qinvokable]
        fn touch(self: Pin<&mut Mixer>, row: i32, control: StripControl, send: i32, pressed: bool);
        /// Double-click: puts a control (as for `touch`) back to its
        /// default, taking back the first click's edit.
        #[qinvokable]
        fn reset(self: Pin<&mut Mixer>, row: i32, control: StripControl, send: i32);
        /// Picks up edits made elsewhere and moves the meters on by
        /// `seconds`, the time since the last call.
        #[qinvokable]
        fn tick(self: Pin<&mut Mixer>, seconds: f64);
        /// The meter roles of every row, flattened: left, right, left hold,
        /// right hold, gain reduction. For the self test.
        #[qinvokable]
        fn meter_levels(self: &Mixer) -> QList_f64;

        /// Re-reads the strips now rather than at the next `tick`, so rows
        /// match the project (after an edit another view made).
        #[qinvokable]
        fn sync(self: Pin<&mut Mixer>);

        /// The row of the strip whose `stripId` role is `strip`, or -1 if
        /// it is gone. For work that outlives a menu or dialog: rows change
        /// as tracks are added, removed and moved, a strip's id does not.
        #[qinvokable]
        fn row_of(self: &Mixer, strip: &QString) -> i32;
    }

    unsafe extern "RustQt" {
        #[inherit]
        #[qsignal]
        #[cxx_name = "dataChanged"]
        fn data_changed(
            self: Pin<&mut Mixer>,
            top_left: &QModelIndex,
            bottom_right: &QModelIndex,
            roles: &QVector_i32,
        );

        #[inherit]
        #[cxx_name = "beginResetModel"]
        fn begin_reset_model(self: Pin<&mut Mixer>);
        #[inherit]
        #[cxx_name = "endResetModel"]
        fn end_reset_model(self: Pin<&mut Mixer>);

        #[inherit]
        fn index(self: &Mixer, row: i32, column: i32, parent: &QModelIndex) -> QModelIndex;
    }

    extern "RustQt" {
        #[qinvokable]
        #[cxx_override]
        fn data(self: &Mixer, index: &QModelIndex, role: i32) -> QVariant;

        /// The roles of the strip at `row` by name, for code that is not a
        /// strip delegate (the arrange view's rows read a track's sends and
        /// outputs); empty when there is no such row.
        #[qinvokable]
        fn get(self: &Mixer, row: i32) -> QMap_QString_QVariant;

        #[qinvokable]
        #[cxx_override]
        #[cxx_name = "roleNames"]
        fn role_names(self: &Mixer) -> QHash_i32_QByteArray;

        #[qinvokable]
        #[cxx_override]
        #[cxx_name = "rowCount"]
        fn row_count(self: &Mixer, parent: &QModelIndex) -> i32;
    }

    impl cxx_qt::Initialize for Mixer {}
}

model_roles!(
    /// What a strip delegate reads.
    enum Role {
        /// The strip's id, which stays with it when its row changes.
        StripId => "stripId",
        Name => "name",
        Kind => "kind",
        VolumeDb => "volumeDb",
        Pan => "pan",
        Muted => "muted",
        Soloed => "soloed",
        Silenced => "silenced",
        HasInstrument => "hasInstrument",
        Instrument => "instrument",
        InstrumentChoice => "instrumentChoice",
        Inserts => "inserts",
        InsertsEnabled => "insertsEnabled",
        InsertMeters => "insertMeters",
        Sends => "sends",
        SendLevels => "sendLevels",
        SendPreFader => "sendPreFader",
        SendChoices => "sendChoices",
        OutputChoices => "outputChoices",
        OutputIndex => "outputIndex",
        LevelLeft => "levelLeft",
        LevelRight => "levelRight",
        HoldLeft => "holdLeft",
        HoldRight => "holdRight",
        GainReduction => "gainReduction",
    }
);
/// The roles `tick` changes.
const METER_ROLES: &[Role] = &[
    Role::LevelLeft,
    Role::LevelRight,
    Role::HoldLeft,
    Role::HoldRight,
    Role::GainReduction,
];

pub struct MixerRust {
    effect_names: QStringList,
    any_soloed: bool,
    write_automation: bool,
    /// The mixer's revision when `strips` was read.
    revision: u64,
    strips: Vec<StripInfo>,
    meters: Vec<MeterDisplay>,
    ballistics: MeterBallistics,
    effect_ids: Vec<String>,
    mixer: AppMixer,
}

impl Default for MixerRust {
    fn default() -> Self {
        Self {
            effect_names: QStringList::default(),
            any_soloed: false,
            write_automation: false,
            revision: 0,
            strips: Vec::new(),
            meters: Vec::new(),
            ballistics: MeterBallistics::default(),
            effect_ids: Vec::new(),
            mixer: AppMixer,
        }
    }
}

fn qml_kind(kind: StripKind) -> qobject::StripKind {
    match kind {
        StripKind::Track => qobject::StripKind::TrackStrip,
        StripKind::Bus => qobject::StripKind::BusStrip,
        StripKind::Master => qobject::StripKind::MasterStrip,
    }
}

impl cxx_qt::Initialize for qobject::Mixer {
    fn initialize(mut self: Pin<&mut Self>) {
        let effects = self.mixer.effects();
        let names = string_list(effects.iter().map(|e| e.name.as_str()));
        self.as_mut().rust_mut().effect_ids = effects.into_iter().map(|e| e.id).collect();
        self.as_mut().set_effect_names(names);
        let strips = self.mixer.strips();
        let soloed = strips.iter().any(|s| s.soloed);
        let meters = vec![MeterDisplay::default(); strips.len()];
        let revision = self.mixer.revision();
        let mut rust = self.as_mut().rust_mut();
        rust.strips = strips;
        rust.meters = meters;
        rust.revision = revision;
        self.as_mut().set_any_soloed(soloed);
    }
}

impl qobject::Mixer {
    fn silent_db(&self) -> f64 {
        daw_core::level::FADER_FLOOR_DB
    }

    fn max_db(&self) -> f64 {
        daw_core::level::FADER_MAX_DB
    }

    fn strip_id(&self, row: i32) -> Option<StripId> {
        let row = usize::try_from(row).ok()?;
        self.strips.get(row).map(|s| s.id)
    }

    fn set_volume(mut self: Pin<&mut Self>, row: i32, db: f64) {
        if let Some(id) = self.strip_id(row) {
            self.as_mut().rust_mut().mixer.set_volume(id, db);
            self.reload();
        }
    }

    fn set_pan(mut self: Pin<&mut Self>, row: i32, pan: f64) {
        if let Some(id) = self.strip_id(row) {
            self.as_mut().rust_mut().mixer.set_pan(id, pan);
            self.reload();
        }
    }

    fn set_muted(mut self: Pin<&mut Self>, row: i32, muted: bool) {
        if let Some(id) = self.strip_id(row) {
            self.as_mut().rust_mut().mixer.set_muted(id, muted);
            self.reload();
        }
    }

    fn set_soloed(mut self: Pin<&mut Self>, row: i32, soloed: bool) {
        if let Some(id) = self.strip_id(row) {
            self.as_mut().rust_mut().mixer.set_soloed(id, soloed);
            self.reload();
        }
    }

    /// The id of the send in row `send` of the strip at `row`.
    fn send_at(&self, row: i32, send: i32) -> Option<SendId> {
        let strip = self.strips.get(usize::try_from(row).ok()?)?;
        Some(strip.sends.get(usize::try_from(send).ok()?)?.id)
    }

    fn set_send_level(mut self: Pin<&mut Self>, row: i32, send: i32, db: f64) {
        if let (Some(id), Some(send)) = (self.strip_id(row), self.send_at(row, send)) {
            self.as_mut().rust_mut().mixer.set_send_level(id, send, db);
            self.reload();
        }
    }

    fn add_send(mut self: Pin<&mut Self>, row: i32, choice: i32) -> bool {
        let target = usize::try_from(row)
            .ok()
            .and_then(|r| self.strips.get(r))
            .and_then(|s| Some((s.id, s.send_choices.get(usize::try_from(choice).ok()?)?.id)));
        let Some((id, target)) = target else {
            return false;
        };
        let added = self.as_mut().rust_mut().mixer.add_send(id, target);
        self.reload();
        added
    }

    fn remove_send(mut self: Pin<&mut Self>, row: i32, send: i32) {
        if let Some(send) = self.send_at(row, send) {
            self.as_mut().rust_mut().mixer.remove_send(send);
            self.reload();
        }
    }

    fn set_send_pre_fader(mut self: Pin<&mut Self>, row: i32, send: i32, pre_fader: bool) {
        if let Some(send) = self.send_at(row, send) {
            self.as_mut()
                .rust_mut()
                .mixer
                .set_send_pre_fader(send, pre_fader);
            self.reload();
        }
    }

    fn set_output(mut self: Pin<&mut Self>, row: i32, choice: i32) {
        let target = usize::try_from(row)
            .ok()
            .and_then(|r| self.strips.get(r))
            .and_then(|s| {
                Some((
                    s.id,
                    s.output_choices.get(usize::try_from(choice).ok()?)?.id,
                ))
            });
        if let Some((id, target)) = target {
            self.as_mut().rust_mut().mixer.set_output(id, target);
            self.reload();
        }
    }

    fn add_insert(mut self: Pin<&mut Self>, row: i32, effect: i32) -> bool {
        let device = usize::try_from(effect)
            .ok()
            .and_then(|i| self.effect_ids.get(i).cloned());
        let (Some(id), Some(device)) = (self.strip_id(row), device) else {
            return false;
        };
        let added = self.as_mut().rust_mut().mixer.add_insert(id, &device);
        if added {
            self.reload();
        }
        added
    }

    fn add_plugin_insert(
        mut self: Pin<&mut Self>,
        row: i32,
        format: &QString,
        plugin: &QString,
        name: &QString,
    ) -> bool {
        let format = format.to_string().parse::<PluginFormatKind>();
        let (Some(id), Ok(format)) = (self.strip_id(row), format) else {
            return false;
        };
        let added = self.as_mut().rust_mut().mixer.add_plugin_insert(
            id,
            format,
            &plugin.to_string(),
            &name.to_string(),
        );
        if added {
            self.reload();
        }
        added
    }

    fn remove_insert(mut self: Pin<&mut Self>, row: i32, insert: i32) {
        if let (Some(id), Ok(insert)) = (self.strip_id(row), usize::try_from(insert)) {
            self.as_mut().rust_mut().mixer.remove_insert(id, insert);
            self.reload();
        }
    }

    fn move_insert(mut self: Pin<&mut Self>, row: i32, insert: i32, to: i32) {
        if let (Some(id), Ok(insert), Ok(to)) = (
            self.strip_id(row),
            usize::try_from(insert),
            usize::try_from(to),
        ) {
            self.as_mut().rust_mut().mixer.move_insert(id, insert, to);
            self.reload();
        }
    }

    fn insert_device(&self, row: i32, insert: i32) -> QString {
        let uid = usize::try_from(row)
            .ok()
            .zip(usize::try_from(insert).ok())
            .and_then(|(r, i)| self.strips.get(r)?.inserts.get(i))
            .map_or("", |i| i.uid.as_str());
        QString::from(uid)
    }

    fn instrument_device(&self, row: i32) -> QString {
        let uid = usize::try_from(row)
            .ok()
            .and_then(|r| self.strips.get(r)?.instrument.as_ref())
            .map_or("", |i| i.uid.as_str());
        QString::from(uid)
    }

    fn set_instrument(mut self: Pin<&mut Self>, row: i32, choice: i32, revision: i32) {
        let choice = crate::instruments_bridge::choice_at(choice, revision);
        if let (Some(id), Some(choice)) = (self.strip_id(row), choice) {
            self.as_mut().rust_mut().mixer.set_instrument(id, &choice);
            self.reload();
        }
    }

    fn set_writing(mut self: Pin<&mut Self>, on: bool) {
        self.as_mut().rust_mut().mixer.set_write_automation(on);
        let on = self.mixer.write_automation();
        if on != self.write_automation {
            self.as_mut().rust_mut().write_automation = on;
            self.as_mut().write_automation_changed();
        }
        self.reload();
    }

    /// The strip at `row` and its `control`, with `send` the index of the
    /// send for `SendControl`.
    fn control(
        &self,
        row: i32,
        control: qobject::StripControl,
        send: i32,
    ) -> Option<(StripId, Control)> {
        use qobject::StripControl as Qml;
        let strip = self.strips.get(usize::try_from(row).ok()?)?;
        let control = match control {
            Qml::VolumeControl => Control::Volume,
            Qml::PanControl => Control::Pan,
            Qml::SendControl => Control::Send(self.send_at(row, send)?),
            _ => return None,
        };
        Some((strip.id, control))
    }

    fn touch(
        mut self: Pin<&mut Self>,
        row: i32,
        control: qobject::StripControl,
        send: i32,
        pressed: bool,
    ) {
        if let Some((id, control)) = self.control(row, control, send) {
            self.as_mut().rust_mut().mixer.touch(id, control, pressed);
            self.reload();
        }
    }

    fn reset(mut self: Pin<&mut Self>, row: i32, control: qobject::StripControl, send: i32) {
        if let Some((id, control)) = self.control(row, control, send) {
            self.as_mut().rust_mut().mixer.reset(id, control);
            self.reload();
        }
    }

    /// Re-reads the strips, which may also have changed elsewhere (another
    /// view, undo, a new project): resets the model if strips came or went,
    /// otherwise signals the rows that changed.
    fn reload(mut self: Pin<&mut Self>) {
        let strips = self.mixer.strips();
        let revision = self.mixer.revision();
        self.as_mut().rust_mut().revision = revision;
        if strips == self.strips {
            return;
        }
        let soloed = strips.iter().any(|s| s.soloed);
        let same_rows = strips.len() == self.strips.len()
            && strips.iter().zip(&self.strips).all(|(a, b)| a.id == b.id);
        if same_rows {
            let changed: Vec<i32> = (0..strips.len())
                .filter(|&i| strips[i] != self.strips[i])
                .map(|i| i as i32)
                .collect();
            self.as_mut().rust_mut().strips = strips;
            let root = QModelIndex::default();
            for row in changed {
                let index = self.index(row, 0, &root);
                self.as_mut()
                    .data_changed(&index, &index, &QVector::default());
            }
        } else {
            self.as_mut().begin_reset_model();
            let meters = vec![MeterDisplay::default(); strips.len()];
            let mut rust = self.as_mut().rust_mut();
            rust.meters = meters;
            rust.ballistics = MeterBallistics::default();
            rust.strips = strips;
            self.as_mut().end_reset_model();
        }
        self.as_mut().set_any_soloed(soloed);
    }

    fn sync(mut self: Pin<&mut Self>) {
        if self.mixer.revision() != self.revision {
            self.as_mut().reload();
        }
    }

    fn meter_levels(&self) -> QList<f64> {
        list(self.meters.iter().flat_map(|m| {
            [
                m.level[0],
                m.level[1],
                m.hold[0],
                m.hold[1],
                m.gain_reduction_db.unwrap_or(-1.0),
            ]
        }))
    }

    fn tick(mut self: Pin<&mut Self>, seconds: f64) {
        self.as_mut().sync();
        let mut rust = self.as_mut().rust_mut();
        let levels = rust.mixer.levels();
        let meters = rust.ballistics.update(&levels, seconds).to_vec();
        if meters == rust.meters {
            return;
        }
        rust.meters = meters;
        let count = self.strips.len() as i32;
        if count > 0 {
            let root = QModelIndex::default();
            let first = self.index(0, 0, &root);
            let last = self.index(count - 1, 0, &root);
            self.as_mut()
                .data_changed(&first, &last, &role_numbers(METER_ROLES));
        }
    }

    fn data(&self, index: &QModelIndex, role: i32) -> QVariant {
        let Some(s) = row(&self.strips, index) else {
            return QVariant::default();
        };
        let m = row(&self.meters, index).copied().unwrap_or_default();
        Role::from_qt(role).map_or_else(QVariant::default, |role| strip_value(s, &m, role))
    }

    fn get(&self, row: i32) -> QMap<QMapPair_QString_QVariant> {
        let Some(r) = usize::try_from(row).ok() else {
            return QMap::default();
        };
        let Some(s) = self.strips.get(r) else {
            return QMap::default();
        };
        let m = self.meters.get(r).copied().unwrap_or_default();
        role_map(|role| strip_value(s, &m, role))
    }

    fn row_of(&self, strip: &QString) -> i32 {
        strip
            .to_string()
            .parse::<StripId>()
            .ok()
            .and_then(|id| self.strips.iter().position(|s| s.id == id))
            .map_or(-1, |row| row as i32)
    }

    fn role_names(&self) -> QHash<QHashPair_i32_QByteArray> {
        Role::names()
    }

    fn row_count(&self, _parent: &QModelIndex) -> i32 {
        self.strips.len() as i32
    }
}

/// What role `role` of strip `s`, metered as `m`, holds.
fn strip_value(s: &StripInfo, m: &MeterDisplay, role: Role) -> QVariant {
    match role {
        Role::StripId => QVariant::from(&QString::from(&s.id.to_string())),
        Role::Name => QVariant::from(&QString::from(s.name.as_str())),
        Role::Kind => QVariant::from(&qml_kind(s.kind).repr),
        Role::VolumeDb => QVariant::from(&s.volume_db),
        Role::Pan => QVariant::from(&s.pan),
        Role::Muted => QVariant::from(&s.muted),
        Role::Soloed => QVariant::from(&s.soloed),
        Role::Silenced => QVariant::from(&s.silenced),
        Role::HasInstrument => QVariant::from(&s.has_instrument),
        Role::Instrument => QVariant::from(&QString::from(
            s.instrument.as_ref().map_or("", |i| i.name.as_str()),
        )),
        Role::InstrumentChoice => QVariant::from(
            &s.instrument_choice
                .and_then(|i| i32::try_from(i).ok())
                .unwrap_or(-1),
        ),
        Role::Inserts => QVariant::from(&string_list(s.inserts.iter().map(|i| i.name.as_str()))),
        Role::InsertsEnabled => {
            let mut on = QList::<bool>::default();
            for i in &s.inserts {
                on.append(i.enabled);
            }
            QVariant::from(&on)
        }
        Role::InsertMeters => QVariant::from(&s.inserts.iter().any(|i| i.has_gain_reduction)),
        Role::Sends => QVariant::from(&string_list(s.sends.iter().map(|x| x.target_name.as_str()))),
        Role::SendLevels => {
            let mut levels = QList::<f64>::default();
            for x in &s.sends {
                levels.append(x.level_db);
            }
            QVariant::from(&levels)
        }
        Role::SendPreFader => {
            let mut pre = QList::<bool>::default();
            for x in &s.sends {
                pre.append(x.pre_fader);
            }
            QVariant::from(&pre)
        }
        Role::SendChoices => {
            QVariant::from(&string_list(s.send_choices.iter().map(|c| c.name.as_str())))
        }
        Role::OutputChoices => QVariant::from(&string_list(
            s.output_choices.iter().map(|c| c.name.as_str()),
        )),
        Role::OutputIndex => {
            let i = s
                .output
                .as_ref()
                .and_then(|o| s.output_choices.iter().position(|c| c.id == o.id));
            QVariant::from(&i.map_or(-1, |i| i as i32))
        }
        Role::LevelLeft => QVariant::from(&m.level[0]),
        Role::LevelRight => QVariant::from(&m.level[1]),
        Role::HoldLeft => QVariant::from(&m.hold[0]),
        Role::HoldRight => QVariant::from(&m.hold[1]),
        Role::GainReduction => QVariant::from(&m.gain_reduction_db.unwrap_or(-1.0)),
    }
}
