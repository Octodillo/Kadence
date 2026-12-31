//! What the window's own commands do, where that is more than one call on
//! the state: Undo and Redo, Zoom In and Out, importing audio, opening a
//! recent project, and what starts with the window.

use std::path::Path;

use crate::message::Message;
use crate::page::Page;
use crate::settings::{self, SettingsStore};
use crate::state::AppState;

impl AppState {
    /// Takes back the last edit; one that cannot be taken back says why
    /// in the status line.
    pub fn undo(&mut self) {
        if let Err(e) = self.doc.undo() {
            self.report(e.into());
        }
    }

    /// Makes the edit last taken back again, as [`undo`](Self::undo).
    pub fn redo(&mut self) {
        if let Err(e) = self.doc.redo() {
            self.report(e.into());
        }
    }

    /// Zooms the timeline of `page` by `factor` for a command that has no
    /// pointer to zoom around. The arrangement keeps the playhead where
    /// it is while it is in view and its middle otherwise; the notes keep
    /// their middle.
    pub fn zoom(&mut self, page: Page, factor: f64) {
        match page {
            Page::Arrange => {
                let width = self.arrange.width;
                let playhead = self.arrange.view.tick_to_x(self.playhead());
                let anchor = if (0.0..=width).contains(&playhead) {
                    playhead
                } else {
                    width / 2.0
                };
                self.arrange.view.zoom_at(factor, anchor);
            }
            Page::Notes => {
                let middle = (self.piano.width - self.piano.keyboard_width) / 2.0;
                self.piano.view.zoom_at(factor, middle);
            }
        }
    }

    /// Imports `file` as a clip at the playhead, on the selected track
    /// when `onto_selected` and on a new one otherwise. A file that cannot
    /// be imported says why in the status line. Returns whether it was.
    pub fn import_audio_at_playhead(&mut self, file: &Path, onto_selected: bool) -> bool {
        let track = self.arrange.selected_track.filter(|_| onto_selected);
        let imported = self.import_audio(file, track, self.playhead());
        imported.map_err(|m| self.report(m)).is_ok()
    }

    /// Opens the bundle at `path` from the list of recent projects, as
    /// [`open`](Self::open); one that is gone leaves the list.
    pub fn open_recent(&mut self, path: &Path) -> Result<(), Message> {
        let opened = self.open(path);
        if !path.exists() {
            self.forget_recent(path);
        }
        opened
    }

    /// What a front end starts once its window is up: the session (see
    /// [`start_session`](Self::start_session)) and then the scan for
    /// plugins, in the folders `store` adds to the usual ones.
    pub fn start(&mut self, store: Box<dyn SettingsStore>, recovery_base: Option<&Path>) {
        let extra = settings::load_plugin_folders(store.as_ref());
        self.start_session(store, recovery_base);
        self.start_plugin_scan(extra);
    }
}

#[cfg(test)]
mod tests {
    use daw_core::time::{PPQ, TickTime};
    use daw_model::commands::AddTrack;
    use daw_model::{Track, TrackKind};

    use crate::engine::StubEngine;
    use crate::page::Page;
    use crate::settings::{self, MemoryStore};
    use crate::state::AppState;

    fn state() -> AppState {
        AppState::with_engine(Box::new(StubEngine::default()))
    }

    fn add_track(s: &mut AppState, name: &str) {
        let track = Track::new(TrackKind::Audio, name);
        s.doc.execute(AddTrack::new(0, track)).unwrap();
    }

    #[test]
    fn undo_and_redo_step_through_the_edits() {
        let mut s = state();
        // Nothing to take back is not an error.
        s.undo();
        s.redo();
        assert_eq!(s.status, None);
        add_track(&mut s, "Guitar");
        s.undo();
        assert!(s.doc.project().tracks.is_empty());
        s.redo();
        assert_eq!(s.doc.project().tracks.len(), 1);
        assert_eq!(s.status, None);
    }

