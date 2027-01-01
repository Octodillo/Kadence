//! `PianoRoll`: the painted note editor on the Edit page, a custom
//! QQuickPaintedItem built like [`ArrangeView`](crate::arrange_view). Input
//! from QML goes to `daw_pianoroll::PianoRoll`; the display list it returns
//! is painted by the same C++ painter.
//!
//! The scene is built on the GUI thread (in the invokables). `paint` runs on
//! the render thread while the GUI thread waits, and only reads the copy
//! stored in this object.

use std::pin::Pin;

use cxx_qt::CxxQtType;
use cxx_qt_lib::{QColor, QList, QString, QStringList, QVariant};
use daw_arrange::{Input, TouchSequence};
use daw_midi::edit::{Quantize, QuantizeEnds};
use daw_pianoroll::{
    Accidentals, Begins, Caret, LYRIC_FIELD_ROOM, LyricField, LyricKey, Menu, PianoRoll as Roll,
};

use crate::automation_bridge::qobject::PointShape;
use crate::automation_bridge::{shape, shape_index};
use crate::clipboard;
use crate::paint::{self, DisplayList, TouchView, cursor_shape, pointer, route, to_qcolor};
use crate::qt_lists::string_list;
use crate::tracks_bridge::row_list;
use daw_frontend::page::Page;
use daw_frontend::state::{self, AppState};
use daw_frontend::tracks::HeaderRow;
use daw_model::NoteView;

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!(<QtQuick/QQuickPaintedItem>);
        type QQuickPaintedItem;
        include!("cxx-qt-lib/qpainter.h");
        type QPainter = cxx_qt_lib::QPainter;
        include!("cxx-qt-lib/qcolor.h");
        type QColor = cxx_qt_lib::QColor;
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;
        include!("cxx-qt-lib/qstringlist.h");
        type QStringList = cxx_qt_lib::QStringList;
        include!("cxx-qt-lib/qlist.h");
        type QList_QVariant = cxx_qt_lib::QList<cxx_qt_lib::QVariant>;
    }

    /// How the notes of an instrument show in the editor.
    #[qenum(PianoRoll)]
    enum NoteView {
        NotesShown,
        NotesFaded,
        NotesHidden,
    }

    /// A key pressed in a lyric field that may be more than a character
    /// (`daw_pianoroll::LyricKey`).
    #[qenum(PianoRoll)]
    enum LyricKey {
        LyricSpace,
        LyricHyphen,
        LyricBackspace,
        LyricEnter,
        LyricEscape,
    }

    #[auto_cxx_name]
    unsafe extern "RustQt" {
        #[qobject]
        #[qml_element]
        #[base = QQuickPaintedItem]
        #[qproperty(QColor, background_color)]
        #[qproperty(QColor, alternate_background_color)]
        #[qproperty(QColor, text_color)]
        #[qproperty(QColor, disabled_text_color)]
        #[qproperty(QColor, highlight_color)]
        #[qproperty(QColor, highlighted_text_color)]
        #[qproperty(QColor, negative_color)]
        #[qproperty(f64, ruler_height)]
        #[qproperty(f64, keyboard_width)]
        #[qproperty(f64, velocity_height)]
        /// Whether the clip's track's automation lanes show, and the
        /// height of each (set by QML).
        #[qproperty(bool, lanes_shown)]
        #[qproperty(f64, lane_height)]
        /// Whether note names spell the black keys as flats (set by QML).
        #[qproperty(bool, flat_note_names)]
        /// The height the lane rows take, and the clip's track's row in
        /// the project and its number of lanes, for the lane headers.
        #[qproperty(f64, lanes_height)]
        #[qproperty(i32, track_index)]
        #[qproperty(i32, lane_count)]
        /// Those lanes as the `lanes` role of `Tracks` describes them, for
        /// their labels.
        #[qproperty(QList_QVariant, lanes)]
        /// Scroll offsets and content size, for the scroll bars.
        #[qproperty(f64, scroll_x)]
        #[qproperty(f64, scroll_y)]
        #[qproperty(f64, content_height)]
        /// Whether there is an instrument whose notes show, and its name.
        #[qproperty(bool, has_instrument)]
        #[qproperty(QString, instrument_name)]
        /// Every selected note is muted (Mute Notes would unmute them).
        #[qproperty(bool, selection_muted)]
        /// The name of the instrument whose note is under the pointer.
        #[qproperty(QString, hover_instrument)]
        #[qproperty(bool, has_selection)]
        /// The notes' lyrics are written on them.
        #[qproperty(bool, lyrics_shown)]
        /// Lyrics are being typed: the two fields, which take
        /// `lyric_fields_width` by `lyric_fields_height` (QML says), go
        /// at `lyric_x`, `lyric_y` in item coordinates, and the palette
        /// of sounds, `lyric_palette_width` by `lyric_palette_height`,
        /// at `lyric_palette_x`, `lyric_palette_y` within the room QML
        /// has for it (`lyric_surround_*`, item coordinates). Each time
        /// `lyric_stop` changes (typing began or came to a note) they
        /// start anew from `lyric_text` and `lyric_ipa`, with the
        /// keyboard in the IPA field if `lyric_in_ipa` and that field's
        /// text marked if `lyric_selected` (see
        /// `daw_pianoroll::LyricField`).
        #[qproperty(bool, typing_lyrics)]
        #[qproperty(f64, lyric_fields_width)]
        #[qproperty(f64, lyric_fields_height)]
        #[qproperty(f64, lyric_x)]
        #[qproperty(f64, lyric_y)]
        #[qproperty(f64, lyric_palette_width)]
        #[qproperty(f64, lyric_palette_height)]
        #[qproperty(f64, lyric_palette_x)]
        #[qproperty(f64, lyric_palette_y)]
        #[qproperty(f64, lyric_surround_x)]
        #[qproperty(f64, lyric_surround_y)]
        #[qproperty(f64, lyric_surround_width)]
        #[qproperty(f64, lyric_surround_height)]
        #[qproperty(QString, lyric_text)]
        #[qproperty(QString, lyric_ipa)]
        #[qproperty(bool, lyric_in_ipa)]
        #[qproperty(bool, lyric_selected)]
        #[qproperty(i32, lyric_stop)]
        /// There is something to paste. Whether it has a place here
        /// `paste` finds out, and says if not.
        #[qproperty(bool, has_clipboard)]
        /// Automation points are selected (Delete deletes them first).
        #[qproperty(bool, has_points)]
        /// A Qt::CursorShape for the pointer's position.
        #[qproperty(i32, cursor_shape)]
        /// A finger is down and held still where there is a context
        /// menu: QML's long-press timer runs, and calls `touchHeld`.
        #[qproperty(bool, touch_holding)]
        type PianoRoll = super::PianoRollRust;

        #[cxx_override]
        unsafe fn paint(self: Pin<&mut PianoRoll>, painter: *mut QPainter);
        /// Builds the picture, if it is stale and the roll shows: once a
        /// frame at most, however many changes there were.
        #[cxx_override]
        #[cxx_name = "updatePolish"]
        fn update_polish(self: Pin<&mut PianoRoll>);

        /// Shows the current state: the properties at once, the picture on
        /// the next frame.
        #[qinvokable]
        fn refresh(self: Pin<&mut PianoRoll>);

        #[qinvokable]
        fn press(self: Pin<&mut PianoRoll>, x: f64, y: f64, button: i32, modifiers: i32);
        #[qinvokable]
        fn motion(self: Pin<&mut PianoRoll>, x: f64, y: f64, modifiers: i32);
        #[qinvokable]
        fn release(self: Pin<&mut PianoRoll>, x: f64, y: f64, modifiers: i32);
        #[qinvokable]
        fn double_click(self: Pin<&mut PianoRoll>, x: f64, y: f64, modifiers: i32);
        #[qinvokable]
        fn cancel_drag(self: Pin<&mut PianoRoll>);
        /// A finger came down at (x, y). What a finger means from here
        /// to its lift is `daw_arrange::TouchSequence`'s to say.
        /// `drag_distance` is how far the toolkit lets a held finger
        /// slide, in pixels, on a screen with this many pixels to the
        /// millimetre.
        #[qinvokable]
        fn touch_press(
            self: Pin<&mut PianoRoll>,
            x: f64,
            y: f64,
            button: i32,
            modifiers: i32,
            drag_distance: f64,
            pixels_per_millimetre: f64,
        );
        /// The finger slid to (x, y). The finger the touch began with is
        /// at (finger_x, finger_y) while it is `tracked`.
        #[qinvokable]
        fn touch_move(
            self: Pin<&mut PianoRoll>,
            x: f64,
            y: f64,
            modifiers: i32,
            tracked: bool,
            finger_x: f64,
            finger_y: f64,
        );
        /// The finger lifted at (x, y).
        #[qinvokable]
        fn touch_release(self: Pin<&mut PianoRoll>, x: f64, y: f64, modifiers: i32);
        /// The finger stayed put for a long press (the timer that runs
        /// while `touchHolding`).
        #[qinvokable]
        fn touch_held(self: Pin<&mut PianoRoll>);
        /// The press was the second of a double tap.
        #[qinvokable]
        fn touch_double_tap(self: Pin<&mut PianoRoll>);
        /// The pointer was taken away, as a finger is by a second one: a
        /// finger's touch or a mouse's drag is called off.
        #[qinvokable]
        fn touch_cancel(self: Pin<&mut PianoRoll>);
        #[qinvokable]
        fn hover(self: Pin<&mut PianoRoll>, x: f64, y: f64);
        #[qinvokable]
        fn wheel(self: Pin<&mut PianoRoll>, x: f64, y: f64, dx: f64, dy: f64, modifiers: i32);
        #[qinvokable]
        fn pinch(self: Pin<&mut PianoRoll>, scale: f64, x: f64, y: f64);
        /// A step of a middle-button drag begun at (x, y): pans by
        /// (dx, dy), or zooms about (x, y) with `zoom`.
        #[qinvokable]
        fn drag_view(self: Pin<&mut PianoRoll>, x: f64, y: f64, dx: f64, dy: f64, zoom: bool);
        /// A pinch by fingers `dx`, `dy` apart, which zooms each axis by
        /// how far the fingers lie along it.
        #[qinvokable]
        fn pinch_along(self: Pin<&mut PianoRoll>, scale: f64, dx: f64, dy: f64, x: f64, y: f64);
        /// A finger is pointing from now on, on a screen with this many
        /// pixels to the millimetre: small things are taken from further
        /// away (see `daw_arrange::Reach`).
        #[qinvokable]
        fn finger_reach(self: Pin<&mut PianoRoll>, pixels_per_millimetre: f64);
        /// A mouse is pointing from now on.
        #[qinvokable]
        fn mouse_reach(self: Pin<&mut PianoRoll>);
        /// Whether a one-finger touch drag from here should scroll the view
        /// instead of editing (see `PianoRoll::touch_pans`), for the touch
        /// test to choose its spots by.
        #[qinvokable]
        fn touch_pans(self: &PianoRoll, x: f64, y: f64) -> bool;
        #[qinvokable]
        fn scroll_to(self: Pin<&mut PianoRoll>, x: f64, y: f64);

        /// Editing actions on the selection.
        #[qinvokable]
        fn quantize(self: Pin<&mut PianoRoll>, strength: f64, ends: bool);
        #[qinvokable]
        fn transpose(self: Pin<&mut PianoRoll>, semitones: i32);
        #[qinvokable]
        fn nudge(self: Pin<&mut PianoRoll>, steps: i32);
        #[qinvokable]
        fn set_velocity(self: Pin<&mut PianoRoll>, velocity: f64);
        #[qinvokable]
        fn scale_velocity(self: Pin<&mut PianoRoll>, factor: f64);
        #[qinvokable]
        fn legato(self: Pin<&mut PianoRoll>);
        #[qinvokable]
        fn glue(self: Pin<&mut PianoRoll>);
        #[qinvokable]
        fn fix_overlaps(self: Pin<&mut PianoRoll>);
        #[qinvokable]
        fn humanize(self: Pin<&mut PianoRoll>);
        #[qinvokable]
        fn reverse(self: Pin<&mut PianoRoll>);
        /// Mutes the selected notes, or lets them play again when all of
        /// them are muted.
        #[qinvokable]
        fn toggle_mute(self: Pin<&mut PianoRoll>);
        #[qinvokable]
        fn duplicate(self: Pin<&mut PianoRoll>);
        /// Copies the selected automation points, or else the selected
        /// notes with their instruments, to the clipboard.
        #[qinvokable]
        fn copy(self: Pin<&mut PianoRoll>);
        /// Copies them and deletes them.
        #[qinvokable]
        fn cut(self: Pin<&mut PianoRoll>);
        /// Pastes at the playhead: notes of one instrument onto the
        /// current one, notes of several each onto its own, points on the
        /// lane last worked on. `Project.status` says why not, if it
        /// could not.
        #[qinvokable]
        fn paste(self: Pin<&mut PianoRoll>);

        /// Pastes at (x, y), where a menu was opened, whatever the pointer
        /// is over by now; (-1, -1) pastes at the playhead.
        #[qinvokable]
        #[cxx_name = "pasteAt"]
        fn paste_at(self: Pin<&mut PianoRoll>, x: f64, y: f64);

        /// Pastes with the pitches moved to the pointer's row.
        #[qinvokable]
        #[cxx_name = "pasteToRow"]
        fn paste_to_row(self: Pin<&mut PianoRoll>);
        #[qinvokable]
        fn delete_selection(self: Pin<&mut PianoRoll>);
        #[qinvokable]
        fn split_at_playhead(self: Pin<&mut PianoRoll>);
        #[qinvokable]
        fn select_all(self: Pin<&mut PianoRoll>);
        #[qinvokable]
        fn zoom(self: Pin<&mut PianoRoll>, factor: f64);
        /// How the notes of the instrument track in row `row` show, a
        /// `NoteView`.
        #[qinvokable]
        fn note_view(self: &PianoRoll, row: i32) -> i32;
        #[qinvokable]
        fn set_note_view(self: Pin<&mut PianoRoll>, row: i32, view: NoteView);
        /// How the instrument in row `row` is set to show, whatever is in
        /// focus; as `note_view`.
        #[qinvokable]
        fn note_setting(self: &PianoRoll, row: i32) -> i32;
        /// Brings the notes of the instrument in row `row` back in full,
        /// however they came to be faded.
        #[qinvokable]
        fn show_notes_of(self: Pin<&mut PianoRoll>, row: i32);
        /// Whether the instrument in row `row` is in focus: while any are,
        /// the others show faded.
        #[qinvokable]
        fn is_focused(self: &PianoRoll, row: i32) -> bool;
        /// Puts the instrument in row `row` in focus, or takes it out.
        #[qinvokable]
        fn toggle_focus(self: Pin<&mut PianoRoll>, row: i32);
        /// A click on the eye of the instrument in row `row`: normal,
        /// faded, in focus and round again.
        #[qinvokable]
        fn cycle_note_view(self: Pin<&mut PianoRoll>, row: i32);
        /// The row of the faded instrument whose note is at a point where
        /// no shown note is, or -1: what the menu there offers to show.
        #[qinvokable]
        fn faded_row_at(self: &PianoRoll, x: f64, y: f64) -> i32;
        /// Selects the looped stretch of time and its notes.
        #[qinvokable]
        fn select_loop_range(self: Pin<&mut PianoRoll>);
        /// Gives the selected automation points an `Automation.PointShape`
        /// (an int here: the enum's type belongs to `Automation`).
        #[qinvokable]
        fn set_point_shape(self: Pin<&mut PianoRoll>, shape: i32);
        /// Deletes the selected automation points (never notes).
        #[qinvokable]
        fn delete_points(self: Pin<&mut PianoRoll>);

        /// Begins typing lyrics at the first selected note.
        #[qinvokable]
        fn edit_lyrics(self: Pin<&mut PianoRoll>);
        /// A key pressed in a lyric field while the fields hold `text`
        /// and `ipa`; `repeating` is whether it is held down. False
        /// when the key is the field's own.
        #[qinvokable]
        fn lyric_key(
            self: Pin<&mut PianoRoll>,
            text: &QString,
            ipa: &QString,
            key: LyricKey,
            repeating: bool,
        ) -> bool;
        /// How much text a lyric field takes, as a text field counts it.
        #[qinvokable]
        fn lyric_room(self: &PianoRoll) -> i32;
        /// The sounds offered for picking by the IPA field: a row to
        /// each entry, its sounds parted by single spaces (no sound's
        /// spelling has one).
        #[qinvokable]
        fn ipa_palette(self: &PianoRoll) -> QStringList;
        /// How many syllables `text` has for Lyrics from Text.
        #[qinvokable]
        fn verse_syllables(self: &PianoRoll, text: &QString) -> i32;
        /// How many notes the selection has for them.
        #[qinvokable]
        fn verse_stops(self: &PianoRoll) -> i32;
        /// Spreads `text` over the selected notes as their spelling.
        #[qinvokable]
        fn lyrics_from_text(self: Pin<&mut PianoRoll>, text: &QString);

        /// Asks for the menu a right click on the selection would open,
        /// at `x`, `y`: the Menu key's, which has no place on the grid.
        #[qinvokable]
        fn menu_key(self: Pin<&mut PianoRoll>, x: f64, y: f64);

        /// The menu of the notes was asked for: `by_pointer` where the
        /// pointer is, otherwise by the Menu key.
        #[qsignal]
        fn note_menu_requested(self: Pin<&mut PianoRoll>, x: f64, y: f64, by_pointer: bool);
        /// The menu of an automation lane was asked for; `shape` is the
        /// `Automation.PointShape` of the selected points when it is
        /// about them, or -1.
        #[qsignal]
        fn point_menu_requested(self: Pin<&mut PianoRoll>, x: f64, y: f64, shape: i32);
    }

    unsafe extern "RustQt" {
        #[inherit]
        fn update(self: Pin<&mut PianoRoll>);
        #[inherit]
        fn polish(self: Pin<&mut PianoRoll>);
        /// The item was shown or hidden (itself or with what holds it).
        #[inherit]
        #[qsignal]
        #[cxx_name = "visibleChanged"]
        fn visible_changed(self: Pin<&mut PianoRoll>);
        #[inherit]
        #[cxx_name = "isVisible"]
        fn is_visible(self: &PianoRoll) -> bool;
        #[inherit]
        fn width(self: &PianoRoll) -> f64;
        #[inherit]
        fn height(self: &PianoRoll) -> f64;
    }

    impl cxx_qt::Constructor<()> for PianoRoll {}
}

