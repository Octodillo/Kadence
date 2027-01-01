//! Copy, cut and paste in the piano roll: the notes shown, and the
//! automation points of the lanes under them.
//!
//! As in the arrange view (see `daw_arrange::clipboard`), the front end
//! keeps the [`Clipboard`] between a copy and a paste, the selected points
//! come before the selected notes, and each of these is one undo step.
//!
//! Notes are copied with their instruments. Pasted notes start at a time
//! on the project's timeline, usually the playhead. Those of one
//! instrument go to the current instrument, so a line can be given to
//! another one; those of several go back each to its own, found by its
//! track's ID or else by its name, and nothing is pasted if one of them is
//! not there. With a time range, the stretch is copied with its notes: the
//! paste is as long as the stretch and the range moves onto it.

use std::collections::{BTreeSet, HashMap, VecDeque};

use daw_arrange::Outcome;
use daw_arrange::clipboard::{Cut, PasteRefusal, check_paste_time, paste_outcome};
use daw_core::time::TickTime;
use daw_midi::model as glue;
use daw_model::clipboard::{Clipboard, Content, CopiedNoteSet, CopiedNotes};
use daw_model::{Document, Lyric, Note, NoteView, Project, Track, TrackId};

use crate::commands::one_step;
use crate::layer::{self, Layer};
use crate::{Area, PianoRoll};

impl PianoRoll {
    /// The selection for the clipboard: the selected automation points, or
    /// else the selected notes. `None` with nothing selected.
    pub fn copy(&self, project: &Project) -> Option<Clipboard> {
        if self.lanes.points_selected(project) {
            let frame = self.selected_frame(project);
            return self.lanes.copy_points(project, frame.as_ref());
        }
        // By instrument, in the order of the tracks.
        let instruments = project.tracks.iter().filter_map(|track| {
            let selected = |n: &daw_model::Note| self.selection.contains(&n.id);
            let layers = [Layer::of_track(track)?];
            let notes = layer::placed(&layers, selected).into_iter();
            let notes = notes.map(layer::Placed::into_song_note).collect();
            (self.note_view(track.id) == NoteView::Shown)
                .then(|| CopiedNotes::new(track.id, track.name.clone(), notes))
        });
        match self.time_range() {
            Some((from, to)) => Clipboard::note_stretch(from, to, instruments),
            None => Clipboard::notes(instruments),
        }
    }

    /// Copies the selection (see [`copy`](Self::copy)) and deletes it.
    pub fn cut(&mut self, doc: &mut Document) -> Cut {
        self.end_drag(doc);
        if self.lanes.points_selected(doc.project()) {
            let frame = self.selected_frame(doc.project());
            return self.lanes.cut_points(doc, frame.as_ref());
        }
        let Some(clipboard) = self.copy(doc.project()) else {
            return (None, Outcome::default());
        };
        doc.seal();
        let o = self.per_layer(doc, |l, ids| glue::cut_selection(l.home, ids));
        doc.seal();
        (o.error.is_none().then_some(clipboard), o)
    }

    /// Whether [`paste`](Self::paste) of `clipboard` at `at` has somewhere
    /// to go; `Err` says why not. (The model may still refuse the edit
    /// itself.)
    pub fn can_paste(
        &self,
        project: &Project,
        clipboard: &Clipboard,
        at: TickTime,
    ) -> Result<(), PasteRefusal> {
        match clipboard.content() {
            Content::Clips(_) => return Err(PasteRefusal::NotForThisView),
            Content::Notes(notes) => {
                self.note_places(project, notes)?;
            }
            Content::Points(_) => {
                self.lanes
                    .paste_target(|lane| self.lane_frame(project, lane))?;
            }
        }
        check_paste_time(at)
    }

