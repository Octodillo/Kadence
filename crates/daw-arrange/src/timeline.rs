//! What every timeline-style editor draws the same way: the bar ruler and
//! the bar, beat and step lines behind the content.
//!
//! Zoomed out, lines and bar numbers thin out to every second, fourth,
//! eighth bar and so on, counted from the first bar. Numbers need more room
//! than lines, so they skip more bars, and as both skip by powers of two
//! every numbered bar has a line.

use std::ops::Range;

use daw_core::time::TickTime;
use daw_midi::grid::{LineKind, Meter};

use crate::scene::{Palette, Rect, Rgba, Scene};
use crate::snap::{MIN_LINE_SPACING, adaptive_grid, bar_stride};
use crate::view::TimelineView;

/// Bar numbers closer together than this are thinned out.
const LABEL_SPACING: f64 = 48.0;

/// The bars and beats of a timeline as one editor shows them.
#[derive(Copy, Clone)]
pub struct TimeGrid<'a> {
    pub view: TimelineView,
    pub meter: &'a Meter,
    /// The item x of the view's left edge.
    pub x: f64,
    /// The width of the view.
    pub width: f64,
    pub palette: Palette,
}

impl TimeGrid<'_> {
    fn visible(&self) -> Range<TickTime> {
        self.view.visible(self.width)
    }

    /// The item x of a line or a number at `t`.
    fn x_of(&self, t: TickTime) -> f64 {
        self.x + self.view.tick_to_x(t)
    }

    /// The colour of a grid line of `kind`.
    pub fn line_color(&self, kind: LineKind) -> Rgba {
        let pal = self.palette;
        let strength = match kind {
            LineKind::Bar => 0.22,
            LineKind::Beat => 0.12,
            LineKind::Step => 0.06,
        };
        pal.background.mix(pal.text, strength)
    }

    /// Bar, beat and step lines from `top` to `bottom`, as fine as the zoom
    /// has room for.
    pub fn grid_lines(&self, s: &mut Scene, top: f64, bottom: f64) {
        let ppt = self.view.px_per_tick();
        let range = self.visible();
        let mut line = |t: TickTime, kind: LineKind| {
            let x = self.x + self.view.tick_to_x(t).round() + 0.5;
            s.vline(x, top, bottom, self.line_color(kind), 1.0);
        };
        match adaptive_grid(ppt, MIN_LINE_SPACING) {
            Some(grid) => {
                for l in grid.lines(range, self.meter) {
                    // A grid line is a bar line even if the grid is finer.
                    let bar = self.meter.bar_at(l.tick).start == l.tick;
                    line(l.tick, if bar { LineKind::Bar } else { l.kind });
                }
            }
            None => {
                let stride = bar_stride(ppt, MIN_LINE_SPACING, self.meter, range.start);
                let shown = bars(self.meter, range.clone(), stride);
                for t in shown.filter(|&t| t >= range.start) {
                    line(t, LineKind::Bar);
                }
            }
        }
    }

    /// Bar numbers with a tick under each, in a ruler `height` tall at the
    /// top of the item. The caller draws the ruler's background and clips.
    ///
    /// The last numbered bar before the left edge is drawn too, so its
    /// number stays until it has scrolled out.
    pub fn ruler_labels(&self, s: &mut Scene, height: f64) {
        let text = self.palette.text;
        let range = self.visible();
        let ppt = self.view.px_per_tick();
        let stride = bar_stride(ppt, LABEL_SPACING, self.meter, range.start);
        for t in bars(self.meter, range, stride) {
            let x = self.x_of(t);
            let tick = x.round() + 0.5;
            s.vline(tick, height * 0.5, height, text.with_alpha(0.5), 1.0);
            s.text(
                Rect::new(x + 3.0, 0.0, LABEL_SPACING * stride as f64, height),
                (self.meter.bar_at(t).index + 1).to_string(),
                text,
                false,
            );
        }
    }
}