pub struct PianoRollRust {
    background_color: QColor,
    alternate_background_color: QColor,
    text_color: QColor,
    disabled_text_color: QColor,
    highlight_color: QColor,
    highlighted_text_color: QColor,
    negative_color: QColor,
    ruler_height: f64,
    keyboard_width: f64,
    velocity_height: f64,
    lanes_shown: bool,
    lane_height: f64,
    flat_note_names: bool,
    lanes_height: f64,
    track_index: i32,
    lane_count: i32,
    lanes: QList<QVariant>,
    /// What `lanes` was made from.
    lane_rows: Vec<HeaderRow>,
    /// The view revision and track row `lane_rows` were read at: they are
    /// read again only when either moves, not on every playing frame.
    lanes_at: Option<(u64, Option<usize>)>,
    scroll_x: f64,
    scroll_y: f64,
    content_height: f64,
    has_instrument: bool,
    instrument_name: QString,
    selection_muted: bool,
    hover_instrument: QString,
    has_selection: bool,
    lyrics_shown: bool,
    typing_lyrics: bool,
    lyric_fields_width: f64,
    lyric_fields_height: f64,
    lyric_x: f64,
    lyric_y: f64,
    lyric_palette_width: f64,
    lyric_palette_height: f64,
    lyric_palette_x: f64,
    lyric_palette_y: f64,
    lyric_surround_x: f64,
    lyric_surround_y: f64,
    lyric_surround_width: f64,
    lyric_surround_height: f64,
    lyric_text: QString,
    lyric_ipa: QString,
    lyric_in_ipa: bool,
    lyric_selected: bool,
    lyric_stop: i32,
    /// The arrival (`LyricField::arrival`) the fields were last started
    /// from, while lyrics are typed.
    lyric_arrival: Option<u32>,
    has_clipboard: bool,
    has_points: bool,
    cursor_shape: i32,
    scene: DisplayList,
    last_press: (f64, f64),
    /// The finger that is down, if one is.
    touch: TouchSequence,
    touch_holding: bool,
}

