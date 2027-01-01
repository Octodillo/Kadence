//! The piano roll, without a toolkit.
//!
//! [`PianoRoll`] holds the editor state for the notes of the song (zoom,
//! scroll, selection, the gesture in progress, the instrument that takes
//! new notes), turns pointer input and menu actions
//! into `daw-model` commands on a [`Document`], and produces a
//! [`Scene`] that a front end paints, the same display list the arrange view
//! uses.
//!
//! Layout, in logical pixels inside the item, top to bottom: a bar ruler
//! (`ruler_height`), the note grid, the velocity lane (`velocity_height`)
//! and, while `lanes_shown`, the track's automation lanes (`lane_height`
//! each, see [`lanes`]). A keyboard strip runs down the left beside the
//! notes (`keyboard_width`). Keys run from 127 at the top to 0 at the
//! bottom.
//!
//! The grid and the pointer work in song ticks. The notes shown are a list
//! of layers (see `layer.rs`), each one home's notes placed in the song:
//! one per instrument track, drawn in the track's colour. An instrument is
//! shown, faded or hidden ([`NoteView`]). The pointer and every command
//! work on the shown ones; faded ones are scenery behind them. The current
//! instrument takes new notes and is drawn on top.
//!
//! Gestures, with the same modifiers as the arrange view:
//! - click a note to select only it, Ctrl+click toggles it, Shift+click
//!   adds it; drag it to move the selection, drag an edge to resize; Alt
//!   disables snapping;
//! - drag on empty space for a rubber band (Shift or Ctrl adds to the
//!   selection);
//! - double-click empty space to add a note, and keep the button down to
//!   hear it; drag past its end before letting go to set its length;
//!   double-click a note to delete it;
//! - click a key to select every note on it (Shift adds, Ctrl toggles);
//! - drag in the velocity lane to draw velocities;
//! - edit the current instrument's automation lanes under its notes, as
//!   in the arrange view (see [`lanes`]);
//! - click the ruler to move the playhead; drag in it to select a stretch
//!   of time with the notes of every shown instrument in it, and drag that
//!   stretch to move them (see `range.rs`).
//!
//! Pressing a key or a note, holding a new note, and dragging a note up or
//! down, auditions its pitch: [`PianoRoll::audition`] says which note should
//! sound, and the front end plays it through the track's instrument.

mod clipboard;
pub mod clips;
mod commands;
mod draw;
mod geometry;
mod gestures;
pub mod lanes;
mod layer;
mod lyrics;
mod range;
mod spans;
mod typing;
mod verse;
mod view;

pub use typing::{Begins, Caret, LYRIC_FIELD_ROOM, LyricField, LyricKey};
pub use verse::{Syllable, syllables};

use std::collections::BTreeSet;
use std::sync::Arc;

use daw_arrange::{
    Env, Input, LaneEditor, Outcome, Palette, ParamCatalog, PointShape, Reach, Scene, Snap,
    Surface, TimelineView,
};
use daw_core::time::TickTime;
use daw_midi::grid::{Grid, Meter};
use daw_midi::model as glue;
use daw_midi::player::Preview;
use daw_midi::{EditNote, NoteData};
use daw_model::{
    Document, Note, NoteHome, NoteUid, NoteView, Project, Track, TrackId, ViewSettings,
};

use crate::gestures::Gesture;
use crate::layer::{Layer, Longest, Placed};

/// How far beside the visible stretch of the song a note can start and
/// still be reached or seen, in pixels.
const REACH_MARGIN: f64 = 48.0;

/// Smallest and largest key row height in logical pixels.
pub const MIN_KEY_HEIGHT: f64 = 6.0;
pub const MAX_KEY_HEIGHT: f64 = 48.0;
/// Row height the roll opens at when the notes fit.
pub const DEFAULT_KEY_HEIGHT: f64 = 14.0;

/// A context menu of the piano roll.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Menu {
    /// For the selected notes, or for pasting where there are none.
    Notes,
    /// For an automation lane, with the shape of its selected points when
    /// the menu is about them rather than about the lane.
    Points(Option<PointShape>),
}

/// Which part of the item a point is in.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Area {
    Ruler,
    Keyboard,
    Notes,
    Velocity,
    /// The automation lane rows.
    Lanes,
    Corner,
}

