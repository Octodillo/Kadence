//! `ArrangeView`: the painted timeline, a custom QQuickPaintedItem. Input from QML handlers goes to
//! `daw_arrange::Arrange`; the display list it returns is flattened for the
//! C++ painter in `cpp/scenepainter.cpp`.
//!
//! The scene is built on the GUI thread (in the invokables). `paint` runs on
//! the render thread while the GUI thread waits, and only reads the copy
//! stored in this object.

use std::pin::Pin;
use std::time::Instant;

use cxx_qt::CxxQtType;
use cxx_qt_lib::{QColor, QList, QString, QUrl};
use daw_arrange::{Arrange, Input, Menu, Reach, TouchSequence};

use crate::automation_bridge::shape_index;
use crate::paint::{self, DisplayList, cursor_shape, pointer, route, to_qcolor};
use daw_frontend::message::{Context, Message};
use daw_frontend::state;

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
        include!("cxx-qt-lib/qurl.h");
        type QUrl = cxx_qt_lib::QUrl;
        include!("cxx-qt-lib/qlist.h");
        type QList_f64 = cxx_qt_lib::QList<f64>;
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
        /// Height of the bar ruler across the top.
        #[qproperty(f64, ruler_height)]
        #[qproperty(f64, track_height)]
        /// Height of one automation lane under a track; set from QML.
        #[qproperty(f64, lane_height)]
        /// Scroll offsets and content size, for scroll bars and the track
        /// header list.
        #[qproperty(f64, scroll_x)]
        #[qproperty(f64, scroll_y)]
        #[qproperty(f64, content_width)]
        #[qproperty(f64, content_height)]
        /// A Qt::CursorShape for the pointer's position.
        #[qproperty(i32, cursor_shape)]
        /// While the gain handle of a clip is dragged: true, with the
        /// clip's gain in dB, for QML to show by the pointer.
        #[qproperty(bool, gain_dragging)]
        #[qproperty(f64, dragged_gain)]
        /// A finger is down and held still where there is a context
        /// menu: QML's long-press timer runs, and calls `touchHeld`.
        #[qproperty(bool, touch_holding)]
        type ArrangeView = super::ArrangeViewRust;

        #[cxx_override]
        unsafe fn paint(self: Pin<&mut ArrangeView>, painter: *mut QPainter);
        /// Builds the picture, if it is stale and the view shows: once a
        /// frame at most, however many changes there were.
        #[cxx_override]
        #[cxx_name = "updatePolish"]
        fn update_polish(self: Pin<&mut ArrangeView>);

        /// Shows the current state: the properties at once, the picture on
        /// the next frame.
        #[qinvokable]
        fn refresh(self: Pin<&mut ArrangeView>);

        /// `button` and `modifiers` are Qt.MouseButton and
        /// Qt.KeyboardModifiers values.
        #[qinvokable]
        fn press(self: Pin<&mut ArrangeView>, x: f64, y: f64, button: i32, modifiers: i32);
        #[qinvokable]
        fn motion(self: Pin<&mut ArrangeView>, x: f64, y: f64, modifiers: i32);
        #[qinvokable]
        fn release(self: Pin<&mut ArrangeView>, x: f64, y: f64, modifiers: i32);
        #[qinvokable]
        fn double_click(self: Pin<&mut ArrangeView>, x: f64, y: f64, modifiers: i32);
        #[qinvokable]
        fn cancel_drag(self: Pin<&mut ArrangeView>);
        /// One finger on the view, from its press to its lift (see
        /// `daw_arrange::TouchSequence`, which says what each of these
        /// means for the view): it came down,
        /// where `drag_distance` is how far the toolkit lets a held
        /// finger slide, in pixels, on a screen with this many pixels to
        /// the millimetre,
        #[qinvokable]
        fn touch_press(
            self: Pin<&mut ArrangeView>,
            x: f64,
            y: f64,
            button: i32,
            modifiers: i32,
            drag_distance: f64,
            pixels_per_millimetre: f64,
        );
        /// slid to (x, y), while the finger the touch began with is at
        /// (finger_x, finger_y) if it is `tracked`,
        #[qinvokable]
        fn touch_move(
            self: Pin<&mut ArrangeView>,
            x: f64,
            y: f64,
            modifiers: i32,
            tracked: bool,
            finger_x: f64,
            finger_y: f64,
        );
        /// lifted,
        #[qinvokable]
        fn touch_release(self: Pin<&mut ArrangeView>, x: f64, y: f64, modifiers: i32);
        /// stayed put for a long press (while `touchHolding`),
        #[qinvokable]
        fn touch_held(self: Pin<&mut ArrangeView>);
        /// made the second press of a double tap,
        #[qinvokable]
        fn touch_double_tap(self: Pin<&mut ArrangeView>);
        /// or was taken away, as by a second finger. This also calls off
        /// a mouse's drag.
        #[qinvokable]
        fn touch_cancel(self: Pin<&mut ArrangeView>);
        /// The name for audio from a file without a name, in the user's
        /// language.
        #[qinvokable]
        fn set_default_names(self: Pin<&mut ArrangeView>, audio: &QString);
        #[qinvokable]
        fn hover(self: Pin<&mut ArrangeView>, x: f64, y: f64);
        /// Pixel deltas, positive when the content should move right/down.
        #[qinvokable]
        fn wheel(self: Pin<&mut ArrangeView>, x: f64, y: f64, dx: f64, dy: f64, modifiers: i32);
        #[qinvokable]
        fn pinch(self: Pin<&mut ArrangeView>, scale: f64, x: f64, y: f64);
        /// A finger is pointing from now on, on a screen with this many
        /// pixels to the millimetre: small things are taken from further
        /// away (see `daw_arrange::Reach`).
        #[qinvokable]
        fn finger_reach(self: Pin<&mut ArrangeView>, pixels_per_millimetre: f64);
        /// A mouse is pointing from now on.
        #[qinvokable]
        fn mouse_reach(self: Pin<&mut ArrangeView>);
        /// How far, in pixels, a fingertip may slide and still be tapping,
        /// on a screen with this many pixels to the millimetre.
        #[qinvokable]
        fn tap_slide(self: &ArrangeView, pixels_per_millimetre: f64) -> f64;
        /// Makes every track row `height` pixels tall (clamped), keeping
        /// the spot at view-y `anchor_y` in place: dragging a track
        /// header's lower edge, anchored at that row's top.
        #[qinvokable]
        fn resize_tracks(self: Pin<&mut ArrangeView>, height: f64, anchor_y: f64);
        /// The track height a new timeline starts with.
        #[qinvokable]
        fn default_track_height(self: &ArrangeView) -> f64;
        /// From the scroll bars.
        #[qinvokable]
        fn scroll_to(self: Pin<&mut ArrangeView>, x: f64, y: f64);
        /// Whether a one-finger touch drag from (x, y) scrolls the view
        /// instead of editing (see `Arrange::touch_pans`), for the touch
        /// test to choose its spots by.
        #[qinvokable]
        fn touch_pans(self: &ArrangeView, x: f64, y: f64) -> bool;
        /// What building the picture (`refresh`) and painting it cost since
        /// the last call, for `--benchmark`: [refresh milliseconds, refresh
        /// count, paint milliseconds, paint count]. Starts counting again.
        /// Paint is drawing into the item's image; uploading that to the
        /// GPU is not in it.
        #[qinvokable]
        fn take_costs(self: Pin<&mut ArrangeView>) -> QList_f64;
        /// Adds a dropped audio file at view position (x, y). Returns false
        /// if it could not; `Project.status` says why.
        #[qinvokable]
        fn drop_file(self: Pin<&mut ArrangeView>, url: &QUrl, x: f64, y: f64) -> bool;

        /// The height of track row `row`: the track and its shown lanes.
        #[qinvokable]
        fn row_height(self: &ArrangeView, row: i32) -> f64;
        /// The row a track header dragged to content-y `y` lands on.
        #[qinvokable]
        fn row_at_content(self: &ArrangeView, y: f64) -> i32;

        /// Asks for the menu a right click on the selection would open,
        /// at `x`, `y`: the Menu key's, which has no place on the
        /// timeline.
        #[qinvokable]
        fn menu_key(self: Pin<&mut ArrangeView>, x: f64, y: f64);

        /// The menu of the selected clips was asked for.
        #[qsignal]
        fn clip_menu_requested(self: Pin<&mut ArrangeView>, x: f64, y: f64);
        /// The menu of the timeline beside the clips was asked for.
        #[qsignal]
        fn timeline_menu_requested(self: Pin<&mut ArrangeView>, x: f64, y: f64);
        /// The menu of an automation lane was asked for; `shape` is the
        /// `Automation.PointShape` of the selected points when it is
        /// about them, or -1.
        #[qsignal]
        fn point_menu_requested(self: Pin<&mut ArrangeView>, x: f64, y: f64, shape: i32);
        /// An instrument's row was double-clicked: the piano roll shows
        /// its notes there, so show the roll.
        #[qsignal]
        fn notes_opened(self: Pin<&mut ArrangeView>);
    }

    unsafe extern "RustQt" {
        #[inherit]
        fn update(self: Pin<&mut ArrangeView>);
        #[inherit]
        fn polish(self: Pin<&mut ArrangeView>);
        /// The item was shown or hidden (itself or with what holds it).
        #[inherit]
        #[qsignal]
        #[cxx_name = "visibleChanged"]
        fn visible_changed(self: Pin<&mut ArrangeView>);
        #[inherit]
        #[cxx_name = "isVisible"]
        fn is_visible(self: &ArrangeView) -> bool;
        #[inherit]
        fn width(self: &ArrangeView) -> f64;
        #[inherit]
        fn height(self: &ArrangeView) -> f64;
    }

    impl cxx_qt::Constructor<()> for ArrangeView {}
}