impl Default for PianoRollRust {
    fn default() -> Self {
        let p = daw_arrange::Palette::default();
        let d = daw_pianoroll::PianoRoll::new();
        Self {
            background_color: to_qcolor(p.background),
            alternate_background_color: to_qcolor(p.alternate_background),
            text_color: to_qcolor(p.text),
            disabled_text_color: to_qcolor(p.disabled_text),
            highlight_color: to_qcolor(p.highlight),
            highlighted_text_color: to_qcolor(p.highlighted_text),
            negative_color: to_qcolor(p.negative),
            ruler_height: d.ruler_height,
            keyboard_width: d.keyboard_width,
            velocity_height: d.velocity_height,
            lanes_shown: d.lanes_shown,
            lane_height: d.lane_height,
            flat_note_names: d.accidentals == Accidentals::Flats,
            lanes_height: 0.0,
            track_index: -1,
            lane_count: 0,
            lanes: QList::default(),
            lane_rows: Vec::new(),
            lanes_at: None,
            scroll_x: 0.0,
            scroll_y: 0.0,
            content_height: 0.0,
            has_instrument: false,
            instrument_name: QString::default(),
            selection_muted: false,
            hover_instrument: QString::default(),
            has_selection: false,
            lyrics_shown: true,
            typing_lyrics: false,
            lyric_fields_width: 0.0,
            lyric_fields_height: 0.0,
            lyric_x: 0.0,
            lyric_y: 0.0,
            lyric_palette_width: 0.0,
            lyric_palette_height: 0.0,
            lyric_palette_x: 0.0,
            lyric_palette_y: 0.0,
            lyric_surround_x: 0.0,
            lyric_surround_y: 0.0,
            lyric_surround_width: 0.0,
            lyric_surround_height: 0.0,
            lyric_text: QString::default(),
            lyric_ipa: QString::default(),
            lyric_in_ipa: false,
            lyric_selected: false,
            lyric_stop: 0,
            lyric_arrival: None,
            has_clipboard: false,
            has_points: false,
            cursor_shape: 0,
            scene: DisplayList::default(),
            last_press: (0.0, 0.0),
            touch: TouchSequence::default(),
            touch_holding: false,
        }
    }
}

