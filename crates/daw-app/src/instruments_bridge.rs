//! `Instruments`: the QML list model of instruments a track can play, over
//! the app's [`InstrumentChoices`](daw_frontend::instrument::InstrumentChoices).
//!
//! The instrument menus on the track header and the channel strip show its
//! rows and pass a row to `Tracks.setInstrument` or
//! `Mixer.setInstrument`. Call `refresh` before showing it: plugin
//! instruments join the list as plugins are scanned.

use std::pin::Pin;

use cxx_qt::CxxQtType;
use cxx_qt_lib::{QHash, QHashPair_i32_QByteArray, QModelIndex, QString, QVariant};
use daw_core::plugin::PluginFormatKind;

use crate::model_roles;
use crate::qt_lists::{ModelRole, row};
use daw_frontend::instrument::InstrumentChoice;
use daw_frontend::state;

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
        include!("cxx-qt-lib/qvariant.h");
        type QVariant = cxx_qt_lib::QVariant;
        include!("cxx-qt-lib/qmodelindex.h");
        type QModelIndex = cxx_qt_lib::QModelIndex;
    }

    #[auto_cxx_name]
    extern "RustQt" {
        #[qobject]
        #[base = QAbstractListModel]
        #[qml_element]
        #[qml_singleton]
        #[qproperty(i32, count)]
        /// The list's revision the rows show; pass it back with a row so a
        /// list that changed since cannot apply a different instrument.
        #[qproperty(i32, revision)]
        type Instruments = super::InstrumentsRust;

        /// Re-reads the list if it changed since the last read.
        #[qinvokable]
        fn refresh(self: Pin<&mut Instruments>);

        /// The row of plugin `plugin` of `format` (a `formatId` of
        /// `Plugins`, see `PluginFormatKind::as_str`), or -1. Call `refresh`
        /// first.
        #[qinvokable]
        fn row_of(self: &Instruments, format: &QString, plugin: &QString) -> i32;
    }

    unsafe extern "RustQt" {
        #[inherit]
        #[cxx_name = "beginResetModel"]
        fn begin_reset_model(self: Pin<&mut Instruments>);
        #[inherit]
        #[cxx_name = "endResetModel"]
        fn end_reset_model(self: Pin<&mut Instruments>);
    }

    extern "RustQt" {
        #[qinvokable]
        #[cxx_override]
        fn data(self: &Instruments, index: &QModelIndex, role: i32) -> QVariant;

        #[qinvokable]
        #[cxx_override]
        #[cxx_name = "roleNames"]
        fn role_names(self: &Instruments) -> QHash_i32_QByteArray;

        #[qinvokable]
        #[cxx_override]
        #[cxx_name = "rowCount"]
        fn row_count(self: &Instruments, parent: &QModelIndex) -> i32;
    }

    impl cxx_qt::Initialize for Instruments {}
}

model_roles!(
    /// The display name, and whether it is one of ours rather than a plugin.
    enum Role {
        Name => "name",
        Builtin => "builtin",
    }
);

#[derive(Default)]
pub struct InstrumentsRust {
    count: i32,
    revision: i32,
    choices: Vec<InstrumentChoice>,
    /// The list's revision when `choices` was read.
    read: Option<u64>,
}

/// A list revision as QML sees it.
pub fn revision_i32(revision: u64) -> i32 {
    // Wraps; only equality matters.
    revision as i32
}

/// The choice at `row` of the list as of `revision`, if the list is still
/// at that revision.
pub fn choice_at(row: i32, revision: i32) -> Option<InstrumentChoice> {
    state::with(|s| {
        if revision_i32(s.instruments.revision()) != revision {
            return None;
        }
        s.instruments.get(usize::try_from(row).ok()?).cloned()
    })
}

impl cxx_qt::Initialize for qobject::Instruments {
    fn initialize(self: Pin<&mut Self>) {
        self.refresh();
    }
}

impl qobject::Instruments {
    fn refresh(mut self: Pin<&mut Self>) {
        let (revision, choices) = state::with(|s| {
            let r = s.instruments.revision();
            let changed = self.read != Some(r);
            (r, changed.then(|| s.instruments.as_slice().to_vec()))
        });
        let Some(choices) = choices else {
            return;
        };
        let count = i32::try_from(choices.len()).unwrap_or(i32::MAX);
        self.as_mut().begin_reset_model();
        let mut rust = self.as_mut().rust_mut();
        rust.choices = choices;
        rust.read = Some(revision);
        self.as_mut().end_reset_model();
        self.as_mut().set_count(count);
        self.as_mut().set_revision(revision_i32(revision));
    }

    fn row_of(&self, format: &QString, plugin: &QString) -> i32 {
        let Ok(format) = format.to_string().parse::<PluginFormatKind>() else {
            return -1;
        };
        let source = daw_model::DeviceSource::Plugin {
            format,
            id: plugin.to_string(),
        };
        self.choices
            .iter()
            .position(|c| c.source == source)
            .and_then(|i| i32::try_from(i).ok())
            .unwrap_or(-1)
    }

    fn data(&self, index: &QModelIndex, role: i32) -> QVariant {
        let Some(c) = row(&self.choices, index) else {
            return QVariant::default();
        };
        let Some(role) = Role::from_qt(role) else {
            return QVariant::default();
        };
        match role {
            Role::Name => QVariant::from(&QString::from(c.name.as_str())),
            Role::Builtin => QVariant::from(&c.is_builtin()),
        }
    }

    fn role_names(&self) -> QHash<QHashPair_i32_QByteArray> {
        Role::names()
    }

    fn row_count(&self, _parent: &QModelIndex) -> i32 {
        i32::try_from(self.choices.len()).unwrap_or(i32::MAX)
    }
}
