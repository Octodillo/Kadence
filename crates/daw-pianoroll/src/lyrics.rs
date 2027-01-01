//! How the notes' lyrics are written on them.
//!
//! A note shows both halves of its lyric: the spelling, then what is sung
//! between slashes, as phonetic writing is set apart in text ("Glo
//! /glɔ/"). Notes of one instrument that start together with the same
//! words are one stop of the line, and the words are written once, on
//! the highest of them.
//!
//! What is sung has a star before it where the track's instrument sings
//! lyrics and cannot sing all of it ("Glo */glɔq/"), as linguists mark a
//! form that is not in the language; beside a bar such words are in the
//! palette's negative colour too.
//!
//! The words go inside the note's bar where it has the room. A short bar
//! has them beside it, on the row under it or the row over it: the first
//! of the two that is free of bars and of other words for their whole
//! length, or else the one that is free for longer, if that is worth
//! reading. There they may run on as far as the row is free; words that
//! come later on that row cut them short. Where neither row is free the
//! bar holds what it can of them.
//!
//! What is in the way is the bars of every instrument in sight, a little
//! past both edges of the view. The take being recorded is not: words
//! show through its bars. And words inside a bar are covered with the
//! bar when another instrument's note lies over it, as its name is.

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
/// How far past the edges of the view bars are still taken in, in
/// pixels: about the length of a lyric.
pub(crate) const REACH: f64 = 120.0;
/// The lowest row in which text is written, inside a bar or beside one.
pub(crate) const LEAST_ROW: f64 = 12.0;

/// The mark before what is sung when not all of it can be.
const UNSUNG: &str = "*";

/// What a note shows of its lyric: nothing of one that is empty.
/// `unsung` is whether its instrument cannot sing all of what is sung.
pub(crate) fn label(lyric: &Lyric, unsung: bool) -> String {
    let star = if unsung { UNSUNG } else { "" };
    match (lyric.text(), lyric.ipa()) {
        (text, "") => text.to_owned(),
        ("", ipa) => format!("{star}/{ipa}/"),
        (text, ipa) => format!("{text} {star}/{ipa}/"),
    }
}

/// How many characters wide `text` is taken to be: marks that sit on the
/// letter before them (as much of phonetic writing does) take no room.
fn letters(text: &str) -> usize {
    let combining = |c: &char| ('\u{300}'..='\u{36f}').contains(c);
    text.chars().filter(|c| !combining(c)).count()
}

/// How wide the [`label`] of `lyric` is taken to be, without writing it
/// out: at least one character.
fn measure(lyric: &Lyric, unsung: bool) -> f64 {
    let (text, ipa) = (letters(lyric.text()), letters(lyric.ipa()));
    // The slashes with their star, and the space between the two.
    let star = usize::from(unsung);
    let around = match (text, ipa) {
        (_, 0) => 0,
        (0, _) => 2 + star,
        _ => 3 + star,
    };
    (text + ipa + around).max(1) as f64 * CHAR_WIDTH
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
    /// Whether the note's instrument cannot sing all of the lyric.
    pub unsung: bool,
    pub r: Rect,
    /// Inside the note's bar, where the note's name would be; otherwise
    /// on a row beside it.
    pub inside: bool,
    /// Which layer's note it is, and which of that layer's bars.
    pub layer: usize,
    pub bar: usize,
}

/// Words to be written, before they have a place.
struct Wanted<'a> {
    lyric: &'a Lyric,
    layer: usize,
    bar: usize,
}

/// The words each layer's notes show, one for each stop and lyric, on
/// the highest note that has them. Bars come in the order notes are
/// kept in: by start, then by key.
fn wanted<'a>(layers: &[Vec<Bar<'a>>]) -> Vec<Wanted<'a>> {
    let mut all: Vec<Wanted> = Vec::new();
    for (layer, bars) in layers.iter().enumerate() {
        // The start of the stop being read, and where its words begin
        // in `all`.
        let mut stop = (None, all.len());
        for (bar, b) in bars.iter().enumerate() {
            let lyric = &b.note.lyric;
            if *lyric == Lyric::default() {
                continue;
            }
            if stop.0 != Some(b.note.start) {
                stop = (Some(b.note.start), all.len());
            }
            match all[stop.1..].iter_mut().find(|w| w.lyric == lyric) {
                Some(lower) => lower.bar = bar,
                None => all.push(Wanted { lyric, layer, bar }),
            }
        }
    }
    all
}