pub struct ArrangeViewRust {
    background_color: QColor,
    alternate_background_color: QColor,
    text_color: QColor,
    disabled_text_color: QColor,
    highlight_color: QColor,
    highlighted_text_color: QColor,
    negative_color: QColor,
    ruler_height: f64,
    track_height: f64,
    lane_height: f64,
    scroll_x: f64,
    scroll_y: f64,
    content_width: f64,
    content_height: f64,
    cursor_shape: i32,
    gain_dragging: bool,
    dragged_gain: f64,
    scene: DisplayList,
    /// Where the last press was, for placing a context menu.
    last_press: (f64, f64),
    /// The finger that is down, if one is.
    touch: TouchSequence,
    touch_holding: bool,
    /// What refreshes and paints cost since `take_costs`.
    costs: Costs,
}

/// Time spent, and how many times, since it was last taken.
#[derive(Default, Clone, Copy)]
struct Costs {
    refresh_ms: f64,
    refreshes: u32,
    paint_ms: f64,
    paints: u32,
}

impl Default for ArrangeViewRust {
    fn default() -> Self {
        let p = daw_arrange::Palette::default();
        Self {
            background_color: to_qcolor(p.background),
            alternate_background_color: to_qcolor(p.alternate_background),
            text_color: to_qcolor(p.text),
            disabled_text_color: to_qcolor(p.disabled_text),
            highlight_color: to_qcolor(p.highlight),
            highlighted_text_color: to_qcolor(p.highlighted_text),
            negative_color: to_qcolor(p.negative),
            ruler_height: 24.0,
            track_height: 64.0,
            lane_height: 40.0,
            scroll_x: 0.0,
            scroll_y: 0.0,
            content_width: 0.0,
            content_height: 0.0,
            cursor_shape: 0,
            gain_dragging: false,
            dragged_gain: 0.0,
            scene: DisplayList::default(),
            last_press: (0.0, 0.0),
            touch: TouchSequence::default(),
            touch_holding: false,
            costs: Costs::default(),
        }
    }
}

