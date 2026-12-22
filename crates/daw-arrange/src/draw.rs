//! Builds the arrange view's display list.

use daw_model::Project;

use crate::automation::static_value;
use crate::clips::{draw_clip, note_picture};
use crate::colors::track_colors;
use crate::scene::{Prim, Rect, Scene};
use crate::timeline::TimeGrid;
use crate::{Arrange, Env};

pub(crate) fn scene(a: &mut Arrange, project: &Project, env: &Env) -> Scene {
    let pal = a.palette;
    let (w, h, rh) = (a.width, a.height, a.ruler_height);
    let mut s = Scene::default();
    s.rect(Rect::new(0.0, 0.0, w, h), pal.background);
    let meter = a.meter(project);
    let lanes = Rect::new(0.0, rh, w, (h - rh).max(0.0));
    let timeline = TimeGrid {
        view: a.view,
        meter: &meter,
        x: 0.0,
        width: w,
        palette: pal,
    };

    // Track lanes, alternating like a list view, the selected one tinted.
    let rows = project.tracks.len();
    let first = a.row_at_content(a.scroll_y, rows);
    let last = (a.row_at_content(a.scroll_y + lanes.h, rows) + 1).min(rows);
    let line = pal.background.mix(pal.text, 0.15);
    let lane_fill = pal.background.mix(pal.text, 0.04);
    let visible = || track_colors(project).enumerate().take(last).skip(first);
    for (row, (track, _)) in visible() {
        let y = a.row_y(row);
        let fill = if a.selected_track == Some(track.id) {
            pal.background.mix(pal.highlight, 0.12)
        } else if row % 2 == 1 {
            pal.alternate_background
        } else {
            pal.background
        };
        s.rect(Rect::new(0.0, y, w, a.track_height), fill);
        s.hline(y + a.track_height - 0.5, 0.0, w, line, 1.0);
        for i in 0..a.lane_rows(row).len() {
            let r = a.lane_rect(row, i);
            s.rect(r, lane_fill);
            s.hline(r.bottom() - 0.5, 0.0, w, line.mix(pal.background, 0.4), 1.0);
        }
    }

    let loop_x = env
        .loop_range
        .map(|(l0, l1)| (a.view.tick_to_x(l0), a.view.tick_to_x(l1)));
    if let Some((x0, x1)) = loop_x {
        s.rect(
            Rect::new(x0, rh, x1 - x0, lanes.h).intersect(&lanes),
            pal.highlight.with_alpha(0.07),
        );
    }

    // The selected stretch of time, behind everything on the tracks.
    let range_x = a.time_range().map(|(from, to)| {
        let (x0, x1) = (a.view.tick_to_x(from), a.view.tick_to_x(to));
        (x0.max(0.0), x1.min(w))
    });
    let range_x = range_x.filter(|(x0, x1)| x1 > x0);
    if let Some((x0, x1)) = range_x {
        let stretch = Rect::new(x0, rh, x1 - x0, lanes.h);
        s.rect(stretch, pal.highlight.with_alpha(0.12));
    }

    timeline.grid_lines(&mut s, lanes.y, lanes.bottom());

    s.push(Prim::PushClip(lanes));
    let range = a.view.visible(w);
    for (row, (track, color)) in visible() {
        note_picture(&mut s, a, row, track, color);
        for clip in &track.clips {
            if clip.start >= range.end || clip.start.0 + clip.length.0 <= range.start.0 {
                continue;
            }
            draw_clip(&mut s, a, env, row, clip, color);
        }
        for (i, lane_row) in a.lane_rows(row).iter().enumerate() {
            let Some(lane) = lane_row
                .lane_in(track)
                .filter(|l| !a.hidden_lanes.contains(&l.id))
            else {
                continue;
            };
            let r = a.lane_rect(row, i);
            if r.bottom() < a.ruler_height || r.y > a.height {
                continue;
            }
            let frame = a.frame_at(track, row, i, lane.target);
            let resting = static_value(a.params.as_ref(), track, lane.target);
            a.lanes.draw(&mut s, &frame, &pal, lane, resting, color);
        }
    }
    if let Some(r) = a.rubber_band() {
        s.push(Prim::RoundRect {
            r,
            radius: 0.0,
            fill: pal.highlight.with_alpha(0.15),
            stroke: pal.highlight,
            stroke_width: 1.0,
        });
    }
    s.push(Prim::PopClip);

    // The ruler: bar numbers over the lanes, with the loop range in it.
    let ruler = Rect::new(0.0, 0.0, w, rh);
    s.rect(ruler, pal.alternate_background);
    if let Some((x0, x1)) = loop_x {
        s.rect(
            Rect::new(x0, 0.0, x1 - x0, rh).intersect(&ruler),
            pal.highlight.with_alpha(0.35),
        );
        for x in [x0, x1] {
            s.vline(x, 0.0, h, pal.highlight.with_alpha(0.7), 1.0);
        }
    }
    if let Some((x0, x1)) = range_x {
        s.rect(
            Rect::new(x0, 0.0, x1 - x0, rh),
            pal.highlight.with_alpha(0.35),
        );
    }
    timeline.ruler_labels(&mut s, rh);
    s.hline(rh - 0.5, 0.0, w, line, 1.0);

    let x = a.view.tick_to_x(env.playhead);
    if (-2.0..w + 2.0).contains(&x) {
        s.vline(x, 0.0, h, pal.highlight, 2.0);
    }
    s
}
