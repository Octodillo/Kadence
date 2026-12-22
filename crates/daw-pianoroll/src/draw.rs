//! The piano roll's display list.

use std::collections::HashMap;

use daw_arrange::scene::{Align, Rgba};
use daw_arrange::{Env, Prim, Rect, Scene, TimeGrid, track_colors};
use daw_core::time::TickTime;
use daw_midi::NoteData;
use daw_midi::grid::Meter;
use daw_model::{NoteUid, Project, TrackId, TrackKind};

use crate::layer::Layer;
use crate::{PianoRoll, is_black, note_name};

const NOTE_RADIUS: f64 = 2.0;
/// How much of its colour a faded instrument's note keeps.
const FADED_STRENGTH: f64 = 0.3;
/// How far a note under another instrument's note sticks out above and
/// below it, in pixels.
const STACKED_GROWTH: f64 = 2.0;

/// How many keys tall an audio clip is.
const CLIP_KEYS: f64 = 6.0;
/// The top key of the first audio track's clips, and how much lower each
/// further track's start, so that they don't cover each other.
const CLIP_TOP_KEY: u8 = 66;
const CLIP_STEP: u8 = 7;

/// The audio clips, behind the notes: at their time, in their track's
/// colour, named with their file so their height isn't read as a pitch.
fn clips(s: &mut Scene, pr: &PianoRoll, project: &Project, colors: &HashMap<TrackId, Rgba>) {
    let pal = pr.palette;
    let n = pr.notes_rect();
    let v = pr.grid_view();
    let audio = project.tracks.iter().filter(|t| t.kind == TrackKind::Audio);
    for (i, track) in audio.enumerate() {
        // Past the bottom key they start over at the top.
        let step = (i % usize::from(CLIP_TOP_KEY / CLIP_STEP)) as u8;
        let top = n.y + v.key_to_y(CLIP_TOP_KEY - step * CLIP_STEP);
        let color = colors.get(&track.id).copied().unwrap_or(pal.highlight);
        for clip in &track.clips {
            let x0 = n.x + pr.view.tick_to_x(clip.start);
            let x1 = n.x + pr.view.tick_to_x(TickTime(clip.start.0 + clip.length.0));
            let r = Rect::new(x0, top, x1 - x0, CLIP_KEYS * pr.key_height);
            if r.right() < n.x || r.x > n.right() || r.bottom() < n.y || r.y > n.bottom() {
                continue;
            }
            let tint = if clip.muted { pal.disabled_text } else { color };
            s.push(Prim::RoundRect {
                r,
                radius: NOTE_RADIUS * 2.0,
                fill: pal.background.mix(tint, 0.25).with_alpha(0.7),
                stroke: pal.background.mix(tint, 0.85),
                stroke_width: 1.0,
            });
            let file = clip
                .source
                .file_name()
                .unwrap_or_default()
                .to_string_lossy();
            let same = clip.source.file_stem().is_some_and(|f| f == &*clip.name);
            let label = if same {
                file.into_owned()
            } else {
                format!("{} · {file}", clip.name)
            };
            // The name stays in sight when the clip starts off the left.
            let tx = r.x.max(n.x) + 4.0;
            if r.right() - tx > 12.0 {
                let line = Rect::new(tx, r.y + 1.0, r.right() - tx - 2.0, pr.key_height);
                s.text(line, label, pal.text, false);
            }
        }
    }
}

