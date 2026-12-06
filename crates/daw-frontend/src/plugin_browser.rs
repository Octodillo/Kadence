//! What a plugin browser shows and edits, over the app's
//! [`PluginCatalog`](daw_session::catalog::PluginCatalog): the filter its
//! choices make, the folders each format is searched in, and the user's own
//! extra folders.
//!
//! A browser numbers its format choices: 0 is any format, and
//! [`FORMATS`] follow from 1.
//!
//! The folder edits take the front end's [`SettingsStore`] to save in: a
//! browser can be used before a session, and its store, has started.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use daw_core::plugin::{PluginDescriptor, PluginFormatKind};
use daw_session::catalog::{FORMATS, Filter, PluginKind};

use crate::settings::{self, SettingsStore};
use crate::state::AppState;

/// The format a browser numbers `number`: [`FORMATS`] from 1. `None` for 0
/// (any format) and for numbers past the last.
fn format_at(number: usize) -> Option<PluginFormatKind> {
    number.checked_sub(1).and_then(|i| FORMATS.get(i)).cloned()
}

/// The filter for a browser's choices: the words typed, the format's
/// number (0 for any, then [`FORMATS`] from 1) and the kind, `None` meaning any.
pub fn filter_for(text: &str, format: usize, kind: Option<PluginKind>) -> Filter {
    Filter {
        text: text.to_owned(),
        format: format_at(format),
        kind,
    }
}

/// Whether two lists would show as the same rows, so a browser need not
/// build its list again.
pub fn same_rows(a: &[PluginDescriptor], b: &[PluginDescriptor]) -> bool {
    let key = |d: &PluginDescriptor| {
        (
            d.format.clone(),
            d.id.clone(),
            d.name.clone(),
            d.vendor.clone(),
            d.is_instrument,
        )
    };
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| key(x) == key(y))
}

/// `$HOME` as a folder of the user's own: not when unset, empty or `/`,
/// where everything would count as theirs.
fn home_folder(home: Option<OsString>) -> Option<PathBuf> {
    home.map(PathBuf::from).filter(|h| h.parent().is_some())
}

/// `path` for showing, with `home` shortened to `~` as users write it.
fn display_folder(path: &Path, home: Option<&Path>) -> String {
    match home.and_then(|home| path.strip_prefix(home).ok()) {
        Some(rest) if rest.as_os_str().is_empty() => "~".to_owned(),
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    }
}

/// The searched `folders` worth showing, as text: those that `exists`, and
/// those in `home` even when they don't, since the user may create them.
/// A system folder this distribution doesn't have is only noise.
fn shown_folders(
    folders: &[PathBuf],
    home: Option<&Path>,
    exists: impl Fn(&Path) -> bool,
) -> Vec<String> {
    folders
        .iter()
        .filter(|f| home.is_some_and(|home| f.starts_with(home)) || exists(f))
        .map(|f| display_folder(f, home))
        .collect()
}

impl AppState {
    /// The folders the format numbered `format` ([`FORMATS`] from 1) is
    /// searched in, as text for showing: those that exist, and those in
    /// the user's home folder (shortened to `~`) even when they don't,
    /// since the user may create them. None for a number that names no
    /// format.
    pub fn shown_format_folders(&self, format: usize) -> Vec<String> {
        let Some(format) = format_at(format) else {
            return Vec::new();
        };
        let home = home_folder(std::env::var_os("HOME"));
        let folders = self.plugins.format_folders(&format);
        shown_folders(&folders, home.as_deref(), Path::is_dir)
    }

    /// Adds `folder` to the user's own plugin folders, saves them in
    /// `store` and scans. Returns false, changing nothing, for a folder
    /// that is listed already or cannot be saved (the settings hold one
    /// path per line).
    pub fn add_plugin_folder(&mut self, store: &mut dyn SettingsStore, folder: PathBuf) -> bool {
        let mut folders = self.plugins.extra_folders().to_vec();
        if folder.to_string_lossy().contains('\n') || folders.contains(&folder) {
            return false;
        }
        folders.push(folder);
        self.set_plugin_folders(store, folders);
        true
    }

    /// Removes the user's plugin folder at `index`, saves the rest in
    /// `store` and scans. Returns false, changing nothing, when there is
    /// no such folder.
    pub fn remove_plugin_folder(&mut self, store: &mut dyn SettingsStore, index: usize) -> bool {
        let mut folders = self.plugins.extra_folders().to_vec();
        if index >= folders.len() {
            return false;
        }
        folders.remove(index);
        self.set_plugin_folders(store, folders);
        true
    }

