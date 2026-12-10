//! Edits of a stretch of the song on every track at once.
//!
//! A [`Retime`] takes out what lies in a stretch of time and moves what
//! comes after it, on all tracks together: emptying a stretch, closing it
//! up (Delete Time) and opening a gap (Insert Time) are the same edit with
//! other numbers. What "lies in" the stretch depends on what a thing is:
//!
//! - A note is there when it starts there, however long it sounds, and an
//!   automation point when it is there.
//! - An audio clip is cut at the edges of the stretch: the part inside
//!   goes, the parts before and after stay, each with its outer fade.
//! - A box of a linked region goes when all of it is inside. One that
//!   lies across an edge cannot be cut, so an edit that moves things
//!   refuses, and one that only empties the stretch leaves it alone.
//!
//! Notes, clips, points and boxes that start at or after the end of the
//! stretch then move by the same amount, the master track's automation
//! included. What marks time rather than content stays: the loop and the
//! playhead (the session's), and the tempo and time signature changes of a
//! song that has any (the app edits one tempo and one time signature).

use std::sync::Arc;

use daw_core::time::{SampleTime, TickTime};
use daw_model::commands::{
    AddClip, ClipField, EditNotes, EditRegions, LaneField, MoveClip, RegionEdit, RemoveClip,
    RemoveNotes, SetClip, SetLane,
};
use daw_model::{
    AutomationLane, AutomationPoint, Clip, ClipId, Command, Fade, Note, NoteHome, Project, Track,
};

use crate::commands::TrimClip;
use crate::{Env, Refusal};

/// Takes out what lies in `from..to` and moves what starts at or after
/// `to` by `dt` ticks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Retime {
    from: TickTime,
    to: TickTime,
    dt: i64,
}

impl Retime {
    /// Empties the stretch; nothing moves.
    pub fn clear(from: TickTime, to: TickTime) -> Self {
        Self { from, to, dt: 0 }
    }

    /// Takes the stretch out of the song: what came after it follows on
    /// from its start.
    pub fn close(from: TickTime, to: TickTime) -> Self {
        let dt = from.0 - to.0;
        Self { from, to, dt }
    }

    /// Opens a gap of `length` at `at`: clips there are cut in two, and
    /// what starts at or after it moves on.
    pub fn open(at: TickTime, length: TickTime) -> Self {
        Self {
            from: at,
            to: at,
            dt: length.0,
        }
    }

    /// The commands of the edit, for `project` as it is: run them in
    /// order as the one step `label`. Empty when there is nothing in the
    /// way and nothing to move. `rate` gives the sample rate of a clip's
    /// file, and is asked only for clips cut at the end of the stretch.
    pub fn edits(
        &self,
        project: &Project,
        env: &Env,
        label: &str,
        mut rate: impl FnMut(&Clip) -> f64,
    ) -> Result<Vec<Box<dyn Command>>, Refusal> {
        let mut edits = Vec::new();
        for track in project.all_tracks() {
            self.notes(track, &mut edits);
            for clip in &track.clips {
                self.clip(track, clip, env, &mut rate, &mut edits);
            }
            for lane in &track.automation {
                edits.extend(self.lane(lane));
            }
        }
        edits.extend(self.boxes(project, label)?);
        Ok(edits)
    }

    fn moved(&self, t: TickTime) -> TickTime {
        TickTime(t.0.saturating_add(self.dt))
    }

    fn notes(&self, track: &Track, edits: &mut Vec<Box<dyn Command>>) {
        let home = NoteHome::Track(track.id);
        let inside = track.notes.iter().filter(|n| self.holds(n.start));
        let gone: Vec<_> = inside.map(|n| n.id).collect();
        if !gone.is_empty() {
            edits.push(Box::new(RemoveNotes::new(home, gone)));
        }
        let after = track.notes.iter().filter(|n| n.start >= self.to);
        let notes: Vec<Note> = after
            .filter(|_| self.dt != 0)
            .map(|n| Note {
                start: self.moved(n.start),
                ..n.clone()
            })
            .collect();
        if !notes.is_empty() {
            edits.push(Box::new(EditNotes { home, notes }));
        }
    }

    /// Whether something at `t` lies in the stretch.
    fn holds(&self, t: TickTime) -> bool {
        (self.from..self.to).contains(&t)
    }