    #[test]
    fn zoom_keeps_the_playhead_in_place_while_it_is_in_view() {
        let mut s = state();
        s.arrange.resize(&s.doc.project().clone(), 800.0, 400.0);
        s.locate(TickTime(2 * PPQ));
        let x = |s: &AppState| s.arrange.view.tick_to_x(s.playhead());
        let before = x(&s);
        assert!((0.0..=800.0).contains(&before) && before > 0.0);
        s.zoom(Page::Arrange, 2.0);
        assert!((x(&s) - before).abs() < 1e-6);

        // Out of view: the middle of the view stays.
        s.arrange.view.scroll_x = x(&s) + s.arrange.view.scroll_x + 5000.0;
        let middle = s.arrange.view.x_to_tick(400.0);
        s.zoom(Page::Arrange, 0.5);
        assert_eq!(s.arrange.view.x_to_tick(400.0), middle);

        // The notes keep the middle of what is beside the keys.
        s.piano.resize(800.0, 400.0);
        s.piano.view.scroll_x = 3000.0;
        let centre = (800.0 - s.piano.keyboard_width) / 2.0;
        let middle = s.piano.view.x_to_tick(centre);
        s.zoom(Page::Notes, 2.0);
        assert_eq!(s.piano.view.x_to_tick(centre), middle);
    }

    #[test]
    fn an_import_that_fails_says_why() {
        let mut s = state();
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("not-audio.wav");
        std::fs::write(&file, b"text").unwrap();
        assert!(!s.import_audio_at_playhead(&file, false));
        assert!(s.status.is_some());
        assert!(s.doc.project().tracks.is_empty());
    }

    #[test]
    fn an_import_goes_to_the_selected_track_only_when_asked() {
        let mut s = state();
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("tone.wav");
        let silence = daw_media::AudioData::silence(48_000, 1, 4800);
        daw_media::write_wav(&file, &silence, daw_media::WavFormat::Float32).unwrap();
        add_track(&mut s, "Guitar");
        let guitar = s.doc.project().tracks[0].id;
        s.arrange.selected_track = Some(guitar);
        s.locate(TickTime(PPQ));

        assert!(s.import_audio_at_playhead(&file, true), "{:?}", s.status);
        let project = s.doc.project();
        assert_eq!(project.tracks.len(), 1);
        assert_eq!(project.tracks[0].clips[0].start, TickTime(PPQ));

        assert!(s.import_audio_at_playhead(&file, false), "{:?}", s.status);
        let project = s.doc.project();
        assert_eq!(project.tracks.len(), 2, "a track of its own");
        assert_eq!(project.track(guitar).unwrap().clips.len(), 1);
    }

    #[test]
    fn starting_brings_the_recent_list_and_scans_the_saved_folders_too() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = MemoryStore::default();
        let extra = vec![dir.path().join("plugins")];
        settings::save_plugin_folders(&mut store, &extra);
        let recent = settings::add_recent(&mut store, &dir.path().join("Song"));
        let mut s = state();
        s.start(Box::new(store), None);
        assert_eq!(s.recent, recent);
        assert_eq!(s.plugins.extra_folders(), extra);
        assert!(s.plugins.is_scanning() || s.plugins.has_scanned());
    }

    #[test]
    fn a_recent_project_that_is_gone_leaves_the_list() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = state();
        s.start_session(Box::new(MemoryStore::default()), None);
        let (kept, gone) = (dir.path().join("Kept"), dir.path().join("Gone"));
        s.save_as(&gone).unwrap();
        s.save_as(&kept).unwrap();
        assert_eq!(s.recent, [kept.clone(), gone.clone()]);
        std::fs::remove_dir_all(&gone).unwrap();

        assert!(s.open_recent(&gone).is_err());
        assert_eq!(s.recent, std::slice::from_ref(&kept));
        // One that fails to open but is there stays, to try again.
        std::fs::remove_file(kept.join("Kept.kadence")).unwrap();
        s.new_document();
        assert!(s.open_recent(&kept).is_err());
        assert_eq!(s.recent, [kept]);
    }
}
