//! Kadence's Plasma front end: the Qt binding of [`daw_frontend`].
//!
//! Startup is in C++ (`cpp/kadence.cpp`) because KAboutData, KCrash and
//! KLocalizedString have no Rust bindings; everything the QML talks to is a
//! Rust `QObject` (see [`bridge`]). What the app does is in `daw-frontend`,
//! which uses no Qt, so another front end can show the same state: this
//! crate holds only the bridge objects, painting and the KConfig store.

pub mod arrange_view;
pub mod arrangement_bridge;
pub mod automation_bridge;
pub mod bridge;
mod clipboard;
pub mod clock_bridge;
pub mod device_panel_bridge;
// `Exporter.start` takes the export dialog's fields one by one.
#[allow(clippy::too_many_arguments)]
pub mod export_bridge;
mod ffi;
pub mod instruments_bridge;
mod kconfig;
pub mod mixer_bridge;
mod paint;
pub mod piano_roll;
pub mod plugin_editors_bridge;
pub mod plugins_bridge;
pub mod project;
mod qt_lists;
pub mod settings_bridge;
mod test_helper;
pub mod tracks_bridge;
pub mod transport_bridge;

use daw_frontend::{settings, state};

/// Run the application with the process arguments. Returns the exit code.
pub fn run() -> i32 {
    // Make sure the linker keeps the QML module and its Rust types.
    cxx_qt::init_crate!(daw_app);
    cxx_qt::init_qml_module!("io.github.octodillo.daw");

    use std::os::unix::ffi::OsStrExt;

    let mut args = Vec::new();
    for arg in std::env::args_os() {
        args.extend_from_slice(arg.as_bytes());
        args.push(0);
    }
    // Read when a bridge object first uses the state, by when the
    // application object exists and KConfig knows whose settings to open.
    state::start_audio_at(|| settings::load_audio_config(&kconfig::KConfigStore));
    let code = ffi::run_application(&args, env!("CARGO_PKG_VERSION"));
    // `main` exits without running thread-local destructors, so stop a
    // running export here: dropping it removes its temporary file. There
    // is no state when the application left before showing anything.
    drop(state::with_existing(|s| s.export.take()));
    code
}
