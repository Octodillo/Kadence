//! Typing lyrics onto notes, one stop of the line after another.
//!
//! A stop is what one syllable is sung on: the notes of one instrument
//! that start together. Typing begins at the first selected note and
//! moves from stop to stop as notation programs do: Space keeps the
//! syllable and goes on, a hyphen does the same and marks that the word
//! goes on too, Backspace in an empty field goes back. The front end
//! shows the two fields ([`LyricField`]) and hands each key that is not
//! the field's own to [`PianoRoll::lyric_key`].
//!
//! Everything typed from [`PianoRoll::edit_lyrics`] until typing ends is
//! one undo step.

use daw_arrange::{DragStep, Outcome, Rect};
use daw_core::time::TickTime;
use daw_midi::model::edit_selection;
use daw_model::{Command, Document, Lyric, NoteHome, NoteUid, Project, TrackId};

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
    typed: Vec<(TickTime, Lyric)>,
    step: DragStep,
}

/// The two fields of the stop being typed on, for the front end to show.
#[derive(Clone, Debug, PartialEq)]
pub struct LyricField {
    /// The bar of the stop's highest note, in item coordinates. It can
    /// lie outside the note grid when the view was moved since.
    pub bar: Rect,
    /// The spelling the stop has.
    pub text: String,
    /// What is sung on it.
    pub ipa: String,
}

/// A key pressed in one of the two fields that may be more than a
/// character.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LyricKey {
    Space,
    Hyphen,
    /// With whether the field it was pressed in is empty.
    Backspace {
        in_empty_field: bool,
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

    /// The edit that writes everything typed so far onto `project`'s
    /// notes, or `None` when they have it all.
    fn edit(&self, project: &Project) -> Option<Box<dyn Command>> {
        let track = project.track(self.track)?;
        let layer = Layer::of_track(track)?;
        let typed = |start: TickTime| self.typed.iter().find(|(at, _)| *at == start);
        let ids = layer.ids(|n| typed(n.start).is_some());
        edit_selection(self.home, layer.notes, &ids, "Edit Lyrics", |notes| {
            for note in notes {
                if let Some((_, lyric)) = typed(note.start) {
                    note.lyric = lyric.clone();
                }
            }
        })
    }
}

/// The notes of the stop at `at`.
fn stop(layer: &Layer, at: TickTime) -> Vec<NoteUid> {
    layer.ids(|n| n.start == at)
}

impl PianoRoll {
    /// Begins typing lyrics at the first selected note. Does nothing
    /// when no note is selected.
    pub fn edit_lyrics(&mut self, doc: &mut Document) -> Outcome {
        self.end_drag(doc);
        self.end_lyrics();
        let layers = self.layers(doc.project());
        let selected = layers.iter().flat_map(|l| {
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
        let notes = layer.notes.iter().filter(|n| n.start == typing.at);
        let top = notes.max_by_key(|n| n.key)?;
        let n = self.notes_rect();
        let r = self.grid_view().note_rect(&layer.in_song(top));
        Some(LyricField {
            bar: Rect::new(r.x + n.x, r.y + n.y, r.w, r.h),
            text: top.lyric.text().to_owned(),
            ipa: top.lyric.ipa().to_owned(),
        })
    }

    /// A key pressed in one of the fields, which hold `text` and `ipa`.
    /// `None` when the key is the field's own: a Backspace that has
    /// something to take away.
    pub fn lyric_key(
        &mut self,
        doc: &mut Document,
        text: &str,
        ipa: &str,
        key: LyricKey,
    ) -> Option<Outcome> {
        let text = text.trim();
        let then = match key {
            LyricKey::Backspace {
                in_empty_field: false,
            } => return None,
            LyricKey::Backspace { .. } => Then::Back,
            LyricKey::Space | LyricKey::Hyphen => Then::Next,
            LyricKey::Enter | LyricKey::Escape => Then::End,
        };
        // The word goes on: said once, and only of a word.
        let goes_on = key == LyricKey::Hyphen && !text.is_empty() && !text.ends_with('-');
        let text = if goes_on {
            format!("{text}-")
        } else {
            text.to_owned()
        };
        Some(self.keep_lyric(doc, Lyric::new(text, ipa.trim()), then))
    }

    /// Ends typing, keeping what was typed. The fields' own words are the
    /// front end's to hand over first ([`LyricKey::Enter`]).
    pub fn end_lyrics(&mut self) {
        self.typing = None;
    }

    /// Writes `lyric` on the stop and moves on.
    fn keep_lyric(&mut self, doc: &mut Document, lyric: Lyric, then: Then) -> Outcome {
        let Some(mut typing) = self.typing.take() else {
            return Outcome::default();
        };
        typing.typed.retain(|(at, _)| *at != typing.at);
        typing.typed.push((typing.at, lyric));
        let mut step = std::mem::take(&mut typing.step);
        let mut out = step.replace(doc, |project| typing.edit(project));
        typing.step = step;
        self.sync_own(doc.project());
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
        if let Some(field) = self.lyric_field(project) {
            self.reveal(field.bar);
        }
    }

    /// Scrolls no further than it takes to have `bar` in the note grid,
    /// with room after it for what is typed.
    fn reveal(&mut self, bar: Rect) {
        const BEFORE: f64 = 16.0;
        const AFTER: f64 = 160.0;
        let n = self.notes_rect();
        if bar.x < n.x + BEFORE {
            self.view.scroll_x += bar.x - n.x - BEFORE;
        } else if bar.x + AFTER > n.right() {
            self.view.scroll_x += (bar.x + AFTER - n.right()).min(bar.x - n.x - BEFORE);
        }
        if bar.y < n.y {
            self.scroll_y += bar.y - n.y;
        } else if bar.bottom() + self.key_height > n.bottom() {
            self.scroll_y += bar.bottom() + self.key_height - n.bottom();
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
