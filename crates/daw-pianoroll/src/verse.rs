//! A whole verse at once: text spread over the selected notes.
//!
//! The text is read as syllables: words are parted by white space, and
//! a hyphen inside a word parts its syllables ("Glo-ri-a" is three).
//! Each syllable goes on one stop, the selected notes of one instrument
//! that start together, in time order, as its spelling; what is sung on
//! a note is left as it is. A syllable whose word goes on keeps the
//! hyphen, as one typed on the note does (see `typing.rs`). An
//! underscore is a stop without a word of its own, for a syllable sung
//! over several notes: its spelling is taken away.
//!
//! A line is an instrument's, as for Legato: with notes of several
//! instruments selected, each instrument's notes get the text from its
//! start. Stops the text does not reach stay as they are, and syllables
//! past the last stop are left out; [`PianoRoll::verse_stops`] and
//! [`syllables`] let the front end say both counts before that happens.

use std::collections::BTreeSet;

use daw_arrange::Outcome;
use daw_model::{Document, Lyric, Note, Project};

use crate::PianoRoll;
use crate::typing::goes_on;

/// What one stop gets of a verse.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Syllable {
    /// This spelling, made to fit a note.
    Spelt(String),
    /// No spelling: the syllable before is still sung.
    Held,
}

/// The two hyphens a keyboard or a pasted text parts syllables with.
fn is_hyphen(c: char) -> bool {
    matches!(c, '-' | '\u{2010}')
}

/// The syllables of `text`, one for each stop it would take.
pub fn syllables(text: &str) -> Vec<Syllable> {
    let mut out = Vec::new();
    for word in text.split_whitespace() {
        if word.chars().all(|c| c == '_') {
            out.extend(word.chars().map(|_| Syllable::Held));
            continue;
        }
        let spelt = |part: &str| Lyric::fitting(part, "").text().to_owned();
        let parts = word.split(is_hyphen).map(spelt);
        let mut parts: Vec<String> = parts.filter(|part| !part.is_empty()).collect();
        // A word that ends in a hyphen goes on in the next one: a line
        // broken inside a word.
        let open = word.ends_with(is_hyphen);
        let last = parts.len().saturating_sub(1);
        for (i, part) in parts.iter_mut().enumerate() {
            if i < last || open {
                *part = goes_on(part);
            }
        }
        out.extend(parts.into_iter().map(Syllable::Spelt));
    }
    out
}

/// Gives the stops of `notes`, which are one instrument's in time
/// order, the syllables in turn.
fn spread(syllables: &[Syllable], notes: &mut [Note]) {
    let mut syllables = syllables.iter();
    let mut stop = None;
    let mut syllable = None;
    for note in notes {
        if stop != Some(note.start) {
            stop = Some(note.start);
            syllable = syllables.next();
        }
        let text = match syllable {
            Some(Syllable::Spelt(text)) => text,
            Some(Syllable::Held) => "",
            None => break,
        };
        note.lyric = Lyric::fitting(text, note.lyric.ipa());
    }
}

impl PianoRoll {
    /// How many stops a verse has to go on: those of the selected notes,
    /// of the instrument that has the most.
    pub fn verse_stops(&self, project: &Project) -> usize {
        let layers = self.layers(project);
        let stops = layers.iter().map(|l| {
            let selected = l.notes.iter().filter(|n| self.selection.contains(&n.id));
            selected.map(|n| n.start).collect::<BTreeSet<_>>().len()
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