impl cxx_qt::Constructor<()> for qobject::PianoRoll {
    type NewArguments = ();
    type BaseArguments = ();
    type InitializeArguments = ();

    fn route_arguments(_: ()) -> ((), (), ()) {
        ((), (), ())
    }

    fn new(_: ()) -> PianoRollRust {
        PianoRollRust::default()
    }

    fn initialize(self: Pin<&mut Self>, _: ()) {
        // A hidden item keeps a stale picture (see `update_polish`): draw
        // it afresh when the item shows again.
        self.on_visible_changed(|item| item.polish()).release();
    }
}

impl TouchView for qobject::PianoRoll {
    type Surface = Roll;

    fn touch_sequence(self: Pin<&mut Self>) -> &mut TouchSequence {
        &mut self.rust_mut().get_mut().touch
    }

    fn pressed_at(mut self: Pin<&mut Self>, x: f64, y: f64) {
        self.as_mut().rust_mut().last_press = (x, y);
    }

    fn take_input(self: Pin<&mut Self>, input: Input) {
        self.input(input);
    }

    fn set_holding(self: Pin<&mut Self>, on: bool) {
        self.set_touch_holding(on);
    }
}

impl qobject::PianoRoll {
    /// # Safety
    /// Called by Qt with a valid painter for the duration of the call.
    unsafe fn paint(self: Pin<&mut Self>, painter: *mut cxx_qt_lib::QPainter) {
        // SAFETY: Qt passes a live, active painter.
        unsafe { self.scene.paint(painter) };
    }

