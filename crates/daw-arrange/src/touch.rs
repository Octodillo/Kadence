//! What one finger on a [`Surface`](crate::Surface) means: a touch screen
//! has no hover, no second button and no wheel, so a finger that comes
//! down may be about to edit, to scroll the view, to tap, or to stay put
//! for the context menu. [`TouchSequence`] follows one finger from its
//! press to its lift and says which [`Input`]s the surface gets for it.
//!
//! A front end tells it what the toolkit saw (the finger came down, slid,
//! lifted, was held as long as a long press takes, was taken away) and
//! hands the inputs it answers to the surface in order. The timer for the
//! long press is the front end's, and runs while
//! [`awaits_hold`](TouchSequence::awaits_hold) says so. A second finger
//! (a pinch) ends the sequence with [`cancel`](TouchSequence::cancel).

use crate::{Button, Input, Pointer};

/// How far, in pixels, a finger may slide from where it came down and
/// still count as not having moved.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Slack {
    /// For a held finger: further than this it is going somewhere, and
    /// no menu may open over what it drags. The toolkit's distance for
    /// the start of a drag.
    pub hold: f64,
    /// For a tap on empty space, which allows for more: the view scrolls
    /// under the finger meanwhile, by less than the finger is wide (see
    /// [`Reach::tap_slide`](crate::Reach::tap_slide)).
    pub tap: f64,
}

/// One finger's touch, from press to lift.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TouchSequence {
    /// The finger that is down.
    touch: Option<Touch>,
}

#[derive(Clone, Debug, PartialEq)]
struct Touch {
    /// Where the finger came down.
    start: (f64, f64),
    /// Where the view was last scrolled to follow it.
    last: (f64, f64),
    /// The finger scrolls the view: the surface has had no press.
    pans: bool,
    /// It has slid further than a tapping finger does.
    moved: bool,
    /// Holding it still as it is will ask for the context menu.
    holding: bool,
    slack: Slack,
}

impl TouchSequence {
    /// A finger came down at `p`. `pans` is whether a drag from there
    /// scrolls the view rather than edit
    /// ([`Surface::touch_pans`](crate::Surface::touch_pans)), `menu`
    /// whether a right click there opens a context menu
    /// ([`Surface::has_menu_at`](crate::Surface::has_menu_at)): where
    /// there is none, a held finger goes on with what it does (a key
    /// sounding, a bar about to be dragged). `slack` is how far it may
    /// slide without having moved.
    pub fn press(&mut self, p: Pointer, pans: bool, menu: bool, slack: Slack) -> Vec<Input> {
        let at = (p.x, p.y);
        let pans = pans && p.button == Button::Left;
        self.touch = Some(Touch {
            start: at,
            last: at,
            pans,
            moved: false,
            holding: menu,
            slack,
        });
        // A finger that may scroll presses nothing yet: its lift tells
        // whether it was a tap.
        if pans { vec![] } else { vec![Input::Press(p)] }
    }

    /// The finger slid to `p`. `finger` is where the toolkit says the
    /// finger the touch began with is now, `None` once it has lifted
    /// while another stays down: a scroll follows that finger only, as
    /// `p` can jump between the two.
    pub fn slide(&mut self, p: Pointer, finger: Option<(f64, f64)>) -> Vec<Input> {
        let Some(touch) = &mut self.touch else {
            return vec![];
        };
        let slid = (p.x - touch.start.0).hypot(p.y - touch.start.1);
        if slid > touch.slack.hold {
            touch.holding = false;
        }
        if slid > touch.slack.tap {
            touch.moved = true;
        }
        if !touch.pans {
            return vec![Input::Motion(p)];
        }
        let Some(at) = finger else {
            return vec![];
        };
        let (dx, dy) = (at.0 - touch.last.0, at.1 - touch.last.1);
        touch.last = at;
        vec![Input::Wheel {
            at: Pointer::left(at.0, at.1),
            dx,
            dy,
        }]
    }

    /// The finger lifted at `p`. One that could have scrolled and did not
    /// move was a tap on empty space: it selects or deselects as a click
    /// there would.
    pub fn lift(&mut self, p: Pointer) -> Vec<Input> {
        match self.touch.take() {
            None => vec![],
            Some(touch) if !touch.pans => vec![Input::Release(p)],
            Some(touch) if touch.moved => vec![],
            Some(touch) => {
                let at = Pointer::left(touch.start.0, touch.start.1);
                vec![Input::Press(at), Input::Release(at)]
            }
        }
    }

