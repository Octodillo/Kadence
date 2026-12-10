//! Edits of linked regions and their instances.
//!
//! One command, [`EditRegions`], runs a list of [`RegionEdit`]s as one
//! step. The rules of regions are checked once, after the last edit, so
//! a step may pass through states that break them: a region is added
//! together with its first instance, and a box is moved out of the way in
//! the step that puts another in its place.
//!
//! A region no instance uses any more, directly or nested, is removed at
//! the end of the step, and comes back with undo.
//!
//! The command keeps the regions and instances as they were and exchanges
//! them on undo and redo. That costs little, as regions are shared, and it
//! makes every edit here exact to undo without an inverse of its own.
//!
//! Whole operations built from these and the note commands (making a
//! region from notes, unlinking, resizing) are in [`super::linking`].

use std::mem::discriminant;
use std::sync::Arc;

use daw_core::time::TickTime;

use crate::change::ChangeSet;
use crate::command::Command;
use crate::error::ModelError;
use crate::id::{ExceptionId, InstanceId, RegionId};
use crate::model::{Color, Project, invalid};
use crate::regions::{
    Exception, Instance, NestedInstance, Region, RegionPart, RegionState, RemovedNote,
};

/// One change to the regions or instances of a project.
#[derive(Clone, Debug, PartialEq)]
pub enum RegionEdit {
    /// Adds a region. The same step gives it an instance, or nests it.
    AddRegion(Arc<Region>),
    /// Removes a region with all its instances, top-level and nested.
    RemoveRegion(RegionId),
    SetRegion(RegionId, RegionField),
    AddInstance(Instance),
    /// Removes an instance. Its region goes with its last use.
    RemoveInstance(InstanceId),
    MoveInstance(InstanceId, TickTime),
    SetInstance(InstanceId, InstanceField),
    AddException(InstanceId, Exception),
    RemoveException(ExceptionId),
    /// Replaces the exception with this one's ID.
    SetException(Exception),
}

#[derive(Clone, Debug, PartialEq)]
pub enum RegionField {
    Name(String),
    Color(Color),
    /// The box's length. Every linked note must still start inside, so a
    /// shorter box is made with [`super::linking::resize_region`].
    Length(TickTime),
    /// The instruments with their notes: adds and removes instruments.
    Parts(Vec<RegionPart>),
    /// The instances of other regions inside this one.
    Nested(Vec<NestedInstance>),
}

#[derive(Clone, Debug, PartialEq)]
pub enum InstanceField {
    Muted(bool),
    /// The linked notes left out of the instance one by one.
    Removed(Vec<RemovedNote>),
}

impl RegionEdit {
    /// The name of a step that is this edit alone.
    pub fn label(&self) -> &'static str {
        match self {
            Self::AddRegion(_) => "Add Linked Region",
            Self::RemoveRegion(_) => "Delete Linked Region",
            Self::SetRegion(_, RegionField::Name(_)) => "Rename Linked Region",
            Self::SetRegion(_, RegionField::Color(_)) => "Change Region Color",
            Self::SetRegion(_, RegionField::Length(_)) => "Resize Linked Region",
            Self::SetRegion(_, RegionField::Parts(_)) => "Change Region Instruments",
            Self::SetRegion(_, RegionField::Nested(_)) => "Change Nested Regions",
            Self::AddInstance(_) => "Add Instance",
            Self::RemoveInstance(_) => "Delete Instance",
            Self::MoveInstance(..) => "Move Instance",
            Self::SetInstance(_, InstanceField::Muted(true)) => "Mute Instance",
            Self::SetInstance(_, InstanceField::Muted(false)) => "Unmute Instance",
            Self::SetInstance(_, InstanceField::Removed(_)) => "Delete in This Instance",
            Self::AddException(..) => "Add Exception",
            Self::RemoveException(_) => "Delete Exception",
            Self::SetException(_) => "Change Exception",
        }
    }

    /// Whether this may bring an ID into the project.
    fn adds_ids(&self) -> bool {
        match self {
            Self::AddRegion(_) | Self::AddInstance(_) | Self::AddException(..) => true,
            Self::SetRegion(_, field) => {
                matches!(field, RegionField::Parts(_) | RegionField::Nested(_))
            }
            _ => false,
        }
    }

    /// Whether `next` carries on the same drag: it sets the same thing
    /// again, so the two undo as one step.
    fn continues_into(&self, next: &Self) -> bool {
        match (self, next) {
            (Self::MoveInstance(a, _), Self::MoveInstance(b, _)) => a == b,
            (Self::SetException(a), Self::SetException(b)) => a.id == b.id,
            (Self::SetRegion(a, fa), Self::SetRegion(b, fb)) => {
                let dragged = matches!(fa, RegionField::Length(_) | RegionField::Color(_));
                a == b && dragged && discriminant(fa) == discriminant(fb)
            }
            _ => false,
        }
    }

    fn run(&self, state: &mut RegionState) -> Result<(), ModelError> {
        match self {
            Self::AddRegion(region) => state.regions.push(region.clone()),
            Self::RemoveRegion(id) => {
                state.region(*id).ok_or(ModelError::RegionNotFound(*id))?;
                state.remove_regions(&[*id]);
            }
            Self::SetRegion(id, field) => {
                let region = state.region_mut(*id)?;
                match field {
                    RegionField::Name(name) => region.name.clone_from(name),
                    RegionField::Color(color) => region.color = *color,
                    RegionField::Length(length) => region.length = *length,
                    RegionField::Parts(parts) => region.parts.clone_from(parts),
                    RegionField::Nested(nested) => {
                        region.nested.clone_from(nested);
                        region.nested.sort_by_key(|n| n.start);
                    }
                }
            }
            Self::AddInstance(instance) => state.insert_instance(instance.clone()),
            Self::RemoveInstance(id) => {
                take_instance(state, *id)?;
            }
            Self::MoveInstance(id, start) => {
                let mut instance = take_instance(state, *id)?;
                instance.start = *start;
                state.insert_instance(instance);
            }
            Self::SetInstance(id, field) => {
                let instance = state.instance_mut(*id)?;
                match field {
                    InstanceField::Muted(muted) => instance.muted = *muted,
                    InstanceField::Removed(removed) => instance.removed.clone_from(removed),
                }
            }
            Self::AddException(id, e) => state.instance_mut(*id)?.exceptions.push(e.clone()),
            Self::RemoveException(id) => {
                let (instance, at) = find_exception(state, *id)?;
                state.instances[instance].exceptions.remove(at);
            }
            Self::SetException(e) => {
                let (instance, at) = find_exception(state, e.id)?;
                state.instances[instance].exceptions[at] = e.clone();
            }
        }
        Ok(())
    }
}