    fn refresh(mut self: Pin<&mut Self>) {
        // What the properties show, read while the state is borrowed.
        struct Shown {
            scroll_x: f64,
            scroll_y: f64,
            content_height: f64,
            instrument_name: Option<String>,
            selection_muted: bool,
            has_selection: bool,
            lyric_field: Option<LyricField>,
            has_clipboard: bool,
            has_points: bool,
            lanes_height: f64,
            track_index: i32,
            lane_count: i32,
            /// The lane rows, when something they show may have changed.
            lanes: Option<Vec<HeaderRow>>,
            lanes_at: (u64, Option<usize>),
        }
        let (w, h) = (self.width(), self.height());
        let palette = paint::theme_palette!(self);
        let (rh, kw, vh) = (self.ruler_height, self.keyboard_width, self.velocity_height);
        let (lanes_shown, lh) = (self.lanes_shown, self.lane_height);
        let lyrics_shown = self.lyrics_shown;
        let lyric_fields = (self.lyric_fields_width, self.lyric_fields_height);
        let lyric_palette = (self.lyric_palette_width, self.lyric_palette_height);
        let lyric_surround = daw_arrange::Rect::new(
            self.lyric_surround_x,
            self.lyric_surround_y,
            self.lyric_surround_width,
            self.lyric_surround_height,
        );
        let accidentals = if self.flat_note_names {
            Accidentals::Flats
        } else {
            Accidentals::Sharps
        };
        let lanes_seen = self.lanes_at;
        let shown = state::with(|s| {
            s.piano.palette = palette;
            s.piano.ruler_height = rh;
            s.piano.keyboard_width = kw;
            s.piano.velocity_height = vh;
            s.piano.lanes_shown = lanes_shown;
            s.piano.lane_height = lh;
            s.piano.lyrics_shown = lyrics_shown;
            s.piano.lyric_fields = lyric_fields;
            s.piano.lyric_palette = lyric_palette;
            s.piano.lyric_surround = lyric_surround;
            s.piano.accidentals = accidentals;
            s.piano.resize(w, h);
            s.prepare_notes_view();
            let p = &s.piano;
            let project = s.doc.project();
            let row = p.track_row(project);
            let lanes_at = (s.view_revision, row);
            Shown {
                scroll_x: p.view.scroll_x,
                scroll_y: p.scroll_y,
                content_height: 128.0 * p.key_height,
                instrument_name: p.instrument_name(project),
                selection_muted: p.selection_muted(project) == Some(true),
                has_selection: !p.selection.is_empty(),
                lyric_field: p.lyric_field(project),
                has_clipboard: s.holds_clipboard(),
                has_points: p.lanes.points_selected(project),
                lanes_height: p.lanes_height(),
                track_index: row.map_or(-1, |i| i as i32),
                lane_count: p.lane_count() as i32,
                lanes: (lanes_seen != Some(lanes_at)).then(|| {
                    let track = p.track(project);
                    track.map(|t| s.lane_rows(t)).unwrap_or_default()
                }),
                lanes_at,
            }
        });
        self.as_mut().set_scroll_x(shown.scroll_x);
        self.as_mut().set_scroll_y(shown.scroll_y);
        self.as_mut().set_content_height(shown.content_height);
        self.as_mut()
            .set_has_instrument(shown.instrument_name.is_some());
        self.as_mut().set_instrument_name(QString::from(
            shown.instrument_name.as_deref().unwrap_or_default(),
        ));
        self.as_mut().set_selection_muted(shown.selection_muted);
        self.as_mut().set_has_selection(shown.has_selection);
        self.as_mut().show_lyric_field(shown.lyric_field);
        self.as_mut().set_has_clipboard(shown.has_clipboard);
        self.as_mut().set_has_points(shown.has_points);
        self.as_mut().set_lanes_height(shown.lanes_height);
        self.as_mut().set_track_index(shown.track_index);
        self.as_mut().set_lane_count(shown.lane_count);
        if let Some(lanes) = shown.lanes {
            self.as_mut().rust_mut().lanes_at = Some(shown.lanes_at);
            if lanes != self.lane_rows {
                self.as_mut().set_lanes(row_list(&lanes));
                self.as_mut().rust_mut().lane_rows = lanes;
            }
        }
        self.as_mut().rust_mut().scene.invalidate();
        self.polish();
    }

