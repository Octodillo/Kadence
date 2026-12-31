//! What the arrange view draws on a track's row: a clip with its frame,
//! name, waveform, fades and handles, and a picture of an instrument's
//! notes along the whole song.

use daw_core::level;
use daw_core::time::{TempoMap, TickTime};
use daw_model::{Clip, Track};

use crate::scene::{Palette, Prim, Rect, Rgba, Scene};
use crate::{Arrange, Env, Peaks};

/// The colours of a clip's frame, the same wherever a clip is drawn. What
/// a view adds (a selected clip's outline, the band behind the name) is
/// the view's own.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClipFrame {
    /// The clip's colour: its track's, or grey when it is muted.
    pub tint: Rgba,
    /// The fill of a clip that covers what is behind it.
    pub fill: Rgba,
    /// The line around it.
    pub stroke: Rgba,
}

impl ClipFrame {
    /// How round the frame's corners are.
    pub const RADIUS: f64 = 3.0;
    /// The space between the frame's left edge and the clip's name.
    pub const NAME_INSET: f64 = 4.0;

    /// The frame of a clip on a track of `color`.
    pub fn of(pal: &Palette, color: Rgba, muted: bool) -> Self {
        let tint = if muted { pal.disabled_text } else { color };
        Self {
            tint,
            fill: pal.background.mix(tint, 0.30),
            stroke: pal.background.mix(tint, 0.85),
        }
    }

    /// Where the name starts in a frame from `left` on, in a view that
    /// starts at `view_left`: it stays in sight when the clip starts off
    /// the left edge.
    pub fn name_x(left: f64, view_left: f64) -> f64 {
        left.max(view_left) + Self::NAME_INSET
    }
}

/// Segments a fade curve is drawn with.
const FADE_SEGMENTS: usize = 24;
/// Clips shorter than this get no name header.
const HEADER_MIN_HEIGHT: f64 = 28.0;
const HEADER_HEIGHT: f64 = 16.0;
/// Space above and below an instrument row's note picture.
const NOTES_MARGIN: f64 = 4.0;

/// One clip of the track in `row`, in the track's colour.
pub(crate) fn draw_clip(
    s: &mut Scene,
    a: &mut Arrange,
    env: &Env,
    row: usize,
    clip: &Clip,
    color: Rgba,
) {
    let pal = a.palette;
    let r = a.clip_rect(row, clip);
    let selected = a.selection.contains(&clip.id);
    let frame = ClipFrame::of(&pal, color, clip.muted);
    let tint = frame.tint;
    let stroke = if selected {
        pal.highlight
    } else {
        frame.stroke
    };
    s.push(Prim::RoundRect {
        r,
        radius: ClipFrame::RADIUS,
        fill: frame.fill,
        stroke,
        stroke_width: if selected { 2.0 } else { 1.0 },
    });
    let mut body = Rect::new(r.x + 1.0, r.y + 1.0, r.w - 2.0, r.h - 2.0);
    if body.w < 2.0 || body.h < 2.0 {
        return;
    }
    s.push(Prim::PushClip(body));
    if r.h >= HEADER_MIN_HEIGHT {
        let header = Rect::new(body.x, body.y, body.w, HEADER_HEIGHT);
        s.rect(header, tint.mix(pal.background, 0.15));
        let on_tint = if tint.luminance() > 0.6 {
            Rgba::rgb(0x23, 0x26, 0x27)
        } else {
            Rgba::rgb(0xff, 0xff, 0xff)
        };
        // Keep the name visible when the clip starts off the left edge, and
        // clear of the fade-in handle on audio clips (always, so it doesn't
        // shift when the handles appear).
        let handle = if a.handles(row, clip).is_some() {
            a.handle_px + 2.0
        } else {
            0.0
        };
        let tx = ClipFrame::name_x(header.x, 0.0) + handle;
        s.text(
            Rect::new(tx, header.y, header.right() - tx - 2.0, header.h),
            &clip.name,
            on_tint,
            false,
        );
        body.y += HEADER_HEIGHT;
        body.h -= HEADER_HEIGHT;
    }
    let ink = pal.text.mix(tint, 0.45);
    let content = Content {
        outer: r,
        body,
        ink,
    };
    let handles = audio(s, a, env, row, clip, &content);
    s.pop_clip();
    // The handles are drawn over the clip's edge.
    if let Some(h) = handles {
        draw_handles(s, &h, clip, pal, ink);
    }
}