    /// Where a pointer at (`x`, `y`) says `clipboard` belongs: the time of
    /// the grid cell under it, and how far to transpose. With `to_row` the
    /// lowest of the earliest notes comes to the pointer's row; otherwise,
    /// and off the note rows, pitches stay. `None` when the point is not
    /// over the timeline.
    pub fn place_at(
        &self,
        project: &Project,
        clipboard: &Clipboard,
        (x, y): (f64, f64),
        to_row: bool,
    ) -> Option<(TickTime, i32)> {
        let area = self.area(x, y);
        if matches!(area, Area::Keyboard | Area::Corner) {
            return None;
        }
        let tick = self.view.x_to_tick(x - self.keyboard_width);
        let at = match self.grid() {
            Some(grid) => grid.floor(tick, &self.meter(project)),
            None => tick,
        };
        let lowest = match clipboard.content() {
            Content::Notes(notes) if to_row && area == Area::Notes => notes
                .instruments
                .iter()
                .flat_map(|i| i.notes.iter())
                .min_by_key(|n| (n.start, n.key))
                .map(|n| n.key),
            _ => None,
        };
        let semitones = lowest.map_or(0, |key| {
            let row = self.grid_view().y_to_key(y - self.ruler_height);
            i32::from(row) - i32::from(key)
        });
        Some((at, semitones))
    }

    /// Pastes `clipboard` with its earliest item, or the start of its
    /// stretch, at `at` on the timeline (the playhead) and selects what
    /// was pasted: notes onto their instruments (see the module
    /// documentation), which show from then on, and points onto the lane
    /// last worked on. Notes land beside any already there, as drawn ones
    /// do. The outcome's `locate` is where a paste that follows this one
    /// belongs: the end of what was pasted.
    pub fn paste(
        &mut self,
        doc: &mut Document,
        clipboard: &Clipboard,
        at: TickTime,
    ) -> Result<Outcome, PasteRefusal> {
        self.paste_notes_moved(doc, clipboard, at, 0, false)
    }

    /// [`paste`](Self::paste) where the pointer is, with the notes moved by
    /// `semitones`, or by as near to it as keeps all of them on the
    /// keyboard. The pointer may not have moved since the last paste, so a
    /// note already there, the same in pitch, start and length, is selected
    /// and not pasted over: the copy would hide under it. Where the copy
    /// has a lyric the note takes it in place of its own, so that the
    /// words of one voice can be pasted onto the same notes of another.
    /// Of notes stacked in one place, a copy goes with the note it was
    /// copied from if that is there, else the first copy with the first
    /// note and so on; a copy more than there are notes is dropped.
    pub fn paste_at_pointer(
        &mut self,
        doc: &mut Document,
        clipboard: &Clipboard,
        at: TickTime,
        semitones: i32,
    ) -> Result<Outcome, PasteRefusal> {
        self.paste_notes_moved(doc, clipboard, at, semitones, true)
    }

