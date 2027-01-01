//! How the notes' lyrics are written on them.
//!
//! A note shows both halves of its lyric: the spelling, then what is sung
//! between slashes, as phonetic writing is set apart in text ("Glo
//! /glɔ/"). Notes of one instrument that start together with the same
//! words are one stop of the line, and the words are written once, on
//! the highest of them.
//!
//! The words go inside the note's bar where it has the room. A short bar
//! has them beside it, on the row under it or the row over it: the first
//! of the two that is free of bars and of other words for their whole
//! length, or else the one that is free for longer, if that is worth
//! reading. There they may run on as far as the row is free; words that
//! come later on that row cut them short. Where neither row is free the
//! bar holds what it can of them.

use std::collections::HashMap;

use daw_arrange::Rect;
use daw_model::Lyric;

use crate::draw::Bar;
use crate::spans::Spans;

/// The least room worth writing in, in pixels, for words that would
/// fill it: shorter words need only their own length.
const ROOM: f64 = 16.0;
/// What a character is taken to be wide, in pixels. The display list does
/// not know the font: this decides only where words go and which give
/// way, and the room they get is all that is free, so that the toolkit
/// cuts short only what really does not fit.
const CHAR_WIDTH: f64 = 7.0;
/// The room kept before words inside a bar, and between words that
/// follow each other on a row.
pub(crate) const INSET: f64 = 3.0;
/// The lowest row in which text is written inside a bar.
pub(crate) const LEAST_ROW: f64 = 12.0;

/// What a note shows of `lyric`, if it has one.
pub(crate) fn label(lyric: &Lyric) -> Option<String> {
    match (lyric.text(), lyric.ipa()) {
        ("", "") => None,
        (text, "") => Some(text.to_owned()),
        ("", ipa) => Some(format!("/{ipa}/")),
        (text, ipa) => Some(format!("{text} /{ipa}/")),
    }
}

/// How wide `text` is taken to be: marks that sit on the letter before
/// them (as much of phonetic writing does) take no room.
fn width(text: &str) -> f64 {
    let combining = |c: &char| ('\u{300}'..='\u{36f}').contains(c);
    text.chars().filter(|c| !combining(c)).count() as f64 * CHAR_WIDTH
}

/// The rectangle of the text inside a bar, its name or its words, in a
/// note grid that begins at `left`: it stays in sight when the bar
/// starts off the left edge.
pub(crate) fn inside(bar: Rect, left: f64) -> Rect {
    let x = bar.x.max(left) + INSET;
    Rect::new(x, bar.y, bar.right() - 1.0 - x, bar.h)
}

/// Where a lyric is written.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Placed {
    pub text: String,
    pub r: Rect,
    /// Inside the note's bar, where the note's name would be; otherwise
    /// on a row beside it.
    pub inside: bool,
    /// Which layer's note it is, and which of that layer's bars.
    pub layer: usize,
    pub bar: usize,
}

/// Words to be written, before they have a place.
struct Wanted {
    text: String,
    layer: usize,
    bar: usize,
}

/// The words each layer's notes show, one for each stop and text, on
/// the highest note that has them. Bars come in the order notes are
/// kept in: by start, then by key.
fn wanted(layers: &[Vec<Bar>]) -> Vec<Wanted> {
    let mut all = Vec::new();
    for (layer, bars) in layers.iter().enumerate() {
        // The words of the stop being read, from where in `all`.
        let mut stop = (None, all.len());
        for (bar, b) in bars.iter().enumerate() {
            let Some(text) = label(&b.note.lyric) else {
                continue;
            };
            if stop.0 != Some(b.note.start) {
                stop = (Some(b.note.start), all.len());
            }
            match all[stop.1..]
                .iter_mut()
                .find(|w: &&mut Wanted| w.text == text)
            {
                Some(lower) => lower.bar = bar,
                None => all.push(Wanted { text, layer, bar }),
            }
        }
    }
    all
}