    fn update_polish(mut self: Pin<&mut Self>) {
        if !self.scene.wants_scene(self.is_visible()) {
            return;
        }
        let scene =
            state::with(|s| s.with_view(|p: &mut Roll, doc, env| p.scene(doc.project(), env)));
        self.as_mut().rust_mut().scene.store(scene);
        self.update();
    }

    /// Shows the fields of the note lyrics are typed on, or none.
    fn show_lyric_field(mut self: Pin<&mut Self>, field: Option<LyricField>) {
        let arrival = field.as_ref().map(|f| f.arrival);
        if let Some(field) = field {
            self.as_mut().set_lyric_x(field.place.x);
            self.as_mut().set_lyric_y(field.place.y);
            self.as_mut().set_lyric_palette_x(field.palette.x);
            self.as_mut().set_lyric_palette_y(field.palette.y);
            if self.lyric_arrival != arrival {
                self.as_mut().set_lyric_text(QString::from(&field.text));
                self.as_mut().set_lyric_ipa(QString::from(&field.ipa));
                self.as_mut()
                    .set_lyric_in_ipa(field.begins == Begins::InIpa);
                self.as_mut()
                    .set_lyric_selected(field.caret == Caret::Selected);
                let stop = self.lyric_stop.wrapping_add(1);
                self.as_mut().set_lyric_stop(stop);
            }
        }
        self.as_mut().rust_mut().lyric_arrival = arrival;
        self.as_mut().set_typing_lyrics(arrival.is_some());
    }

    fn edit_lyrics(mut self: Pin<&mut Self>) {
        // Begun anew on the stop it is on already, the fields start anew.
        self.as_mut().rust_mut().lyric_arrival = None;
        self.act(|s| s.piano.edit_lyrics(&mut s.doc));
    }

    fn lyric_key(
        self: Pin<&mut Self>,
        text: &QString,
        ipa: &QString,
        key: qobject::LyricKey,
        repeating: bool,
    ) -> bool {
        let Some(key) = lyric_key(key, repeating) else {
            return false;
        };
        let (text, ipa) = (text.to_string(), ipa.to_string());
        let out = state::with(|s| s.piano.lyric_key(&mut s.doc, &text, &ipa, key));
        let Some(out) = out else {
            return false;
        };
        self.after(out);
        true
    }

    fn lyric_room(&self) -> i32 {
        LYRIC_FIELD_ROOM as i32
    }

    fn ipa_palette(&self) -> QStringList {
        let rows = daw_frontend::ipa_palette::rows();
        string_list(rows.iter().map(|row| row.join(" ")))
    }

    fn verse_syllables(&self, text: &QString) -> i32 {
        daw_pianoroll::syllables(&text.to_string()).len() as i32
    }

    fn verse_stops(&self) -> i32 {
        state::with(|s| s.piano.verse_stops(s.doc.project()) as i32)
    }

    fn lyrics_from_text(self: Pin<&mut Self>, text: &QString) {
        let text = text.to_string();
        self.act(|s| s.piano.lyrics_from_text(&mut s.doc, &text));
    }

    /// Applies an outcome, then redraws and tells QML.
    fn after(mut self: Pin<&mut Self>, out: daw_arrange::Outcome) {
        let any = out.document || out.view || out.locate.is_some() || out.set_loop.is_some();
        let menu = state::with(|s| {
            s.apply(out);
            s.sync_audition();
            s.piano.take_menu_request()
        });
        if any {
            self.as_mut().refresh();
        }
        if let Some(menu) = menu {
            let (x, y) = self.rust().last_press;
            self.open_menu(menu, x, y, true);
        }
    }

    /// Has QML open `menu` at `x`, `y`.
    fn open_menu(self: Pin<&mut Self>, menu: Menu, x: f64, y: f64, by_pointer: bool) {
        match menu {
            Menu::Notes => self.note_menu_requested(x, y, by_pointer),
            Menu::Points(shape) => self.point_menu_requested(x, y, shape.map_or(-1, shape_index)),
        }
    }

    fn menu_key(self: Pin<&mut Self>, x: f64, y: f64) {
        let menu = state::with(|s| s.piano.selection_menu(s.doc.project()));
        self.open_menu(menu, x, y, false);
    }

    /// Hands pointer input to the piano roll and shows what came of it.
    fn input(self: Pin<&mut Self>, input: Input) {
        self.after(route::<Roll>(input));
    }

    fn press(mut self: Pin<&mut Self>, x: f64, y: f64, button: i32, modifiers: i32) {
        self.as_mut().rust_mut().last_press = (x, y);
        self.input(Input::Press(pointer(x, y, button, modifiers)));
    }

    fn motion(self: Pin<&mut Self>, x: f64, y: f64, modifiers: i32) {
        self.input(Input::Motion(pointer(x, y, 1, modifiers)));
    }

    fn release(self: Pin<&mut Self>, x: f64, y: f64, modifiers: i32) {
        self.input(Input::Release(pointer(x, y, 1, modifiers)));
    }