/// The rows beside the bars, and what is free of them for words.
struct Beside {
    /// What the bars take of each key's row, in whole pixels.
    bars: HashMap<u8, Spans>,
    /// The last words written on each key's row: which of those placed,
    /// and the least width they are worth reading at.
    last: HashMap<u8, (usize, f64)>,
}

impl Beside {
    fn of(layers: &[Vec<Bar>]) -> Self {
        let mut bars: HashMap<u8, Spans> = HashMap::new();
        for b in layers.iter().flatten() {
            let (from, to) = (b.rect.x.round(), b.rect.right().round());
            bars.entry(b.data.key)
                .or_default()
                .add(from as i64, to as i64);
        }
        let last = HashMap::new();
        Self { bars, last }
    }

    /// How much of the row of `key` is free from `x` on for words worth
    /// reading at `worth`: `None` where that much is not, and no end
    /// where no bar follows. Words from further left give way as long as
    /// they keep what they are worth; words that begin nearer are in the
    /// way.
    fn room(&mut self, placed: &[Placed], key: u8, x: f64, worth: f64) -> Option<f64> {
        if let Some(&(before, its_worth)) = self.last.get(&key)
            && placed[before].r.x > x - INSET - worth.max(its_worth)
        {
            return None;
        }
        let ahead = self.bars.get_mut(&key);
        let ahead = ahead.and_then(|bars| bars.free_from(x.round() as i64));
        let room = ahead.map_or(f64::INFINITY, |free| free as f64 - INSET);
        (room >= worth).then_some(room)
    }

    /// Takes the row of `key` from `x` on for the words placed next,
    /// and cuts short the words before them on it.
    fn take(&mut self, placed: &mut [Placed], key: u8, x: f64, worth: f64) {
        if let Some((before, _)) = self.last.insert(key, (placed.len(), worth)) {
            let before = &mut placed[before].r;
            before.w = before.w.min(x - INSET - before.x);
        }
    }
}