    /// The finger has stayed put for as long as a long press takes: it
    /// asks for the context menu where it came down, as a right click
    /// does. What it had begun is called off first; from here on it
    /// neither scrolls nor opens another menu.
    pub fn held(&mut self) -> Vec<Input> {
        let Some(touch) = self.touch.as_mut().filter(|t| t.holding) else {
            return vec![];
        };
        touch.holding = false;
        let began = !std::mem::take(&mut touch.pans);
        let (x, y) = touch.start;
        let right = Pointer {
            button: Button::Right,
            ..Pointer::left(x, y)
        };
        let menu = [Input::Press(right), Input::Release(Pointer::left(x, y))];
        began
            .then_some(Input::Cancel)
            .into_iter()
            .chain(menu)
            .collect()
    }

    /// The press was the second of a double tap, which is the surface's
    /// own gesture from here on (it may go on as a drag): not a scroll,
    /// and not a held finger.
    pub fn double_tap(&mut self) {
        if let Some(touch) = &mut self.touch {
            touch.holding = false;
            touch.pans = false;
        }
    }

    /// The finger was taken away (a second one began a pinch): whatever it
    /// had begun is called off.
    pub fn cancel(&mut self) -> Vec<Input> {
        self.touch = None;
        vec![Input::Cancel]
    }

