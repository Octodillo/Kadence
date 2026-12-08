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
//! of layers (see `layer.rs`), each one home's notes placed in the song; for
//! now there is one, the current instrument's, along the whole song.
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
//! - click the ruler to move the playhead.
//!
//! Pressing a key or a note, holding a new note, and dragging a note up or
//! down, auditions its pitch: [`PianoRoll::audition`] says which note should
//! sound, and the front end plays it through the track's instrument.

mod clipboard;
mod commands;
mod draw;
mod geometry;
mod gestures;
pub mod lanes;
mod layer;
mod view;

use std::collections::BTreeSet;
use std::sync::Arc;

use daw_arrange::{
    Env, Input, LaneEditor, Outcome, Palette, ParamCatalog, Reach, Scene, Snap, Surface,
    TimelineView,
};
use daw_core::time::TickTime;
use daw_midi::grid::{Grid, Meter};
use daw_midi::model as glue;
use daw_midi::player::Preview;
use daw_midi::{EditNote, NoteData};
use daw_model::{Document, Note, NoteHome, NoteUid, Project, Track, TrackId};

use crate::gestures::Gesture;
use crate::layer::{Layer, Placed};

/// Smallest and largest key row height in logical pixels.
pub const MIN_KEY_HEIGHT: f64 = 6.0;
pub const MAX_KEY_HEIGHT: f64 = 48.0;
/// Row height the roll opens at when the notes fit.
pub const DEFAULT_KEY_HEIGHT: f64 = 14.0;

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

/// The piano roll's state. See the crate docs.
#[derive(Clone, Debug)]
pub struct PianoRoll {
    /// The current instrument: the instrument track whose notes show and
    /// that takes new notes. [`sync`](Self::sync) has it follow the track
    /// selected in the app and moves it to another when it is gone.
    pub instrument: Option<TrackId>,
    pub view: TimelineView,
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
    /// A right press on a lane asked for the point menu; `true` on a point.
    lane_menu_requested: Option<bool>,
    gesture: Option<Gesture>,
    /// The note the pointer is sounding, if any.
    audition: Option<Preview>,
    menu_requested: bool,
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
            instrument: None,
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
            new_velocity: 0.8,
            new_length: None,
            lanes_shown: true,
            lane_height: 40.0,
            params: None,
            lanes: LaneEditor::default(),
            lane_count: 0,
            lane_menu_requested: None,
            gesture: None,
            audition: None,
            fit_pending: None,
            sized: false,
            live: Vec::new(),
            reach: Reach::MOUSE,
            menu_requested: false,
        }
    }

    /// The current instrument's track, while it exists.
    fn instrument_track<'a>(&self, project: &'a Project) -> Option<&'a Track> {
        let track = project.track(self.instrument?)?;
        track.kind.takes_notes().then_some(&**track)
    }

    /// The note layers, bottom first: for now the current instrument's.
    pub(crate) fn layers<'a>(&self, project: &'a Project) -> Vec<Layer<'a>> {
        let layer = self.instrument_track(project).and_then(Layer::of_track);
        layer.into_iter().collect()
    }

    /// The one of `layers` that new notes go to.
    pub(crate) fn current_of<'l, 'a>(&self, layers: &'l [Layer<'a>]) -> Option<&'l Layer<'a>> {
        let home = NoteHome::Track(self.instrument?);
        layers.iter().find(|l| l.home == home)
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

    /// Makes `track` the current instrument, keeping the view where it is.
    /// The selection goes: it was of another instrument's notes. Does
    /// nothing for a track that holds no notes, or the current one.
    pub fn show(&mut self, project: &Project, track: TrackId) {
        let takes_notes = project.track(track).is_some_and(|t| t.kind.takes_notes());
        if !takes_notes || self.instrument == Some(track) {
            return;
        }
        self.instrument = Some(track);
        self.selection.clear();
        self.lanes.clear_selection();
        self.lane_count = self.lane_track(project).map_or(0, |t| t.automation.len());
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
    /// (after an undo, a glue or a deleted track) and points whose lane
    /// changed are dropped; and the lane rows are counted. The front end
    /// calls it before reading the selection or the layout.
    pub fn sync(&mut self, project: &Project, selected: Option<TrackId>) {
        if let Some(track) = selected {
            self.show(project, track);
        }
        if self.instrument_track(project).is_none() {
            let first = project.tracks.iter().find(|t| t.kind.takes_notes());
            self.instrument = None;
            match first {
                Some(track) => self.show(project, track.id),
                None => self.selection.clear(),
            }
        }
        if !self.selection.is_empty() {
            let ids = layer::note_ids(&self.layers(project));
            self.selection.retain(|s| ids.contains(s));
        }
        self.lane_count = self.lane_track(project).map_or(0, |t| t.automation.len());
        self.lanes.check(project);
        self.forget_hidden_points(project);
        self.clamp_scroll();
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
