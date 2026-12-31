//! The note editor's view of the instruments: which of them show, faded or
//! not at all, which is the current one, and the selected stretch of time.
//!
//! How the instruments show belongs to the project but is no edit of it:
//! it is kept in its own file in the bundle ([`daw_model::ViewSettings`]),
//! read when a project opens and written when it is saved and when it is
//! closed. Changing it is no undo step and leaves the project unmodified.
//!
//! The file is written only when the settings changed, so a project that
//! was only looked at keeps its file dates. Selecting another instrument
//! is such a change: the current instrument is one of the settings.
//! Closing a project with unsaved edits writes nothing: the settings may
//! name tracks that the saved project does not have.

use daw_model::{NoteView, TrackId};

use crate::page::Page;
use crate::state::AppState;

impl AppState {
    /// The track in row `row` of the project.
    pub fn track_in_row(&self, row: i32) -> Option<TrackId> {
        let row = usize::try_from(row).ok()?;
        self.doc.project().tracks.get(row).map(|t| t.id)
    }

    /// Takes the view settings saved with the open project, or the
    /// defaults for one that has none: after the document was replaced.
    pub(crate) fn load_note_views(&mut self) {
        let saved = self.doc.bundle().map(|b| b.load_view());
        self.piano
            .set_view_settings(self.doc.project(), saved.unwrap_or_default());
        // As the roll took them: with a current instrument, and without
        // the tracks that are gone. Until they differ from this, there is
        // nothing to write.
        self.note_views_saved = Some(self.piano.view_settings().clone());
    }

    /// Writes the view settings into the project's bundle, if it has one
    /// and they changed: with a save of the project. A failure is not
    /// reported: nothing of the song is lost with them, and the next save
    /// tries again.
    pub(crate) fn save_note_views(&mut self) {
        if Some(self.piano.view_settings()) != self.note_views_saved.as_ref() {
            self.write_note_views();
        }
    }

    /// Writes the view settings into the project's bundle whether or not
    /// they changed: the project was saved to another folder, which has
    /// none of them yet, or another project's. After a failure nothing is
    /// known of what the folder has, so the next save writes too.
    pub(crate) fn write_note_views(&mut self) {
        let settings = self.piano.view_settings();
        if let Some(bundle) = self.doc.bundle() {
            let written = bundle.save_view(settings).is_ok();
            self.note_views_saved = written.then(|| settings.clone());
        }
    }

    /// Writes the view settings as the project is closed, unless its
    /// edits are being dropped (see the module documentation).
    pub(crate) fn keep_note_views(&mut self) {
        if !self.doc.is_modified() {
            self.save_note_views();
        }
    }

    /// Draws the notes of `track` as `view` in the note editor.
    pub fn set_note_view(&mut self, track: TrackId, view: NoteView) {
        self.piano.set_note_view(self.doc.project(), track, view);
        self.touch();
    }

    /// A click on the eye of the instrument `track`.
    pub fn cycle_note_view(&mut self, track: TrackId) {
        if self.doc.project().track(track).is_some() {
            self.piano.cycle_note_view(self.doc.project(), track);
            self.touch();
        }
    }

    /// Puts the instrument `track` in focus, or takes it out (see
    /// `PianoRoll::toggle_focus`).
    pub fn toggle_focus_on(&mut self, track: TrackId) {
        if self.doc.project().track(track).is_some() {
            self.piano.toggle_focus(self.doc.project(), track);
            self.touch();
        }
    }

    /// Brings the notes of the instrument `track` back in full, however
    /// they came to be faded: set so, or by another instrument's focus.
    pub fn show_notes_of(&mut self, track: TrackId) {
        if self.doc.project().track(track).is_some() {
            self.piano.show_notes_of(self.doc.project(), track);
            self.touch();
        }
    }

    /// Selects the looped stretch of time on `page` (in the note editor
    /// with its notes): a time range without the pointer. `false` without
    /// a loop.
    pub fn select_loop_range(&mut self, page: Page) -> bool {
        let Some((from, to)) = self.loop_range() else {
            return false;
        };
        match page {
            Page::Arrange => self.arrange.select_time_range(from, to),
            Page::Notes => self.piano.select_time_range(self.doc.project(), from, to),
        };
        self.touch();
        true
    }
}

