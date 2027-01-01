//! A whole verse at once: text spread over the selected notes.
//!
//! The text is read as syllables: words are parted by white space, and
//! a hyphen inside a word parts its syllables ("Glo-ri-a" is three). A
//! syllable has a letter or a digit: a dash that stands alone, or what
//! does not show at all, is none and takes no note. Each syllable goes
//! on one stop, the selected notes of one instrument that start
//! together, in time order, as its spelling; what is sung on a note is
//! left as it is. A syllable whose word goes on keeps the hyphen, as one
//! typed on the note does (see `typing.rs`). An underscore, alone or
//! between the hyphens of a word ("Glo-_-ri-a"), also with a comma or
//! such on it, is a stop without a word of its own, for a syllable sung
//! over several notes: its spelling is taken away.
//!
//! A line is an instrument's, as for Legato: with notes of several
//! instruments selected, each instrument's notes get the text from its
//! start. (The roll's layers are what "an instrument's notes" means
//! here: today each layer is one track's notes.) Stops the text does
//! not reach stay as they are, and syllables past the last stop are
//! left out; [`PianoRoll::verse_stops`] and [`syllables`] let the front
//! end say both counts before that happens.

use daw_arrange::Outcome;
use daw_model::{Document, Lyric, Note, Project};

use crate::PianoRoll;
use crate::typing;

/// What one stop gets of a verse.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Syllable {
    /// This spelling, made to fit a note.
    Spelt(String),
    /// No spelling: the syllable before is still sung.
    Held,
}

/// What parts the syllables of a word: the hyphen of the keyboard, the
/// two that Unicode has for text (one of them non-breaking), the wide one
/// of Chinese and Japanese input, and the soft hyphen that hyphenated
/// text from web pages and PDFs carries unseen.
fn is_hyphen(c: char) -> bool {
    matches!(c, '-' | '\u{2010}' | '\u{2011}' | '\u{ff0d}' | '\u{ad}')
}

/// The syllables of `text`, one for each stop it would take.
pub fn syllables(text: &str) -> Vec<Syllable> {
    let mut out = Vec::new();
    for word in text.split_whitespace() {
        let spelt = |part: &str| part.chars().any(char::is_alphanumeric);
        // Also with the comma or full stop of its phrase on it ("_,").
        let held = |part: &str| !spelt(part) && part.contains('_');
        let parts = word
            .split(is_hyphen)
            .filter(|part| held(part) || spelt(part));
        let parts: Vec<&str> = parts.collect();
        // A word that ends in a hyphen goes on in the next one: a line
        // broken inside a word.
        let open = word.ends_with(is_hyphen);
        for (i, part) in parts.iter().enumerate() {
            if held(part) {
                out.extend(part.matches('_').map(|_| Syllable::Held));
                continue;
            }
            let goes_on = open || parts[i + 1..].iter().any(|later| spelt(later));
            let text = Lyric::fitting(part, "").text().to_owned();
            out.push(Syllable::Spelt(if goes_on {
                typing::goes_on(&text)
            } else {
                text
            }));
        }
    }
    out
}

/// Whether two notes of an instrument are one stop: they start together.
fn one_stop(a: &Note, b: &Note) -> bool {
    a.start == b.start
}

/// Gives the stops of `notes`, which are one instrument's in time
/// order, the syllables in turn.
fn spread(syllables: &[Syllable], notes: &mut [Note]) {
    for (stop, syllable) in notes.chunk_by_mut(one_stop).zip(syllables) {
        let text = match syllable {
            Syllable::Spelt(text) => text,
            Syllable::Held => "",
        };
        for note in stop {
            note.lyric = Lyric::fitting(text, note.lyric.ipa());
        }
    }
}

impl PianoRoll {
    /// How many stops a verse has to go on: those of the selected notes,
    /// of the instrument that has the most.
    pub fn verse_stops(&self, project: &Project) -> usize {
        let layers = self.layers(project);
        let stops = layers.iter().map(|l| {
            let selected = l.notes.iter().filter(|n| self.selection.contains(&n.id));
            let selected: Vec<&Note> = selected.collect();
            selected.chunk_by(|a, b| one_stop(a, b)).count()
        });
        stops.max().unwrap_or(0)
    }

    /// Spreads `text` over the selected notes as their spelling (see the
    /// module documentation), as one undo step. Typing under way ends.
    pub fn lyrics_from_text(&mut self, doc: &mut Document, text: &str) -> Outcome {
        self.end_lyrics();
        let syllables = syllables(text);
        self.edit_selected(doc, "Lyrics from Text", |_, notes| {
            spread(&syllables, notes);
        })
    }
}
