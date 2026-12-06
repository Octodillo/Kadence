//! `Plugins`: the QML list model of installed plugins, for the plugin
//! browser, over the app's [`PluginCatalog`](daw_session::catalog::PluginCatalog).
//!
//! Each row is a plugin that passes the current filter. The model starts a
//! background scan when QML first uses it; `sync` shows its progress and
//! results. Plugin names, vendors and scan failures are the plugins' own
//! text; the format names (`formats`) are not translated.

use std::path::PathBuf;
use std::pin::Pin;

use cxx_qt::CxxQtType;
use cxx_qt_lib::{
    QHash, QHashPair_i32_QByteArray, QModelIndex, QString, QStringList, QUrl, QVariant,
};
use daw_core::plugin::PluginDescriptor;
use daw_session::catalog::{FORMATS, Filter, PluginKind};

use crate::kconfig::KConfigStore;
use crate::model_roles;
use crate::qt_lists::{ModelRole, row, string_list};
use daw_frontend::plugin_browser::{self, same_rows};
use daw_frontend::settings;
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
        include!("cxx-qt-lib/qvariant.h");
        type QVariant = cxx_qt_lib::QVariant;
        include!("cxx-qt-lib/qmodelindex.h");
        type QModelIndex = cxx_qt_lib::QModelIndex;
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;
        include!("cxx-qt-lib/qstringlist.h");
        type QStringList = cxx_qt_lib::QStringList;
        include!("cxx-qt-lib/qurl.h");
        type QUrl = cxx_qt_lib::QUrl;
    }

    /// Which plugins a browser shows.
    #[qenum(Plugins)]
    enum PluginKind {
        AnyPlugin,
        InstrumentPlugin,
        EffectPlugin,
    }

    #[auto_cxx_name]
    extern "RustQt" {
        #[qobject]
        #[base = QAbstractListModel]
        #[qml_element]
        #[qml_singleton]
        /// A scan is running.
        #[qproperty(bool, scanning)]
        /// Bundles scanned so far, and found, by the running scan; the
        /// total is 0 until the scan has looked through the folders.
        #[qproperty(i32, scan_done)]
        #[qproperty(i32, scan_total)]
        /// A scan has finished, so an empty list means none installed.
        #[qproperty(bool, has_scanned)]
        /// Rows: plugins that pass the filter.
        #[qproperty(i32, count)]
        /// Plugins installed, whatever the filter.
        #[qproperty(i32, installed_count)]
        /// Bundles the last scan could not load, and why (the plugin's or
        /// the format's own words, in English), in parallel.
        #[qproperty(QStringList, failed_bundles)]
        #[qproperty(QStringList, failure_reasons)]
        /// Folders the user added to the search.
        #[qproperty(QStringList, extra_folders)]
        /// The formats' names as users know them, in the order a browser
        /// lists them; `setFilter` and `formatFolders` number them from 1.
        /// They never change.
        #[qproperty(QStringList, formats, READ = formats, CONSTANT)]
        type Plugins = super::PluginsRust;

        fn formats(self: &Plugins) -> QStringList;

        /// Shows the scan's progress and results as the state's beat left
        /// them. Called by the UI's clock.
        #[qinvokable]
        fn sync(self: Pin<&mut Plugins>);

        /// Scans again, retrying plugins that failed before.
        #[qinvokable]
        fn rescan(self: Pin<&mut Plugins>);

        /// Shows plugins whose name or vendor holds every word of `text`,
        /// of `format` (0 any, else a format of `formats` counted from 1)
        /// and of `kind`.
        #[qinvokable]
        fn set_filter(self: Pin<&mut Plugins>, text: &QString, format: i32, kind: PluginKind);

        /// Adds a folder to the search, saves it and rescans. False if it
        /// is not a local folder or already listed.
        #[qinvokable]
        fn add_folder(self: Pin<&mut Plugins>, url: &QUrl) -> bool;

        #[qinvokable]
        fn remove_folder(self: Pin<&mut Plugins>, index: i32);

        /// The folders searched for a format (numbered as in `setFilter`,
        /// from 1) before the added ones, in search order, with the home
        /// folder written `~`. Folders outside the home folder that do
        /// not exist are left out.
        #[qinvokable]
        fn format_folders(self: &Plugins, format: i32) -> QStringList;

        /// Row `row` as [formatId, pluginId, name], or empty.
        #[qinvokable]
        fn plugin_at(self: &Plugins, row: i32) -> QStringList;
    }

    unsafe extern "RustQt" {
        #[inherit]
        #[cxx_name = "beginResetModel"]
        fn begin_reset_model(self: Pin<&mut Plugins>);
        #[inherit]
        #[cxx_name = "endResetModel"]
        fn end_reset_model(self: Pin<&mut Plugins>);
    }

    extern "RustQt" {
        #[qinvokable]
        #[cxx_override]
        fn data(self: &Plugins, index: &QModelIndex, role: i32) -> QVariant;

        #[qinvokable]
        #[cxx_override]
        #[cxx_name = "roleNames"]
        fn role_names(self: &Plugins) -> QHash_i32_QByteArray;

        #[qinvokable]
        #[cxx_override]
        #[cxx_name = "rowCount"]
        fn row_count(self: &Plugins, parent: &QModelIndex) -> i32;
    }

    impl cxx_qt::Initialize for Plugins {}
}

