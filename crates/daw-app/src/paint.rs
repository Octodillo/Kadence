//! What the painted items (the arrange view and the piano roll) share: the
//! flat form of a `daw_arrange::Scene` that C++ paints with QPainter (see
//! `cpp/scenepainter.cpp`), kept between paints in a [`DisplayList`], the
//! theme colours they take from QML, how Qt's pointer events and cursors
//! map to `daw_arrange`'s, and how pointer input reaches the item's
//! [`Surface`] in the application state ([`route`]).

use std::pin::Pin;

use cxx_qt_lib::QColor;
use daw_arrange::{
    Button, Cursor, Input, Outcome, Pointer, Prim, Reach, Rgba, Scene, Slack, Surface,
    TouchSequence, scene::Align,
};

use daw_frontend::state::{self, View};

#[cxx::bridge(namespace = "kadence")]
mod ffi {
    /// One primitive. Which fields matter depends on `kind`; see
    /// `scenepainter.cpp`.
    #[derive(Clone, Debug, Default)]
    struct PaintOp {
        kind: u8,
        x: f64,
        y: f64,
        w: f64,
        h: f64,
        radius: f64,
        fill: u32,
        stroke: u32,
        width: f64,
        /// Bit 0: bold text. Bit 1: centred text.
        flags: u8,
        /// Index into the text list.
        text: u32,
        /// Range of `(min, max)` pairs in the wave list.
        wave_start: u32,
        wave_len: u32,
    }

    unsafe extern "C++" {
        include!("daw-app/src/cpp/scenepainter.h");
        include!("cxx-qt-lib/qpainter.h");
        #[namespace = ""]
        type QPainter = cxx_qt_lib::QPainter;

        #[cxx_name = "paintScene"]
        fn paint_scene(
            painter: Pin<&mut QPainter>,
            ops: &[PaintOp],
            texts: &[String],
            waves: &[f32],
        );
    }
}

pub use ffi::{PaintOp, paint_scene};

pub const RECT: u8 = 0;
pub const ROUND_RECT: u8 = 1;
pub const LINE: u8 = 2;
pub const TEXT: u8 = 3;
pub const WAVE: u8 = 4;
pub const PUSH_CLIP: u8 = 5;
pub const POP_CLIP: u8 = 6;

/// Flattens one primitive, appending its text or wave data to the lists.
pub fn op(p: Prim, texts: &mut Vec<String>, waves: &mut Vec<f32>) -> PaintOp {
    let rect = |kind: u8, r: daw_arrange::Rect| PaintOp {
        kind,
        x: r.x,
        y: r.y,
        w: r.w,
        h: r.h,
        ..Default::default()
    };
    match p {
        Prim::Rect { r, fill } => PaintOp {
            fill: fill.0,
            ..rect(RECT, r)
        },
        Prim::RoundRect {
            r,
            radius,
            fill,
            stroke,
            stroke_width,
        } => PaintOp {
            radius,
            fill: fill.0,
            stroke: stroke.0,
            width: stroke_width,
            ..rect(ROUND_RECT, r)
        },
        Prim::Line {
            x0,
            y0,
            x1,
            y1,
            color,
            width,
        } => PaintOp {
            kind: LINE,
            x: x0,
            y: y0,
            w: x1,
            h: y1,
            stroke: color.0,
            width,
            ..Default::default()
        },
        Prim::Text {
            r,
            text,
            color,
            bold,
            align,
        } => {
            texts.push(text);
            PaintOp {
                fill: color.0,
                flags: u8::from(bold) | if align == Align::Center { 2 } else { 0 },
                text: (texts.len() - 1) as u32,
                ..rect(TEXT, r)
            }
        }
        Prim::Wave { r, columns, color } => {
            // Counted in (min, max) pairs.
            let start = (waves.len() / 2) as u32;
            for (lo, hi) in &columns {
                waves.push(*lo);
                waves.push(*hi);
            }
            PaintOp {
                fill: color.0,
                wave_start: start,
                wave_len: columns.len() as u32,
                ..rect(WAVE, r)
            }
        }
        Prim::PushClip(r) => rect(PUSH_CLIP, r),
        Prim::PopClip => PaintOp {
            kind: POP_CLIP,
            ..Default::default()
        },
    }
}

