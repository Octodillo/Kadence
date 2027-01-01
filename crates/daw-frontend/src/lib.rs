//! Kadence's application logic, with no UI toolkit in it.
//!
//! A front end (the Plasma one is `daw-app`) holds the [`state::AppState`]
//! through [`state::with`], triggers a [`clock::Clock`] from its timer,
//! shows what the modules here return and passes the user's actions back.
//! It brings three things of its own:
//!
//! - a [`settings::SettingsStore`] for [`state::AppState::start_session`],
//!   and [`state::start_at_settings`] to say where the saved settings
//!   are;
//! - a `main` that calls [`run_plugin_child`] before anything else;
//! - the words: [`message::Fields`] is a message as data.
//!
//! `docs/toolkit-neutrality.md` says what belongs on which side.

mod actions;
pub mod audio;
pub mod clipboard;
pub mod clock;
pub mod demo;
pub mod device_params;
pub mod double_click;
pub mod engine;
pub mod export;
pub mod instrument;
pub mod ipa_palette;
pub mod lanes;
pub mod message;
pub mod midi_sources;
pub mod mixer;
mod note_views;
pub mod page;
pub mod paths;
pub mod plugin_browser;
pub mod plugin_editors;
mod recording;
pub mod recovery;
pub mod sampler;
mod saved_settings;
pub mod session_mixer;
pub mod settings;
pub mod state;
pub mod tracks;
pub mod transport;

/// Runs a plugin sandbox host or scanner if the arguments ask for one
/// (`--plugin-host <socket>` or `--scan <format> <bundle>`), which the
/// session's plugin loader starts this executable with. Call it first thing,
/// before the toolkit sees the arguments. `None` means start the
/// application.
pub fn run_plugin_child() -> Option<std::process::ExitCode> {
    let registry = daw_plugins::default_registry();
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    daw_plugin_host::run_host_child(&registry, args.iter().cloned())
        .or_else(|| daw_plugins::run_scan_child(&registry, args))
}
