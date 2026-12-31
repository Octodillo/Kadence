//! Where things are in the item: the layout, scrolling and zooming.

use daw_arrange::{Outcome, Pointer, Rect};
use daw_core::time::TickTime;
use daw_model::Project;

use crate::view::{PianoRollView, VelocityLane};
use crate::{Area, DEFAULT_KEY_HEIGHT, MAX_KEY_HEIGHT, MIN_KEY_HEIGHT, PianoRoll, outcome_view};

/// `scale` shared between the two axes by the angle of the line between
/// the fingers: within 25 degrees of level it is all horizontal, within 25
/// of upright all vertical, at 45 both, blending between. Fingers with no
/// direction scale both.
fn scale_by_axis(scale: f64, dx: f64, dy: f64) -> (f64, f64) {
    if !(dx.is_finite() && dy.is_finite()) || (dx == 0.0 && dy == 0.0) {
        return (scale, scale);
    }
    let angle = dy.abs().atan2(dx.abs()).to_degrees();
    let share = |from_axis: f64| ((65.0 - from_axis) / 20.0).clamp(0.0, 1.0);
    (scale.powf(share(angle)), scale.powf(share(90.0 - angle)))
}

/// The zoom factor for `distance` of wheel or drag: twice for two notches
/// of a wheel (240), or as many pixels.
fn wheel_zoom(distance: f64) -> f64 {
    (distance / 240.0).exp2()
}

/// Space above the tallest velocity stem.
const VELOCITY_INSET: f64 = 4.0;

impl PianoRoll {
    /// The note grid.
    pub fn notes_rect(&self) -> Rect {
        Rect::new(
            self.keyboard_width,
            self.ruler_height,
            (self.width - self.keyboard_width).max(0.0),
            (self.height - self.ruler_height - self.velocity_height - self.lanes_height()).max(0.0),
        )
    }

    pub fn velocity_rect(&self) -> Rect {
        let n = self.notes_rect();
        Rect::new(
            n.x,
            n.bottom(),
            n.w,
            // The lanes keep their rows on a short item; velocity gives way.
            self.velocity_height
                .min(self.height - n.bottom() - self.lanes_height())
                .max(0.0),
        )
    }

    pub fn area(&self, x: f64, y: f64) -> Area {
        let n = self.notes_rect();
        let lanes = self.lanes_rect();
        if lanes.h > 0.0 && y >= lanes.y {
            return if x < n.x { Area::Corner } else { Area::Lanes };
        }
        match (x < n.x, y < n.y, y >= n.bottom()) {
            (true, true, _) | (true, _, true) => Area::Corner,
            (true, false, false) => Area::Keyboard,
            (false, true, _) => Area::Ruler,
            (false, false, true) => Area::Velocity,
            (false, false, false) => Area::Notes,
        }
    }

    fn content_height(&self) -> f64 {
        128.0 * self.key_height
    }

    pub(crate) fn clamp_scroll(&mut self) {
        let max = (self.content_height() - self.notes_rect().h).max(0.0);
        // Not `clamp` and `max` alone, which keep a NaN for good.
        let finite = |v: f64| if v.is_finite() { v } else { 0.0 };
        self.scroll_y = finite(self.scroll_y).clamp(0.0, max);
        self.view.scroll_x = finite(self.view.scroll_x).max(0.0);
    }

    /// Keeps the playhead over the note grid while playing (see
    /// [`daw_arrange::TimelineView::follow`]). Returns whether the view moved.
    pub fn follow(&mut self, playhead: TickTime) -> bool {
        let width = self.notes_rect().w;
        self.view.follow(playhead, width)
    }

    /// The note-grid geometry, in coordinates relative to the note grid's
    /// top-left corner.
    pub(crate) fn grid_view(&self) -> PianoRollView {
        PianoRollView {
            time: self.view,
            scroll_y: self.scroll_y,
            key_height: self.key_height,
        }
    }

    /// Item coordinates to note-grid coordinates.
    pub(crate) fn local(&self, x: f64, y: f64) -> (f64, f64) {
        let n = self.notes_rect();
        (x - n.x, y - n.y)
    }

    /// The top of the velocity lane's drawing area and its geometry, shared
    /// by drawing and input so a click lands where the stem is drawn.
    pub(crate) fn velocity_lane(&self) -> (f64, VelocityLane) {
        let vel = self.velocity_rect();
        let inset = VELOCITY_INSET.min(vel.h);
        (
            vel.y + inset,
            VelocityLane {
                height: vel.h - inset,
            },
        )
    }

    /// Keys with a visible row, lowest first.
    pub fn visible_keys(&self) -> std::ops::RangeInclusive<u8> {
        self.grid_view().visible_keys(self.notes_rect().h)
    }