    fn clip(
        &self,
        track: &Track,
        clip: &Arc<Clip>,
        env: &Env,
        rate: &mut impl FnMut(&Clip) -> f64,
        edits: &mut Vec<Box<dyn Command>>,
    ) {
        let (start, end) = (clip.start, TickTime(clip.start.0 + clip.length.0));
        if end <= self.from {
            return;
        }
        if start >= self.to {
            if self.dt != 0 {
                let to = self.moved(start);
                edits.push(Box::new(MoveClip::new(clip.id, track.id, to)));
            }
            return;
        }
        // It reaches into the stretch, or across the place of a gap.
        let (before, after) = (start < self.from, end > self.to);
        let rest = after.then(|| {
            let mut rest = right_part(clip, env, rate(clip), self.to);
            rest.start = self.moved(rest.start);
            rest
        });
        match (before, rest) {
            (false, None) => edits.push(Box::new(RemoveClip::new(clip.id))),
            (true, rest) => {
                edits.extend(keep_left(clip, self.from));
                edits.extend(rest.map(|r| Box::new(AddClip::new(track.id, r)) as Box<dyn Command>));
            }
            // What is left keeps the clip's ID, so it stays selected and
            // any drag of it goes on.
            (false, Some(rest)) => {
                let id = clip.id;
                if rest.fade_in != clip.fade_in {
                    let field = ClipField::FadeIn(rest.fade_in);
                    edits.push(Box::new(SetClip::new(id, field)));
                }
                if rest.fade_out != clip.fade_out {
                    let field = ClipField::FadeOut(rest.fade_out);
                    edits.push(Box::new(SetClip::new(id, field)));
                }
                let trim = TrimClip::new(id, rest.start, rest.length, rest.offset);
                edits.push(Box::new(trim));
            }
        }
    }

    fn lane(&self, lane: &AutomationLane) -> Option<Box<dyn Command>> {
        let kept = lane.points.iter().filter(|p| !self.holds(p.tick));
        let points: Vec<AutomationPoint> = kept
            .map(|p| AutomationPoint {
                tick: if p.tick >= self.to {
                    self.moved(p.tick)
                } else {
                    p.tick
                },
                ..p.clone()
            })
            .collect();
        (points != lane.points).then(|| {
            Box::new(SetLane {
                id: lane.id,
                field: LaneField::Points(points),
            }) as Box<dyn Command>
        })
    }

    /// The boxes of linked regions: those inside the stretch go, those
    /// after it move.
    fn boxes(&self, project: &Project, label: &str) -> Result<Option<Box<dyn Command>>, Refusal> {
        let mut edits = Vec::new();
        for instance in &project.instances {
            let Some(region) = project.region(instance.region) else {
                continue;
            };
            let (start, end) = (instance.start, instance.start.0 + region.length.0);
            if start >= self.to {
                if self.dt != 0 {
                    edits.push(RegionEdit::MoveInstance(instance.id, self.moved(start)));
                }
            } else if start >= self.from && end <= self.to.0 {
                edits.push(RegionEdit::RemoveInstance(instance.id));
            } else if end > self.from.0 && self.dt != 0 {
                // Across an edge: half a box is no box.
                return Err(Refusal::RegionAcrossEdge(region.name.clone()));
            }
        }
        Ok((!edits.is_empty())
            .then(|| Box::new(EditRegions::new(label, edits)) as Box<dyn Command>))
    }
}

/// The edits that leave of `clip` what comes before `at`, a place inside
/// it: the clip ends there, without a fade-out, and its fade-in is no
/// longer than it.
pub(crate) fn keep_left(clip: &Clip, at: TickTime) -> Vec<Box<dyn Command>> {
    let length = at.0 - clip.start.0;
    let (fade_in, _) = fitted_fades(clip);
    let mut edits: Vec<Box<dyn Command>> = Vec::new();
    let mut set = |field| edits.push(Box::new(SetClip::new(clip.id, field)));
    if fade_in.min(length) != clip.fade_in.length.0 {
        let fade = Fade::new(TickTime(fade_in.min(length)), clip.fade_in.shape);
        set(ClipField::FadeIn(fade));
    }
    if !clip.fade_out.is_none() {
        set(ClipField::FadeOut(Fade::default()));
    }
    set(ClipField::Length(TickTime(length)));
    edits
}

/// What comes of `clip` from `at` on, a place inside it, as a clip of its
/// own: the same audio at the same time, without a fade-in, and with a
/// fade-out no longer than it. The cut-off part of a fade is lost, as in
/// most DAWs.
pub(crate) fn right_part(clip: &Clip, env: &Env, rate: f64, at: TickTime) -> Clip {
    let mut right = clip.clone();
    right.id = ClipId::new();
    right.start = at;
    right.length = TickTime(clip.start.0 + clip.length.0 - at.0);
    let shift = env.ticks_to_samples(at).0 - env.ticks_to_samples(clip.start).0;
    right.offset = SampleTime(clip.offset.0 + env.engine_to_file(shift, rate));
    let (_, fade_out) = fitted_fades(clip);
    right.fade_in = Fade::default();
    right.fade_out.length = TickTime(fade_out.min(right.length.0));
    right
}

fn fitted_fades(clip: &Clip) -> (i64, i64) {
    daw_model::fit_fades(clip.fade_in.length.0, clip.fade_out.length.0, clip.length.0)
}
