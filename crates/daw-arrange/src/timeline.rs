//! What every timeline-style editor draws the same way: the bar ruler and
//! the bar, beat and step lines behind the content.

use std::ops::Range;

use daw_core::time::TickTime;
use daw_midi::grid::{LineKind, Meter};

use crate::scene::{Palette, Rect, Rgba, Scene};
use crate::snap::{MIN_LINE_SPACING, adaptive_grid, bar_stride};
use crate::view::TimelineView;

/// Bar numbers closer together than this are thinned out.
const LABEL_SPACING: f64 = 48.0;

/// A timeline as one editor shows it: the view, and where in the item tick
/// positions are drawn (`x` is the item x of the view's left edge).
#[derive(Copy, Clone)]
pub struct Timeline<'a> {
    pub view: TimelineView,
    pub meter: &'a Meter,
    pub x: f64,
    pub width: f64,
    pub palette: &'a Palette,
}

impl Timeline<'_> {
    fn visible(&self) -> Range<TickTime> {
        self.view.visible(self.width)
    }

    fn x_of(&self, t: TickTime) -> f64 {
        self.x + self.view.tick_to_x(t)
    }

    fn line_color(&self, kind: LineKind) -> Rgba {
        let pal = self.palette;
        pal.background.mix(
            pal.text,
            match kind {
                LineKind::Bar => 0.22,
                LineKind::Beat => 0.12,
                LineKind::Step => 0.06,
            },
        )
    }

    /// Bar, beat and step lines from `top` to `bottom`, as fine as the zoom
    /// has room for; zoomed far out, only every few bars.
    pub fn grid_lines(&self, s: &mut Scene, top: f64, bottom: f64) {
        let ppt = self.view.px_per_tick();
        let range = self.visible();
        let mut line = |t: TickTime, kind: LineKind| {
            let x = self.x_of(t).round() + 0.5;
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
                for t in bars(self.meter, range, stride) {
                    line(t, LineKind::Bar);
                }
            }
        }
    }

    /// Bar numbers with a tick under each, in a ruler `height` tall at the
    /// top of the item. The caller draws the ruler's background and clips.
    pub fn ruler_labels(&self, s: &mut Scene, height: f64) {
        let text = self.palette.text;
        let mut range = self.visible();
        // Include the bar that starts just off the left edge so its number shows.
        range.start = self.meter.bar_at(range.start).start;
        let stride = bar_stride(
            self.view.px_per_tick(),
            LABEL_SPACING,
            self.meter,
            range.start,
        );
        for t in bars(self.meter, range, stride) {
            let x = self.x_of(t);
            s.vline(
                x.round() + 0.5,
                height * 0.5,
                height,
                text.with_alpha(0.5),
                1.0,
            );
            s.text(
                Rect::new(x + 3.0, 0.0, LABEL_SPACING * stride as f64, height),
                (self.meter.bar_at(t).index + 1).to_string(),
                text,
                false,
            );
        }
    }
}

/// Bar starts in `range`, every `stride` bars counting from bar 0.
fn bars(meter: &Meter, range: Range<TickTime>, stride: i64) -> Vec<TickTime> {
    let mut out = Vec::new();
    let mut index = meter.bar_at(range.start).index;
    index -= index.rem_euclid(stride);
    loop {
        let t = meter.bar_start(index);
        if t >= range.end || out.len() > 10_000 {
            break;
        }
        if t >= range.start {
            out.push(t);
        }
        index += stride;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::Prim;

    fn lines_and_labels(px_per_beat: f64) -> (usize, Vec<String>) {
        let meter = Meter::default();
        let palette = Palette::default();
        let timeline = Timeline {
            view: TimelineView {
                px_per_beat,
                scroll_x: 0.0,
            },
            meter: &meter,
            x: 50.0,
            width: 400.0,
            palette: &palette,
        };
        let mut grid = Scene::default();
        timeline.grid_lines(&mut grid, 0.0, 100.0);
        let mut ruler = Scene::default();
        timeline.ruler_labels(&mut ruler, 24.0);
        let first_text = ruler.prims.iter().find_map(|p| match p {
            Prim::Text { r, .. } => Some(r.x),
            _ => None,
        });
        // Bar 1 is at the timeline's left edge, not the item's.
        assert_eq!(first_text, Some(53.0));
        (grid.prims.len(), ruler.texts().map(String::from).collect())
    }

    #[test]
    fn lines_thin_out_with_the_zoom_and_never_vanish() {
        // 100 px per beat: 400 px is one 4/4 bar, with lines finer than beats.
        let (lines, labels) = lines_and_labels(100.0);
        assert!(lines > 4, "{lines}");
        assert_eq!(labels, ["1", "2"]);
        // 1 px per beat: 100 bars in view, too close for a line each.
        let (lines, labels) = lines_and_labels(1.0);
        assert!((4..=50).contains(&lines), "{lines}");
        assert_eq!(labels[..3], ["1", "17", "33"]);
    }
}