/// Where a clip's content is drawn: the clip's whole rectangle, the part
/// under its name (which the scene is clipped to), and the colour.
#[derive(Copy, Clone)]
struct Content {
    outer: Rect,
    body: Rect,
    ink: Rgba,
}

/// A clip's waveform at the clip's gain and its fades. Returns the
/// handles to draw once the scene is no longer clipped to the clip, while
/// they are in use.
fn audio(
    s: &mut Scene,
    a: &mut Arrange,
    env: &Env,
    row: usize,
    clip: &Clip,
    content: &Content,
) -> Option<crate::Handles> {
    let path = env.resolve(&clip.source);
    if let Peaks::Ready(cache) = a.peaks.get(&path) {
        waveform(s, a, env, clip, &cache, content);
    }
    let handles = a.handles(row, clip)?;
    fades(s, content, &handles, clip, a.palette.background);
    a.active_handles(row, clip).map(|_| handles)
}

/// A small picture of the notes of the instrument track in `row`, along
/// the whole song, in the track's colour. Muted notes are faint. The key
/// range is that of every note of the track, so the picture keeps its
/// scale while the view scrolls.
pub(crate) fn note_picture(s: &mut Scene, a: &Arrange, row: usize, track: &Track, color: Rgba) {
    let keys = track.notes.iter().map(|n| n.key);
    let (Some(lo), Some(hi)) = (keys.clone().min(), keys.max()) else {
        return;
    };
    let body = Rect::new(
        0.0,
        a.row_y(row) + NOTES_MARGIN,
        a.width,
        a.track_height - 2.0 * NOTES_MARGIN,
    );
    let pal = a.palette;
    let ink = pal.text.mix(color, 0.45);
    let faint = pal.background.mix(ink, 0.35);
    // At least an octave, so a few notes don't fill the row.
    let span = f64::from((hi - lo).max(11) + 1);
    let lo = f64::from(lo) - (span - f64::from(hi - lo + 1)) / 2.0;
    let nh = (body.h / span).max(1.0);
    let range = a.view.visible(a.width);
    // Sorted by start: nothing after the first note past the view shows.
    let shown = track.notes.partition_point(|n| n.start < range.end);
    for n in &track.notes[..shown] {
        let end = TickTime(n.start.0 + n.length.0);
        if end <= range.start {
            continue;
        }
        let (x0, w) = a.view.x_span(n.start, n.length);
        let y = body.bottom() - (f64::from(n.key) - lo + 1.0) * nh;
        let fill = if n.muted { faint } else { ink };
        s.rect(Rect::new(x0, y, w, nh.max(1.0)), fill);
    }
}

/// Fade curves over the waveform, with the faded-out part dimmed.
fn fades(s: &mut Scene, content: &Content, h: &crate::Handles, clip: &Clip, background: Rgba) {
    let Content {
        outer: r,
        body,
        ink,
    } = *content;
    let dim = background.with_alpha(0.45);
    // (from x, to x, shape, rising)
    let curves = [
        (r.x, h.fade_in_x, clip.fade_in.shape, true),
        (h.fade_out_x, r.right(), clip.fade_out.shape, false),
    ];
    for (x0, x1, shape, rising) in curves {
        let w = x1 - x0;
        if w < 1.0 {
            continue;
        }
        let y_at = |i: usize| {
            let t = i as f32 / FADE_SEGMENTS as f32;
            let g = shape.gain(if rising { t } else { 1.0 - t });
            body.bottom() - f64::from(g) * body.h
        };
        let step = w / FADE_SEGMENTS as f64;
        for i in 0..FADE_SEGMENTS {
            let xa = x0 + i as f64 * step;
            // Dim above the curve: what the fade takes away.
            let mid = (y_at(i) + y_at(i + 1)) / 2.0;
            s.rect(Rect::new(xa, body.y, step, mid - body.y), dim);
            s.push(Prim::Line {
                x0: xa,
                y0: y_at(i),
                x1: xa + step,
                y1: y_at(i + 1),
                color: ink,
                width: 1.5,
            });
        }
    }
}