impl cxx_qt::Constructor<()> for qobject::ArrangeView {
    type NewArguments = ();
    type BaseArguments = ();
    type InitializeArguments = ();

    fn route_arguments(_: ()) -> ((), (), ()) {
        ((), (), ())
    }

    fn new(_: ()) -> ArrangeViewRust {
        ArrangeViewRust::default()
    }

    fn initialize(self: Pin<&mut Self>, _: ()) {
        // A hidden item keeps a stale picture (see `update_polish`): draw
        // it afresh when the item shows again.
        self.on_visible_changed(|item| item.polish()).release();
    }
}

impl qobject::ArrangeView {
    /// # Safety
    /// Called by Qt with a valid painter for the duration of the call.
    unsafe fn paint(mut self: Pin<&mut Self>, painter: *mut cxx_qt_lib::QPainter) {
        let start = Instant::now();
        // SAFETY: Qt passes a live, active painter.
        if !unsafe { self.scene.paint(painter) } {
            return;
        }
        let costs = &mut self.as_mut().rust_mut().costs;
        costs.paint_ms += millis_since(start);
        costs.paints += 1;
    }

    fn take_costs(self: Pin<&mut Self>) -> QList<f64> {
        let c = std::mem::take(&mut self.rust_mut().costs);
        let mut out = QList::default();
        for v in [
            c.refresh_ms,
            f64::from(c.refreshes),
            c.paint_ms,
            f64::from(c.paints),
        ] {
            out.append(v);
        }
        out
    }