    /// Scrolls to the song position a fit is pending for and fits the key
    /// range of every layer's notes, shrinking the rows if they do not
    /// fit. Waits for a size if there is none yet.
    pub(crate) fn fit(&mut self, project: &Project) {
        let Some(at) = self.fit_pending else {
            return;
        };
        let layers = self.layers(project);
        if layers.is_empty() {
            self.fit_pending = None;
            return;
        }
        let h = self.notes_rect().h;
        if !self.sized || h <= 0.0 || self.width <= self.keyboard_width {
            return;
        }
        self.fit_pending = None;
        let keys = layers.iter().flat_map(|l| l.notes).map(|n| n.key);
        let (lo, hi) = match (keys.clone().min(), keys.max()) {
            (Some(lo), Some(hi)) => (f64::from(lo), f64::from(hi)),
            _ => (60.0, 60.0),
        };
        // A row of room above and below.
        let needed = hi - lo + 3.0;
        self.key_height = DEFAULT_KEY_HEIGHT
            .min(h / needed)
            .clamp(MIN_KEY_HEIGHT, MAX_KEY_HEIGHT);
        // A little room before it.
        self.view.scroll_x = (at.0 as f64 * self.view.px_per_tick() - 16.0).max(0.0);
        let center = (lo + hi) / 2.0;
        let rows = h / self.key_height;
        self.scroll_y = ((127.5 - center) - rows / 2.0) * self.key_height;
        self.clamp_scroll();
    }

    /// Fits the view to the item size.
    pub fn resize(&mut self, width: f64, height: f64) {
        self.width = width.max(0.0);
        self.height = height.max(0.0);
        self.sized = true;
        self.clamp_scroll();
    }

    /// Finishes a fit that was asked for before the item had a size.
    pub fn fit_if_pending(&mut self, project: &Project) {
        self.fit(project);
    }

    /// Mouse wheel or touchpad scroll, as in the arrange view: Ctrl zooms
    /// time, Ctrl+Shift zooms keys, Shift scrolls sideways.
    pub fn wheel(&mut self, p: Pointer, dx: f64, dy: f64) -> Outcome {
        let ax = p.x - self.keyboard_width;
        if p.ctrl && p.shift {
            self.zoom_keys(wheel_zoom(dy), p.y);
        } else if p.ctrl {
            self.view.zoom_at(wheel_zoom(dy), ax);
        } else if p.shift {
            self.view.scroll_by(-(dx + dy));
        } else {
            self.view.scroll_by(-dx);
            self.scroll_y -= dy;
        }
        self.clamp_scroll();
        outcome_view()
    }

    /// A pinch gesture: `scale` relative to the previous update, centred on
    /// (`x`, `y`). Over the notes it zooms time and the keys together, so
    /// what is between the fingers stays between them; over the ruler and
    /// the lanes below the notes, which have no keys, only time.
    pub fn pinch(&mut self, scale: f64, x: f64, y: f64) -> Outcome {
        self.zoom_axes(scale, scale, x, y)
    }

    /// A pinch by fingers `dx`, `dy` apart: side by side they zoom only
    /// time, one above the other only the keys, and diagonally both.
    pub fn pinch_along(&mut self, scale: f64, dx: f64, dy: f64, x: f64, y: f64) -> Outcome {
        let (time, keys) = scale_by_axis(scale, dx, dy);
        self.zoom_axes(time, keys, x, y)
    }

    /// A step of a drag that holds the view itself (the middle button),
    /// begun at (`x`, `y`) and gone on by (`dx`, `dy`). It pans, so what
    /// was grabbed stays under the pointer; with `zoom`, right zooms time
    /// in and up zooms the keys in, both about where the drag began.
    pub fn drag_view(&mut self, x: f64, y: f64, dx: f64, dy: f64, zoom: bool) -> Outcome {
        if zoom {
            return self.zoom_axes(wheel_zoom(dx), wheel_zoom(-dy), x, y);
        }
        self.view.scroll_by(-dx);
        self.scroll_y -= dy;
        self.clamp_scroll();
        outcome_view()
    }

    fn zoom_axes(&mut self, time: f64, keys: f64, x: f64, y: f64) -> Outcome {
        let usable = |s: f64| s.is_finite() && s > 0.0;
        if !usable(time) || !usable(keys) {
            return Outcome::default();
        }
        self.view.zoom_at(time, x - self.keyboard_width);
        if matches!(self.area(x, y), Area::Notes | Area::Keyboard) {
            self.zoom_keys(keys, y);
        }
        self.clamp_scroll();
        outcome_view()
    }

    pub fn zoom_keys(&mut self, factor: f64, anchor_y: f64) {
        let content_y = anchor_y - self.ruler_height + self.scroll_y;
        let rows = content_y / self.key_height;
        self.key_height = (self.key_height * factor).clamp(MIN_KEY_HEIGHT, MAX_KEY_HEIGHT);
        self.scroll_y = rows * self.key_height - (anchor_y - self.ruler_height);
        self.clamp_scroll();
    }
}