model_roles!(
    /// `name` and `vendor` are the plugin's; `format` is its display name,
    /// `formatId` the name `Mixer.addPluginInsert` takes; `pluginId` its id.
    enum Role {
        Name => "name",
        Vendor => "vendor",
        Format => "format",
        FormatId => "formatId",
        PluginId => "pluginId",
        Instrument => "instrument",
    }
);

#[derive(Default)]
pub struct PluginsRust {
    count: i32,
    scanning: bool,
    scan_done: i32,
    scan_total: i32,
    has_scanned: bool,
    installed_count: i32,
    failed_bundles: QStringList,
    failure_reasons: QStringList,
    extra_folders: QStringList,
    /// The catalog's revision when `rows` was read.
    revision: Option<u64>,
    filter: Filter,
    rows: Vec<PluginDescriptor>,
}

/// A row or number from QML as the browser's logic counts them. A negative
/// one becomes a number that is out of range there too.
fn number(n: i32) -> usize {
    usize::try_from(n).unwrap_or(usize::MAX)
}

/// The filter for the browser's choices: `format` and `kind` as in
/// `Plugins.setFilter`, out-of-range values meaning any.
fn filter_for(text: &str, format: i32, kind: qobject::PluginKind) -> Filter {
    let kind = match kind {
        qobject::PluginKind::InstrumentPlugin => Some(PluginKind::Instrument),
        qobject::PluginKind::EffectPlugin => Some(PluginKind::Effect),
        _ => None,
    };
    plugin_browser::filter_for(text, number(format), kind)
}

impl cxx_qt::Initialize for qobject::Plugins {
    fn initialize(mut self: Pin<&mut Self>) {
        // The app starts the scan as its session starts; this is for a
        // browser shown without one (the self test).
        let folders = settings::load_plugin_folders(&KConfigStore);
        state::with(|s| s.start_plugin_scan(folders));
        self.as_mut().reload();
    }
}

impl qobject::Plugins {
    /// Re-reads the catalog: rows, scan state and folders.
    fn reload(mut self: Pin<&mut Self>) {
        let filter = self.filter.clone();
        let (revision, rows, installed, failed, folders, scanned) = state::with(|s| {
            let c = &s.plugins;
            (
                c.revision(),
                c.filtered(&filter).cloned().collect::<Vec<_>>(),
                c.plugins().len(),
                c.failed().to_vec(),
                c.extra_folders().to_vec(),
                c.has_scanned(),
            )
        });
        if !same_rows(&rows, &self.rows) {
            let count = i32::try_from(rows.len()).unwrap_or(i32::MAX);
            self.as_mut().begin_reset_model();
            self.as_mut().rust_mut().rows = rows;
            self.as_mut().end_reset_model();
            self.as_mut().set_count(count);
        }
        self.as_mut().rust_mut().revision = Some(revision);
        self.as_mut()
            .set_installed_count(i32::try_from(installed).unwrap_or(i32::MAX));
        self.as_mut().set_has_scanned(scanned);
        self.as_mut().set_failed_bundles(string_list(
            failed
                .iter()
                .map(|f| f.bundle.to_string_lossy().into_owned()),
        ));
        self.as_mut()
            .set_failure_reasons(string_list(failed.iter().map(|f| f.reason.clone())));
        self.as_mut().set_extra_folders(string_list(
            folders.iter().map(|f| f.to_string_lossy().into_owned()),
        ));
        self.as_mut().tick_progress();
    }

