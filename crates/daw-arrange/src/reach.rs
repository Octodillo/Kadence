//! How far the pointer reaches. A mouse points at one pixel; a fingertip
//! covers some millimetres and hides what is under it, so with a finger the
//! small things (the ends of clips and notes, handles, automation points)
//! are taken from further away, and a press must slide further before it
//! is a drag. The front end says which is in use.

/// The pointer's reach, in logical pixels.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Reach {
    /// The widest zone inside each end of a clip or a note that resizes
    /// it.
    pub edge: f64,
    /// How much of the middle of a clip or a note the end zones leave for
    /// moving it. Something no wider than this is all body: its ends are
    /// taken from beside it.
    pub body: f64,
    /// How far outside an end or a point a press still takes it, where
    /// nothing else is under the pointer.
    pub around: f64,
    /// How far a press slides before it is a drag and no longer a click.
    pub slop: f64,
}

/// The part of a clip or a note along the timeline.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Part {
    Start,
    Body,
    End,
}

/// Logical pixels to the millimetre on a screen that does not say: 96 to
/// the inch.
const USUAL_DENSITY: f64 = 96.0 / 25.4;

/// The densities believed. Screens that report their aspect ratio as their
/// size (16 x 9 mm) claim a hundred pixels to the millimetre.
const DENSITIES: std::ops::RangeInclusive<f64> = 3.0..=12.0;

/// `px_per_mm` as a screen reports it, made usable.
fn density(px_per_mm: f64) -> f64 {
    if px_per_mm.is_finite() && px_per_mm > 0.0 {
        px_per_mm.clamp(*DENSITIES.start(), *DENSITIES.end())
    } else {
        USUAL_DENSITY
    }
}

impl Reach {
    pub const MOUSE: Reach = Reach {
        edge: 6.0,
        body: 0.0,
        around: 0.0,
        slop: 3.0,
    };

    /// A fingertip on a screen with `px_per_mm` logical pixels to the
    /// millimetre: end zones up to 4 mm wide that leave 6 mm of body, 3 mm
    /// of reach around small things, and 1.5 mm of slide before a drag.
    pub fn finger(px_per_mm: f64) -> Reach {
        let mm = density(px_per_mm);
        Reach {
            edge: 4.0 * mm,
            body: 6.0 * mm,
            around: 3.0 * mm,
            slop: 1.5 * mm,
        }
    }

    /// How far a fingertip may slide on a button and still press it, on a
    /// screen with `px_per_mm` logical pixels to the millimetre: 4 mm. For
    /// front ends, whose toolkits take a slide of a millimetre for the
    /// start of a scroll.
    pub fn tap_slide(px_per_mm: f64) -> f64 {
        4.0 * density(px_per_mm)
    }

    /// The same reach for taking hold, but only of what is under the
    /// pointer: what a double click or a context menu is about.
    pub fn exact(self) -> Reach {
        Reach {
            around: 0.0,
            ..self
        }
    }

    /// Which part of something that spans `left..right` is at `x`: an end
    /// within `edge` of it inside, the body between. An end zone is no
    /// more than `share` of the width and leaves `body` in the middle.
    /// Outside, `None`.
    pub fn part_inside(&self, x: f64, left: f64, right: f64, share: f64) -> Option<Part> {
        if x < left || x >= right {
            return None;
        }
        let width = right - left;
        let edge = self
            .edge
            .min(width * share)
            .min((width - self.body) / 2.0)
            .max(0.0);
        Some(if x < left + edge {
            Part::Start
        } else if x >= right - edge {
            Part::End
        } else {
            Part::Body
        })
    }

    /// The end of something that spans `left..right` that `x` is just
    /// outside of, within `around`, and how far from it `x` is. Of several
    /// things in reach, the nearest end is the one meant.
    pub fn end_outside(&self, x: f64, left: f64, right: f64) -> Option<(Part, f64)> {
        let (end, distance) = if x < left {
            (Part::Start, left - x)
        } else if x >= right {
            (Part::End, x - right)
        } else {
            return None;
        };
        (distance <= self.around).then_some((end, distance))
    }