/// The last scene, flattened for the painter and kept until the next one.
///
/// Building a scene is the costly part of showing a change, so an item does
/// it at most once a frame and only while it shows: a change marks the list
/// stale ([`invalidate`](Self::invalidate)) and asks Qt for a polish, and
/// the item's `updatePolish` builds and stores the scene if
/// [`wants_scene`](Self::wants_scene).
#[derive(Default)]
pub struct DisplayList {
    ops: Vec<PaintOp>,
    texts: Vec<String>,
    waves: Vec<f32>,
    stale: bool,
}

impl DisplayList {
    /// What is stored no longer shows the state.
    pub fn invalidate(&mut self) {
        self.stale = true;
    }

    /// Whether to build a scene now: the stored one is stale and the item
    /// is `visible`. A hidden item stays stale until it shows again.
    pub fn wants_scene(&self, visible: bool) -> bool {
        self.stale && visible
    }

    /// Replaces what is shown with `scene`, reusing the lists' storage.
    pub fn store(&mut self, scene: Scene) {
        self.stale = false;
        self.ops.clear();
        self.texts.clear();
        self.waves.clear();
        for p in scene.prims {
            self.ops.push(op(p, &mut self.texts, &mut self.waves));
        }
    }

    /// Paints the stored scene, for a `QQuickPaintedItem`'s `paint`.
    /// Returns whether there was a painter to paint with.
    ///
    /// # Safety
    /// `painter` is null or a live, active painter, as Qt passes one for
    /// the duration of `paint`.
    pub unsafe fn paint(&self, painter: *mut cxx_qt_lib::QPainter) -> bool {
        // SAFETY: the caller passes null or a live painter.
        let Some(painter) = (unsafe { painter.as_mut() }) else {
            return false;
        };
        // SAFETY: QPainter is not moved while we hold it.
        let painter = unsafe { Pin::new_unchecked(painter) };
        paint_scene(painter, &self.ops, &self.texts, &self.waves);
        true
    }
}

pub fn to_qcolor(c: Rgba) -> QColor {
    QColor::from_rgba(
        i32::from(c.r()),
        i32::from(c.g()),
        i32::from(c.b()),
        i32::from(c.a()),
    )
}

pub fn to_rgba(c: &QColor) -> Rgba {
    let ch = |v: i32| v.clamp(0, 255) as u32;
    Rgba(ch(c.alpha()) << 24 | ch(c.red()) << 16 | ch(c.green()) << 8 | ch(c.blue()))
}

// Qt::KeyboardModifier and Qt::MouseButton values.
const SHIFT: i32 = 0x0200_0000;
const CTRL: i32 = 0x0400_0000;
const ALT: i32 = 0x0800_0000;

/// A pointer event as QML passes it: `button` a Qt::MouseButton and
/// `modifiers` Qt::KeyboardModifiers.
pub fn pointer(x: f64, y: f64, button: i32, modifiers: i32) -> Pointer {
    Pointer {
        x,
        y,
        button: match button {
            2 => Button::Right,
            4 => Button::Middle,
            _ => Button::Left,
        },
        shift: modifiers & SHIFT != 0,
        ctrl: modifiers & CTRL != 0,
        alt: modifiers & ALT != 0,
    }
}

/// Hands pointer input to the state's surface `S` (the arrange view or the
/// piano roll). The item then applies the outcome, each in its own way.
pub fn route<S: Surface + View>(input: Input) -> Outcome {
    state::with(|s| s.with_view(|surface: &mut S, doc, env| surface.input(doc, env, input)))
}

/// Whether a one-finger touch drag from (`x`, `y`) scrolls the state's
/// surface `S` rather than edit it.
pub fn touch_pans<S: Surface + View>(x: f64, y: f64) -> bool {
    state::with(|s| {
        let project = s.doc.project();
        S::of(&mut s.arrange, &mut s.piano).touch_pans(project, x, y)
    })
}

/// A painted view of the state's surface that one finger can be on: QML
/// tells the view what the finger did, the view's [`TouchSequence`] says
/// what that means, and the view takes the inputs it answers. The views
/// say where they keep things; the rest is the same for each.
pub trait TouchView: Sized {
    /// The state's surface the view shows.
    type Surface: Surface + View;

    /// The finger that is down, if one is.
    fn touch_sequence(self: Pin<&mut Self>) -> &mut TouchSequence;
    /// A press goes to the surface at (`x`, `y`): a menu it asks for
    /// opens there.
    fn pressed_at(self: Pin<&mut Self>, x: f64, y: f64);
    /// Hands the surface `input` and shows what came of it.
    fn take_input(self: Pin<&mut Self>, input: Input);
    /// Tells QML whether its long-press timer runs.
    fn set_holding(self: Pin<&mut Self>, on: bool);