/// A note the pointer is sounding.
#[derive(Clone, Copy, Debug)]
struct Audition {
    preview: Preview,
    /// The track whose note it is; `None` for the current instrument's (a
    /// key pressed, a note just drawn).
    from: Option<TrackId>,
}

impl Audition {
    /// One for the current instrument to sound.
    fn own(preview: Preview) -> Self {
        Self {
            preview,
            from: None,
        }
    }
}

/// What an instrument that sings lyrics cannot sing: says of a lyric's
/// phonetic writing whether some of it is left out.
pub type Unsung = fn(&str) -> bool;

/// The piano roll's state. See the crate docs.
#[derive(Clone, Debug)]
pub struct PianoRoll {
    /// How each instrument's notes are drawn, and the current instrument:
    /// the one that takes new notes and is drawn on top.
    /// [`sync`](Self::sync) has it follow the track selected in the app
    /// and moves it to another when it is gone. The front end saves these
    /// with the project (see [`ViewSettings`]).
    settings: ViewSettings,
    /// The longest note of each instrument, as of the last
    /// [`sync`](Self::sync).
    longest: Longest,
    /// The instruments whose notes the selection was last checked against
    /// (see [`check_selection`](Self::check_selection)).
    selectable: Vec<TrackId>,
    /// The selected stretch of time (see `range.rs`).
    range: Option<(TickTime, TickTime)>,
    pub view: TimelineView,
    /// Where the pointer is over the item, if it is: where a paste goes.
    pub pointer: Option<(f64, f64)>,
    /// Pixels from the top of key 127's row to the top of the note grid.
    pub scroll_y: f64,
    pub key_height: f64,
    pub width: f64,
    pub height: f64,
    pub keyboard_width: f64,
    pub ruler_height: f64,
    pub velocity_height: f64,
    pub palette: Palette,
    pub snap: Snap,
    pub selection: BTreeSet<NoteUid>,
    /// Notes of a take being recorded onto the current instrument, drawn
    /// over its own notes. Set by the front end.
    pub live: Vec<NoteData>,
    /// How far the pointer in use reaches for note ends and automation
    /// points: set it for a finger before its press.
    pub reach: Reach,
    /// How note names spell the black keys.
    pub accidentals: Accidentals,
    /// Whether the notes' lyrics are written on them.
    pub lyrics_shown: bool,
    /// What the track's instrument cannot sing, if it sings lyrics. A
    /// lyric it leaves some of out is written marked (see [`lyrics`]).
    /// No instrument sings until the front end, which knows them, says
    /// so.
    pub unsung: fn(&Track) -> Option<Unsung>,
    /// The width and height the front end's two lyric fields take
    /// together (see [`LyricField::place`]).
    pub lyric_fields: (f64, f64),
    /// How much of the item, from its bottom up, the front end's palette
    /// of sounds takes while lyrics are typed: the fields stay out of
    /// it, and so does the bar of each stop that is come to.
    pub lyric_cover: f64,
    /// Velocity of drawn notes, 0 to 1.
    pub new_velocity: f64,
    /// Length of drawn notes in ticks; `None` is one grid step.
    pub new_length: Option<i64>,
    /// Whether the track's automation lanes show under the velocity lane.
    pub lanes_shown: bool,
    /// Height of one automation lane row.
    pub lane_height: f64,
    /// Device parameter ranges for the lanes, as the arrange view's.
    pub params: Option<Arc<dyn ParamCatalog>>,
    /// The selected points and the drag on the lanes.
    pub lanes: LaneEditor,
    /// Lanes on the current instrument, as of the last [`sync`](Self::sync).
    lane_count: usize,
    gesture: Option<Gesture>,
    /// The lyrics being typed, if any (see `typing.rs`).
    typing: Option<typing::Typing>,
    /// The note the pointer is sounding, if any.
    audition: Option<Audition>,
    /// The context menu the last press asked for.
    menu_requested: Option<Menu>,
    /// Fit the view to the notes once the item has a size, with this song
    /// position at the left.
    fit_pending: Option<TickTime>,
    /// Whether `resize` has given the real item size yet.
    sized: bool,
}

impl Default for PianoRoll {
    fn default() -> Self {
        Self::new()
    }
}

/// Whose edit changed the notes the roll then looks at again.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Edit {
    /// One the roll made on its selection.
    Own,
    /// Any other: an undo, a recording, another page.
    Other,
}

