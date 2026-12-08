//! How far the pointer reaches. A mouse points at one pixel; a fingertip
//! covers some millimetres and hides what is under it, so with a finger the
//! small things (the ends of clips and notes, handles, automation points)
//! are taken from further away. The front end says which is in use.

/// The pointer's reach, in logical pixels.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Reach {
    /// The width of the zone inside each end of a clip or a note that
    /// resizes it.
    pub edge: f64,
    /// How far outside an end, a handle or a point a press still takes it,
    /// where nothing else is under the pointer.
    pub around: f64,
}

/// The part of a clip or a note along the timeline.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Part {
    Start,
    Body,
    End,
}

impl Reach {
    pub const MOUSE: Reach = Reach {
        edge: 6.0,
        around: 0.0,
    };

    /// A fingertip on a screen with `px_per_mm` logical pixels to the
    /// millimetre: end zones 4 mm wide, and 3 mm of reach around small
    /// things. Never less than the mouse's.
    pub fn finger(px_per_mm: f64) -> Reach {
        let mm = if px_per_mm.is_finite() {
            px_per_mm
        } else {
            0.0
        };
        Reach {
            edge: (4.0 * mm).max(Self::MOUSE.edge),
            around: (3.0 * mm).max(Self::MOUSE.around),
        }
    }

    /// Which part of something that spans `left..right` is at `x`: an end
    /// within `edge` of it inside (but no more than `share` of the width,
    /// so a short one keeps a body), the body between. Outside, `None`.
    pub fn part_inside(&self, x: f64, left: f64, right: f64, share: f64) -> Option<Part> {
        if x < left || x >= right {
            return None;
        }
        let edge = self.edge.min((right - left) * share);
        Some(if x < left + edge {
            Part::Start
        } else if x >= right - edge {
            Part::End
        } else {
            Part::Body
        })
    }

    /// The end of something that spans `left..right` that `x` is just
    /// outside of, within `around`.
    pub fn end_outside(&self, x: f64, left: f64, right: f64) -> Option<Part> {
        if x < left && x >= left - self.around {
            Some(Part::Start)
        } else if x >= right && x < right + self.around {
            Some(Part::End)
        } else {
            None
        }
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
    }

    #[test]
    fn a_finger_reaches_millimetres_inside_and_outside() {
        // The Steam Deck's screen at 100%: about 8.4 px to the millimetre.
        let r = Reach::finger(8.4);
        assert_eq!(r.part_inside(130.0, 100.0, 400.0, 0.25), Some(Part::Start));
        assert_eq!(r.part_inside(140.0, 100.0, 400.0, 0.25), Some(Part::Body));
        assert_eq!(r.end_outside(80.0, 100.0, 400.0), Some(Part::Start));
        assert_eq!(r.end_outside(420.0, 100.0, 400.0), Some(Part::End));
        assert_eq!(r.end_outside(70.0, 100.0, 400.0), None);
        // A screen that reports no density still gets the mouse's reach.
        assert_eq!(Reach::finger(0.0), Reach::MOUSE);
        assert_eq!(Reach::finger(f64::NAN), Reach::MOUSE);
    }
}
