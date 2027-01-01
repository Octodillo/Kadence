//! Typing lyrics onto notes, one stop of the line after another.
//!
//! A stop is what one syllable is sung on: the notes of one instrument
//! that start together. Typing begins at the first selected note and
//! moves from stop to stop as notation programs do: Space keeps the
//! syllable and goes on, a hyphen does the same and marks that the word
//! goes on too, Backspace in empty fields goes back. The front end
//! shows the two fields ([`LyricField`]) and hands each key that is not
//! the field's own to [`PianoRoll::lyric_key`].
//!
//! Leaving a stop writes its fields on it only when they are not what
//! the stop's highest note has, which is what they were given: passing
//! over a stop leaves its notes as they are, also a chord whose notes
//! have different words. Fields that differ are written on every note
//! of the stop, and a stop put back to what the fields were first given
//! is as it was before typing began, every note of it.
//!
//! Everything typed from [`PianoRoll::edit_lyrics`] until typing ends is
//! one undo step, unless something else changes the project meanwhile
//! (an undo, a take that ends): what was typed until then stays as it
//! is then, and what is typed after is a step of its own.

use std::cmp::Ordering;

use daw_arrange::{DragStep, Outcome, Rect};
use daw_core::time::TickTime;
use daw_midi::model::edit_selection;
use daw_model::{
    Command, Document, Lyric, MAX_LYRIC_BYTES, Note, NoteHome, NoteUid, Project, TrackId,
};

use crate::layer::Layer;
use crate::{PianoRoll, outcome_view};

/// The typing under way.
#[derive(Clone, Debug)]
pub(crate) struct Typing {
    /// The instrument whose notes are written on.
    track: TrackId,
    /// Where its notes live.
    home: NoteHome,
    /// The start of the stop the fields are on, as its notes are stored.
    at: TickTime,
    /// What was typed since typing began, by stop.
    typed: Vec<Typed>,
    step: DragStep,
    /// Where the project's history was when typing last looked.
    seen: u64,
    /// How often the fields came to a stop.
    arrival: u32,
    /// How the fields begin on this stop.
    start: (Begins, Caret),
}

/// What was typed on one stop.
#[derive(Clone, Debug)]
struct Typed {
    at: TickTime,
    /// What the stop's notes get; `None` once the fields are back to
    /// what they were first given: each note then has what it had.
    lyric: Option<Lyric>,
    /// What the fields were given when the stop was first typed on.
    was: Lyric,
    /// What each note of the stop had then.
    had: Vec<(NoteUid, Lyric)>,
}

/// The field that has the keyboard when the fields come to a stop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Begins {
    InSpelling,
    /// Whoever types only what is sung stays in that field: on the way
    /// on when the stop left was given sounds and no spelling, on the
    /// way back when the stop come to has sounds and no spelling.
    InIpa,
}

/// What of that field's text is marked when the fields come to a stop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Caret {
    /// All of it, so that typing replaces it.
    Selected,
    /// Nothing, with the caret after it: on the way back, so that
    /// Backspace mends the end of a word instead of clearing it.
    AtEnd,
}

/// The two fields of the stop being typed on, for the front end to show.
#[derive(Clone, Debug, PartialEq)]
pub struct LyricField {
    /// Where the two fields go, in item coordinates and of the size in
    /// [`PianoRoll::lyric_fields`]: at the bar of the stop's highest
    /// note, on the side the line does not go next (under it, or over
    /// it when the next stop is lower) or on the other where that side
    /// has no room, and always within the note grid, also when the view
    /// has left the bar behind.
    pub place: Rect,
    /// Where the palette of sounds goes when it shows, of the size in
    /// [`PianoRoll::lyric_palette`]: by the fields, where it covers the
    /// least of them, then the least of the bar, and then leaves the
    /// note grid the least. Of such places the first of: past the
    /// fields on their side of the bar, past the bar on its other side,
    /// after the fields and before them. It stays within
    /// [`PianoRoll::lyric_surround`], so only a window too small for
    /// fields, bar and palette has it over the fields.
    pub palette: Rect,
    /// The spelling the stop has.
    pub text: String,
    /// What is sung on it.
    pub ipa: String,
    /// Changes each time the fields come to a stop: they then start anew
    /// from `text` and `ipa`. Until it changes they are the user's.
    pub arrival: u32,
    pub begins: Begins,
    pub caret: Caret,
}

/// A key pressed in one of the two fields that may be more than a
/// character.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LyricKey {
    Space,
    Hyphen,
    /// With whether the key is held down and repeating.
    Backspace {
        repeating: bool,
    },
    Enter,
    Escape,
}

/// Where typing goes once the fields are kept.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Then {
    Next,
    Back,
    End,
}