    fn refresh(mut self: Pin<&mut Self>) {
        let start = Instant::now();
        let (w, h) = (self.width(), self.height());
        let palette = paint::theme_palette!(self);
        let ruler = self.ruler_height;
        let lane_height = self.lane_height;
        let (sx, sy, cw, ch, th) = state::with(|s| {
            s.arrange.palette = palette;
            s.arrange.ruler_height = ruler;
            // Unclamped (but never zero), so rows stay level with the lane
            // headers, which use the property as it is.
            s.arrange.lane_height = lane_height.max(1.0);
            let project = s.doc.project().clone();
            s.arrange.resize(&project, w, h);
            s.share_position();
            let a = &s.arrange;
            (
                a.view.scroll_x,
                a.scroll_y,
                a.content_width(s.doc.content_end()),
                a.content_height(&project),
                a.track_height,
            )
        });
        self.as_mut().set_scroll_x(sx);
        self.as_mut().set_scroll_y(sy);
        self.as_mut().set_content_width(cw);
        self.as_mut().set_content_height(ch);
        self.as_mut().set_track_height(th);
        let mut rust = self.as_mut().rust_mut();
        // The setters too: they run QML bindings (the headers follow the
        // scroll position).
        rust.costs.refresh_ms += millis_since(start);
        rust.scene.invalidate();
        self.polish();
    }

    fn update_polish(mut self: Pin<&mut Self>) {
        if !self.scene.wants_scene(self.is_visible()) {
            return;
        }
        let start = Instant::now();
        let scene = state::with(|s| {
            s.arrange.peaks.poll();
            s.with_view(|a: &mut Arrange, doc, env| a.scene(doc.project(), env))
        });
        let mut rust = self.as_mut().rust_mut();
        rust.scene.store(scene);
        rust.costs.refresh_ms += millis_since(start);
        rust.costs.refreshes += 1;
        self.update();
    }

    /// Applies an outcome, then redraws and tells QML.
    fn after(mut self: Pin<&mut Self>, out: daw_arrange::Outcome) {
        let menu = out.context_menu;
        let open = out.open_notes.is_some();
        let any = out.document || out.view || out.locate.is_some() || out.set_loop.is_some();
        let gain = state::with(|s| {
            s.apply(out);
            s.arrange.dragged_gain(s.doc.project())
        });
        self.as_mut().set_gain_dragging(gain.is_some());
        if let Some(db) = gain {
            self.as_mut().set_dragged_gain(db);
        }
        if any {
            self.as_mut().refresh();
        }
        if open {
            self.as_mut().notes_opened();
        }
        if let Some(menu) = menu {
            let (x, y) = self.rust().last_press;
            self.open_menu(menu, x, y);
        }
    }

    /// Has QML open `menu` at `x`, `y`.
    fn open_menu(self: Pin<&mut Self>, menu: Menu, x: f64, y: f64) {
        match menu {
            Menu::Clips => self.clip_menu_requested(x, y),
            Menu::Timeline => self.timeline_menu_requested(x, y),
            Menu::Points(shape) => self.point_menu_requested(x, y, shape.map_or(-1, shape_index)),
        }
    }

    fn menu_key(self: Pin<&mut Self>, x: f64, y: f64) {
        let menu = state::with(|s| s.arrange.selection_menu(s.doc.project()));
        self.open_menu(menu, x, y);
    }