    /// Whether a press at `from` that is now at `to` has slid far enough
    /// to be a drag.
    pub fn dragged(&self, from: (f64, f64), to: (f64, f64)) -> bool {
        (to.0 - from.0).hypot(to.1 - from.1) >= self.slop
    }
}

impl Default for Reach {
    fn default() -> Self {
        Self::MOUSE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mouse_takes_ends_only_inside_and_a_short_span_keeps_its_body() {
        let r = Reach::MOUSE;
        assert_eq!(r.part_inside(102.0, 100.0, 200.0, 0.25), Some(Part::Start));
        assert_eq!(r.part_inside(106.0, 100.0, 200.0, 0.25), Some(Part::Body));
        assert_eq!(r.part_inside(194.0, 100.0, 200.0, 0.25), Some(Part::End));
        assert_eq!(r.part_inside(200.0, 100.0, 200.0, 0.25), None);
        // 8 px wide: 2 px ends.
        assert_eq!(r.part_inside(102.0, 100.0, 108.0, 0.25), Some(Part::Body));
        assert_eq!(r.end_outside(99.0, 100.0, 200.0), None);
        assert!(!r.dragged((10.0, 10.0), (12.0, 10.0)));
        assert!(r.dragged((10.0, 10.0), (13.0, 10.0)));
    }

    #[test]
    fn a_finger_reaches_millimetres_inside_and_outside() {
        // The Steam Deck's screen at 100%: about 8.4 px to the millimetre.
        let r = Reach::finger(8.4);
        assert_eq!(r.part_inside(130.0, 100.0, 400.0, 0.25), Some(Part::Start));
        assert_eq!(r.part_inside(140.0, 100.0, 400.0, 0.25), Some(Part::Body));
        assert_eq!(r.end_outside(80.0, 100.0, 400.0), Some((Part::Start, 20.0)));
        assert_eq!(r.end_outside(420.0, 100.0, 400.0), Some((Part::End, 20.0)));
        assert_eq!(r.end_outside(70.0, 100.0, 400.0), None);
        // A tap that slides a millimetre is still a tap.
        assert!(!r.dragged((10.0, 10.0), (18.0, 10.0)));
        assert!(r.dragged((10.0, 10.0), (24.0, 10.0)));
        assert_eq!(r.exact().end_outside(99.0, 100.0, 400.0), None);
        assert_eq!(r.exact().edge, r.edge);
    }

    #[test]
    fn a_finger_leaves_something_short_its_body() {
        let r = Reach::finger(8.4);
        // 6 mm is about 50 px: a 24 px note is all body, where a mouse has
        // ends of a third.
        for x in [100.0, 112.0, 123.0] {
            assert_eq!(r.part_inside(x, 100.0, 124.0, 1.0 / 3.0), Some(Part::Body));
        }
        assert_eq!(
            Reach::MOUSE.part_inside(101.0, 100.0, 124.0, 1.0 / 3.0),
            Some(Part::Start)
        );
        // 96 px: the ends take what the body leaves, 23 px each.
        assert_eq!(
            r.part_inside(122.0, 100.0, 196.0, 1.0 / 3.0),
            Some(Part::Start)
        );
        assert_eq!(
            r.part_inside(124.0, 100.0, 196.0, 1.0 / 3.0),
            Some(Part::Body)
        );
    }

    #[test]
    fn a_density_no_screen_has_is_not_believed() {
        // Unknown: 96 to the inch.
        for unknown in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert_eq!(Reach::finger(unknown), Reach::finger(USUAL_DENSITY));
        }
        // A panel that gives its aspect ratio as its size.
        assert_eq!(Reach::finger(120.0), Reach::finger(12.0));
        assert_eq!(Reach::finger(120.0).around, 36.0);
        assert_eq!(Reach::finger(0.5), Reach::finger(3.0));
        assert_eq!(Reach::tap_slide(120.0), 48.0);
        assert!((Reach::tap_slide(8.4) - 33.6).abs() < 1e-9);
    }
}