fn outcome_view() -> Outcome {
    Outcome {
        view: true,
        ..Outcome::default()
    }
}

fn outcome_document() -> Outcome {
    Outcome {
        document: true,
        view: true,
        ..Outcome::default()
    }
}

impl PianoRoll {
    pub fn new() -> Self {
        Self {
            settings: ViewSettings::default(),
            longest: Longest::default(),
            selectable: Vec::new(),
            range: None,
            pointer: None,
            view: TimelineView {
                px_per_beat: 96.0,
                scroll_x: 0.0,
            },
            scroll_y: 0.0,
            key_height: DEFAULT_KEY_HEIGHT,
            width: 800.0,
            height: 600.0,
            keyboard_width: 56.0,
            ruler_height: 24.0,
            velocity_height: 72.0,
            palette: Palette::default(),
            snap: Snap::Adaptive,
            selection: BTreeSet::new(),
            accidentals: Accidentals::default(),
            lyrics_shown: true,
            unsung: |_| None,
            lyric_fields: (220.0, 32.0),
            lyric_cover: 0.0,
            new_velocity: 0.8,
            new_length: None,
            lanes_shown: true,
            lane_height: 40.0,
            params: None,
            lanes: LaneEditor::default(),
            lane_count: 0,
            gesture: None,
            typing: None,
            audition: None,
            fit_pending: None,
            sized: false,
            live: Vec::new(),
            reach: Reach::MOUSE,
            menu_requested: None,
        }
    }