    fn paste_notes_moved(
        &mut self,
        doc: &mut Document,
        clipboard: &Clipboard,
        at: TickTime,
        semitones: i32,
        skip_twins: bool,
    ) -> Result<Outcome, PasteRefusal> {
        self.end_drag(doc);
        self.can_paste(doc.project(), clipboard, at)?;
        match clipboard.content() {
            Content::Clips(_) => Err(PasteRefusal::NotForThisView),
            Content::Notes(notes) => {
                let project = doc.project();
                let next = TickTime(at.0.saturating_add(clipboard.span().0));
                let places = self.note_places(project, notes)?;
                let keys = places
                    .iter()
                    .flat_map(|(_, c)| c.notes.iter().map(|n| i32::from(n.key)));
                let (low, high) = (keys.clone().min(), keys.max());
                let semitones = semitones.clamp(-low.unwrap_or(0), 127 - high.unwrap_or(127));
                // The notes already there that a pasted one would hide.
                let mut there: Vec<daw_model::NoteUid> = Vec::new();
                let pasted = places.iter().filter_map(|(layer, copied)| {
                    let mut moved = copied.notes.to_vec();
                    for note in &mut moved {
                        note.key = (i32::from(note.key) + semitones) as u8;
                    }
                    let start = layer.home_time(at);
                    // The notes already there that take a copy's lyric, each
                    // with that lyric.
                    let mut worded: Vec<(&Note, &Lyric)> = Vec::new();
                    if skip_twins {
                        // Looked up, not searched for each: both can be many.
                        let place =
                            |key: u8, from: TickTime, length: TickTime| (key, from.0, length.0);
                        let mut twins: HashMap<_, VecDeque<&Note>> = HashMap::new();
                        for n in layer.notes.iter() {
                            let same = twins.entry(place(n.key, n.start, n.length));
                            same.or_default().push_back(n);
                        }
                        let places: Vec<_> = moved
                            .iter()
                            .map(|n| place(n.key, TickTime(n.start.0 + start.0), n.length))
                            .collect();
                        // A copy that lands on the note it was copied from
                        // goes with that note, so that notes pasted onto
                        // themselves stay as they are.
                        let own: Vec<Option<&Note>> = moved
                            .iter()
                            .zip(&places)
                            .map(|(copy, at)| {
                                let same = twins.get_mut(at)?;
                                let index = same.iter().position(|n| n.id == copy.id)?;
                                same.remove(index)
                            })
                            .collect();
                        let copies = std::mem::take(&mut moved).into_iter();
                        for ((note, copy), (at, own)) in
                            copies.zip(&copied.notes).zip(places.iter().zip(own))
                        {
                            let Some(same) = twins.get_mut(at) else {
                                moved.push(note);
                                continue;
                            };
                            // Of the others in one place each copy has a
                            // note of its own, in stored order; a copy more
                            // than there are notes is dropped.
                            let Some(twin) = own.or_else(|| same.pop_front()) else {
                                continue;
                            };
                            there.push(twin.id);
                            if !copy.lyric.is_empty() {
                                worded.push((twin, &copy.lyric));
                            }
                        }
                    }
                    glue::paste_notes(layer.home, &moved, start, &worded)
                });
                let (edits, ids): (Vec<_>, Vec<_>) = pasted.unzip();
                let tracks: Vec<TrackId> = places.iter().map(|(layer, _)| layer.track).collect();
                let mut ids = ids.concat();
                ids.extend(there);
                let o = self.add_notes(doc, one_step(edits), ids);
                let o = paste_outcome(o, next)?;
                // What was pasted is to be seen.
                if tracks.iter().any(|t| self.note_view(*t) != NoteView::Shown) {
                    for track in tracks {
                        self.settings.show_fully(track);
                    }
                }
                // The stretch comes with its notes, so the next paste, a
                // move or Duplicate carries on from it. Its notes are the
                // pasted ones, not those that were there already.
                if notes.stretch.is_some() {
                    self.range = daw_arrange::stretch(at, next);
                }
                // Notes and points aren't selected together.
                self.lanes.clear_selection();
                Ok(o)
            }
            Content::Points(points) => {
                let project = doc.project();
                let (lane, frame) = self
                    .lanes
                    .paste_target(|lane| self.lane_frame(project, lane))?;
                let grid = self.lane_grid(project);
                let o = self
                    .lanes
                    .paste_points(doc, &frame, &grid, lane, points, at)?;
                self.selection.clear();
                Ok(o)
            }
        }
    }

    /// Where the notes of each copied instrument go.
    fn note_places<'p, 'c>(
        &self,
        project: &'p Project,
        notes: &'c CopiedNoteSet,
    ) -> Result<Vec<(Layer<'p>, &'c CopiedNotes)>, PasteRefusal> {
        let current = self.current(project).ok_or(PasteRefusal::NoInstrument)?;
        if let [only] = notes.instruments.as_slice() {
            return Ok(vec![(current, only)]);
        }
        let instruments = || project.tracks.iter().filter(|t| t.kind.takes_notes());
        // Each takes a track of its own: the one it was copied from, or
        // else the first of its name that is no other's own and not taken
        // yet.
        let own = |copied: &CopiedNotes| instruments().find(|t| t.id == copied.track);
        let mut taken: BTreeSet<TrackId> = notes
            .instruments
            .iter()
            .filter_map(own)
            .map(|t| t.id)
            .collect();
        let mut place = |copied: &'c CopiedNotes| {
            let mut by_name = || {
                let free =
                    instruments().find(|t| t.name == copied.name && !taken.contains(&t.id))?;
                taken.insert(free.id);
                Some(free)
            };
            let track: &'p Track = own(copied)
                .or_else(&mut by_name)
                .ok_or_else(|| PasteRefusal::NoSuchInstrument(copied.name.clone()))?;
            let layer = Layer::of_track(track).ok_or(PasteRefusal::NoInstrument)?;
            Ok((layer, copied))
        };
        notes.instruments.iter().map(&mut place).collect()
    }
}
