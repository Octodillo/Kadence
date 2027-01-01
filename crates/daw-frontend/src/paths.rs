//! Where Kadence keeps files of its own: under the XDG base directories.
//! Flatpak points these at the app's own folders. And what a path is
//! called where only a name fits.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// `kadence` in the user's data directory (`$XDG_DATA_HOME`, else
/// `~/.local/share`): unsaved projects' recovery copies and recordings.
pub fn data_dir() -> Option<PathBuf> {
    xdg_dir("XDG_DATA_HOME", ".local/share")
}

/// `kadence` in the user's cache directory (`$XDG_CACHE_HOME`, else
/// `~/.cache`): what can be made again, like plugin scan results.
pub fn cache_dir() -> Option<PathBuf> {
    xdg_dir("XDG_CACHE_HOME", ".cache")
}

/// What to call the file or folder at `path` where there is room for a
/// name only: its last part, whether or not the path ends in a slash, or
/// the whole path where it has none (`/`, or one that ends in `..`).
pub fn file_name(path: &Path) -> String {
    let name = path.file_name().map_or(path.as_os_str(), |name| name);
    name.to_string_lossy().into_owned()
}

fn xdg_dir(var: &str, home_default: &str) -> Option<PathBuf> {
    base_dir(
        std::env::var_os(var),
        std::env::var_os("HOME"),
        home_default,
    )
    .map(|base| base.join("kadence"))
}

/// An XDG base directory: `value` when it is an absolute path (the
/// specification says to ignore a relative one), else `home_default` under
/// `home`. `None` when there is neither.
fn base_dir(
    value: Option<OsString>,
    home: Option<OsString>,
    home_default: &str,
) -> Option<PathBuf> {
    value
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| home.map(|h| PathBuf::from(h).join(home_default)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn os(s: &str) -> Option<OsString> {
        Some(s.into())
    }

    #[test]
    fn an_absolute_variable_wins_over_home() {
        assert_eq!(
            base_dir(os("/data"), os("/home/u"), ".local/share"),
            Some("/data".into())
        );
    }

    #[test]
    fn an_unset_or_relative_variable_falls_back_to_home() {
        for value in [None, os("relative/data"), os("")] {
            assert_eq!(
                base_dir(value, os("/home/u"), ".cache"),
                Some("/home/u/.cache".into())
            );
        }
    }

    #[test]
    fn a_path_is_called_by_its_last_part() {
        for (path, name) in [
            ("/home/u/Songs/First.kadence", "First.kadence"),
            ("/home/u/Songs/First.kadence/", "First.kadence"),
            ("audio/snare.wav", "snare.wav"),
            ("snare.wav", "snare.wav"),
            ("Songs/First.kadence/.", "First.kadence"),
            ("/home/u/Mes chansons/Été.kadence", "Été.kadence"),
            ("/", "/"),
            ("", ""),
            (".", "."),
            ("..", ".."),
            ("Songs/..", "Songs/.."),
        ] {
            assert_eq!(file_name(Path::new(path)), name, "{path:?}");
        }
    }

    #[test]
    fn nothing_set_gives_nothing() {
        assert_eq!(base_dir(None, None, ".cache"), None);
        assert_eq!(base_dir(os("relative"), None, ".cache"), None);
    }
}