    /// The current instrument's track, while it exists.
    fn instrument_track<'a>(&self, project: &'a Project) -> Option<&'a Track> {
        let track = project.track(self.settings.current?)?;
        track.kind.takes_notes().then_some(&**track)
    }

    /// The layers of the instruments drawn as `view`, bottom first: in the
    /// order of the tracks, with the current instrument's on top.
    fn layers_drawn<'a>(&self, project: &'a Project, view: NoteView) -> Vec<Layer<'a>> {
        let drawn = |t: &&'a std::sync::Arc<Track>| self.settings.view(t.id) == view;
        let tracks = project.tracks.iter().filter(drawn);
        let layer = |t: &'a std::sync::Arc<Track>| {
            let longest = self.longest.of(t);
            Layer::of_track(t).map(|l| Layer { longest, ..l })
        };
        let mut layers: Vec<_> = tracks.filter_map(layer).collect();
        // Stable, so the others keep the order of the tracks.
        layers.sort_by_key(|l| Some(l.track) == self.settings.current);
        layers
    }

    /// The note layers the pointer and the commands work on, bottom first:
    /// those of the instruments that are [`NoteView::Shown`].
    pub(crate) fn layers<'a>(&self, project: &'a Project) -> Vec<Layer<'a>> {
        self.layers_drawn(project, NoteView::Shown)
    }

    /// The layers of the [`NoteView::Faded`] instruments: drawn behind the
    /// others, and nothing else.
    pub(crate) fn scenery<'a>(&self, project: &'a Project) -> Vec<Layer<'a>> {
        self.layers_drawn(project, NoteView::Faded)
    }

    /// `layers` with only the notes the pointer can reach or the picture
    /// can show: those that may sound in the stretch of the song in view.
    pub(crate) fn in_view<'a>(&self, layers: Vec<Layer<'a>>) -> Vec<Layer<'a>> {
        let seen = self.view.visible(self.notes_rect().w);
        // A finger reaches a note end from beside it, and the shortest
        // note is drawn a little wider than it is.
        let beside = TickTime((REACH_MARGIN / self.view.px_per_tick()).ceil() as i64);
        let (from, to) = (seen.start.0 - beside.0, seen.end.0 + beside.0);
        let cut = |l: Layer<'a>| l.cut(TickTime(from), TickTime(to));
        layers.into_iter().map(cut).collect()
    }

    /// The one of `layers` that new notes go to.
    pub(crate) fn current_of<'l, 'a>(&self, layers: &'l [Layer<'a>]) -> Option<&'l Layer<'a>> {
        let home = NoteHome::Track(self.settings.current?);
        layers.iter().find(|l| l.home == home)
    }

    /// How the notes of each instrument are drawn and which is current,
    /// for the front end to save.
    pub fn view_settings(&self) -> &ViewSettings {
        &self.settings
    }

    /// Takes over saved view settings, of a project just opened.
    pub fn set_view_settings(&mut self, project: &Project, settings: ViewSettings) {
        self.settings = settings;
        self.settings.forget_lost_lanes(project);
        self.selection.clear();
        self.range = None;
        self.sync(project, None);
    }

    /// Whether the automation lane `lane` has a row under the notes.
    pub fn has_row(&self, lane: daw_model::LaneId) -> bool {
        self.settings.lane_shown(lane)
    }

    /// Gives the automation lane `lane` a row under the notes, or keeps it
    /// out: it plays all the same. Points picked on a lane that leaves are
    /// no longer picked.
    pub fn set_lane_shown(
        &mut self,
        project: &Project,
        lane: daw_model::LaneId,
        shown: bool,
    ) -> Outcome {
        self.settings.set_lane_shown(lane, shown);
        self.sync(project, None);
        outcome_view()
    }

    /// How the notes of the instrument `track` are drawn.
    pub fn note_view(&self, track: TrackId) -> NoteView {
        self.settings.view(track)
    }

    /// Draws the notes of `track` as `view`. Notes that can no longer be
    /// picked leave the selection. The current instrument is drawn in full
    /// all the same, until another takes over.
    /// Ends a gesture under way (see [`select_all`](Self::select_all)).
    pub fn set_note_view(&mut self, doc: &mut Document, track: TrackId, view: NoteView) -> Outcome {
        self.end_drag(doc);
        self.settings.set_view(track, view);
        self.clear_time_range();
        self.sync(doc.project(), None);
        outcome_view()
    }

    /// A click on the eye of the instrument `track` (see
    /// `ViewSettings::cycle_view`).
    /// Ends a gesture under way (see [`select_all`](Self::select_all)).
    pub fn cycle_note_view(&mut self, doc: &mut Document, track: TrackId) -> Outcome {
        self.end_drag(doc);
        self.settings.cycle_view(track);
        self.clear_time_range();
        self.sync(doc.project(), None);
        outcome_view()
    }

    /// Puts the instrument `track` in focus, or takes it out: while any
    /// are in focus, the others are drawn faded. Notes that can no longer
    /// be picked leave the selection.
    /// Ends a gesture under way (see [`select_all`](Self::select_all)).
    pub fn toggle_focus(&mut self, doc: &mut Document, track: TrackId) -> Outcome {
        self.end_drag(doc);
        self.settings.toggle_focus(track);
        self.clear_time_range();
        self.sync(doc.project(), None);
        outcome_view()
    }

    /// Has the notes of the instrument `track` drawn in full again: a
    /// fade or hiding ends, and it joins the focus when there is one (see
    /// `ViewSettings::show_fully`).
    /// Ends a gesture under way (see [`select_all`](Self::select_all)).
    pub fn show_notes_of(&mut self, doc: &mut Document, track: TrackId) -> Outcome {
        self.end_drag(doc);
        self.settings.show_fully(track);
        self.clear_time_range();
        self.sync(doc.project(), None);
        outcome_view()
    }

    /// The layer new notes go to.
    pub(crate) fn current<'a>(&self, project: &'a Project) -> Option<Layer<'a>> {
        self.current_of(&self.layers(project)).copied()
    }

    /// The current instrument's track, while there is one: the track that
    /// plays the notes drawn here, and whose automation lanes show.
    pub fn track(&self, project: &Project) -> Option<TrackId> {
        self.current(project).map(|l| l.track)
    }

    /// The current instrument's name, for the page title.
    pub fn instrument_name(&self, project: &Project) -> Option<String> {
        self.instrument_track(project).map(|t| t.name.clone())
    }

    /// Makes `track` the current instrument, which shows while it is,
    /// keeping the view where it is and the selected notes selected. The
    /// selected automation points go: the lanes are another track's now.
    /// Does nothing for a track that holds no notes, or the current one.
    pub fn show(&mut self, project: &Project, track: TrackId) {
        let takes_notes = project.track(track).is_some_and(|t| t.kind.takes_notes());
        if !takes_notes || self.settings.current == Some(track) {
            return;
        }
        if self.settings.view(track) != NoteView::Shown {
            // Notes come into view that the stretch of time did not pick.
            self.clear_time_range();
        }
        self.settings.set_current(track);
        self.lanes.clear_selection();
        self.count_lanes(project);
        self.gesture = None;
        self.audition = None;
        self.live.clear();
    }

    /// Opens the notes of the instrument `track` for editing: makes it the
    /// current instrument, puts the song position `at` at the left and
    /// fits the keys to the notes.
    pub fn open(&mut self, project: &Project, track: TrackId, at: TickTime) {
        self.show(project, track);
        self.fit_pending = Some(at);
        self.fit(project);
    }

    pub fn meter(&self, project: &Project) -> Meter {
        glue::meter(&project.tempo)
    }

    /// The grid edits snap to at this zoom, if any.
    pub fn grid(&self) -> Option<Grid> {
        self.snap.grid(self.view.px_per_tick())
    }

    /// Brings the state in line with `project` and the track selected in
    /// the app: a `selected` instrument track becomes the current one, and
    /// when the current one is gone (or there was none) the first
    /// instrument track takes its place; selected IDs whose notes are gone
    /// (after an undo, a glue or a deleted track) or no longer shown and
    /// points whose lane changed are dropped; and the lane rows are counted. The front end
    /// calls it before reading the selection or the layout.
    pub fn sync(&mut self, project: &Project, selected: Option<TrackId>) {
        self.sync_after(project, selected, Edit::Other);
    }

    /// [`sync`](Self::sync) after an edit of the roll's own.
    pub(crate) fn sync_own(&mut self, project: &Project) {
        self.sync_after(project, None, Edit::Own);
    }

    fn sync_after(&mut self, project: &Project, selected: Option<TrackId>, edit: Edit) {
        if let Some(track) = selected {
            self.show(project, track);
        }
        let notes_changed = self.longest.sync(project);
        self.settings.prune(project);
        if self.settings.current.is_none() {
            // The first that shows already, before one would have to be
            // brought out for it.
            let instruments = || project.tracks.iter().filter(|t| t.kind.takes_notes());
            let shown = instruments().find(|t| self.settings.view(t.id) == NoteView::Shown);
            match shown.or_else(|| instruments().next()) {
                Some(track) => self.show(project, track.id),
                None => self.selection.clear(),
            }
        }
        self.check_selection(project, notes_changed);
        self.check_typing(project);
        if notes_changed {
            self.check_time_range(project, edit);
        }
        self.count_lanes(project);
        self.lanes.check(project);
        self.forget_hidden_points(project);
        self.clamp_scroll();
    }

    /// Drops from the selection the notes that are gone or no longer
    /// shown, and from the selection a gesture under way has kept to put
    /// back (an undo or a take can change notes while the button is held).
    /// That takes a look at every shown note, so it is done only when
    /// notes changed (`notes_changed`) or other instruments are shown, and
    /// not on every call of [`sync`](Self::sync), which comes once a frame.
    fn check_selection(&mut self, project: &Project, notes_changed: bool) {
        let layers = self.layers(project);
        let shown = layers.iter().map(|l| l.track);
        if !notes_changed && shown.clone().eq(self.selectable.iter().copied()) {
            return;
        }
        self.selectable = shown.collect();
        let check = |selected: &mut BTreeSet<NoteUid>| {
            if !selected.is_empty() {
                // The selection is the smaller set to look things up in.
                let notes = layers.iter().flat_map(|l| l.notes);
                let found = notes.filter(|n| selected.contains(&n.id));
                *selected = found.map(|n| n.id).collect();
            }
        };
        check(&mut self.selection);
        match &mut self.gesture {
            Some(Gesture::Band { base: kept, .. }) => check(kept),
            Some(Gesture::Range(draw)) => check(&mut draw.before_mut().0),
            _ => {}
        }
    }

    /// The selected notes of every layer, placed in the song.
    pub(crate) fn selected_in_song(&self, project: &Project) -> Vec<Placed> {
        layer::placed(&self.layers(project), |n| self.selection.contains(&n.id))
    }

    /// The stored notes of the layer that takes new notes (the current
    /// instrument's, at their song positions), for tests and the front end.
    pub fn notes<'a>(&self, project: &'a Project) -> &'a [Note] {
        self.current(project).map_or(&[], |l| l.notes)
    }

    /// The selected notes' data as stored, for the front end's status line.
    pub fn selected_data(&self, project: &Project) -> Vec<NoteData> {
        let selected = self.selected_in_song(project);
        selected.iter().map(|p| p.note.data()).collect()
    }

    /// The picture for the current state.
    pub fn scene(&self, project: &Project, env: &Env) -> Scene {
        draw::scene(self, project, env)
    }
}