/// The fade and gain handles: small squares along the clip's top edge (see
/// [`Arrange::handles`](crate::Arrange::handles)), filled where they are set
/// to something.
fn draw_handles(s: &mut Scene, h: &crate::Handles, clip: &Clip, pal: Palette, ink: Rgba) {
    let set = [
        (h.fade_in, !clip.fade_in.is_none()),
        (h.fade_out, !clip.fade_out.is_none()),
        (h.gain, clip.gain_db != 0.0),
    ];
    for (r, active) in set {
        s.push(Prim::RoundRect {
            r,
            radius: 2.0,
            fill: if active {
                pal.highlight
            } else {
                pal.background
            },
            stroke: if active { pal.highlight } else { ink },
            stroke_width: 1.0,
        });
    }
}

fn waveform(
    s: &mut Scene,
    a: &Arrange,
    env: &Env,
    clip: &Clip,
    cache: &daw_media::PeakCache,
    content: &Content,
) {
    let Content { body, ink, .. } = *content;
    let gain = level::db_to_gain(clip.gain_db) as f32;
    let offset = clip.offset;
    // Only the visible part of the clip.
    let x0 = body.x.max(0.0).floor();
    let x1 = body.right().min(a.width).ceil();
    let width = (x1 - x0) as usize;
    if width == 0 || cache.channels == 0 {
        return;
    }
    let clip_start = env.tempo.ticks_to_samples(clip.start, env.sample_rate).0;
    let ratio = f64::from(cache.sample_rate) / env.sample_rate;
    let file_frame = |x: f64| {
        let t = a.view.x_to_tick(x);
        // The offset is in the file's own frames.
        let engine = env.tempo.ticks_to_samples(t, env.sample_rate).0 - clip_start;
        ((engine.max(0) as f64 * ratio) as i64 + offset.0).max(0) as u64
    };
    let (f0, full) = (file_frame(x0), file_frame(x1));
    // The file may end before the clip does.
    let f1 = full.min(cache.frames);
    if f1 <= f0 {
        return;
    }
    let drawn = ((f1 - f0) as f64 / (full - f0) as f64 * width as f64).round() as usize;
    let channels = cache.channels.min(2);
    let lane_h = body.h / channels as f64;
    let mut columns = Vec::new();
    for ch in 0..channels {
        cache.query(ch, f0, f1, drawn.max(1), &mut columns);
        // Drawn at the clip's gain so a gain change shows.
        if gain != 1.0 {
            for (lo, hi) in &mut columns {
                *lo = (*lo * gain).clamp(-1.0, 1.0);
                *hi = (*hi * gain).clamp(-1.0, 1.0);
            }
        }
        s.push(Prim::Wave {
            r: Rect::new(
                x0,
                body.y + ch as f64 * lane_h,
                columns.len() as f64,
                lane_h,
            ),
            columns: std::mem::take(&mut columns),
            color: ink,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_muted_clip_loses_its_colour_and_a_name_stays_in_sight() {
        let pal = Palette::default();
        let red = Rgba::rgb(0xda, 0x44, 0x53);
        let plain = ClipFrame::of(&pal, red, false);
        let muted = ClipFrame::of(&pal, red, true);
        assert_eq!(plain.tint, red);
        assert_eq!(muted.tint, pal.disabled_text);
        assert_ne!(plain.stroke, muted.stroke);
        assert_ne!(plain.fill, muted.fill);
        assert_eq!(ClipFrame::name_x(40.0, 0.0), 40.0 + ClipFrame::NAME_INSET);
        assert_eq!(ClipFrame::name_x(-300.0, 0.0), ClipFrame::NAME_INSET);
        assert_eq!(ClipFrame::name_x(10.0, 48.0), 48.0 + ClipFrame::NAME_INSET);
    }
}
