//! The piano roll's display list.

use std::collections::HashMap;

use daw_arrange::scene::{Align, Rgba};
use daw_arrange::{ClipFrame, Env, Prim, Rect, Scene, TimeGrid, track_colors};
use daw_midi::NoteData;
use daw_midi::grid::Meter;
use daw_model::{Note, Project, TrackId};

use crate::layer::Layer;
use crate::{PianoRoll, is_black, lyrics, note_name};

/// The stretches of time that the notes of the layers above cover on one
/// key. Before one is looked for they are put in order and overlapping
/// ones made one, so a note finds whether it is under another without a
/// look at each: with the whole song in view that is every note of the
/// key.
#[derive(Default)]
struct Covered {
    /// From and to, in song ticks.
    spans: Vec<(i64, i64)>,
    /// Notes came in since the stretches were last put in order.
    unsettled: bool,
}

impl Covered {
    /// Takes a note in.
    fn add(&mut self, note: &NoteData) {
        self.spans.push((note.start.0, note.end().0));
        self.unsettled = true;
    }

    /// Orders the stretches by start, which also orders their ends: no
    /// two overlap after it.
    fn settle(&mut self) {
        self.unsettled = false;
        self.spans.sort_unstable();
        self.spans.dedup_by(|next, kept| {
            let overlap = next.0 < kept.1;
            if overlap {
                kept.1 = kept.1.max(next.1);
            }
            overlap
        });
    }

    /// Whether a note above sounds during some of `note`.
    fn covers(&mut self, note: &NoteData) -> bool {
        if self.unsettled {
            self.settle();
        }
        let (start, end) = (note.start.0, note.end().0);
        // The first stretch that ends after the note starts is the one
        // that starts earliest of those that do.
        let reaching = self.spans.partition_point(|&(_, to)| to <= start);
        self.spans
            .get(reaching)
            .is_some_and(|&(from, _)| from < end)
    }
}

const NOTE_RADIUS: f64 = 2.0;
/// How much of its colour an audio clip behind the notes has.
const CLIP_STRENGTH: f64 = 0.16;
/// The height of the line a clip's name is written on, and the least
/// room a name is written in, in pixels.
const CLIP_LABEL_HEIGHT: f64 = 16.0;
const CLIP_LABEL_ROOM: f64 = 12.0;
/// How much of its colour a faded instrument's note keeps.
const FADED_STRENGTH: f64 = 0.3;
/// How far a note under another instrument's note sticks out above and
/// below it, in pixels.
const STACKED_GROWTH: f64 = 2.0;

/// A note in view, what it is in the song and its bar.
type Bar<'a> = (&'a Note, NoteData, Rect);