    fn set_plugin_folders(&mut self, store: &mut dyn SettingsStore, folders: Vec<PathBuf>) {
        settings::save_plugin_folders(store, &folders);
        self.plugins.set_extra_folders(folders);
        self.plugins.scan(false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::StubEngine;
    use crate::settings::MemoryStore;
    use daw_plugins::Scanner;
    use daw_session::catalog::PluginCatalog;

    #[test]
    fn filters_follow_the_browser_choices() {
        assert_eq!(filter_for("", 0, None), Filter::default());
        let f = filter_for("eq", 3, Some(PluginKind::Effect));
        assert_eq!(f.text, "eq");
        assert_eq!(f.format, Some(PluginFormatKind::Lv2));
        assert_eq!(f.kind, Some(PluginKind::Effect));
        let f = filter_for("", 1, Some(PluginKind::Instrument));
        assert_eq!(f.format, Some(PluginFormatKind::Clap));
        assert_eq!(f.kind, Some(PluginKind::Instrument));
        assert_eq!(filter_for("", 9, None).format, None);
    }

    #[test]
    fn folders_show_the_home_folder_as_a_tilde() {
        let home = Some(Path::new("/home/me"));
        assert_eq!(display_folder(Path::new("/home/me/.clap"), home), "~/.clap");
        assert_eq!(display_folder(Path::new("/home/me"), home), "~");
        assert_eq!(
            display_folder(Path::new("/home/meg/.clap"), home),
            "/home/meg/.clap"
        );
        assert_eq!(
            display_folder(Path::new("/usr/lib/clap"), home),
            "/usr/lib/clap"
        );
        assert_eq!(
            display_folder(Path::new("/home/me/.clap"), None),
            "/home/me/.clap"
        );
    }

    #[test]
    fn the_root_folder_is_nobodys_home() {
        assert_eq!(
            home_folder(Some("/home/me".into())),
            Some(PathBuf::from("/home/me"))
        );
        for none in [Some("/".into()), Some("".into()), None] {
            assert_eq!(home_folder(none), None);
        }
    }

    #[test]
    fn missing_folders_are_shown_only_in_the_home_folder() {
        let folders = ["/home/me/.lv2", "/usr/lib/lv2", "/usr/lib64/lv2"].map(PathBuf::from);
        let exists = |p: &Path| p == Path::new("/usr/lib/lv2");
        assert_eq!(
            shown_folders(&folders, Some(Path::new("/home/me")), exists),
            ["~/.lv2", "/usr/lib/lv2"]
        );
        assert_eq!(shown_folders(&folders, None, exists), ["/usr/lib/lv2"]);
    }

    #[test]
    fn formats_are_numbered_from_one() {
        assert_eq!(format_at(1), Some(PluginFormatKind::Clap));
        assert_eq!(format_at(3), Some(PluginFormatKind::Lv2));
        for none in [0, FORMATS.len() + 1, usize::MAX] {
            assert_eq!(format_at(none), None);
        }
    }

    #[test]
    fn rows_are_the_same_when_they_would_show_the_same() {
        let plugin = |name: &str| PluginDescriptor {
            format: PluginFormatKind::Clap,
            id: "com.example.eq".into(),
            name: name.to_owned(),
            vendor: "Example".into(),
            path: "/p/eq.clap".into(),
            is_instrument: false,
            ports: (2, 2),
        };
        let moved = PluginDescriptor {
            path: "/q/eq.clap".into(),
            ..plugin("EQ")
        };
        assert!(same_rows(&[plugin("EQ")], &[moved]));
        assert!(!same_rows(&[plugin("EQ")], &[plugin("EQ 2")]));
        assert!(!same_rows(&[plugin("EQ")], &[]));
    }

    #[test]
    fn the_users_folders_are_saved_as_they_are_edited() {
        let mut s = AppState::with_engine(Box::new(StubEngine::default()));
        // Each edit scans: a catalog that looks nowhere and loads nothing.
        s.plugins = FORMATS.iter().fold(
            PluginCatalog::new(Scanner::new("true", [""; 0])),
            |catalog, format| catalog.with_folders(format.clone(), Vec::new()),
        );
        let mut store = MemoryStore::default();
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (dir.path().join("a"), dir.path().join("b"));

        assert!(s.add_plugin_folder(&mut store, a.clone()));
        assert!(s.add_plugin_folder(&mut store, b.clone()));
        // Listed already, and a name the settings cannot hold.
        assert!(!s.add_plugin_folder(&mut store, a.clone()));
        assert!(!s.add_plugin_folder(&mut store, dir.path().join("two\nlines")));
        assert_eq!(s.plugins.extra_folders(), [a.clone(), b.clone()]);
        assert_eq!(settings::load_plugin_folders(&store), [a, b.clone()]);

        assert!(!s.remove_plugin_folder(&mut store, 2));
        assert_eq!(s.plugins.extra_folders().len(), 2);
        assert!(s.remove_plugin_folder(&mut store, 0));
        assert_eq!(s.plugins.extra_folders(), std::slice::from_ref(&b));
        assert_eq!(settings::load_plugin_folders(&store), [b]);
    }

    #[test]
    fn no_folders_are_shown_for_a_number_that_names_no_format() {
        let s = AppState::with_engine(Box::new(StubEngine::default()));
        assert!(s.shown_format_folders(0).is_empty());
        assert!(s.shown_format_folders(FORMATS.len() + 1).is_empty());
    }
}