/// Places the lyrics of the notes in view, given layer by layer with
/// their bars, the first `faded` of them faded instruments', in a note
/// grid `grid` whose rows are `row` high. `unsung` says of a layer and a
/// lyric of it whether the layer's instrument cannot sing all of the
/// lyric. See the module for the rules.
pub(crate) fn place(
    layers: &[Vec<Bar>],
    faded: usize,
    row: f64,
    grid: Rect,
    unsung: &dyn Fn(usize, &Lyric) -> bool,
) -> Vec<Placed> {
    let mut wanted = wanted(layers);
    if wanted.is_empty() || row < LEAST_ROW {
        return Vec::new();
    }
    let rect = |w: &Wanted| layers[w.layer][w.bar].rect;
    // From the left, so that words on a row meet those before them, and
    // where two begin together, a shown instrument's before a faded one's.
    wanted.sort_by(|a, b| {
        let by_x = rect(a).x.total_cmp(&rect(b).x);
        by_x.then((a.layer < faded).cmp(&(b.layer < faded)))
    });
    let mut beside = Beside::of(layers);
    let mut placed: Vec<Placed> = Vec::new();
    for w in wanted {
        let b = &layers[w.layer][w.bar];
        let (bar, key) = (b.rect, b.data.key);
        let marked = unsung(w.layer, w.lyric);
        let needs = measure(w.lyric, marked);
        let worth = needs.min(ROOM);
        let put = |r: Rect, inside: bool| Placed {
            text: label(w.lyric, marked),
            unsung: marked,
            r,
            inside,
            layer: w.layer,
            bar: w.bar,
        };
        let within = inside(bar, grid.x);
        if within.w - INSET >= needs {
            placed.push(put(within, true));
            continue;
        }
        // Beside the bar, from where it begins, kept in sight at the
        // left edge for as long as the bar is.
        let x = bar.x.max(grid.x.min(bar.right()));
        // Under it first, as words are set under notes; only rows wholly
        // in view, whose bars are known.
        let rows = [key.checked_sub(1), key.checked_add(1)];
        let rows = rows.into_iter().flatten().filter_map(|line| {
            let y = bar.y + (f64::from(key) - f64::from(line)) * row;
            let in_view = y >= grid.y && y + bar.h <= grid.bottom();
            let room = in_view.then(|| beside.room(&placed, line, x, worth));
            room.flatten().map(|room| (line, y, room))
        });
        // The first row that holds the words whole, or else the roomier
        // (the first, of two alike).
        let mut best: Option<(u8, f64, f64)> = None;
        for candidate in rows {
            let better = best.is_none_or(|best| best.2 < needs && candidate.2 > best.2);
            if better {
                best = Some(candidate);
            }
        }
        match best {
            Some((line, y, room)) => {
                // The edge of the view is not in the way: what runs
                // past it is clipped.
                let w = room.min((grid.right() - x).max(needs));
                beside.take(&mut placed, line, x, worth);
                placed.push(put(Rect::new(x, y, w, bar.h), false));
            }
            // What the bar holds of them, if that is worth reading.
            None if within.w >= worth => placed.push(put(within, true)),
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

    /// The words placed where every instrument sings all of them.
    fn place(layers: &[Vec<Bar>], faded: usize, row: f64, grid: Rect) -> Vec<Placed> {
        super::place(layers, faded, row, grid, &|_, _| false)
    }

    /// Only the lyrics their layer's instrument cannot sing are marked,
    /// and the star is counted in the room they need.
    #[test]
    fn words_an_instrument_cannot_sing_are_marked() {
        // A bar with the room for seven letters and a half.
        let room = 7.5 * CHAR_WIDTH + 2.0 * INSET;
        let sings = [(note(0, 60, "", "glɔq"), 100.0, room)];
        let plays = [(note(0, 72, "", "glɔq"), 100.0, room)];
        let layers = [layer(&sings), layer(&plays)];
        let placed = super::place(&layers, 0, ROW, GRID, &|layer, lyric| {
            layer == 0 && lyric.ipa().contains('q')
        });
        let of = |layer: usize| placed.iter().find(|p| p.layer == layer).unwrap();
        assert_eq!((of(0).text.as_str(), of(0).unsung), ("*/glɔq/", true));
        assert_eq!((of(1).text.as_str(), of(1).unsung), ("/glɔq/", false));
        // Six letters fit in the bar, seven with the star do too, but
        // not in one a letter shorter.
        assert!(of(0).inside && of(1).inside);
        let room = 6.5 * CHAR_WIDTH + 2.0 * INSET;
        let sings = [(note(0, 60, "", "glɔq"), 100.0, room)];
        let plays = [(note(0, 72, "", "glɔq"), 100.0, room)];
        let layers = [layer(&sings), layer(&plays)];
        let placed = super::place(&layers, 0, ROW, GRID, &|layer, _| layer == 0);
        let of = |layer: usize| placed.iter().find(|p| p.layer == layer).unwrap();
        assert!(!of(0).inside && of(1).inside);
    }

    #[test]
    fn a_lyric_shows_its_spelling_and_what_is_sung() {
        for (text, ipa, shown) in [
            ("Glo", "", "Glo"),
            ("", "glɔ", "/glɔ/"),
            ("Glo", "glɔ", "Glo /glɔ/"),
        ] {
            let lyric = Lyric::new(text, ipa);
            assert_eq!(label(&lyric, false), shown);
            // Measured as it is written.
            assert_eq!(
                measure(&lyric, false),
                shown.chars().count() as f64 * CHAR_WIDTH
            );
        }
        // What cannot all be sung has a star before it.
        for (text, ipa, shown) in [("", "glɔq", "*/glɔq/"), ("Glo", "glɔq", "Glo */glɔq/")] {
            let lyric = Lyric::new(text, ipa);
            assert_eq!(label(&lyric, true), shown);
            assert_eq!(
                measure(&lyric, true),
                shown.chars().count() as f64 * CHAR_WIDTH
            );
        }
        // A mark on a letter takes no room of its own, and words of
        // marks alone still take some.
        assert_eq!(measure(&Lyric::new("", "ɔ̃ː"), false), 4.0 * CHAR_WIDTH);
        assert_eq!(measure(&Lyric::new("\u{301}", ""), false), CHAR_WIDTH);
    }

    #[test]
    fn words_go_inside_a_bar_with_room_and_under_a_short_one() {
        let notes = [
            (note(0, 60, "Glo", "glɔ"), 10.0, 80.0),
            (note(50, 60, "", ""), 100.0, 80.0),
            (note(100, 60, "Glo", "glɔ"), 200.0, 20.0),
        ];
        let placed = place(&[layer(&notes)], 0, ROW, GRID);
        assert_eq!(placed.len(), 2, "a note without words shows none");
        assert!(placed[0].inside);
        assert_eq!(placed[0].r, Rect::new(13.0, y_of(60), 76.0, 13.0));
        assert_eq!((placed[0].layer, placed[0].bar), (0, 0));
        // Under the bar, with all the row has free.
        assert!(!placed[1].inside);
        assert_eq!(placed[1].r, Rect::new(200.0, y_of(59), 800.0, 13.0));
        assert_eq!(placed[1].bar, 2);
        // Rows too low for text show none.
        assert!(place(&[layer(&notes)], 0, 8.0, GRID).is_empty());
    }

    #[test]
    fn a_short_word_needs_only_its_own_length() {
        // One letter under a short bar, with a bar soon after on that row.
        let notes = [
            (note(0, 60, "O", ""), 10.0, 6.0),
            (note(5, 59, "", ""), 22.0, 40.0),
        ];
        let placed = place(&[layer(&notes)], 0, ROW, GRID);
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
        let placed = place(&[layer(&down)], 0, ROW, GRID);
        let rows: Vec<f64> = placed.iter().map(|p| p.r.y).collect();
        assert_eq!(rows, [y_of(63), y_of(62), y_of(59)]);
        // Room that holds the words whole is enough, and ends before
        // the bar that follows on that row.
        let fits = [
            (note(0, 60, "Glo", ""), 10.0, 20.0),
            (note(10, 59, "", ""), 40.0, 20.0),
        ];
        let placed = place(&[layer(&fits)], 0, ROW, GRID);
        assert_eq!(placed[0].r, Rect::new(10.0, y_of(59), 27.0, 13.0));
        // Another instrument's bar is as much in the way.
        let one = [(note(0, 60, "Glo", "glɔ"), 10.0, 20.0)];
        let other = [
            (note(0, 59, "", ""), 0.0, 100.0),
            (note(0, 61, "", ""), 0.0, 100.0),
        ];
        let placed = place(&[layer(&other), layer(&one)], 0, ROW, GRID);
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
        let close = place(&[layer(&notes)], 0, ROW, GRID);
        assert_eq!(close.len(), 4);
        assert!(close.iter().all(|p| p.r.y == y_of(59)));
        let widths: Vec<f64> = close.iter().map(|p| p.r.w).collect();
        assert_eq!(widths, [27.0, 27.0, 27.0, 910.0]);
        // With the whole song in view, words that would begin within a
        // few pixels of those before them find that row taken and go to
        // the other, and so on: what is left is what can be read.
        let notes = line(6.0);
        let far = place(&[layer(&notes)], 0, ROW, GRID);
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
        let placed = place(&[layer(&voices)], 0, ROW, GRID);
        let rows: Vec<f64> = placed.iter().map(|p| p.r.y).collect();
        assert_eq!(rows, [y_of(61), y_of(63)]);
        // A second voice between the two: its words are on another row
        // and cut nothing.
        let two = [
            (note(0, 60, "Glo", "glɔ"), 0.0, 10.0),
            (note(5, 70, "Ky", "ki"), 15.0, 10.0),
            (note(10, 60, "ri", "ri"), 60.0, 10.0),
        ];
        let placed = place(&[layer(&two)], 0, ROW, GRID);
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
        let placed = place(&[layer(&chord)], 0, ROW, GRID);
        let shown: Vec<(&str, usize)> = placed.iter().map(|p| (p.text.as_str(), p.bar)).collect();
        // Another voice's words between the two do not part them.
        assert_eq!(shown, [("Glo /glɔ/", 2), ("ri /ri/", 1)]);
        // Wide bars: the words are inside the highest, and the others
        // keep their names.
        let wide = chord.clone().map(|(n, x, _)| (n, x, 200.0));
        let placed = place(&[layer(&wide)], 0, ROW, GRID);
        assert_eq!(placed.len(), 2);
        assert!(placed.iter().all(|p| p.inside && p.bar != 0));
    }

    #[test]
    fn words_stay_in_sight_at_the_edges() {
        let grid = Rect::new(50.0, 0.0, 500.0, 127.0 * ROW);
        // A long note that starts left of the view: its words begin
        // where the view does.
        let long = [(note(0, 60, "Glo", "glɔ"), -300.0, 600.0)];
        let placed = place(&[layer(&long)], 0, ROW, grid);
        assert_eq!(placed[0].r.x, 50.0 + INSET);
        // In the lowest row there is nothing under the bar: over it.
        let grid = Rect::new(0.0, 0.0, 500.0, y_of(60) - 0.5 + ROW);
        let low = [(note(0, 60, "Glo", "glɔ"), 10.0, 20.0)];
        let placed = place(&[layer(&low)], 0, ROW, grid);
        assert_eq!(placed[0].r.y, y_of(61));
        // In the highest row in view there is nothing over it: with a
        // bar under it too, a bar this short shows nothing.
        let grid = Rect::new(0.0, y_of(60) - 0.5, 500.0, 40.0 * ROW);
        let high = [
            (note(0, 59, "", ""), 0.0, 100.0),
            (note(0, 60, "Glo", "glɔ"), 10.0, 6.0),
        ];
        assert_eq!(place(&[layer(&high)], 0, ROW, grid), []);
        // A short bar half off the left edge: its words begin at the
        // edge, and go out with the end of the bar once it has left.
        let grid = Rect::new(50.0, 0.0, 500.0, 127.0 * ROW);
        for (bar, words) in [(40.0, 50.0), (20.0, 38.0)] {
            let leaving = [(note(0, 60, "Glo", "glɔ"), bar, 18.0)];
            let placed = place(&[layer(&leaving)], 0, ROW, grid);
            assert_eq!(placed[0].r.x, words);
            assert!(!placed[0].inside);
        }
    }

    #[test]
    fn the_right_edge_of_the_view_is_not_in_the_way() {
        // Near the edge the words are on the row they are on elsewhere,
        // and as long as they are: what runs past the edge is clipped.
        for x in [900.0, 950.0, 970.0, 995.0] {
            let near = [(note(0, 60, "Glo", "glɔ"), x, 6.0)];
            let placed = place(&[layer(&near)], 0, ROW, GRID);
            let room = (1000.0 - x).max(9.0 * CHAR_WIDTH);
            assert_eq!(placed[0].r, Rect::new(x, y_of(59), room, 13.0), "{x}");
        }
    }

    #[test]
    fn words_keep_their_rows_between_whole_pixels() {
        // A line that steps up, each note ending where the next begins,
        // as the zoom puts it: between pixels. The bar before, on the
        // row under each note, ends where its words begin and is not in
        // their way.
        for (first, step) in [(10.0, 20.0), (10.5, 20.5), (10.25, 19.37), (0.74, 24.26)] {
            let at = |i: u8| {
                let x = first + f64::from(i) * step;
                (note(i64::from(i) * 10, 60 + i, "la", "la"), x, step)
            };
            let line: Vec<(Note, f64, f64)> = (0..6).map(at).collect();
            let placed = place(&[layer(&line)], 0, ROW, GRID);
            let rows: Vec<f64> = placed.iter().map(|p| p.r.y).collect();
            let under: Vec<f64> = (0..6).map(|i| y_of(59 + i)).collect();
            assert_eq!(rows, under, "from {first} in steps of {step}");
        }
    }

    #[test]
    fn of_two_rows_that_cannot_hold_the_words_the_roomier_has_them() {
        let rows = |under: f64, over: f64| {
            let notes = [
                (note(0, 60, "Glo", "glɔ"), 10.0, 6.0),
                (note(5, 59, "", ""), under, 40.0),
                (note(5, 61, "", ""), over, 40.0),
            ];
            place(&[layer(&notes)], 0, ROW, GRID)[0].r
        };
        assert_eq!(rows(33.0, 53.0), Rect::new(10.0, y_of(61), 40.0, 13.0));
        assert_eq!(rows(53.0, 33.0), Rect::new(10.0, y_of(59), 40.0, 13.0));
        // Alike: under the bar.
        assert_eq!(rows(53.0, 53.0).y, y_of(59));
    }

    #[test]
    fn what_is_worth_reading_decides_inside_a_bar_and_on_a_row() {
        // Inside a bar words keep a margin at its end.
        let inside_at = |w: f64| {
            let notes = [(note(0, 60, "Glo", ""), 10.0, w)];
            place(&[layer(&notes)], 0, ROW, GRID)[0].inside
        };
        assert!(inside_at(28.0));
        assert!(!inside_at(27.0));
        // Between two bars, a short word is held by a bar that a long
        // one would not be.
        let shut_in = |text: &str| {
            let notes = [
                (note(0, 59, "", ""), 0.0, 100.0),
                (note(0, 60, text, ""), 10.0, 12.0),
                (note(0, 61, "", ""), 0.0, 100.0),
            ];
            place(&[layer(&notes)], 0, ROW, GRID)
        };
        assert!(shut_in("O")[0].inside);
        assert_eq!(shut_in("Gloria"), []);
        // Words give way to later ones only as far as they stay worth
        // reading: a letter soon after a long word goes to the other row.
        let notes = [
            (note(0, 60, "Glo", "glɔ"), 10.0, 6.0),
            (note(5, 60, "O", ""), 24.0, 6.0),
        ];
        let placed = place(&[layer(&notes)], 0, ROW, GRID);
        assert_eq!(placed[0].r, Rect::new(10.0, y_of(59), 990.0, 13.0));
        assert_eq!(placed[1].r.y, y_of(61));
    }

    #[test]
    fn instruments_share_the_rows_and_a_shown_one_goes_first() {
        // Two instruments on one key, the later one's note first in
        // time: its words end where the other's begin.
        let one = [(note(10, 60, "ri", "ri"), 60.0, 6.0)];
        let other = [(note(0, 60, "Glo", "glɔ"), 10.0, 6.0)];
        let placed = place(&[layer(&one), layer(&other)], 0, ROW, GRID);
        let found: Vec<(usize, Rect)> = placed.iter().map(|p| (p.layer, p.r)).collect();
        let (first, then) = (
            Rect::new(10.0, y_of(59), 47.0, 13.0),
            Rect::new(60.0, y_of(59), 940.0, 13.0),
        );
        assert_eq!(found, [(1, first), (0, then)]);
        // The same words at the same time on two instruments are each
        // one's own.
        let unison = [(note(0, 72, "Glo", "glɔ"), 10.0, 6.0)];
        let placed = place(&[layer(&other), layer(&unison)], 0, ROW, GRID);
        assert_eq!(placed.len(), 2);
        // A faded and a shown note in the same place: the words under
        // the bar are the shown note's.
        let faded = [(note(0, 60, "Ky", "ki"), 10.0, 6.0)];
        let placed = place(&[layer(&faded), layer(&other)], 1, ROW, GRID);
        let rows: Vec<(usize, f64)> = placed.iter().map(|p| (p.layer, p.r.y)).collect();
        assert_eq!(rows, [(1, y_of(59)), (0, y_of(61))]);
    }

    #[test]
    fn a_long_song_in_view_costs_little_more_with_words_on_every_note() {
        // 20 000 notes across a view 1 000 pixels wide: very few have
        // room for their words, and none is written out to find that.
        let at = |i: i64| {
            (
                note(i * 10, 60 + (i % 12) as u8, "Glo", "glɔ"),
                i as f64 / 20.0,
                0.05,
            )
        };
        let song: Vec<(Note, f64, f64)> = (0..20_000).map(at).collect();
        let bars = [layer(&song)];
        let start = std::time::Instant::now();
        let placed = place(&bars, 0, ROW, GRID);
        assert!(placed.len() < 1_000, "{} words", placed.len());
        // Generous for a debug build on slow CI.
        assert!(start.elapsed().as_millis() < 250, "{:?}", start.elapsed());
    }
}