/// Places the lyrics of the notes in view, given layer by layer with
/// their bars, in a note grid `grid` whose rows are `row` high. See the
/// module for the rules.
pub(crate) fn place(layers: &[Vec<Bar>], row: f64, grid: Rect) -> Vec<Placed> {
    let mut wanted = wanted(layers);
    if wanted.is_empty() {
        return Vec::new();
    }
    let rect = |w: &Wanted| layers[w.layer][w.bar].rect;
    // From the left, so that words on a row meet those before them.
    wanted.sort_by(|a, b| rect(a).x.total_cmp(&rect(b).x));
    // What the bars take of each key's row, in whole pixels.
    let mut taken: HashMap<u8, Spans> = HashMap::new();
    for b in layers.iter().flatten() {
        let row = taken.entry(b.data.key).or_default();
        row.add(b.rect.x.floor() as i64, b.rect.right().ceil() as i64);
    }
    let mut placed: Vec<Placed> = Vec::new();
    // The last words written on each key's row.
    let mut last_on: HashMap<u8, usize> = HashMap::new();
    for w in wanted {
        let b = &layers[w.layer][w.bar];
        let (bar, key) = (b.rect, b.data.key);
        let needs = width(&w.text);
        let worth = needs.min(ROOM);
        let put = |r: Rect, inside: bool| Placed {
            text: w.text.clone(),
            r,
            inside,
            layer: w.layer,
            bar: w.bar,
        };
        let within = inside(bar, grid.x);
        if row >= LEAST_ROW && within.w - INSET >= needs {
            placed.push(put(within, true));
            continue;
        }
        // Beside the bar: under it first, as words are set under notes.
        let x = bar.x.max(grid.x);
        let beside = [key.checked_sub(1), key.checked_add(1)]
            .into_iter()
            .flatten();
        let rooms = beside.filter(|_| row >= LEAST_ROW).filter_map(|line| {
            let y = bar.y + (f64::from(key) - f64::from(line)) * row;
            if y < grid.y || y + bar.h > grid.bottom() {
                return None;
            }
            // Words that begin where these would are in the way; words
            // from further left give way, and keep what is worth reading.
            let before = last_on.get(&line).map(|&at| placed[at].r.x);
            if before.is_some_and(|before| before > x - worth - INSET) {
                return None;
            }
            let bars = taken
                .get_mut(&line)
                .and_then(|t| t.free_from(x.floor() as i64));
            let room = bars.map_or(grid.right() - x, |room| room as f64 - INSET);
            (room >= worth).then_some((line, Rect::new(x, y, room, bar.h)))
        });
        // The first row that holds them whole, or else the roomier.
        let rooms: Vec<(u8, Rect)> = rooms.collect();
        let whole = rooms.iter().find(|(_, r)| r.w >= needs);
        let roomier = rooms.iter().max_by(|a, b| a.1.w.total_cmp(&b.1.w));
        let free = whole.or(roomier).copied();
        match free {
            Some((line, r)) => {
                if let Some(&before) = last_on.get(&line) {
                    let before = &mut placed[before].r;
                    before.w = before.w.min(x - INSET - before.x);
                }
                last_on.insert(line, placed.len());
                placed.push(put(r, false));
            }
            // What the bar holds of them, if that is worth reading.
            None if row >= LEAST_ROW && within.w >= worth => placed.push(put(within, true)),
            None => {}
        }
    }
    placed
}

#[cfg(test)]
mod tests {
    use daw_core::time::TickTime;
    use daw_midi::NoteData;
    use daw_model::Note;

    use super::*;

    const ROW: f64 = 14.0;
    const GRID: Rect = Rect {
        x: 0.0,
        y: 0.0,
        w: 1000.0,
        h: 127.0 * ROW,
    };

    fn note(start: i64, key: u8, text: &str, ipa: &str) -> Note {
        let mut note = Note::new(TickTime(start), TickTime(10), key, 0.8);
        note.lyric = Lyric::new(text, ipa);
        note
    }