impl PianoRoll {
    /// A layer's notes in view, with their bars.
    fn bars<'a>(&self, l: &Layer<'a>) -> Vec<Bar<'a>> {
        let (n, v, rows) = (self.notes_rect(), self.grid_view(), self.visible_keys());
        let placed = l.notes.iter().filter_map(|note| {
            let d = l.in_song(note);
            let r = v.note_rect(&d);
            let r = Rect::new(r.x + n.x, r.y + n.y + 0.5, r.w.max(2.0), r.h - 1.0);
            let visible = rows.contains(&d.key) && r.right() >= n.x && r.x <= n.right();
            visible.then_some((note, d, r))
        });
        placed.collect()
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
    // The audio clips, behind every note: framed as on the arrange view,
    // but see-through, so that the grid and the selected time still
    // show, and named where there is room.
    for clip in pr.clip_boxes(project) {
        let color = colors.get(&clip.track).copied().unwrap_or(pal.highlight);
        let frame = ClipFrame::of(&pal, color, clip.muted);
        let r = clip.rect;
        s.push(Prim::RoundRect {
            r,
            radius: ClipFrame::RADIUS,
            fill: frame.tint.with_alpha(CLIP_STRENGTH),
            stroke: frame.stroke,
            stroke_width: 1.0,
        });
        // The name ends where the clip or the view does.
        let x = ClipFrame::name_x(r.x, n.x);
        let room = r.right().min(n.right()) - x - ClipFrame::NAME_INSET;
        if room > CLIP_LABEL_ROOM && r.h >= CLIP_LABEL_HEIGHT {
            let line = Rect::new(x, r.y + 1.0, room, CLIP_LABEL_HEIGHT);
            s.text(line, clip.label, pal.text, false);
        }
    }

    // Notes, layer over layer in their tracks' colours.
    let color = |l: &Layer| colors.get(&l.track).copied().unwrap_or(pal.highlight);
    // Faded instruments are scenery: faint, flat and behind the rest.
    // The words of a layer's notes, where they are shown: written once
    // every bar is drawn, so that no bar covers the words under another.
    let words = |notes: &[Bar]| {
        let bars = notes.iter().map(|(note, _, r)| (*note, *r));
        let shown = pr.lyrics_shown.then(|| lyrics::place(bars, pr.key_height));
        shown.unwrap_or_default()
    };
    let mut written: Vec<(lyrics::Placed, Rgba)> = Vec::new();
    let faded_text = pal.background.mix(pal.text, 2.0 * FADED_STRENGTH);
    for l in &pr.in_view(pr.scenery(project)) {
        let fill = pal.background.mix(color(l), FADED_STRENGTH);
        let notes = pr.bars(l);
        for (_, _, r) in &notes {
            s.rect(*r, fill);
        }
        written.extend(words(&notes).into_iter().map(|p| (p, faded_text)));
    }
    // Shown ones: selected notes in the highlight colour, muted ones
    // greyed, velocity as opacity. A note under another instrument's note
    // on the same key is drawn taller, so its outline stays in sight.
    let visible: Vec<_> = layers.iter().map(|l| pr.bars(l)).collect();
    let mut above: HashMap<u8, Covered> = HashMap::new();
    let mut hidden_under: Vec<Vec<bool>> = vec![Vec::new(); layers.len()];
    for (i, notes) in visible.iter().enumerate().rev() {
        let mut covered = |d: &NoteData| above.get_mut(&d.key).is_some_and(|c| c.covers(d));
        hidden_under[i] = notes.iter().map(|(_, d, _)| covered(d)).collect();
        for (_, d, _) in notes {
            above.entry(d.key).or_default().add(d);
        }
    }
    for ((l, notes), under) in layers.iter().zip(&visible).zip(&hidden_under) {
        let own = color(l);
        // A bar that holds its words shows those, not the note's name.
        let (inside, below): (Vec<_>, Vec<_>) = words(notes).into_iter().partition(|p| p.inside);
        let mut inside: HashMap<usize, lyrics::Placed> =
            inside.into_iter().map(|p| (p.bar, p)).collect();
        written.extend(below.into_iter().map(|p| (p, pal.text)));
        for (at, ((note, d, r), under)) in notes.iter().zip(under).enumerate() {
            let id = &note.id;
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
            let text = if fill.luminance() > 0.55 {
                pal.text
            } else {
                pal.highlighted_text
            };
            if let Some(words) = inside.remove(&at) {
                s.text(words.r, words.text, text, false);
            } else if r.w > 28.0 && pr.key_height >= 12.0 {
                s.text(
                    Rect::new(r.x + 3.0, r.y, r.w - 4.0, r.h),
                    note_name(d.key, pr.accidentals),
                    text,
                    false,
                );
            }
        }
    }
    for (placed, color) in written {
        s.text(placed.r, placed.text, color, false);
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

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;

    fn covered(notes: impl IntoIterator<Item = (i64, i64)>) -> Covered {
        let mut covered = Covered::default();
        for (start, length) in notes {
            covered.add(&NoteData::new(start, length, 60, 1.0));
        }
        covered
    }

    #[test]
    fn a_note_is_covered_by_a_note_that_sounds_during_it() {
        // Lengths and gaps of every kind, from a fixed scramble of numbers.
        let mut seed = 7u64;
        let mut next = |below: i64| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            (seed >> 33) as i64 % below
        };
        let above: Vec<_> = (0..200).map(|_| (next(1_000), next(40))).collect();
        let mut spans = covered(above.iter().copied());
        for _ in 0..2_000 {
            let (start, length) = (next(1_100) - 50, next(40));
            let overlaps = |&(s, l): &(i64, i64)| s < start + length && start < s + l;
            let note = NoteData::new(start, length, 60, 1.0);
            let expected = above.iter().any(overlaps);
            assert_eq!(spans.covers(&note), expected, "{start} for {length}");
        }
    }

    #[test]
    fn a_long_song_in_view_is_not_searched_note_by_note() {
        // Notes with gaps between them, so none makes one stretch with
        // its neighbour.
        let count = 200_000;
        let mut spans = covered((0..count).map(|k| (k * 10, 5)));
        assert!(!spans.covers(&NoteData::new(-10, 5, 60, 1.0)));
        assert_eq!(spans.spans.len(), count as usize);
        let start = Instant::now();
        let under = (0..count).filter(|k| spans.covers(&NoteData::new(k * 10 + 7, 2, 60, 1.0)));
        assert_eq!(under.count(), 0);
        // A look at every stretch for every note would be 40 000 million
        // looks; this is 200 000 searches.
        assert!(start.elapsed().as_millis() < 500, "{:?}", start.elapsed());
    }
}