#[cfg(test)]
mod tests {
    use daw_core::time::{PPQ, TickTime};
    use daw_model::commands::AddTrack;
    use daw_model::{Document, Note, NoteView, Project, Track, TrackId, TrackKind};

    use crate::engine::StubEngine;
    use crate::page::Page;
    use crate::state::AppState;

    fn state() -> AppState {
        AppState::with_engine(Box::new(StubEngine::default()))
    }

    /// A project with two instruments, a note each on beats 2 and 3.
    fn two_instruments(s: &mut AppState) -> (TrackId, TrackId) {
        let mut ids = Vec::new();
        for (i, name) in ["keys", "bass"].into_iter().enumerate() {
            let mut track = Track::new(TrackKind::Instrument, name);
            let at = TickTime((i as i64 + 1) * PPQ);
            track.notes = vec![Note::new(at, TickTime(PPQ), 60, 0.8)].into();
            ids.push(track.id);
            s.doc.execute(AddTrack::new(i, track)).unwrap();
        }
        s.sync();
        s.sync_piano();
        (ids[0], ids[1])
    }

    #[test]
    fn preparing_the_notes_view_follows_the_selected_track_and_the_arrangement() {
        let mut s = state();
        let (_, bass) = two_instruments(&mut s);
        s.piano.resize(800.0, 400.0);
        s.prepare_notes_view();
        s.arrange.selected_track = Some(bass);
        s.arrange.view.scroll_x = 700.0;
        s.prepare_notes_view();
        assert_eq!(s.piano.track(s.doc.project()), Some(bass));
        assert!(left(&s.arrange.view) > 0);
        assert_views_together(&s);
    }

    /// The song position at a view's left edge, in ticks.
    fn left(view: &daw_arrange::TimelineView) -> i64 {
        view.x_to_tick(0.0).0
    }

    fn assert_views_together(s: &AppState) {
        let apart = left(&s.piano.view) - left(&s.arrange.view);
        assert!(apart.abs() <= 1, "{apart} ticks apart");
    }

    /// The order matters: notes opened before the editor has a size are
    /// fitted once it has one, and the arrangement comes along to where
    /// the fit put them in the same go.
    #[test]
    fn preparing_fits_the_notes_opened_before_there_was_a_size_and_takes_the_arrangement_along() {
        let mut s = state();
        let (_, bass) = two_instruments(&mut s);
        let at = TickTime(64 * PPQ);
        s.arrange.selected_track = Some(bass);
        s.piano.open(s.doc.project(), bass, at);
        assert_eq!(left(&s.piano.view), 0, "no size yet: the fit waits");
        s.piano.resize(800.0, 400.0);
        s.prepare_notes_view();
        // A little room before the place, as a fit leaves.
        let before = at.0 - left(&s.piano.view);
        assert!((0..PPQ).contains(&before), "{before} ticks before it");
        assert_views_together(&s);
    }

    #[test]
    fn humanize_moves_the_selected_notes_as_one_edit_differently_each_time() {
        let mut s = state();
        two_instruments(&mut s);
        let notes = |s: &AppState| -> Vec<Note> {
            let tracks = s.doc.project().tracks.iter();
            tracks.flat_map(|t| t.notes.iter().cloned()).collect()
        };
        let before = notes(&s);
        assert!(!s.humanize_notes().document, "nothing is selected");
        assert_eq!(notes(&s), before);
        s.piano.select_all(s.doc.project());
        assert!(s.humanize_notes().document);
        let first = notes(&s);
        assert_ne!(first, before);
        s.doc.undo().unwrap();
        assert_eq!(notes(&s), before);
        // Asked for again, it is another variation.
        std::thread::sleep(std::time::Duration::from_millis(2));
        s.humanize_notes();
        assert_ne!(notes(&s), first);
        assert_ne!(notes(&s), before);
    }

    #[test]
    fn view_settings_are_saved_with_the_project_and_come_back_when_it_opens() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("song");
        let mut s = state();
        let (keys, bass) = two_instruments(&mut s);
        s.save_as(&path).unwrap();
        assert_eq!(s.track_in_row(1), Some(bass));
        assert_eq!(s.track_in_row(2), None);

        // Changing how an instrument shows is no change to the project.
        let steps = s.doc.history().undo_len();
        s.set_note_view(bass, NoteView::Faded);
        assert!(!s.doc.is_modified());
        assert_eq!(s.doc.history().undo_len(), steps);