/// The starts of every `stride`th bar, counting from bar 0, from the last
/// one at or before `range.start` to the end of `range`.
fn bars(meter: &Meter, range: Range<TickTime>, stride: i64) -> impl Iterator<Item = TickTime> {
    let first = meter.bar_at(range.start).index;
    let first = first - first.rem_euclid(stride);
    let starts = (0..).map(move |i| meter.bar_start(first + i * stride));
    starts.take_while(move |&t| t < range.end)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::Prim;

    /// A view 400 px wide whose left edge is at item x 50.
    fn grid(meter: &Meter, px_per_beat: f64, scroll_x: f64) -> TimeGrid<'_> {
        TimeGrid {
            view: TimelineView {
                px_per_beat,
                scroll_x,
            },
            meter,
            x: 50.0,
            width: 400.0,
            palette: Palette::default(),
        }
    }

    /// The x and colour of each grid line.
    fn lines(grid: &TimeGrid) -> Vec<(f64, Rgba)> {
        let mut s = Scene::default();
        grid.grid_lines(&mut s, 10.0, 90.0);
        let line = |p: &Prim| match p {
            Prim::Line {
                x0,
                y0,
                x1,
                y1,
                color,
                ..
            } => {
                assert_eq!((x0, *y0, *y1), (x1, 10.0, 90.0));
                (*x0, *color)
            }
            other => panic!("not a line: {other:?}"),
        };
        s.prims.iter().map(line).collect()
    }

    /// The number and x of each ruler label.
    fn labels(grid: &TimeGrid) -> Vec<(String, f64)> {
        let mut s = Scene::default();
        grid.ruler_labels(&mut s, 24.0);
        let label = |p: &Prim| match p {
            Prim::Text { text, r, .. } => Some((text.clone(), r.x)),
            _ => None,
        };
        s.prims.iter().filter_map(label).collect()
    }

    #[test]
    fn bars_and_beats_are_drawn_from_the_views_left_edge() {
        // 20 px per beat: 4/4 bars are 80 px, with room for beats only.
        let meter = Meter::default();
        let g = grid(&meter, 20.0, 0.0);
        let (bar, beat) = (g.line_color(LineKind::Bar), g.line_color(LineKind::Beat));
        let line = |i: i32| {
            (
                50.5 + 20.0 * f64::from(i),
                if i % 4 == 0 { bar } else { beat },
            )
        };
        assert_eq!(lines(&g), (0..=20).map(line).collect::<Vec<_>>());
        let number = |i: i32| ((i + 1).to_string(), 53.0 + 80.0 * f64::from(i));
        assert_eq!(labels(&g), (0..=5).map(number).collect::<Vec<_>>());
    }

    #[test]
    fn zoomed_out_every_few_bars_get_a_line_and_fewer_a_number() {
        // 1 px per beat: bars are 4 px, so a line every fourth bar (16 px)
        // and a number every sixteenth (64 px).
        let meter = Meter::default();
        let g = grid(&meter, 1.0, 0.0);
        let bar = g.line_color(LineKind::Bar);
        let drawn = lines(&g);
        assert_eq!(drawn.len(), 26);
        assert_eq!(drawn[..3], [(50.5, bar), (66.5, bar), (82.5, bar)]);
        let numbers: Vec<String> = labels(&g).into_iter().map(|(n, _)| n).collect();
        assert_eq!(numbers, ["1", "17", "33", "49", "65", "81", "97"]);
    }

    #[test]
    fn a_number_stays_until_it_has_scrolled_out() {
        // Scrolled by 6 px, bar 1's number starts 3 px left of the view and
        // is still partly in it; no line is drawn left of the view.
        let meter = Meter::default();
        let g = grid(&meter, 1.0, 6.0);
        let numbers = labels(&g);
        assert_eq!(numbers[0], ("1".to_string(), 47.0));
        assert_eq!(numbers[1], ("17".to_string(), 111.0));
        assert_eq!(lines(&g)[0].0, 60.5);
    }
}
