//! `kadence`: see the `daw_app` library.

use std::process::ExitCode;

fn main() -> ExitCode {
    // A plugin sandbox or scanner the app started: no Qt there, and its log
    // lines carry its own name.
    if let Some(code) = daw_frontend::run_plugin_child() {
        return code;
    }
    daw_core::logging::init("kadence");
    daw_frontend::save_request::install();
    std::process::exit(daw_app::run());
}