impl Typing {
    /// The layer being written on, if the instrument still shows.
    fn layer<'l, 'a>(&self, layers: &'l [Layer<'a>]) -> Option<&'l Layer<'a>> {
        layers.iter().find(|l| l.home == self.home)
    }

    /// The highest note of the stop the fields are on: the one whose
    /// words they show.
    fn top<'a>(&self, layer: &Layer<'a>) -> Option<&'a Note> {
        let notes = layer.notes.iter().filter(|n| n.start == self.at);
        notes.max_by_key(|n| n.key)
    }

    /// The edit that writes everything typed so far onto `project`'s
    /// notes, or `None` when they have it all.
    fn edit(&self, project: &Project) -> Option<Box<dyn Command>> {
        let track = project.track(self.track)?;
        let layer = Layer::of_track(track)?;
        let typed = |start: TickTime| self.typed.iter().find(|typed| typed.at == start);
        let ids = layer.ids(|n| typed(n.start).is_some());
        edit_selection(self.home, layer.notes, &ids, "Edit Lyrics", |notes| {
            for note in notes {
                let Some(typed) = typed(note.start) else {
                    continue;
                };
                let had = || typed.had.iter().find(|(id, _)| *id == note.id);
                match &typed.lyric {
                    Some(lyric) => note.lyric = lyric.clone(),
                    None => note.lyric = had().map_or_else(Lyric::default, |(_, l)| l.clone()),
                }
            }
        })
    }
}

/// The spelling `text`, which fits a note, marked as a syllable whose
/// word goes on: with a hyphen after it, said once, and only of a word.
/// Made to fit again: on a spelling as long as a note can hold, the
/// hyphen is the byte too many and is left out.
pub(crate) fn goes_on(text: &str) -> String {
    if text.is_empty() || text.ends_with('-') {
        return text.to_owned();
    }
    Lyric::fitting(&format!("{text}-"), "").text().to_owned()
}

/// The notes of the stop at `at`.
fn stop(layer: &Layer, at: TickTime) -> Vec<NoteUid> {
    layer.ids(|n| n.start == at)
}

/// How much text a lyric field must take, in UTF-16 units, which is how
/// text fields count: all that a note's text can be (it has no more
/// units than its [`MAX_LYRIC_BYTES`] bytes). A field that took less
/// would cut the words a note has, and leaving the stop would write the
/// cut words back. What a note cannot hold of a full field is left out
/// when it is kept (see [`PianoRoll::lyric_key`]).
pub const LYRIC_FIELD_ROOM: usize = MAX_LYRIC_BYTES;

/// The space between a bar and the fields.
const GAP: f64 = 4.0;

impl PianoRoll {
    /// Begins typing lyrics at the first selected note. Does nothing
    /// when no note is selected.
    pub fn edit_lyrics(&mut self, doc: &mut Document) -> Outcome {
        self.end_drag(doc);
        let layers = self.layers(doc.project());
        // The current instrument's layer is the last: of notes that start
        // together, its note is the one.
        let selected = layers.iter().rev().flat_map(|l| {
            let notes = l.notes.iter().filter(|n| self.selection.contains(&n.id));
            notes.map(move |n| (l.origin.0 + n.start.0, l, n.start))
        });
        let Some((_, layer, at)) = selected.min_by_key(|(song, ..)| *song) else {
            return Outcome::default();
        };
        let (track, home) = (layer.track, layer.home);
        self.typing = Some(Typing {
            track,
            home,
            at,
            typed: Vec::new(),
            step: DragStep::default(),
            seen: doc.history().position(),
            arrival: 0,
            start: (Begins::InSpelling, Caret::Selected),
        });
        self.go_to_stop(doc.project());
        outcome_view()
    }

    /// Whether lyrics are being typed.
    pub fn typing_lyrics(&self) -> bool {
        self.typing.is_some()
    }

    /// The fields of the stop being typed on; `None` when no lyrics are
    /// being typed.
    pub fn lyric_field(&self, project: &Project) -> Option<LyricField> {
        let typing = self.typing.as_ref()?;
        let layers = self.layers(project);
        let layer = typing.layer(&layers)?;
        let top = typing.top(layer)?;
        // The line falls: its next notes are under this bar.
        let next = layer.notes.iter().find(|n| n.start > typing.at);
        let next = next.map(|next| layer.notes.iter().filter(move |n| n.start == next.start));
        let next = next.and_then(|stop| stop.map(|n| n.key).max());
        let falls = next.is_some_and(|next| next < top.key);
        let bar = self.bar_of(layer, top);
        let place = self.fields_place(bar, falls);
        Some(LyricField {
            place,
            palette: self.palette_place(bar, place),
            text: top.lyric.text().to_owned(),
            ipa: top.lyric.ipa().to_owned(),
            arrival: typing.arrival,
            begins: typing.start.0,
            caret: typing.start.1,
        })
    }

