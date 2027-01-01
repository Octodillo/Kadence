//! How a note's lyric is written on it.
//!
//! A note shows both halves of its lyric: the spelling, then what is sung
//! between slashes, as phonetic writing is set apart in text ("Glo
//! /glɔ/"). Notes that start together on one instrument with the same
//! words are one stop of the line and show the words once.

use daw_arrange::Rect;
use daw_model::{Lyric, Note};

/// The least room a lyric is written in, in pixels.
const ROOM: f64 = 16.0;
/// What a character is taken to be wide, in pixels. The display list does
/// not know the font; this only decides where the words go, and the
/// toolkit cuts short what does not fit after all.
const CHAR_WIDTH: f64 = 7.0;
/// The room kept around words inside a note's bar, and between two
/// lyrics that follow each other under their bars.
const INSET: f64 = 3.0;
/// The height of the line under a bar.
const LINE_HEIGHT: f64 = 14.0;
/// The lowest row a bar can have for words to be written inside it.
const LEAST_ROW: f64 = 12.0;

/// What a note shows of `lyric`, if it has one.
pub(crate) fn label(lyric: &Lyric) -> Option<String> {
    match (lyric.text(), lyric.ipa()) {
        ("", "") => None,
        (text, "") => Some(text.to_owned()),
        ("", ipa) => Some(format!("/{ipa}/")),
        (text, ipa) => Some(format!("{text} /{ipa}/")),
    }
}

/// Where a lyric is written.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Placed {
    pub text: String,
    pub r: Rect,
    /// Inside the note's bar, where the note's name would be; otherwise
    /// on a line under the bar.
    pub inside: bool,
    /// Which of the bars given it is written in or under.
    pub bar: usize,
}

/// Places the lyrics of one instrument's notes in view, given with their
/// bars in the order of their starts. Words go inside a bar that has
/// the room, and under it otherwise: there they may run on past the bar,
/// up to the next words written on that line, and are left out where
/// that leaves too little to read, as it does with the whole song in
/// view.
pub(crate) fn place<'a>(bars: impl IntoIterator<Item = (&'a Note, Rect)>, row: f64) -> Vec<Placed> {
    let mut placed: Vec<Placed> = Vec::new();
    // The stop of the last words written under a bar, and where they are.
    let mut stop: Option<(i64, usize)> = None;
    // The words under bars that may reach those to come.
    let mut open: Vec<usize> = Vec::new();
    for (at_bar, (note, bar)) in bars.into_iter().enumerate() {
        let Some(text) = label(&note.lyric) else {
            continue;
        };
        let wanted = text.chars().count() as f64 * CHAR_WIDTH;
        if row >= LEAST_ROW && bar.w - 2.0 * INSET >= wanted {
            let r = Rect::new(bar.x + INSET, bar.y, bar.w - INSET - 1.0, bar.h);
            placed.push(Placed {
                text,
                r,
                inside: true,
                bar: at_bar,
            });
            continue;
        }
        // One of a chord with the same words: written once, under the
        // lowest of its bars.
        if let Some((start, at)) = stop
            && start == note.start.0
            && placed[at].text == text
        {
            let lowest = &mut placed[at];
            if bar.bottom() > lowest.r.y {
                (lowest.r.y, lowest.bar) = (bar.bottom(), at_bar);
            }
            continue;
        }
        // Words before it on the same line end where these begin.
        let r = Rect::new(bar.x, bar.bottom(), wanted + INSET, LINE_HEIGHT);
        open.retain(|&before| {
            let before = &mut placed[before].r;
            let reaches = before.right() > r.x - INSET;
            if reaches && (before.y - r.y).abs() < LINE_HEIGHT && before.x < r.x {
                before.w = r.x - INSET - before.x;
                return false;
            }
            reaches
        });
        open.push(placed.len());
        stop = Some((note.start.0, placed.len()));
        placed.push(Placed {
            text,
            r,
            inside: false,
            bar: at_bar,
        });
    }
    placed.retain(|p| p.inside || p.r.w >= ROOM);
    placed
}