        // Saved when the project is closed for another one...
        s.new_document();
        assert_eq!(s.piano.note_view(bass), NoteView::Shown);
        s.open(&path).unwrap();
        assert_eq!(s.piano.note_view(bass), NoteView::Faded);
        assert_eq!(s.piano.view_settings().current, Some(keys));

        // ... with the current instrument, which shows while it is that
        // and is faded again afterwards...
        s.arrange.selected_track = Some(bass);
        s.sync_piano();
        assert_eq!(s.piano.note_view(bass), NoteView::Shown);
        s.new_document();
        s.open(&path).unwrap();
        assert_eq!(s.piano.view_settings().current, Some(bass));
        s.arrange.selected_track = Some(keys);
        s.sync_piano();
        assert_eq!(s.piano.note_view(bass), NoteView::Faded);

        // ... when it is saved, and when the app closes.
        s.set_note_view(bass, NoteView::Hidden);
        s.save().unwrap();
        let saved = |s: &AppState| s.doc.bundle().unwrap().load_view();
        assert_eq!(saved(&s).view(bass), NoteView::Hidden);
        s.set_note_view(bass, NoteView::Shown);
        s.arrange.selected_track = Some(bass);
        s.sync_piano();
        let bundle = s.doc.bundle().unwrap().clone();
        s.shutdown();
        let saved = bundle.load_view();
        assert_eq!(saved.view(bass), NoteView::Shown);
        assert_eq!(saved.current, Some(bass));
    }

    #[test]
    fn a_copy_saved_under_another_name_shows_the_instruments_as_the_original() {
        let dir = tempfile::tempdir().unwrap();
        let (first, copy) = (dir.path().join("song"), dir.path().join("copy"));
        let mut s = state();
        let (_, bass) = two_instruments(&mut s);
        s.save_as(&first).unwrap();
        s.set_note_view(bass, NoteView::Hidden);
        s.save().unwrap();
        s.new_document();
        s.open(&first).unwrap();

        // Nothing about the views changed since the project was opened:
        // the copy's folder still has to be told.
        s.save_as(&copy).unwrap();
        s.new_document();
        s.open(&copy).unwrap();
        assert_eq!(s.piano.note_view(bass), NoteView::Hidden);
    }

    #[test]
    fn a_project_without_a_folder_keeps_its_views_until_it_is_replaced() {
        let mut s = state();
        let (keys, bass) = two_instruments(&mut s);
        s.set_note_view(bass, NoteView::Faded);
        s.save_note_views();
        assert_eq!(s.piano.note_view(bass), NoteView::Faded);
        assert_eq!(s.piano.view_settings().current, Some(keys));
        s.replace_document(Document::new(Project::default()));
        assert_eq!(*s.piano.view_settings(), Default::default());
    }

    #[test]
    fn a_project_that_was_only_looked_at_is_not_written_to() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("song");
        let mut s = state();
        let (_, bass) = two_instruments(&mut s);
        s.save_as(&path).unwrap();
        let file = s.doc.bundle().unwrap().view_file();
        std::fs::remove_file(&file).unwrap();

        // Opened and closed: no file comes back.
        s.new_document();
        s.open(&path).unwrap();
        s.new_document();
        assert!(!file.exists());

        // Closed with edits that are dropped: the settings may name a
        // track the saved project does not have.
        s.open(&path).unwrap();
        let track = Track::new(TrackKind::Instrument, "new");
        let new = track.id;
        s.doc.execute(AddTrack::new(2, track)).unwrap();
        s.arrange.selected_track = Some(new);
        s.sync_piano();
        s.set_note_view(bass, NoteView::Hidden);
        assert_eq!(s.piano.view_settings().current, Some(new));
        s.new_document();
        assert!(!file.exists());

        // A change of the views alone is kept.
        s.open(&path).unwrap();
        s.set_note_view(bass, NoteView::Hidden);
        s.new_document();
        assert!(file.exists());
    }

    #[test]
    fn focus_fades_the_other_instruments_and_is_saved_with_the_views() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("song");
        let mut s = state();
        let (keys, bass) = two_instruments(&mut s);
        s.save_as(&path).unwrap();
        s.arrange.selected_track = Some(keys);
        s.sync_piano();
        s.toggle_focus_on(bass);
        assert_eq!(s.piano.track(s.doc.project()), Some(keys));
        assert_eq!(s.piano.note_view(keys), NoteView::Shown, "the current one");
        s.arrange.selected_track = Some(bass);
        s.sync_piano();
        assert_eq!(s.piano.note_view(keys), NoteView::Faded, "out of focus");
        assert!(!s.doc.is_modified(), "focus is no edit of the project");

        // Saved with the project's views, and back when it opens.
        s.new_document();
        s.open(&path).unwrap();
        assert!(s.piano.view_settings().is_focused(bass));
        assert_eq!(s.piano.note_view(keys), NoteView::Faded);

        // Ending the focus brings the others back as they were set.
        s.toggle_focus_on(bass);
        assert_eq!(s.piano.note_view(keys), NoteView::Shown);
    }

    #[test]
    fn showing_the_notes_of_a_faded_instrument_works_however_it_faded() {
        let mut s = state();
        let (keys, bass) = two_instruments(&mut s);
        let drums = Track::new(TrackKind::Instrument, "drums");
        let drums_id = drums.id;
        s.doc.execute(AddTrack::new(2, drums)).unwrap();
        s.arrange.selected_track = Some(drums_id);
        s.sync();
        s.sync_piano();

        // Set to be faded.
        s.set_note_view(bass, NoteView::Faded);
        s.show_notes_of(bass);
        assert_eq!(s.piano.note_view(bass), NoteView::Shown);

        // Faded by another's focus: it joins the focus.
        s.toggle_focus_on(keys);
        assert_eq!(s.piano.note_view(bass), NoteView::Faded);
        s.show_notes_of(bass);
        assert_eq!(s.piano.note_view(bass), NoteView::Shown);
        assert!(s.piano.view_settings().is_focused(bass));

        // Both at once: set to be faded while another is in focus.
        s.set_note_view(bass, NoteView::Faded);
        assert!(!s.piano.view_settings().is_focused(bass));
        s.show_notes_of(bass);
        assert_eq!(s.piano.note_view(bass), NoteView::Shown);
        assert!(s.piano.view_settings().is_focused(keys), "the focus stays");
    }

    #[test]
    fn the_focus_of_a_deleted_track_ends_and_does_not_come_back_with_undo() {
        let mut s = state();
        let (keys, bass) = two_instruments(&mut s);
        s.arrange.selected_track = Some(keys);
        s.sync_piano();
        s.toggle_focus_on(bass);
        assert_eq!(s.piano.note_view(keys), NoteView::Shown, "current");
        s.doc
            .execute(daw_model::commands::RemoveTrack::new(bass))
            .unwrap();
        s.sync();
        s.sync_piano();
        assert!(!s.piano.view_settings().is_focused(bass));
        // The view is no part of the project's history: the track comes
        // back shown, and nothing fades for it.
        s.doc.undo().unwrap();
        s.sync();
        s.sync_piano();
        assert!(!s.piano.view_settings().is_focused(bass));
        assert_eq!(s.piano.note_view(bass), NoteView::Shown);
        assert_eq!(s.piano.note_view(keys), NoteView::Shown);
    }

    #[test]
    fn a_time_range_in_arrange_ends_with_its_song() {
        let mut s = state();
        s.arrange.select_time_range(TickTime(0), TickTime(PPQ));
        s.replace_document(Document::new(Project::new("other")));
        assert_eq!(s.arrange.time_range(), None);
    }

    #[test]
    fn the_loop_takes_the_time_range_and_gives_it_back() {
        let mut s = state();
        two_instruments(&mut s);
        assert!(!s.select_loop_range(Page::Notes));
        let range = (TickTime(PPQ), TickTime(2 * PPQ));
        s.piano.select_time_range(s.doc.project(), range.0, range.1);
        // Not from the Arrange page, where the range is not in sight.
        s.toggle_loop(Page::Arrange);
        assert_eq!(s.loop_range(), Some((TickTime(0), TickTime(16 * PPQ))));
        s.toggle_loop(Page::Arrange);
        s.toggle_loop(Page::Notes);
        assert_eq!(s.loop_range(), Some(range));
        s.piano.select_none();
        assert!(s.select_loop_range(Page::Notes));
        assert_eq!(s.piano.time_range(), Some(range));
        assert_eq!(s.piano.selection.len(), 1);
    }
}
