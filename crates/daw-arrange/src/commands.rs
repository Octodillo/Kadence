//! Edit commands the arrange view needs on top of `daw-model`'s own.

use std::mem;
use std::sync::Arc;

use daw_core::time::{SampleTime, TickTime};
use daw_model::{Change, ChangeSet, Clip, ClipId, Command, ModelError, Project, TrackId};

/// A clip's start, length and file offset.
type Extent = (TickTime, TickTime, SampleTime);

/// Moves a clip's left edge, its right edge or both, keeping its audio
/// where it is on the timeline: the file offset shifts to match.
#[derive(Debug)]
pub struct TrimClip {
    pub id: ClipId,
    pub start: TickTime,
    pub length: TickTime,
    pub offset: SampleTime,
    /// Where the clip was in its track's list, and its extent.
    old: Option<(usize, Extent)>,
}

impl TrimClip {
    pub fn new(id: ClipId, start: TickTime, length: TickTime, offset: SampleTime) -> Self {
        Self {
            id,
            start,
            length,
            offset,
            old: None,
        }
    }

    /// Gives `clip` an extent and returns the one it had.
    fn resize(clip: &mut Clip, (start, length, offset): Extent) -> Extent {
        (
            mem::replace(&mut clip.start, start),
            mem::replace(&mut clip.length, length),
            mem::replace(&mut clip.offset, offset),
        )
    }

    fn changes(&self, track: TrackId) -> ChangeSet {
        [Change::ClipList(track), Change::Clip(self.id)]
            .into_iter()
            .collect()
    }
}

impl Command for TrimClip {
    fn label(&self) -> String {
        "Resize Clip".into()
    }

    fn apply(&mut self, project: &mut Project) -> Result<ChangeSet, ModelError> {
        let (track, index) = project
            .clip_location(self.id)
            .ok_or(ModelError::ClipNotFound(self.id))?;
        // The same checks a project file gets, so a trim can't save one
        // that will not load.
        daw_model::check_tick(self.start, "clip start")?;
        daw_model::check_length(self.length, "clip length")?;
        daw_model::check_audio_offset(self.offset)?;
        let clips = &mut project.track_mut(track)?.clips;
        let mut arc = clips.remove(index);
        let old = Self::resize(
            Arc::make_mut(&mut arc),
            (self.start, self.length, self.offset),
        );
        // A clip whose start stays keeps its place among the clips that
        // start with it (which of them is on top); a moved one goes on top.
        let at = if old.0 == self.start {
            index
        } else {
            clips.partition_point(|c| c.start <= self.start)
        };
        clips.insert(at, arc);
        self.old = Some((index, old));
        Ok(self.changes(track))
    }

    fn revert(&mut self, project: &mut Project) -> Result<ChangeSet, ModelError> {
        let (index, extent) = self
            .old
            .take()
            .ok_or_else(|| ModelError::Invalid("TrimClip reverted before apply".into()))?;
        let (track, now) = project
            .clip_location(self.id)
            .ok_or(ModelError::ClipNotFound(self.id))?;
        let clips = &mut project.track_mut(track)?.clips;
        let mut arc = clips.remove(now);
        Self::resize(Arc::make_mut(&mut arc), extent);
        clips.insert(index.min(clips.len()), arc);
        Ok(self.changes(track))
    }
}