    /// Lets the touch under way answer what the toolkit saw, and hands
    /// the view the inputs it gives.
    fn touch(mut self: Pin<&mut Self>, f: impl FnOnce(&mut TouchSequence) -> Vec<Input>) {
        let inputs = f(self.as_mut().touch_sequence());
        for input in inputs {
            if let Input::Press(p) = input {
                self.as_mut().pressed_at(p.x, p.y);
            }
            self.as_mut().take_input(input);
        }
        let holding = self.as_mut().touch_sequence().awaits_hold();
        self.set_holding(holding);
    }

    /// A finger came down at `p`: the sequence starts with what the
    /// surface says of that place. The slack is the toolkit's
    /// `drag_distance` for a held finger and a tap's on a screen with
    /// `pixels_per_millimetre`.
    fn finger_down(
        mut self: Pin<&mut Self>,
        p: Pointer,
        drag_distance: f64,
        pixels_per_millimetre: f64,
    ) {
        // A new press waits its own time, whatever became of the last.
        self.as_mut().set_holding(false);
        let (pans, menu) = state::with(|s| {
            let project = s.doc.project();
            let surface = Self::Surface::of(&mut s.arrange, &mut s.piano);
            (
                surface.touch_pans(project, p.x, p.y),
                surface.has_menu_at(p.x, p.y),
            )
        });
        let slack = Slack {
            hold: drag_distance,
            tap: Reach::tap_slide(pixels_per_millimetre),
        };
        self.touch(|touch| touch.press(p, pans, menu, slack));
    }

    /// It slid to `p`, the finger the touch began with being at `finger`
    /// while the toolkit follows it.
    fn finger_slid(self: Pin<&mut Self>, p: Pointer, finger: Option<(f64, f64)>) {
        self.touch(|touch| touch.slide(p, finger));
    }

    /// It lifted at `p`.
    fn finger_up(self: Pin<&mut Self>, p: Pointer) {
        self.touch(|touch| touch.lift(p));
    }

    /// It stayed put for a long press.
    fn finger_held(self: Pin<&mut Self>) {
        self.touch(TouchSequence::held);
    }

    /// Its press was the second of a double tap.
    fn second_tap(self: Pin<&mut Self>) {
        self.touch(|touch| {
            touch.double_tap();
            vec![]
        });
    }

    /// The pointer was taken away: a finger's touch or a mouse's drag is
    /// called off.
    fn pointer_gone(self: Pin<&mut Self>) {
        self.touch(TouchSequence::cancel);
    }
}

/// Says whether a finger or a mouse is pointing at the state's surface `S`:
/// `finger` is the screen's pixels per millimetre under a finger, `None`
/// for a mouse.
pub fn set_reach<S: Surface + View>(finger: Option<f64>) {
    let reach = finger.map_or(Reach::MOUSE, Reach::finger);
    state::with(|s| S::of(&mut s.arrange, &mut s.piano).set_reach(reach));
}

/// Scrolls the state's surface `S` to where the item's scroll bars are.
pub fn scroll_to<S: Surface + View>(x: f64, y: f64) {
    state::with(|s| {
        S::of(&mut s.arrange, &mut s.piano).scroll_to(x, y);
        s.touch();
    });
}

/// Qt::CursorShape values.
pub fn cursor_shape(c: Cursor) -> i32 {
    match c {
        Cursor::Arrow => 0,
        Cursor::Move => 17,
        Cursor::ResizeHorizontal => 6,
        Cursor::ResizeVertical => 5,
        Cursor::Pointing => 13,
        Cursor::Crosshair => 2,
    }
}

/// The [`Palette`](daw_arrange::Palette) of a painted item's seven
/// theme-colour properties (`background_color` and so on, which QML binds
/// to the Kirigami theme).
macro_rules! theme_palette {
    ($item:expr) => {
        daw_arrange::Palette {
            background: $crate::paint::to_rgba(&$item.background_color),
            alternate_background: $crate::paint::to_rgba(&$item.alternate_background_color),
            text: $crate::paint::to_rgba(&$item.text_color),
            disabled_text: $crate::paint::to_rgba(&$item.disabled_text_color),
            highlight: $crate::paint::to_rgba(&$item.highlight_color),
            highlighted_text: $crate::paint::to_rgba(&$item.highlighted_text_color),
            negative: $crate::paint::to_rgba(&$item.negative_color),
        }
    };
}
pub(crate) use theme_palette;