impl Surface for PianoRoll {
    fn input(&mut self, doc: &mut Document, env: &Env, input: Input) -> Outcome {
        match input {
            Input::Press(p) => self.press(doc, env, p),
            Input::Motion(p) => self.motion(doc, p),
            Input::Release(p) => self.release(doc, p),
            Input::DoubleClick(p) => self.double_click(doc, p),
            Input::Cancel => self.cancel(doc),
            Input::Wheel { at, dx, dy } => self.wheel(at, dx, dy),
            Input::Pinch { scale, x, y } => self.pinch(scale, x, y),
        }
    }

    fn scroll_to(&mut self, x: f64, y: f64) {
        self.view.scroll_x = x.max(0.0);
        self.scroll_y = y.max(0.0);
    }

    fn touch_pans(&self, project: &Project, x: f64, y: f64) -> bool {
        PianoRoll::touch_pans(self, project, x, y)
    }

    fn has_menu_at(&self, x: f64, y: f64) -> bool {
        PianoRoll::has_menu_at(self, x, y)
    }

    fn set_reach(&mut self, reach: Reach) {
        self.reach = reach;
    }
}

/// How note names spell the black keys: A♯ or B♭.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum Accidentals {
    #[default]
    Sharps,
    Flats,
}

impl Accidentals {
    /// The names of the twelve pitch classes, from C.
    fn names(self) -> [&'static str; 12] {
        match self {
            Self::Sharps => [
                "C", "C♯", "D", "D♯", "E", "F", "F♯", "G", "G♯", "A", "A♯", "B",
            ],
            Self::Flats => [
                "C", "D♭", "D", "E♭", "E", "F", "G♭", "G", "A♭", "A", "B♭", "B",
            ],
        }
    }
}