    fn tick_progress(mut self: Pin<&mut Self>) {
        let progress = state::with(|s| s.plugins.progress());
        let count = |n: usize| i32::try_from(n).unwrap_or(i32::MAX);
        self.as_mut().set_scanning(progress.is_some());
        let p = progress.unwrap_or_default();
        self.as_mut().set_scan_done(count(p.done));
        self.as_mut().set_scan_total(count(p.total));
    }

    fn sync(mut self: Pin<&mut Self>) {
        let revision = state::with(|s| s.plugins.revision());
        if self.revision != Some(revision) {
            self.as_mut().reload();
        } else {
            self.as_mut().tick_progress();
        }
    }

    fn rescan(mut self: Pin<&mut Self>) {
        state::with(|s| s.plugins.scan(true));
        self.as_mut().reload();
    }

    fn set_filter(
        mut self: Pin<&mut Self>,
        text: &QString,
        format: i32,
        kind: qobject::PluginKind,
    ) {
        let filter = filter_for(&text.to_string(), format, kind);
        if filter != self.filter {
            self.as_mut().rust_mut().filter = filter;
            self.as_mut().reload();
        }
    }

    fn add_folder(mut self: Pin<&mut Self>, url: &QUrl) -> bool {
        let Some(path) = url.to_local_file() else {
            return false;
        };
        let path = PathBuf::from(path.to_string());
        let added = state::with(|s| s.add_plugin_folder(&mut KConfigStore, path));
        if added {
            self.as_mut().reload();
        }
        added
    }

    fn remove_folder(mut self: Pin<&mut Self>, index: i32) {
        let changed = state::with(|s| s.remove_plugin_folder(&mut KConfigStore, number(index)));
        if changed {
            self.as_mut().reload();
        }
    }

    fn format_folders(&self, format: i32) -> QStringList {
        string_list(state::with(|s| s.shown_format_folders(number(format))))
    }

    fn formats(&self) -> QStringList {
        string_list(FORMATS.iter().map(|f| f.display_name().to_owned()))
    }

    fn plugin_at(&self, row: i32) -> QStringList {
        let Some(p) = usize::try_from(row).ok().and_then(|r| self.rows.get(r)) else {
            return QStringList::default();
        };
        string_list([p.format.as_str().to_owned(), p.id.clone(), p.name.clone()])
    }

    fn data(&self, index: &QModelIndex, role: i32) -> QVariant {
        let Some(p) = row(&self.rows, index) else {
            return QVariant::default();
        };
        let text = |s: &str| QVariant::from(&QString::from(s));
        let Some(role) = Role::from_qt(role) else {
            return QVariant::default();
        };
        match role {
            Role::Name => text(&p.name),
            Role::Vendor => text(&p.vendor),
            Role::Format => text(p.format.display_name()),
            Role::FormatId => text(p.format.as_str()),
            Role::PluginId => text(&p.id),
            Role::Instrument => QVariant::from(&p.is_instrument),
        }
    }

    fn role_names(&self) -> QHash<QHashPair_i32_QByteArray> {
        Role::names()
    }

    fn row_count(&self, _parent: &QModelIndex) -> i32 {
        i32::try_from(self.rows.len()).unwrap_or(i32::MAX)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use daw_core::plugin::PluginFormatKind;

    #[test]
    fn filters_take_the_browsers_numbers() {
        use qobject::PluginKind as Qml;
        assert_eq!(filter_for("", 0, Qml::AnyPlugin), Filter::default());
        let f = filter_for("eq", 3, Qml::EffectPlugin);
        assert_eq!(f.text, "eq");
        assert_eq!(f.format, Some(PluginFormatKind::Lv2));
        assert_eq!(f.kind, Some(PluginKind::Effect));
        let f = filter_for("", 1, Qml::InstrumentPlugin);
        assert_eq!(f.kind, Some(PluginKind::Instrument));
        for odd in [9, -1, i32::MIN] {
            let f = filter_for("", odd, Qml { repr: -1 });
            assert_eq!((f.format, f.kind), (None, None));
        }
    }
}