pub(crate) fn scene(pr: &PianoRoll, project: &Project, env: &Env) -> Scene {
    let pal = pr.palette;
    let (w, h) = (pr.width, pr.height);
    let mut s = Scene::default();
    s.rect(Rect::new(0.0, 0.0, w, h), pal.background);
    let n = pr.notes_rect();
    let vel = pr.velocity_rect();
    let line = pal.background.mix(pal.text, 0.15);
    // Only the notes that can be in view: the rest are not visited.
    let layers = pr.in_view(pr.layers(project));
    let current = pr.current_of(&layers);
    let v = pr.grid_view();
    let meter = pr.meter(project);

    // Key rows: black keys darker, a stronger line under each C.
    s.push(Prim::PushClip(n));
    let rows = pr.visible_keys();
    for key in rows.clone() {
        let y = n.y + v.key_to_y(key);
        let row = Rect::new(n.x, y, n.w, pr.key_height);
        if is_black(key) {
            s.rect(row, pal.alternate_background.mix(pal.text, 0.04));
        }
        if key % 12 == 0 {
            s.hline(y + pr.key_height - 0.5, n.x, n.right(), line, 1.0);
        }
    }

    let timeline = pr.timeline(&meter);
    timeline.grid_lines(&mut s, n.y, vel.bottom());

    // The selected stretch of time, behind the notes and the stems.
    let range = pr.time_range().map(|(from, to)| {
        let (x0, x1) = (pr.view.tick_to_x(from), pr.view.tick_to_x(to));
        (n.x + x0.max(0.0), n.x + x1.min(n.w))
    });
    let range = range.filter(|(x0, x1)| x1 > x0);
    if let Some((x0, x1)) = range {
        let stretch = Rect::new(x0, n.y, x1 - x0, vel.bottom() - n.y);
        s.push(Prim::PopClip);
        s.rect(stretch, pal.highlight.with_alpha(0.12));
        s.push(Prim::PushClip(n));
    }

    let colors: HashMap<TrackId, Rgba> = track_colors(project).map(|(t, c)| (t.id, c)).collect();
    clips(&mut s, pr, project, &colors);

    // Notes, layer over layer in their tracks' colours.
    let color = |l: &Layer| colors.get(&l.track).copied().unwrap_or(pal.highlight);
    // A layer's notes in view, with their rectangles.
    let in_view = |l: &Layer| -> Vec<(NoteUid, NoteData, Rect)> {
        let notes = l.notes.iter();
        let placed = notes.filter_map(|note| {
            let d = l.in_song(note);
            let r = v.note_rect(&d);
            let r = Rect::new(r.x + n.x, r.y + n.y + 0.5, r.w.max(2.0), r.h - 1.0);
            let visible = rows.contains(&d.key) && r.right() >= n.x && r.x <= n.right();
            visible.then_some((note.id, d, r))
        });
        placed.collect()
    };
    // Faded instruments are scenery: faint, flat and behind the rest.
    for l in &pr.in_view(pr.scenery(project)) {
        let fill = pal.background.mix(color(l), FADED_STRENGTH);
        for (_, _, r) in in_view(l) {
            s.rect(r, fill);
        }
    }
    // Shown ones: selected notes in the highlight colour, muted ones
    // greyed, velocity as opacity. A note under another instrument's note
    // on the same key is drawn taller, so its outline stays in sight.
    let visible: Vec<_> = layers.iter().map(in_view).collect();
    let mut above: HashMap<u8, Vec<(i64, i64)>> = HashMap::new();
    let mut hidden_under: Vec<Vec<bool>> = vec![Vec::new(); layers.len()];
    for (i, notes) in visible.iter().enumerate().rev() {
        let covered = |d: &NoteData| {
            let over = above.get(&d.key).into_iter().flatten();
            over.into_iter()
                .any(|&(start, end)| start < d.end().0 && d.start.0 < end)
        };
        hidden_under[i] = notes.iter().map(|(_, d, _)| covered(d)).collect();
        for (_, d, _) in notes {
            above.entry(d.key).or_default().push((d.start.0, d.end().0));
        }
    }
    for ((l, notes), under) in layers.iter().zip(&visible).zip(&hidden_under) {
        let own = color(l);
        for ((id, d, r), under) in notes.iter().zip(under) {
            let r = if *under {
                Rect::new(r.x, r.y - STACKED_GROWTH, r.w, r.h + 2.0 * STACKED_GROWTH)
            } else {
                *r
            };
            let selected = pr.selection.contains(id);
            let base = match (selected, d.muted) {
                (true, _) => pal.highlight,
                (false, true) => pal.disabled_text,
                (false, false) => own,
            };
            let strength = if d.muted { 0.25 } else { 1.0 };
            let fill = pal
                .background
                .mix(base, (0.45 + 0.55 * d.velocity) * strength);
            let stroke = if selected {
                pal.text
            } else {
                base.mix(pal.text, 0.3)
            };
            s.push(Prim::RoundRect {
                r,
                radius: NOTE_RADIUS,
                fill,
                stroke,
                stroke_width: 1.0,
            });
            if r.w > 28.0 && pr.key_height >= 12.0 {
                let text = if fill.luminance() > 0.55 {
                    pal.text
                } else {
                    pal.highlighted_text
                };
                s.text(
                    Rect::new(r.x + 3.0, r.y, r.w - 4.0, r.h),
                    note_name(d.key, pr.accidentals),
                    text,
                    false,
                );
            }
        }
    }
    // A take being recorded, outlined in the highlight colour.
    let live_origin = current.map_or(0, |l| l.origin.0);
    for d in &pr.live {
        if !rows.contains(&d.key) {
            continue;
        }
        let mut d = *d;
        d.start.0 += live_origin;
        let mut r = v.note_rect(&d);
        r.x += n.x;
        r.y += n.y;
        s.push(Prim::RoundRect {
            r: Rect::new(r.x, r.y + 0.5, r.w.max(2.0), r.h - 1.0),
            radius: NOTE_RADIUS,
            fill: pal.highlight.with_alpha(0.35),
            stroke: pal.highlight,
            stroke_width: 1.0,
        });
    }
    if let Some(b) = pr.band() {
        s.push(Prim::RoundRect {
            r: b,
            radius: 0.0,
            fill: pal.highlight.with_alpha(0.2),
            stroke: pal.highlight,
            stroke_width: 1.0,
        });
    }
    s.push(Prim::PopClip);

    // Velocity lane.
    s.rect(vel, pal.alternate_background);
    s.hline(vel.y + 0.5, 0.0, w, line, 1.0);
    if !layers.is_empty() {
        let (top, lane) = pr.velocity_lane();
        s.push(Prim::PushClip(vel));
        // Stems of the shown instruments, in their colours.
        let stems = layers.iter().flat_map(|l| {
            let own = color(l);
            let notes = l.notes.iter();
            notes.map(move |note| (own, note.id, l.in_song(note)))
        });
        for (own, id, d) in stems {
            let x = n.x + v.note_rect(&d).x;
            if x < n.x - 4.0 || x > n.right() + 4.0 {
                continue;
            }
            let top = top + lane.velocity_to_y(d.velocity);
            let c = match (pr.selection.contains(&id), d.muted) {
                (true, _) => pal.highlight,
                (false, true) => pal.disabled_text.with_alpha(0.55),
                (false, false) => own.mix(pal.text, 0.2).with_alpha(0.8),
            };
            s.vline(x + 0.5, top, vel.bottom(), c, 2.0);
            s.rect(Rect::new(x - 2.0, top - 2.0, 5.0, 5.0), c);
        }
        s.push(Prim::PopClip);
    }

    pr.draw_lanes(&mut s, project);

    // Keyboard strip. Keys are light and dark whatever the colour scheme,
    // taken from the scheme's own darkest and lightest colours.
    let kb = Rect::new(0.0, n.y, pr.keyboard_width, n.h);
    let (dark, light) = if pal.background.luminance() < pal.text.luminance() {
        (pal.background, pal.text)
    } else {
        (pal.text, pal.background)
    };
    let white_key = light.mix(dark, 0.06);
    let black_key = dark.mix(light, 0.12);
    let sounding = pr.audition().map(|a| a.key);
    s.push(Prim::PushClip(kb));
    s.rect(kb, white_key);
    for key in rows {
        let y = n.y + v.key_to_y(key);
        if sounding == Some(key) {
            // The key being auditioned, pressed down.
            let w = if is_black(key) {
                pr.keyboard_width * 0.62
            } else {
                pr.keyboard_width
            };
            s.rect(Rect::new(0.0, y, w, pr.key_height), pal.highlight);
        } else if is_black(key) {
            s.rect(
                Rect::new(0.0, y, pr.keyboard_width * 0.62, pr.key_height),
                black_key,
            );
        }
        if !is_black(key) {
            s.hline(
                y + pr.key_height - 0.5,
                0.0,
                pr.keyboard_width,
                white_key.mix(dark, 0.25),
                1.0,
            );
        }
        if key % 12 == 0 && pr.key_height >= 9.0 {
            s.push(Prim::Text {
                r: Rect::new(
                    pr.keyboard_width * 0.62,
                    y,
                    pr.keyboard_width * 0.38 - 2.0,
                    pr.key_height,
                ),
                text: note_name(key, pr.accidentals),
                color: dark.mix(light, 0.35),
                bold: false,
                align: Align::Left,
            });
        }
    }
    s.push(Prim::PopClip);
    s.vline(pr.keyboard_width - 0.5, n.y, h, line, 1.0);

    // Ruler with bar numbers.
    let rh = pr.ruler_height;
    s.rect(Rect::new(0.0, 0.0, w, rh), pal.alternate_background);
    s.hline(rh - 0.5, 0.0, w, line, 1.0);
    s.push(Prim::PushClip(Rect::new(n.x, 0.0, n.w, rh)));
    if let Some((x0, x1)) = range {
        s.rect(
            Rect::new(x0, 0.0, x1 - x0, rh),
            pal.highlight.with_alpha(0.35),
        );
    }
    timeline.ruler_labels(&mut s, rh);
    s.push(Prim::PopClip);

    // Playhead.
    let x = n.x + pr.view.tick_to_x(env.playhead);
    if (n.x - 2.0..w + 2.0).contains(&x) {
        s.vline(x, 0.0, pr.lanes_rect().bottom(), pal.highlight, 2.0);
    }
    s
}

impl PianoRoll {
    /// The timeline beside the keyboard, as the notes and the lanes under
    /// them show it.
    pub(crate) fn timeline<'a>(&self, meter: &'a Meter) -> TimeGrid<'a> {
        let n = self.notes_rect();
        TimeGrid {
            view: self.view,
            meter,
            x: n.x,
            width: n.w,
            palette: self.palette,
        }
    }
}