    /// Whether the front end's long-press timer should be running: a
    /// finger is down where there is a menu and has not gone anywhere.
    pub fn awaits_hold(&self) -> bool {
        self.touch.as_ref().is_some_and(|t| t.holding)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SLACK: Slack = Slack {
        hold: 10.0,
        tap: 25.0,
    };

    fn at(x: f64, y: f64) -> Pointer {
        Pointer::left(x, y)
    }

    fn right(x: f64, y: f64) -> Pointer {
        Pointer {
            button: Button::Right,
            ..at(x, y)
        }
    }

    #[test]
    fn a_finger_on_something_edits_as_a_mouse_does() {
        let mut touch = TouchSequence::default();
        assert_eq!(
            touch.press(at(5.0, 5.0), false, true, SLACK),
            [Input::Press(at(5.0, 5.0))]
        );
        assert!(touch.awaits_hold());
        assert_eq!(
            touch.slide(at(50.0, 5.0), Some((50.0, 5.0))),
            [Input::Motion(at(50.0, 5.0))]
        );
        assert!(!touch.awaits_hold(), "a finger going somewhere is not held");
        assert_eq!(touch.lift(at(60.0, 5.0)), [Input::Release(at(60.0, 5.0))]);
        assert_eq!(touch, TouchSequence::default());
    }

    #[test]
    fn a_finger_on_empty_space_scrolls_the_view_and_presses_nothing() {
        let mut touch = TouchSequence::default();
        assert_eq!(touch.press(at(100.0, 100.0), true, true, SLACK), []);
        // The scroll follows the finger the toolkit names, not the
        // position of the event, and by steps.
        let step = |dx, dy, x, y| Input::Wheel {
            at: at(x, y),
            dx,
            dy,
        };
        assert_eq!(
            touch.slide(at(999.0, 999.0), Some((130.0, 90.0))),
            [step(30.0, -10.0, 130.0, 90.0)]
        );
        assert_eq!(
            touch.slide(at(0.0, 0.0), Some((135.0, 95.0))),
            [step(5.0, 5.0, 135.0, 95.0)]
        );
        // The finger lifted while another stays down: nothing to follow.
        assert_eq!(touch.slide(at(300.0, 300.0), None), []);
        assert_eq!(touch.lift(at(300.0, 300.0)), []);
    }

    #[test]
    fn a_tap_on_empty_space_is_a_click_where_the_finger_came_down() {
        let mut touch = TouchSequence::default();
        assert_eq!(touch.press(at(100.0, 100.0), true, false, SLACK), []);
        // It slides a little, as fingers do: more than a held finger may,
        // less than a tap allows.
        let wheel = touch.slide(at(112.0, 100.0), Some((112.0, 100.0)));
        assert!(matches!(wheel[..], [Input::Wheel { .. }]));
        assert_eq!(
            touch.lift(at(112.0, 100.0)),
            [
                Input::Press(at(100.0, 100.0)),
                Input::Release(at(100.0, 100.0))
            ]
        );

        // Further than that it was a scroll, however it ends.
        touch.press(at(100.0, 100.0), true, false, SLACK);
        touch.slide(at(126.0, 100.0), Some((126.0, 100.0)));
        touch.slide(at(100.0, 100.0), Some((100.0, 100.0)));
        assert_eq!(touch.lift(at(100.0, 100.0)), []);
    }

    #[test]
    fn only_the_left_button_scrolls() {
        let mut touch = TouchSequence::default();
        let p = right(100.0, 100.0);
        assert_eq!(touch.press(p, true, true, SLACK), [Input::Press(p)]);
        assert_eq!(touch.lift(p), [Input::Release(p)]);
    }

    #[test]
    fn a_held_finger_asks_for_the_menu_where_it_came_down() {
        // On something: the drag the press may have begun is called off.
        let mut touch = TouchSequence::default();
        touch.press(at(5.0, 5.0), false, true, SLACK);
        touch.slide(at(9.0, 5.0), Some((9.0, 5.0)));
        assert!(touch.awaits_hold(), "a finger is never quite still");
        let menu = [Input::Press(right(5.0, 5.0)), Input::Release(at(5.0, 5.0))];
        assert_eq!(touch.held(), [&[Input::Cancel][..], &menu[..]].concat());
        assert!(!touch.awaits_hold());
        assert_eq!(touch.held(), [], "one menu for one press");
        // The finger is still down: the surface hears of it to the end.
        assert_eq!(
            touch.slide(at(40.0, 5.0), Some((40.0, 5.0))),
            [Input::Motion(at(40.0, 5.0))]
        );
        assert_eq!(touch.lift(at(40.0, 5.0)), [Input::Release(at(40.0, 5.0))]);

        // On empty space nothing was begun; the scroll ends, and the lift
        // is not a tap.
        touch.press(at(100.0, 100.0), true, true, SLACK);
        assert_eq!(touch.held(), menu.map(|input| shifted(input, 95.0)));
        assert_eq!(
            touch.slide(at(101.0, 100.0), Some((101.0, 100.0))),
            [Input::Motion(at(101.0, 100.0))]
        );
        assert_eq!(
            touch.lift(at(101.0, 100.0)),
            [Input::Release(at(101.0, 100.0))]
        );
    }

    /// `input` moved by `by` along both axes.
    fn shifted(input: Input, by: f64) -> Input {
        let moved = |p: Pointer| Pointer {
            x: p.x + by,
            y: p.y + by,
            ..p
        };
        match input {
            Input::Press(p) => Input::Press(moved(p)),
            Input::Release(p) => Input::Release(moved(p)),
            other => other,
        }
    }

    #[test]
    fn no_menu_where_there_is_none_or_once_the_finger_went_somewhere() {
        let mut touch = TouchSequence::default();
        touch.press(at(5.0, 5.0), false, false, SLACK);
        assert!(!touch.awaits_hold());
        assert_eq!(touch.held(), []);
        touch.lift(at(5.0, 5.0));

        touch.press(at(5.0, 5.0), false, true, SLACK);
        touch.slide(at(16.0, 5.0), Some((16.0, 5.0)));
        // Coming back does not make it a held finger again.
        touch.slide(at(5.0, 5.0), Some((5.0, 5.0)));
        assert!(!touch.awaits_hold());
        assert_eq!(touch.held(), []);
        touch.lift(at(5.0, 5.0));

        assert_eq!(touch.held(), [], "no finger is down");
        assert_eq!(touch.slide(at(5.0, 5.0), None), []);
        assert_eq!(touch.lift(at(5.0, 5.0)), []);
    }

    #[test]
    fn the_second_press_of_a_double_tap_neither_scrolls_nor_holds() {
        let mut touch = TouchSequence::default();
        touch.press(at(100.0, 100.0), true, true, SLACK);
        touch.lift(at(100.0, 100.0));
        assert_eq!(touch.press(at(100.0, 100.0), true, true, SLACK), []);
        touch.double_tap();
        assert!(!touch.awaits_hold());
        assert_eq!(
            touch.slide(at(140.0, 100.0), Some((140.0, 100.0))),
            [Input::Motion(at(140.0, 100.0))]
        );
        assert_eq!(
            touch.lift(at(140.0, 100.0)),
            [Input::Release(at(140.0, 100.0))]
        );
    }

    /// A pointer with Ctrl and Shift held.
    fn modified(x: f64, y: f64) -> Pointer {
        Pointer {
            ctrl: true,
            shift: true,
            ..at(x, y)
        }
    }

    #[test]
    fn a_scroll_and_a_tap_take_no_modifiers() {
        // The view would zoom for Ctrl with a wheel, and add to the
        // selection for Shift with a click: a finger means neither.
        let mut touch = TouchSequence::default();
        touch.press(modified(100.0, 100.0), true, false, SLACK);
        assert_eq!(
            touch.slide(modified(105.0, 100.0), Some((105.0, 100.0))),
            [Input::Wheel {
                at: at(105.0, 100.0),
                dx: 5.0,
                dy: 0.0
            }]
        );
        assert_eq!(
            touch.lift(modified(105.0, 100.0)),
            [
                Input::Press(at(100.0, 100.0)),
                Input::Release(at(100.0, 100.0))
            ]
        );
        // An edit keeps them, as a mouse's does.
        let p = modified(5.0, 5.0);
        assert_eq!(touch.press(p, false, false, SLACK), [Input::Press(p)]);
        assert_eq!(touch.slide(p, None), [Input::Motion(p)]);
        assert_eq!(touch.lift(p), [Input::Release(p)]);
    }

    #[test]
    fn a_slide_is_measured_from_where_the_finger_came_down() {
        // Up to the slack and no further, along either axis or both.
        for (dx, dy) in [(10.0, 0.0), (0.0, 10.0), (6.0, 8.0)] {
            let mut touch = TouchSequence::default();
            touch.press(at(100.0, 100.0), false, true, SLACK);
            touch.slide(at(100.0 + dx, 100.0 + dy), None);
            assert!(touch.awaits_hold(), "{dx}, {dy}");
            touch.slide(at(100.0 + 1.1 * dx, 100.0 + 1.1 * dy), None);
            assert!(!touch.awaits_hold(), "{dx}, {dy}");
        }
        for (dx, dy) in [(25.0, 0.0), (0.0, 25.0), (15.0, 20.0)] {
            let mut touch = TouchSequence::default();
            let tap = [
                Input::Press(at(100.0, 100.0)),
                Input::Release(at(100.0, 100.0)),
            ];
            let to = at(100.0 + dx, 100.0 + dy);
            touch.press(at(100.0, 100.0), true, false, SLACK);
            touch.slide(to, None);
            assert_eq!(touch.lift(to), tap, "{dx}, {dy}");
            let to = at(100.0 + 1.1 * dx, 100.0 + 1.1 * dy);
            touch.press(at(100.0, 100.0), true, false, SLACK);
            touch.slide(to, None);
            assert_eq!(touch.lift(to), [], "{dx}, {dy}");
        }

        // A slow scroll adds up: each step is short, the way is long.
        let mut touch = TouchSequence::default();
        touch.press(at(100.0, 100.0), true, true, SLACK);
        for step in 1..=6 {
            let x = 100.0 + 5.0 * f64::from(step);
            touch.slide(at(x, 100.0), Some((x, 100.0)));
            assert_eq!(touch.awaits_hold(), step <= 2, "step {step}");
        }
        assert_eq!(touch.lift(at(130.0, 100.0)), []);

        // The way is the event's, whatever finger the scroll follows.
        touch.press(at(100.0, 100.0), true, true, SLACK);
        touch.slide(at(100.0, 100.0), Some((500.0, 500.0)));
        assert!(touch.awaits_hold());
        assert!(matches!(
            touch.lift(at(100.0, 100.0))[..],
            [Input::Press(_), Input::Release(_)]
        ));
        touch.press(at(100.0, 100.0), true, true, SLACK);
        touch.slide(at(500.0, 500.0), Some((100.0, 100.0)));
        assert!(!touch.awaits_hold());
        assert_eq!(touch.lift(at(100.0, 100.0)), []);
    }

    #[test]
    fn a_finger_taken_away_calls_off_what_it_began() {
        // With no finger down too: a front end has one call for a pointer
        // that was taken away, and a mouse's drag ends by it as well.
        assert_eq!(TouchSequence::default().cancel(), [Input::Cancel]);

        let mut touch = TouchSequence::default();
        touch.press(at(5.0, 5.0), false, true, SLACK);
        assert_eq!(touch.cancel(), [Input::Cancel]);
        assert!(!touch.awaits_hold());
        assert_eq!(touch.lift(at(5.0, 5.0)), []);
    }
}