    /// A layer's bars: each note at `x` and `w` wide, on its key's row.
    fn layer<'a>(notes: &'a [(Note, f64, f64)]) -> Vec<Bar<'a>> {
        let bar = |(note, x, w): &'a (Note, f64, f64)| Bar {
            note,
            data: NoteData::new(note.start.0, note.length.0, note.key, note.velocity),
            rect: Rect::new(*x, (127.0 - f64::from(note.key)) * ROW + 0.5, *w, ROW - 1.0),
        };
        notes.iter().map(bar).collect()
    }

    fn y_of(key: u8) -> f64 {
        (127.0 - f64::from(key)) * ROW + 0.5
    }

    #[test]
    fn a_lyric_shows_its_spelling_and_what_is_sung() {
        assert_eq!(label(&Lyric::default()), None);
        assert_eq!(label(&Lyric::new("Glo", "")).unwrap(), "Glo");
        assert_eq!(label(&Lyric::new("", "glɔ")).unwrap(), "/glɔ/");
        assert_eq!(label(&Lyric::new("Glo", "glɔ")).unwrap(), "Glo /glɔ/");
        // A mark on a letter takes no room of its own.
        assert_eq!(width("/ɔ̃ː/"), 4.0 * CHAR_WIDTH);
    }

    #[test]
    fn words_go_inside_a_bar_with_room_and_under_a_short_one() {
        let notes = [
            (note(0, 60, "Glo", "glɔ"), 10.0, 80.0),
            (note(50, 60, "", ""), 100.0, 80.0),
            (note(100, 60, "Glo", "glɔ"), 200.0, 20.0),
        ];
        let placed = place(&[layer(&notes)], ROW, GRID);
        assert_eq!(placed.len(), 2, "a note without words shows none");
        assert!(placed[0].inside);
        assert_eq!(placed[0].r, Rect::new(13.0, y_of(60), 76.0, 13.0));
        assert_eq!((placed[0].layer, placed[0].bar), (0, 0));
        // Under the bar, with all the row has free.
        assert!(!placed[1].inside);
        assert_eq!(placed[1].r, Rect::new(200.0, y_of(59), 800.0, 13.0));
        assert_eq!(placed[1].bar, 2);
        // Rows too low for text show none.
        assert!(place(&[layer(&notes)], 8.0, GRID).is_empty());
    }

    #[test]
    fn a_short_word_needs_only_its_own_length() {
        // One letter under a short bar, with a bar soon after on that row.
        let notes = [
            (note(0, 60, "O", ""), 10.0, 6.0),
            (note(5, 59, "", ""), 22.0, 40.0),
        ];
        let placed = place(&[layer(&notes)], ROW, GRID);
        assert_eq!(placed.len(), 1);
        assert_eq!(placed[0].r, Rect::new(10.0, y_of(59), 9.0, 13.0));
    }

    #[test]
    fn words_keep_off_the_bars_beside_their_own() {
        // A line that steps down: the row under each note soon holds the
        // next note, so the words go over it, where they have room.
        let down = [
            (note(0, 62, "Glo", "glɔ"), 10.0, 20.0),
            (note(10, 61, "ri", "ri"), 32.0, 20.0),
            (note(20, 60, "a", "ɑ"), 54.0, 20.0),
        ];
        let placed = place(&[layer(&down)], ROW, GRID);
        let rows: Vec<f64> = placed.iter().map(|p| p.r.y).collect();
        assert_eq!(rows, [y_of(63), y_of(62), y_of(59)]);
        // Room that holds the words whole is enough, and ends before
        // the bar that follows on that row.
        let fits = [
            (note(0, 60, "Glo", ""), 10.0, 20.0),
            (note(10, 59, "", ""), 40.0, 20.0),
        ];
        let placed = place(&[layer(&fits)], ROW, GRID);
        assert_eq!(placed[0].r, Rect::new(10.0, y_of(59), 27.0, 13.0));
        // Another instrument's bar is as much in the way.
        let one = [(note(0, 60, "Glo", "glɔ"), 10.0, 20.0)];
        let other = [
            (note(0, 59, "", ""), 0.0, 100.0),
            (note(0, 61, "", ""), 0.0, 100.0),
        ];
        let placed = place(&[layer(&other), layer(&one)], ROW, GRID);
        // Both rows are taken: the bar holds what it can.
        assert_eq!(placed.len(), 1);
        assert!(placed[0].inside);
        assert_eq!(
            placed[0].r,
            inside(Rect::new(10.0, y_of(60), 20.0, 13.0), 0.0)
        );
        assert_eq!((placed[0].layer, placed[0].bar), (1, 0));
    }

    #[test]
    fn words_on_a_row_end_where_the_next_begin_and_go_when_there_is_no_room() {
        let line = |step: f64| -> Vec<(Note, f64, f64)> {
            let at = |i: i64| (note(i * 10, 60, "Glo", "glɔ"), i as f64 * step, step - 1.0);
            (0..4).map(at).collect()
        };
        // Close together: each is cut where the next begins, the last
        // has the rest of the row.
        let notes = line(30.0);
        let close = place(&[layer(&notes)], ROW, GRID);
        assert_eq!(close.len(), 4);
        assert!(close.iter().all(|p| p.r.y == y_of(59)));
        assert_eq!(close[0].r.w, 27.0);
        assert_eq!(close[3].r.w, 910.0);
        // With the whole song in view, words that would begin within a
        // few pixels of those before them find that row taken and go to
        // the other, and so on: what is left is what can be read.
        let notes = line(6.0);
        let far = place(&[layer(&notes)], ROW, GRID);
        assert!(far.len() < 4, "{far:?}");
        for (a, b) in far.iter().zip(far.iter().skip(1)) {
            assert!(a.r.y != b.r.y || a.r.right() <= b.r.x, "{a:?} {b:?}");
        }
        // Two voices that start together, the lower with a bar under it:
        // its words go over it, and the upper voice's, which would be on
        // that row too, go over their own bar.
        let voices = [
            (note(0, 59, "", ""), 0.0, 100.0),
            (note(0, 60, "Glo", "glɔ"), 10.0, 10.0),
            (note(0, 62, "Ky", "ki"), 10.0, 10.0),
        ];
        let placed = place(&[layer(&voices)], ROW, GRID);
        let rows: Vec<f64> = placed.iter().map(|p| p.r.y).collect();
        assert_eq!(rows, [y_of(61), y_of(63)]);
        // A second voice between the two: its words are on another row
        // and cut nothing.
        let two = [
            (note(0, 60, "Glo", "glɔ"), 0.0, 10.0),
            (note(5, 70, "Ky", "ki"), 15.0, 10.0),
            (note(10, 60, "ri", "ri"), 60.0, 10.0),
        ];
        let placed = place(&[layer(&two)], ROW, GRID);
        assert_eq!(placed[0].r.w, 57.0);
        assert_eq!(placed[1].r.w, 985.0);
    }

    #[test]
    fn a_chord_with_the_same_words_shows_them_once_on_its_highest_note() {
        let chord = [
            (note(0, 60, "Glo", "glɔ"), 10.0, 20.0),
            (note(0, 64, "ri", "ri"), 10.0, 20.0),
            (note(0, 67, "Glo", "glɔ"), 10.0, 20.0),
        ];
        let placed = place(&[layer(&chord)], ROW, GRID);
        let shown: Vec<(&str, usize)> = placed.iter().map(|p| (p.text.as_str(), p.bar)).collect();
        // Another voice's words between the two do not part them.
        assert_eq!(shown, [("Glo /glɔ/", 2), ("ri /ri/", 1)]);
        // Wide bars: the words are inside the highest, and the others
        // keep their names.
        let wide = chord.clone().map(|(n, x, _)| (n, x, 200.0));
        let placed = place(&[layer(&wide)], ROW, GRID);
        assert_eq!(placed.len(), 2);
        assert!(placed.iter().all(|p| p.inside && p.bar != 0));
    }

    #[test]
    fn words_stay_in_sight_at_the_edges() {
        let grid = Rect::new(50.0, 0.0, 500.0, 127.0 * ROW);
        // A long note that starts left of the view: its words begin
        // where the view does.
        let long = [(note(0, 60, "Glo", "glɔ"), -300.0, 600.0)];
        let placed = place(&[layer(&long)], ROW, grid);
        assert_eq!(placed[0].r.x, 50.0 + INSET);
        // In the lowest row there is nothing under the bar: over it.
        let grid = Rect::new(0.0, 0.0, 500.0, y_of(60) - 0.5 + ROW);
        let low = [(note(0, 60, "Glo", "glɔ"), 10.0, 20.0)];
        let placed = place(&[layer(&low)], ROW, grid);
        assert_eq!(placed[0].r.y, y_of(61));
    }
}