    /// The bar of `note`, in item coordinates.
    fn bar_of(&self, layer: &Layer, note: &Note) -> Rect {
        let n = self.notes_rect();
        let r = self.grid_view().note_rect(&layer.in_song(note));
        Rect::new(r.x + n.x, r.y + n.y, r.w, r.h)
    }

    /// Where the fields go for a stop whose highest note has `bar`;
    /// `falls` is whether the next stop is lower. They are not to cover
    /// the notes that are typed on next, nor the words just kept, which
    /// are written on the line's side of a short note.
    fn fields_place(&self, bar: Rect, falls: bool) -> Rect {
        let n = self.notes_rect();
        let (w, h) = self.lyric_fields;
        let (under, over) = (bar.bottom() + GAP, bar.y - GAP - h);
        let (room_under, room_over) = (under + h <= n.bottom(), over >= n.y);
        let y = if (falls && room_over) || !room_under {
            over
        } else {
            under
        };
        within(n, Rect::new(bar.x, y, w, h))
    }

    /// Where the palette of sounds goes for fields at `fields` by `bar`
    /// (see [`LyricField::palette`]).
    fn palette_place(&self, bar: Rect, fields: Rect) -> Rect {
        let grid = self.notes_rect();
        let surround = self.lyric_surround;
        let room = if surround.w > 0.0 && surround.h > 0.0 {
            surround
        } else {
            grid
        };
        let (w, h) = self.lyric_palette;
        let (past_fields, past_bar) = if fields.y >= bar.y {
            (fields.bottom() + GAP, bar.y - GAP - h)
        } else {
            (fields.y - GAP - h, bar.bottom() + GAP)
        };
        let top = fields.y.min(bar.y);
        let corners = [
            (fields.x, past_fields),
            (fields.x, past_bar),
            (fields.right() + GAP, top),
            (fields.x - GAP - w, top),
        ];
        // Each as it is and moved into the grid, which may uncover the
        // fields or cover them.
        let places = corners.into_iter().flat_map(|(x, y)| {
            let place = Rect::new(x, y, w, h);
            [within(grid, place), place].map(|place| within(room, place))
        });
        let cost = |place: &Rect| {
            let outside = |of: Rect| w * h - shared(place, &of);
            [
                shared(place, &fields),
                shared(place, &bar),
                outside(room),
                outside(grid),
            ]
        };
        let least = places.min_by(|a, b| cost(a).partial_cmp(&cost(b)).unwrap_or(Ordering::Equal));
        least.unwrap_or_default()
    }

    /// A key pressed in one of the fields, which hold `text` and `ipa`.
    /// A hyphen marks the spelling; where there is none (only what is
    /// sung was typed) it is Space.
    /// `None` when the key is the field's own: a Backspace while either
    /// field holds something, or one that repeats (a key held down to
    /// clear a field does not run on into the stops before), and any key
    /// while no lyrics are typed.
    ///
    /// What a note cannot hold of the fields is left out: text past
    /// the length a lyric may have, as a field of limited length does
    /// with what is pasted into it, and anything that breaks a line.
    pub fn lyric_key(
        &mut self,
        doc: &mut Document,
        text: &str,
        ipa: &str,
        key: LyricKey,
    ) -> Option<Outcome> {
        self.typing.as_ref()?;
        let empty = text.is_empty() && ipa.is_empty();
        let fitting = Lyric::fitting(text, ipa);
        let text = fitting.text();
        let then = match key {
            LyricKey::Backspace { repeating } if repeating || !empty => return None,
            LyricKey::Backspace { .. } => Then::Back,
            LyricKey::Space | LyricKey::Hyphen => Then::Next,
            LyricKey::Enter | LyricKey::Escape => Then::End,
        };
        let text = if key == LyricKey::Hyphen {
            goes_on(text)
        } else {
            text.to_owned()
        };
        let lyric = Lyric::fitting(&text, fitting.ipa());
        Some(self.keep_lyric(doc, lyric, then))
    }

    /// Ends typing, keeping what was typed. The fields' own words are the
    /// front end's to hand over first ([`LyricKey::Enter`]).
    pub fn end_lyrics(&mut self) {
        self.typing = None;
    }