    fn double_click(self: Pin<&mut Self>, x: f64, y: f64, modifiers: i32) {
        self.input(Input::DoubleClick(pointer(x, y, 1, modifiers)));
    }

    fn cancel_drag(self: Pin<&mut Self>) {
        self.input(Input::Cancel);
    }

    fn touch_press(
        self: Pin<&mut Self>,
        x: f64,
        y: f64,
        button: i32,
        modifiers: i32,
        drag_distance: f64,
        pixels_per_millimetre: f64,
    ) {
        let p = pointer(x, y, button, modifiers);
        self.finger_down(p, drag_distance, pixels_per_millimetre);
    }

    fn touch_move(
        self: Pin<&mut Self>,
        x: f64,
        y: f64,
        modifiers: i32,
        tracked: bool,
        finger_x: f64,
        finger_y: f64,
    ) {
        let finger = tracked.then_some((finger_x, finger_y));
        self.finger_slid(pointer(x, y, 1, modifiers), finger);
    }

    fn touch_release(self: Pin<&mut Self>, x: f64, y: f64, modifiers: i32) {
        self.finger_up(pointer(x, y, 1, modifiers));
    }

    fn touch_held(self: Pin<&mut Self>) {
        self.finger_held();
    }

    fn touch_double_tap(self: Pin<&mut Self>) {
        self.second_tap();
    }

    fn touch_cancel(self: Pin<&mut Self>) {
        self.pointer_gone();
    }

    fn hover(mut self: Pin<&mut Self>, x: f64, y: f64) {
        state::with(|s| s.piano.pointer = on_item(x, y));
        let (c, instrument) = state::with(|s| {
            let project = s.doc.project();
            let instrument = s.piano.instrument_at(project, x, y);
            let name = instrument.and_then(|id| project.track(id).map(|t| t.name.clone()));
            (s.piano.cursor(project, x, y), name)
        });
        self.as_mut().set_cursor_shape(cursor_shape(c));
        self.as_mut()
            .set_hover_instrument(QString::from(instrument.as_deref().unwrap_or_default()));
    }

    fn note_view(&self, row: i32) -> i32 {
        state::with(|s| {
            view_number(
                s.track_in_row(row)
                    .map(|t| s.piano.note_view(t))
                    .unwrap_or_default(),
            )
        })
    }

    fn note_setting(&self, row: i32) -> i32 {
        state::with(|s| {
            view_number(
                s.track_in_row(row)
                    .map(|t| s.piano.view_settings().set_view_of(t))
                    .unwrap_or_default(),
            )
        })
    }

    fn is_focused(&self, row: i32) -> bool {
        state::with(|s| {
            s.track_in_row(row)
                .is_some_and(|t| s.piano.view_settings().is_focused(t))
        })
    }

    fn set_note_view(self: Pin<&mut Self>, row: i32, view: qobject::NoteView) {
        let Some(view) = note_view(view) else {
            return;
        };
        state::with(|s| {
            if let Some(track) = s.track_in_row(row) {
                s.set_note_view(track, view);
            }
        });
        self.refresh();
    }

    fn toggle_focus(self: Pin<&mut Self>, row: i32) {
        state::with(|s| {
            if let Some(track) = s.track_in_row(row) {
                s.toggle_focus_on(track);
            }
        });
        self.refresh();
    }

    fn show_notes_of(self: Pin<&mut Self>, row: i32) {
        state::with(|s| {
            if let Some(track) = s.track_in_row(row) {
                s.show_notes_of(track);
            }
        });
        self.refresh();
    }

    fn cycle_note_view(self: Pin<&mut Self>, row: i32) {
        state::with(|s| {
            if let Some(track) = s.track_in_row(row) {
                s.cycle_note_view(track);
            }
        });
        self.refresh();
    }

    fn faded_row_at(&self, x: f64, y: f64) -> i32 {
        state::with(|s| {
            let project = s.doc.project();
            let faded = s.piano.faded_at(project, x, y);
            let row = faded.and_then(|id| project.tracks.iter().position(|t| t.id == id));
            row.map_or(-1, |row| row as i32)
        })
    }

    fn select_loop_range(self: Pin<&mut Self>) {
        state::with(|s| s.select_loop_range(Page::Notes));
        self.refresh();
    }

    fn wheel(self: Pin<&mut Self>, x: f64, y: f64, dx: f64, dy: f64, modifiers: i32) {
        let at = pointer(x, y, 0, modifiers);
        self.input(Input::Wheel { at, dx, dy });
    }

    fn touch_pans(&self, x: f64, y: f64) -> bool {
        paint::touch_pans::<Roll>(x, y)
    }

    fn pinch(self: Pin<&mut Self>, scale: f64, x: f64, y: f64) {
        self.input(Input::Pinch { scale, x, y });
    }

    fn drag_view(self: Pin<&mut Self>, x: f64, y: f64, dx: f64, dy: f64, zoom: bool) {
        let out = state::with(|s| s.piano.drag_view(x, y, dx, dy, zoom));
        self.after(out);
    }

    fn pinch_along(self: Pin<&mut Self>, scale: f64, dx: f64, dy: f64, x: f64, y: f64) {
        let out = state::with(|s| s.piano.pinch_along(scale, dx, dy, x, y));
        self.after(out);
    }

    fn finger_reach(self: Pin<&mut Self>, pixels_per_millimetre: f64) {
        paint::set_reach::<Roll>(Some(pixels_per_millimetre));
    }

    fn mouse_reach(self: Pin<&mut Self>) {
        paint::set_reach::<Roll>(None);
    }

    fn scroll_to(self: Pin<&mut Self>, x: f64, y: f64) {
        paint::scroll_to::<Roll>(x, y);
        self.refresh();
    }

