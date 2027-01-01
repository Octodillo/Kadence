//! Test helpers for `--smoke-test` and `--screenshot-dir` (see SelfTest.qml).

use cxx_qt_lib::{QString, QUrl};

#[cxx_qt::bridge]
pub mod self_test {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;
        include!("cxx-qt-lib/qurl.h");
        type QUrl = cxx_qt_lib::QUrl;
    }

    #[auto_cxx_name]
    extern "RustQt" {
        #[qobject]
        #[qml_element]
        #[qml_singleton]
        type TestHelper = super::TestHelperRust;

        /// Save the visible window titled `title` as a PNG at `path`.
        #[qinvokable]
        fn save_screenshot(self: &TestHelper, title: &QString, path: &QString) -> bool;

        /// Replace the document with a small demo song (two audio tracks with
        /// generated audio, a MIDI track) for screenshots. Returns false if
        /// the audio could not be written.
        #[qinvokable]
        fn load_demo_project(self: &TestHelper) -> bool;

        /// Replace the document with `tracks` audio tracks of `clips` clips
        /// each, for `--benchmark`. With `lanes`, every track also has
        /// volume and pan automation, shown in the arrange view.
        #[qinvokable]
        fn load_stress_project(self: &TestHelper, tracks: i32, clips: i32, lanes: bool) -> bool;

        /// Writes `line` to standard output, or to standard error when
        /// `error`. Benchmark results go here rather than through Qt's
        /// logging, which may send them to the journal instead of the
        /// terminal.
        #[qinvokable]
        fn print_line(self: &TestHelper, line: &QString, error: bool);

        /// A monotonic clock in milliseconds, for frame timing.
        #[qinvokable]
        fn now_ms(self: &TestHelper) -> f64;

        /// Deletes the temporary demo and benchmark projects.
        #[qinvokable]
        fn remove_temp_files(self: &TestHelper);

        /// Shows the first instrument that has notes in the piano roll, at
        /// its first note, as a double-click there in the arrange view
        /// would. Returns false if no instrument has notes.
        #[qinvokable]
        fn open_first_notes(self: &TestHelper) -> bool;

        /// How many notes the piano roll's instrument has.
        #[qinvokable]
        fn piano_note_count(self: &TestHelper) -> i32;

        /// The lyrics of the piano roll's notes, one for the notes that
        /// start together, in the order of time: each as "spelling/ipa",
        /// with a "|" between them.
        #[qinvokable]
        fn piano_lyrics(self: &TestHelper) -> QString;

        /// How many audio clips the project has.
        #[qinvokable]
        fn clip_count(self: &TestHelper) -> i32;

        /// The sum of the keys of the piano roll's notes.
        #[qinvokable]
        fn piano_key_sum(self: &TestHelper) -> i32;

        /// Make a temporary folder holding a bundle `Files` whose clips play
        /// `outside/kick.wav` (outside the bundle) and `moved/snare.wav`
        /// (missing: the file is in `found/`). Returns the folder, or "".
        #[qinvokable]
        fn make_files_test(self: &TestHelper) -> QString;

        /// Leave a never-saved project with one track behind in a scratch
        /// folder, as a crash would, and offer it for recovery.
        #[qinvokable]
        fn offer_test_recovery(self: &TestHelper) -> bool;
        /// A file URL for `name` in a fresh directory of this process's
        /// own under the temporary directory.
        #[qinvokable]
        fn temp_file_url(self: &TestHelper, name: &QString) -> QUrl;

        /// Whether the local file at `url` exists.
        #[qinvokable]
        fn file_exists(self: &TestHelper, url: &QUrl) -> bool;
    }
}

#[derive(Default)]
pub struct TestHelperRust;

impl self_test::TestHelper {
    fn save_screenshot(&self, title: &QString, path: &QString) -> bool {
        crate::ffi::save_window_screenshot(&title.to_string(), &path.to_string())
    }

    fn load_demo_project(&self) -> bool {
        daw_frontend::state::with(|s| match daw_frontend::demo::build() {
            Ok(doc) => {
                s.replace_document(doc);
                true
            }
            Err(e) => {
                // Test-only; the self test reports the failure.
                log::error!("demo project: {e}");
                false
            }
        })
    }

    fn load_stress_project(&self, tracks: i32, clips: i32, lanes: bool) -> bool {
        let (tracks, clips) = (tracks.max(0) as usize, clips.max(0) as usize);
        daw_frontend::state::with(|s| match daw_frontend::demo::stress(tracks, clips, lanes) {
            Ok(doc) => {
                s.replace_document(doc);
                let project = s.doc.project().clone();
                if lanes && let Some((last, rest)) = project.tracks.split_last() {
                    // Expanding one track lays out all of them, so mark the
                    // rest first and lay out once, with the last.
                    s.arrange.expanded.extend(rest.iter().map(|t| t.id));
                    let out = s.arrange.set_expanded(&project, last.id, true);
                    s.apply(out);
                }
                true
            }
            Err(e) => {
                log::error!("stress project: {e}");
                false
            }
        })
    }

    fn print_line(&self, line: &QString, error: bool) {
        use std::io::Write;
        // Nowhere to report a closed stream to.
        let _ = if error {
            writeln!(std::io::stderr().lock(), "{line}")
        } else {
            let mut out = std::io::stdout().lock();
            writeln!(out, "{line}").and_then(|()| out.flush())
        };
    }