fn take_instance(state: &mut RegionState, id: InstanceId) -> Result<Instance, ModelError> {
    let at = state.instances.iter().position(|i| i.id == id);
    let at = at.ok_or(ModelError::InstanceNotFound(id))?;
    Ok(state.instances.remove(at))
}

/// Where an exception is: the index of its instance, and its own in it.
fn find_exception(state: &RegionState, id: ExceptionId) -> Result<(usize, usize), ModelError> {
    let instances = state.instances.iter().enumerate();
    let mut found = instances.filter_map(|(i, instance)| {
        let at = instance.exceptions.iter().position(|e| e.id == id)?;
        Some((i, at))
    });
    found.next().ok_or_else(|| invalid("exception not found"))
}

/// Runs [`RegionEdit`]s as one undoable step (see the [module](self) text).
#[derive(Debug)]
pub struct EditRegions {
    label: String,
    edits: Vec<RegionEdit>,
    /// Once applied: the regions and instances the project does not hold
    /// right now, from before this step or, after an undo, from after it.
    other: Option<RegionState>,
}

impl EditRegions {
    /// A step of several edits, named `label` in the Edit menu.
    pub fn new(label: impl Into<String>, edits: Vec<RegionEdit>) -> Self {
        Self {
            label: label.into(),
            edits,
            other: None,
        }
    }

    /// A step of one edit, under the edit's own name. Steps of one edit
    /// that set the same thing again, as a drag does, merge.
    pub fn one(edit: RegionEdit) -> Self {
        Self::new(edit.label(), vec![edit])
    }

    pub fn edits(&self) -> &[RegionEdit] {
        &self.edits
    }

    /// The regions and instances after the edits, checked against the
    /// project. The project is as before when this returns.
    fn edited(&self, project: &mut Project) -> Result<RegionState, ModelError> {
        let mut state = RegionState::of(project);
        for edit in &self.edits {
            edit.run(&mut state)?;
        }
        state.drop_unused();
        state.swap(project);
        let mut checked = project.check_regions();
        if checked.is_ok() && self.edits.iter().any(RegionEdit::adds_ids) {
            checked = project.check_unique_ids();
        }
        state.swap(project);
        checked.map(|()| state)
    }

    fn exchange(&mut self, mut other: RegionState, project: &mut Project) -> ChangeSet {
        other.swap(project);
        let changes = other.changes(&RegionState::of(project));
        self.other = Some(other);
        changes
    }
}

impl Command for EditRegions {
    fn label(&self) -> String {
        self.label.clone()
    }

    fn apply(&mut self, project: &mut Project) -> Result<ChangeSet, ModelError> {
        let after = match self.other.take() {
            // A redo: what this step made the first time.
            Some(after) => after,
            None => self.edited(project)?,
        };
        Ok(self.exchange(after, project))
    }

    fn revert(&mut self, project: &mut Project) -> Result<ChangeSet, ModelError> {
        let before = self.other.take();
        let before = before.ok_or_else(|| invalid("EditRegions reverted before apply"))?;
        Ok(self.exchange(before, project))
    }

    fn merge(&mut self, next: &dyn Command) -> bool {
        // This step holds the state from before the drag and the project
        // holds the latest, so merging is dropping `next`.
        let Some(next) = next.downcast_ref::<Self>() else {
            return false;
        };
        let continues = match (self.edits.as_slice(), next.edits.as_slice()) {
            ([mine], [theirs]) => mine.continues_into(theirs),
            _ => false,
        };
        if continues {
            self.edits.clone_from(&next.edits);
        }
        continues
    }
}