    fn act(self: Pin<&mut Self>, f: impl FnOnce(&mut state::AppState) -> daw_arrange::Outcome) {
        let out = state::with(f);
        self.after(out);
    }

    fn quantize(self: Pin<&mut Self>, strength: f64, ends: bool) {
        let q = Quantize {
            strength,
            ends: if ends {
                QuantizeEnds::Snap
            } else {
                QuantizeEnds::KeepLength
            },
        };
        self.act(|s| s.piano.quantize(&mut s.doc, q));
    }

    fn transpose(self: Pin<&mut Self>, semitones: i32) {
        self.act(|s| s.piano.transpose(&mut s.doc, semitones));
    }

    fn nudge(self: Pin<&mut Self>, steps: i32) {
        self.act(|s| s.piano.nudge(&mut s.doc, steps));
    }

    fn toggle_mute(self: Pin<&mut Self>) {
        self.act(|s| s.piano.toggle_mute(&mut s.doc));
    }

    fn set_velocity(self: Pin<&mut Self>, velocity: f64) {
        self.act(|s| s.piano.set_velocity(&mut s.doc, velocity));
    }

    fn scale_velocity(self: Pin<&mut Self>, factor: f64) {
        self.act(|s| s.piano.scale_velocity(&mut s.doc, factor));
    }

    fn legato(self: Pin<&mut Self>) {
        self.act(|s| s.piano.legato(&mut s.doc));
    }

    fn glue(self: Pin<&mut Self>) {
        self.act(|s| s.piano.glue(&mut s.doc));
    }

    fn fix_overlaps(self: Pin<&mut Self>) {
        self.act(|s| s.piano.fix_overlaps(&mut s.doc));
    }

    fn humanize(self: Pin<&mut Self>) {
        self.act(AppState::humanize_notes);
    }

    fn reverse(self: Pin<&mut Self>) {
        self.act(|s| s.piano.reverse(&mut s.doc));
    }

    fn copy(self: Pin<&mut Self>) {
        clipboard::copy(Page::Notes);
        self.shown_again();
    }

    fn cut(self: Pin<&mut Self>) {
        clipboard::cut(Page::Notes);
        self.shown_again();
    }

    fn paste_at(self: Pin<&mut Self>, x: f64, y: f64) {
        state::with(|s| s.paste_at(Page::Notes, on_item(x, y)));
        self.shown_again();
    }

    fn paste_to_row(self: Pin<&mut Self>) {
        state::with(|s| s.paste_to_row());
        self.shown_again();
    }

    fn paste(self: Pin<&mut Self>) {
        clipboard::paste(Page::Notes);
        self.shown_again();
    }

    /// Redraws after an edit that applied its own outcome.
    fn shown_again(self: Pin<&mut Self>) {
        self.after(daw_arrange::Outcome {
            view: true,
            ..Default::default()
        });
    }

    fn duplicate(self: Pin<&mut Self>) {
        self.act(|s| s.piano.duplicate(&mut s.doc));
    }

    fn delete_selection(self: Pin<&mut Self>) {
        self.act(|s| s.piano.delete_selection(&mut s.doc));
    }

    fn split_at_playhead(self: Pin<&mut Self>) {
        self.act(|s| {
            let at = s.playhead();
            s.piano.split_at(&mut s.doc, at)
        });
    }

    fn select_all(self: Pin<&mut Self>) {
        self.act(|s| s.piano.select_all(&mut s.doc));
    }

    fn set_point_shape(self: Pin<&mut Self>, i: i32) {
        let to = shape(PointShape { repr: i });
        self.act(|s| s.piano.set_point_shape(&mut s.doc, to));
    }

    fn delete_points(self: Pin<&mut Self>) {
        self.act(|s| s.piano.delete_points(&mut s.doc));
    }

    fn zoom(self: Pin<&mut Self>, factor: f64) {
        self.act(|s| {
            s.zoom(Page::Notes, factor);
            daw_arrange::Outcome {
                view: true,
                ..Default::default()
            }
        });
    }
}

/// A point of the item as QML gives it: off the item, `x` or `y` is
/// negative.
fn on_item(x: f64, y: f64) -> Option<(f64, f64)> {
    (x >= 0.0 && y >= 0.0).then_some((x, y))
}

/// A view as QML's `PianoRoll.NoteView` value.
fn view_number(view: NoteView) -> i32 {
    use qobject::NoteView as Qml;
    match view {
        NoteView::Shown => Qml::NotesShown,
        NoteView::Faded => Qml::NotesFaded,
        NoteView::Hidden => Qml::NotesHidden,
    }
    .repr
}

/// The key QML's `PianoRoll.LyricKey` names, if it names one.
fn lyric_key(key: qobject::LyricKey, repeating: bool) -> Option<LyricKey> {
    use qobject::LyricKey as Qml;
    match key {
        Qml::LyricSpace => Some(LyricKey::Space),
        Qml::LyricHyphen => Some(LyricKey::Hyphen),
        Qml::LyricBackspace => Some(LyricKey::Backspace { repeating }),
        Qml::LyricEnter => Some(LyricKey::Enter),
        Qml::LyricEscape => Some(LyricKey::Escape),
        _ => None,
    }
}

/// The view QML's `PianoRoll.NoteView` names, if it names one.
fn note_view(view: qobject::NoteView) -> Option<NoteView> {
    use qobject::NoteView as Qml;
    match view {
        Qml::NotesShown => Some(NoteView::Shown),
        Qml::NotesFaded => Some(NoteView::Faded),
        Qml::NotesHidden => Some(NoteView::Hidden),
        _ => None,
    }
}