    /// Hands pointer input to the arrange view and shows what came of it.
    fn input(self: Pin<&mut Self>, input: Input) {
        self.after(route::<Arrange>(input));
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

    fn set_default_names(self: Pin<&mut Self>, audio: &QString) {
        state::with(|s| {
            s.arrange.names = daw_arrange::DefaultNames {
                audio: audio.to_string(),
            };
        });
    }

    fn cancel_drag(self: Pin<&mut Self>) {
        self.input(Input::Cancel);
    }

    /// Lets the touch under way answer what the toolkit saw, hands the
    /// view the inputs it gives, and tells QML whether the long-press
    /// timer runs.
    fn touch(mut self: Pin<&mut Self>, f: impl FnOnce(&mut TouchSequence) -> Vec<Input>) {
        let inputs = f(&mut self.as_mut().rust_mut().touch);
        for input in inputs {
            if let Input::Press(p) = input {
                // A menu it asks for opens there.
                self.as_mut().rust_mut().last_press = (p.x, p.y);
            }
            self.as_mut().input(input);
        }
        let holding = self.rust().touch.awaits_hold();
        self.set_touch_holding(holding);
    }

    fn touch_press(
        mut self: Pin<&mut Self>,
        x: f64,
        y: f64,
        button: i32,
        modifiers: i32,
        drag_distance: f64,
        pixels_per_millimetre: f64,
    ) {
        // A new press waits its own time, whatever became of the last.
        self.as_mut().set_touch_holding(false);
        let p = pointer(x, y, button, modifiers);
        self.touch(|touch| {
            paint::touch_press::<Arrange>(touch, p, drag_distance, pixels_per_millimetre)
        });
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
        let p = pointer(x, y, 1, modifiers);
        let finger = tracked.then_some((finger_x, finger_y));
        self.touch(|touch| touch.slide(p, finger));
    }

    fn touch_release(self: Pin<&mut Self>, x: f64, y: f64, modifiers: i32) {
        self.touch(|touch| touch.lift(pointer(x, y, 1, modifiers)));
    }

    fn touch_held(self: Pin<&mut Self>) {
        self.touch(TouchSequence::held);
    }

    fn touch_double_tap(self: Pin<&mut Self>) {
        self.touch(|touch| {
            touch.double_tap();
            vec![]
        });
    }

    fn touch_cancel(self: Pin<&mut Self>) {
        self.touch(TouchSequence::cancel);
    }

    fn hover(mut self: Pin<&mut Self>, x: f64, y: f64) {
        let (c, changed) = state::with(|s| {
            let project = s.doc.project();
            // First, so the cursor sees the hovered clip's handles.
            let changed = s.arrange.hover(project, x, y);
            (s.arrange.cursor(project, x, y), changed)
        });
        self.as_mut().set_cursor_shape(cursor_shape(c));
        if changed {
            // The hovered clip shows its fade and gain handles.
            self.refresh();
        }
    }

    fn wheel(self: Pin<&mut Self>, x: f64, y: f64, dx: f64, dy: f64, modifiers: i32) {
        let at = pointer(x, y, 0, modifiers);
        self.input(Input::Wheel { at, dx, dy });
    }

    fn pinch(self: Pin<&mut Self>, scale: f64, x: f64, y: f64) {
        self.input(Input::Pinch { scale, x, y });
    }

    fn finger_reach(self: Pin<&mut Self>, pixels_per_millimetre: f64) {
        paint::set_reach::<Arrange>(Some(pixels_per_millimetre));
    }

    fn mouse_reach(self: Pin<&mut Self>) {
        paint::set_reach::<Arrange>(None);
    }

    fn tap_slide(&self, pixels_per_millimetre: f64) -> f64 {
        Reach::tap_slide(pixels_per_millimetre)
    }

    fn resize_tracks(self: Pin<&mut Self>, height: f64, anchor_y: f64) {
        if !height.is_finite() || height <= 0.0 || !anchor_y.is_finite() {
            return;
        }
        state::with(|s| {
            let project = s.doc.project().clone();
            let factor = height / s.arrange.track_height.max(1.0);
            s.arrange.zoom_tracks(&project, factor, anchor_y);
            s.touch();
        });
        self.refresh();
    }

    fn default_track_height(&self) -> f64 {
        daw_arrange::DEFAULT_TRACK_HEIGHT
    }

    fn scroll_to(self: Pin<&mut Self>, x: f64, y: f64) {
        paint::scroll_to::<Arrange>(x, y);
        self.refresh();
    }

    fn touch_pans(&self, x: f64, y: f64) -> bool {
        paint::touch_pans::<Arrange>(x, y)
    }

    fn row_height(&self, row: i32) -> f64 {
        let Ok(row) = usize::try_from(row) else {
            return self.track_height;
        };
        state::with(|s| {
            let project = s.doc.project().clone();
            s.arrange.relayout(&project);
            if row < project.tracks.len() {
                s.arrange.row_height(row)
            } else {
                s.arrange.track_height
            }
        })
    }

    fn row_at_content(&self, y: f64) -> i32 {
        state::with(|s| {
            let project = s.doc.project().clone();
            s.arrange.relayout(&project);
            s.arrange.row_at_content(y, project.tracks.len()) as i32
        })
    }

    fn drop_file(mut self: Pin<&mut Self>, url: &QUrl, x: f64, y: f64) -> bool {
        let ok = state::with(|s| {
            let Some(path) = url.to_local_file() else {
                s.report(Message::NotLocalFile(Context::Import));
                return false;
            };
            let path = std::path::PathBuf::from(path.to_string());
            let project = s.doc.project();
            let track = s.arrange.drop_track(project, y);
            let at = s.arrange.drop_tick(project, x);
            s.import_audio_or_report(&path, track, at)
        });
        self.as_mut().refresh();
        ok
    }
}

fn millis_since(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.0
}
