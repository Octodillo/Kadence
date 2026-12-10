//! C++ glue for the KDE Frameworks calls that have no Rust binding:
//! application startup (KAboutData, KLocalizedString, KCrash, the QML
//! engine) and KConfig. See `cpp/kadence.h`. Startup calls back into Rust
//! once it has parsed the command line.

#[cxx::bridge(namespace = "kadence")]
mod bridge {
    unsafe extern "C++" {
        include!("daw-app/src/cpp/kadence.h");

        /// Set up the KDE application and run its event loop. `args` holds
        /// the raw argument bytes, each followed by a NUL, since arguments
        /// (file names) need not be UTF-8.
        #[cxx_name = "runApplication"]
        fn run_application(args: &[u8], version: &str) -> i32;

        /// Save the visible window titled `title` as an image. For tests.
        #[cxx_name = "saveWindowScreenshot"]
        fn save_window_screenshot(title: &str, path: &str) -> bool;

        /// Put `text` on the system clipboard as data of type `mime`.
        #[cxx_name = "setClipboard"]
        fn set_clipboard(mime: &str, text: &str);

        /// A value from the app's KConfig file, or "" when unset.
        #[cxx_name = "configRead"]
        fn config_read(group: &str, key: &str) -> String;

        /// Store a value in the app's KConfig file (in memory until synced).
        #[cxx_name = "configWrite"]
        fn config_write(group: &str, key: &str, value: &str);

        /// Write pending KConfig changes to disk.
        #[cxx_name = "configSync"]
        fn config_sync();
    }

    extern "Rust" {
        /// Called once the command line is parsed, before QML loads, for a
        /// test or benchmark run. See [`daw_frontend::engine::use_quiet_audio`].
        #[cxx_name = "useQuietAudio"]
        fn use_quiet_audio(purpose: &str);

        /// The type of Kadence's data on the system clipboard.
        #[cxx_name = "clipboardMimeType"]
        fn clipboard_mime_type() -> &'static str;

        /// The system clipboard changed, or the app started: `ours` says
        /// whether it holds data of Kadence's type, and `text` is that
        /// data. Qt calls it while `set_clipboard` runs, too: so that is
        /// never called with the app's state held.
        #[cxx_name = "systemClipboardChanged"]
        fn system_clipboard_changed(ours: bool, text: &[u8]);
    }
}

fn clipboard_mime_type() -> &'static str {
    daw_model::clipboard::MIME_TYPE
}

fn system_clipboard_changed(ours: bool, text: &[u8]) {
    crate::clipboard::system_changed(ours.then_some(text));
}

fn use_quiet_audio(purpose: &str) {
    daw_frontend::engine::use_quiet_audio(purpose);
}

pub use bridge::*;