    /// Writes `lyric` on the stop unless it is what the fields were given
    /// there, and moves on.
    fn keep_lyric(&mut self, doc: &mut Document, lyric: Lyric, then: Then) -> Outcome {
        let Some(mut typing) = self.typing.take() else {
            return Outcome::default();
        };
        if doc.history().position() != typing.seen {
            // Something else changed the project: replaying what was
            // typed before would undo that. The step is no longer the
            // last, so what is typed now begins another.
            typing.typed.clear();
        }
        let at = typing.at;
        let (has, had) = {
            let layers = self.layers(doc.project());
            let layer = typing.layer(&layers);
            let top = layer.and_then(|l| typing.top(l));
            let stop = layer.map(|l| l.notes.iter().filter(|n| n.start == at));
            let had = stop.map(|stop| stop.map(|n| (n.id, n.lyric.clone())).collect());
            (top.map(|n| n.lyric.clone()), had.unwrap_or_default())
        };
        let mut out = Outcome::default();
        if let Some(has) = has {
            let before = typing.typed.iter().position(|typed| typed.at == at);
            let mut typed = match before {
                Some(i) => typing.typed.remove(i),
                None => Typed {
                    at,
                    lyric: None,
                    was: has,
                    had,
                },
            };
            typed.lyric = (lyric != typed.was).then(|| lyric.clone());
            typing.typed.push(typed);
            let mut step = std::mem::take(&mut typing.step);
            out = step.replace(doc, |project| typing.edit(project));
            typing.step = step;
            self.sync_own(doc.project());
        }
        typing.seen = doc.history().position();
        let layers = self.layers(doc.project());
        let starts = typing
            .layer(&layers)
            .map(|l| l.notes.iter().map(|n| n.start));
        let to = starts.and_then(|mut starts| match then {
            Then::Next => starts.find(|&start| start > typing.at),
            // The first note: there is nowhere to go back to.
            Then::Back => Some(
                starts
                    .rfind(|&start| start < typing.at)
                    .unwrap_or(typing.at),
            ),
            Then::End => None,
        });
        if let Some(to) = to {
            typing.at = to;
            let only_sung = |l: &Lyric| l.text().is_empty() && !l.ipa().is_empty();
            let come_to = typing.layer(&layers).and_then(|l| typing.top(l));
            let (in_ipa, caret) = match then {
                Then::Back => (come_to.is_some_and(|n| only_sung(&n.lyric)), Caret::AtEnd),
                _ => (only_sung(&lyric), Caret::Selected),
            };
            let begins = if in_ipa {
                Begins::InIpa
            } else {
                Begins::InSpelling
            };
            typing.start = (begins, caret);
            self.typing = Some(typing);
            self.go_to_stop(doc.project());
        }
        out.view = true;
        out
    }

    /// Selects the stop being typed on and brings it into view.
    fn go_to_stop(&mut self, project: &Project) {
        let Some(typing) = &self.typing else {
            return;
        };
        let layers = self.layers(project);
        let Some(layer) = typing.layer(&layers) else {
            self.typing = None;
            return;
        };
        self.selection = stop(layer, typing.at).into_iter().collect();
        let bar = typing.top(layer).map(|top| self.bar_of(layer, top));
        if let Some(typing) = &mut self.typing {
            typing.arrival += 1;
        }
        if let Some(bar) = bar {
            self.reveal(bar);
        }
    }

    /// Scrolls no further than it takes to have `bar` in the note grid,
    /// with room after it for the fields.
    fn reveal(&mut self, bar: Rect) {
        const BEFORE: f64 = 16.0;
        let n = self.notes_rect();
        let after = self.lyric_fields.0;
        if bar.x < n.x + BEFORE {
            self.view.scroll_x += bar.x - n.x - BEFORE;
        } else if bar.x + after > n.right() {
            self.view.scroll_x += (bar.x + after - n.right()).min(bar.x - n.x - BEFORE);
        }
        if bar.y < n.y {
            self.scroll_y += bar.y - n.y;
        } else if bar.bottom() > n.bottom() {
            self.scroll_y += bar.bottom() - n.bottom();
        }
        self.clamp_scroll();
    }

    /// Ends typing when what it was on is gone: after every change of
    /// the project or of what the roll shows.
    pub(crate) fn check_typing(&mut self, project: &Project) {
        if self.typing.is_some() && self.lyric_field(project).is_none() {
            self.typing = None;
        }
    }
}

/// `rect` moved into `room`; from its start where it is larger.
fn within(room: Rect, rect: Rect) -> Rect {
    let x = rect.x.min(room.right() - rect.w).max(room.x);
    let y = rect.y.min(room.bottom() - rect.h).max(room.y);
    Rect::new(x, y, rect.w, rect.h)
}

/// The area two rectangles share.
fn shared(a: &Rect, b: &Rect) -> f64 {
    let w = a.right().min(b.right()) - a.x.max(b.x);
    let h = a.bottom().min(b.bottom()) - a.y.max(b.y);
    w.max(0.0) * h.max(0.0)
}