#[cfg(test)]
mod tests {
    use daw_core::time::TickTime;

    use super::*;

    fn note(start: i64, key: u8, text: &str, ipa: &str) -> Note {
        let mut note = Note::new(TickTime(start), TickTime(10), key, 0.8);
        note.lyric = Lyric::new(text, ipa);
        note
    }

    fn bar(x: f64, y: f64, w: f64) -> Rect {
        Rect::new(x, y, w, 13.0)
    }

    #[test]
    fn a_lyric_shows_its_spelling_and_what_is_sung() {
        assert_eq!(label(&Lyric::default()), None);
        assert_eq!(label(&Lyric::new("Glo", "")).unwrap(), "Glo");
        assert_eq!(label(&Lyric::new("", "glɔ")).unwrap(), "/glɔ/");
        assert_eq!(label(&Lyric::new("Glo", "glɔ")).unwrap(), "Glo /glɔ/");
    }

    #[test]
    fn words_go_inside_a_bar_with_room_and_under_a_short_one() {
        let (long, short) = (note(0, 60, "Glo", "glɔ"), note(100, 60, "Glo", "glɔ"));
        let plain = note(50, 60, "", "");
        let bars = [
            (&long, bar(10.0, 40.0, 80.0)),
            (&plain, bar(100.0, 40.0, 80.0)),
            (&short, bar(200.0, 40.0, 20.0)),
        ];
        let placed = place(bars, 14.0);
        assert_eq!(placed.len(), 2, "a note without words shows none");
        assert!(placed[0].inside);
        assert_eq!(placed[0].r, Rect::new(13.0, 40.0, 76.0, 13.0));
        assert!(!placed[1].inside);
        // Under the bar, and on past its end.
        assert_eq!((placed[1].r.x, placed[1].r.y), (200.0, 53.0));
        assert!(placed[1].r.w > 20.0);
        // Rows too low for text: the long bar's words go under it too.
        let placed = place(bars, 8.0);
        assert!(placed.iter().all(|p| !p.inside));
    }

    #[test]
    fn words_under_the_bars_end_where_the_next_begin_and_go_when_there_is_no_room() {
        let notes: Vec<Note> = (0..4).map(|i| note(i * 10, 60, "Glo", "glɔ")).collect();
        let at = |step: f64| {
            let bars = notes.iter().enumerate();
            let bars = bars.map(|(i, n)| (n, bar(i as f64 * step, 40.0, step - 1.0)));
            place(bars, 14.0)
        };
        // Close together: each is cut where the next begins, the last
        // has its room.
        let close = at(30.0);
        assert_eq!(close.len(), 4);
        assert_eq!(close[0].r.w, 27.0);
        assert!(close[3].r.w > 60.0);
        // With the whole song in view only the last has room to be read.
        let far = at(6.0);
        assert_eq!(far.len(), 1);
        assert_eq!(far[0].r.x, 18.0);
    }

    #[test]
    fn a_chord_with_the_same_words_shows_them_once_under_its_lowest_note() {
        let chord = [
            note(0, 64, "Glo", "glɔ"),
            note(0, 60, "Glo", "glɔ"),
            note(0, 67, "Glo", "glɔ"),
        ];
        let ys = [40.0, 96.0, 0.0];
        let bars = chord.iter().zip(ys).map(|(n, y)| (n, bar(10.0, y, 20.0)));
        let placed = place(bars, 14.0);
        assert_eq!(placed.len(), 1);
        assert_eq!(placed[0].r.y, 96.0 + 13.0);
        assert_eq!(placed[0].bar, 1);
        // Other words at the same time are another voice's: both show.
        let mut other = chord.clone();
        other[1].lyric = Lyric::new("ri", "ri");
        let bars = other.iter().zip(ys).map(|(n, y)| (n, bar(10.0, y, 20.0)));
        assert_eq!(place(bars, 14.0).len(), 3);
    }
}