    fn now_ms(&self) -> f64 {
        static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
        START
            .get_or_init(std::time::Instant::now)
            .elapsed()
            .as_secs_f64()
            * 1000.0
    }

    fn remove_temp_files(&self) {
        daw_frontend::demo::remove_temp_files();
    }

    fn open_first_notes(&self) -> bool {
        daw_frontend::state::with(|s| {
            let first = s
                .doc
                .project()
                .tracks
                .iter()
                .find_map(|t| Some((t.id, t.notes.first()?.start)));
            if let Some(open_notes) = first {
                s.apply(daw_arrange::Outcome {
                    open_notes: Some(open_notes),
                    ..Default::default()
                });
            }
            first.is_some()
        })
    }

    fn piano_note_count(&self) -> i32 {
        daw_frontend::state::with(|s| s.piano.notes(s.doc.project()).len() as i32)
    }

    fn piano_lyrics(&self) -> QString {
        let lyrics = daw_frontend::state::with(|s| {
            let mut notes: Vec<_> = s.piano.notes(s.doc.project()).iter().collect();
            notes.dedup_by_key(|n| n.start);
            let lyric = |n: &&daw_model::Note| format!("{}/{}", n.lyric.text(), n.lyric.ipa());
            notes.iter().map(lyric).collect::<Vec<_>>().join("|")
        });
        QString::from(&lyrics)
    }

    fn clip_count(&self) -> i32 {
        daw_frontend::state::with(|s| {
            let tracks = s.doc.project().tracks.iter();
            tracks.map(|t| t.clips.len()).sum::<usize>() as i32
        })
    }

    fn piano_key_sum(&self) -> i32 {
        daw_frontend::state::with(|s| {
            s.piano
                .notes(s.doc.project())
                .iter()
                .map(|n| i32::from(n.key))
                .sum()
        })
    }

    fn make_files_test(&self) -> QString {
        match files_test() {
            Ok(dir) => QString::from(dir.display().to_string().as_str()),
            Err(e) => {
                log::error!("files test: {e}");
                QString::default()
            }
        }
    }

    fn offer_test_recovery(&self) -> bool {
        let base = test_dir("recovery");
        let result = (|| -> Result<(), String> {
            let scratch =
                daw_frontend::recovery::Scratch::create(&base).map_err(|e| e.to_string())?;
            let mut p = daw_model::Project::default();
            p.tracks
                .push(daw_model::Track::new(daw_model::TrackKind::Instrument, "Recovered").into());
            scratch.write(&p).map_err(|e| e.to_string())?;
            // Dropped without removing the folder, as a crash would.
            Ok(())
        })();
        if let Err(e) = result {
            log::error!("recovery test: {e}");
            return false;
        }
        daw_frontend::state::with(|s| {
            s.recovery = daw_frontend::recovery::find(Some(&base), &[]);
            s.touch();
            !s.recovery.is_empty()
        })
    }

    fn temp_file_url(&self, name: &QString) -> QUrl {
        let dir = std::env::temp_dir().join(format!("kadence-test-{}", std::process::id()));
        // A missing directory shows up as a failed export in the test.
        let _ = std::fs::create_dir_all(&dir);
        QUrl::from_local_file(&QString::from(
            dir.join(name.to_string()).display().to_string().as_str(),
        ))
    }

    fn file_exists(&self, url: &QUrl) -> bool {
        url.to_local_file()
            .is_some_and(|p| std::path::Path::new(&p.to_string()).exists())
    }
}

/// A fresh folder for one part of the self test.
fn test_dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir()
        .join(format!("kadence-selftest-{}", std::process::id()))
        .join(name);
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn files_test() -> Result<std::path::PathBuf, String> {
    use daw_core::time::{SampleTime, TickTime};
    use daw_model::{Clip, Document, Project, Track, TrackKind};

    let dir = test_dir("files");
    let err = |e: &dyn std::fmt::Display| e.to_string();
    let tone = daw_media::AudioData {
        sample_rate: 48_000,
        channels: vec![vec![0.25; 4_800]],
    };
    for f in ["outside/kick.wav", "found/snare.wav"] {
        let path = dir.join(f);
        std::fs::create_dir_all(path.parent().expect("has a folder")).map_err(|e| err(&e))?;
        daw_media::write_wav(&path, &tone, daw_media::WavFormat::Float32).map_err(|e| err(&e))?;
    }
    let clip = |name: &str, source: std::path::PathBuf, start: i64| {
        std::sync::Arc::new(Clip::new(
            name,
            TickTime(start),
            TickTime(daw_core::time::PPQ),
            source,
            SampleTime(0),
        ))
    };
    let mut t = Track::new(TrackKind::Audio, "Drums");
    t.clips = vec![
        clip("Kick", dir.join("outside/kick.wav"), 0),
        clip("Snare", dir.join("moved/snare.wav"), daw_core::time::PPQ),
    ];
    let mut p = Project::new("Files");
    p.tracks.push(t.into());
    let mut doc = Document::new(p);
    doc.save_as(dir.join("Files")).map_err(|e| err(&e))?;
    Ok(dir)
}