/// Note names with C4 as middle C (key 60), as KDE and most DAWs show them.
pub fn note_name(key: u8, accidentals: Accidentals) -> String {
    let name = accidentals.names()[usize::from(key) % 12];
    format!("{name}{}", i32::from(key) / 12 - 1)
}

/// Whether `key` is a black key.
pub fn is_black(key: u8) -> bool {
    matches!(key % 12, 1 | 3 | 6 | 8 | 10)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use daw_core::time::PPQ;
    use daw_midi::NoteData;
    use daw_midi::model::new_note;
    use daw_model::TrackKind;

    use super::*;

    /// Drawing and the pointer take their notes from `in_view`, so what it
    /// leaves out of a long song is what they do not pay for.
    #[test]
    fn only_the_notes_near_the_stretch_in_view_are_looked_at() {
        let mut project = Project::new("t");
        for name in ["a", "b"] {
            let mut track = Track::new(TrackKind::Instrument, name);
            let eighths = (0..25_000).map(|k| NoteData::new(k * PPQ / 2, PPQ / 2, 60, 0.8));
            track.notes = eighths.map(new_note).collect::<Vec<_>>().into();
            project.tracks.push(Arc::new(track));
        }
        let mut pr = PianoRoll::new();
        pr.resize(1280.0, 800.0);
        pr.sync(&project, None);
        pr.view.scroll_x = pr.view.tick_to_x(TickTime(6_000 * PPQ));

        let seen = pr.view.visible(pr.notes_rect().w);
        let beats = (seen.end.0 - seen.start.0) / PPQ;
        let layers = pr.in_view(pr.layers(&project));
        assert_eq!(layers.len(), 2);
        for l in &layers {
            // Two notes a beat, and a few beside the edges.
            let count = l.notes.len() as i64;
            assert!(count >= 2 * beats, "{count} notes for {beats} beats");
            assert!(count <= 2 * beats + 8, "{count} notes for {beats} beats");
            assert!(l.in_song(&l.notes[0]).start.0 > 5_990 * PPQ);
        }
        // Without the longest length known, every earlier note may reach.
        let unknown = pr
            .layers(&project)
            .into_iter()
            .map(|l| Layer { longest: None, ..l });
        let layers = pr.in_view(unknown.collect());
        assert!(layers[0].notes.len() > 12_000);
    }
}
