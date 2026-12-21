//! Manual timing of a real plugin through the sandbox: where the time goes when a project
//! loads an instrument such as sfizz. Not run by default:
//!
//! ```text
//! cargo build --release -p daw-plugin-host
//! DAW_HOST=target/release/daw-plugin-host DAW_PLUGIN=/usr/lib/vst3/sfizz.vst3 \
//!   cargo test --release -p daw-session --test plugin_load_timing -- --ignored --nocapture
//! ```

use std::path::PathBuf;
use std::time::Instant;

use daw_core::plugin::PluginFormatKind;
use daw_engine::EngineConfig;
use daw_model::commands::{AddDevice, AddTrack};
use daw_model::{Device, DeviceSource, Document, Project, Track, TrackKind};
use daw_plugin_host::{HostLauncher, SandboxConfig};
use daw_session::{PluginLoader, PluginStatus, SandboxLoader, Session, SessionConfig};

#[test]
#[ignore = "needs a real plugin and the sandbox host binary (see the module docs)"]
fn load_stages_of_a_real_plugin() {
    let host = PathBuf::from(std::env::var("DAW_HOST").expect("DAW_HOST"));
    let plugin = PathBuf::from(std::env::var("DAW_PLUGIN").expect("DAW_PLUGIN"));
    let launcher = HostLauncher::new(host, Vec::<String>::new());
    let t = Instant::now();
    let found = launcher
        .scanner()
        .scan(&PluginFormatKind::Vst3, &plugin)
        .expect("scan")
        .plugins;
    println!("scan: {:?}, {} plugin(s)", t.elapsed(), found.len());
    let first = found[0].clone();
    let mut config = SandboxConfig::new(launcher);
    config.rt_priority = None;
    let mut loader = SandboxLoader::new(config).with_known(found);
    for round in 0..3 {
        let t = Instant::now();
        let mut loaded = loader
            .load(&first.format, &first.id, 48_000.0, 256)
            .unwrap_or_else(|e| panic!("load: {e}"));
        println!("round {round}: load {:?}", t.elapsed());
        let t = Instant::now();
        let params = loaded.instance.params();
        println!(
            "round {round}: params() {:?} for {}",
            t.elapsed(),
            params.len()
        );
        let t = Instant::now();
        let state = loaded.instance.save_state();
        println!(
            "round {round}: save_state {:?} ({:?})",
            t.elapsed(),
            state.map(|s| s.len())
        );
    }
}

/// How long the session's thread is held by a sync that has a real plugin to load, loading on
/// that thread and in the background.
#[test]
#[ignore = "needs a real plugin and the sandbox host binary (see the module docs)"]
fn sync_time_with_a_real_plugin() {
    let host = PathBuf::from(std::env::var("DAW_HOST").expect("DAW_HOST"));
    let plugin = PathBuf::from(std::env::var("DAW_PLUGIN").expect("DAW_PLUGIN"));
    let launcher = HostLauncher::new(host, Vec::<String>::new());
    let found = launcher
        .scanner()
        .scan(&PluginFormatKind::Vst3, &plugin)
        .expect("scan")
        .plugins;
    let first = found[0].clone();
    for background in [false, true] {
        let mut config = SandboxConfig::new(launcher.clone());
        config.rt_priority = None;
        let mut loader = SandboxLoader::new(config).with_known(found.clone());
        if background {
            loader = loader.in_background();
        }
        let (mut session, _proc) = Session::new(SessionConfig {
            engine: EngineConfig {
                sample_rate: 48_000.0,
                max_frames: 256,
                ..Default::default()
            },
            inputs: 0,
            outputs: 2,
        });
        session.set_plugin_loader(Some(Box::new(loader)));
        let mut doc = Document::new(Project::new("timing"));
        let track = Track::new(TrackKind::Instrument, "Keys");
        let id = track.id;
        doc.execute(AddTrack::new(0, track)).unwrap();
        let device = Device::new(
            "Plugin",
            DeviceSource::Plugin {
                format: first.format.clone(),
                id: first.id.clone(),
            },
        );
        let device_id = device.id;
        doc.execute(AddDevice {
            track: id,
            index: 0,
            device,
        })
        .unwrap();
        let t = Instant::now();
        session.sync(&doc.snapshot()).unwrap();
        println!(
            "background={background}: sync held the thread for {:?}",
            t.elapsed()
        );
        let t = Instant::now();
        while session.plugin_status(device_id) != Some(PluginStatus::Running) {
            session.tick();
            std::thread::sleep(std::time::Duration::from_millis(5));
            assert!(t.elapsed().as_secs() < 60);
        }
        println!(
            "background={background}: running after a further {:?}",
            t.elapsed()
        );
    }
}
