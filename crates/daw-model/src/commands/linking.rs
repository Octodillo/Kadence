//! Whole operations on linked regions, each one undo step: making a
//! region from the notes of a stretch of the song, turning an instance
//! back into plain notes, and resizing a region's box.
//!
//! None of them changes what is heard. A note that stops being linked
//! becomes a plain note under the ID it had as a sounding, so a player
//! holding it does not cut it and an undo is exact. Linking is the other
//! way round and cannot keep the IDs a player knows: see [`link`].
//!
//! Each function reads the project and returns the step for the project
//! as it is then. Run the step before anything else changes the notes or
//! regions; built for an older state, it would move the wrong notes.

use std::collections::HashSet;
use std::sync::Arc;

use daw_core::time::TickTime;

use super::regions::{EditRegions, RegionEdit, RegionField};
use super::{AddNotes, Batch, RemoveNotes};
use crate::command::Command;
use crate::error::ModelError;
use crate::id::{InstanceId, NoteUid, RegionId, TrackId};
use crate::model::{Note, Project, check_length, check_tick, invalid};
use crate::notes::{HeardNote, NoteHome};
use crate::regions::{Exception, Instance, Region};

/// Makes `region` with `instance` as its first use, and moves into it
/// the plain notes of the region's instruments that start inside the
/// instance's box, muted ones too. They keep their IDs.
///
/// The instance must be a plain one, not muted and without exceptions
/// or removed notes, as those would change what is heard. A box that
/// takes in another region's box is refused when the step runs; nesting
/// is an edit of its own.
///
/// The notes are heard as before, but under new sounding IDs
/// ([`crate::regions::sounding_id`]), so a player that keys on them sees
/// the notes of the box go and come: one that sounds across the step is
/// cut and starts again only if the playhead reaches its start.
pub fn link(
    project: &Project,
    mut region: Region,
    instance: Instance,
) -> Result<Batch, ModelError> {
    const LABEL: &str = "Create Linked Region";
    if instance.region != region.id {
        return Err(invalid("the instance is of another region"));
    }
    if instance.muted || !instance.exceptions.is_empty() || !instance.removed.is_empty() {
        return Err(invalid(
            "a region starts with an instance that plays all of it",
        ));
    }
    check_tick(instance.start, "instance start")?;
    check_length(region.length, "region length")?;
    let span = instance.start.0..instance.start.0 + region.length.0;
    let mut commands: Vec<Box<dyn Command>> = Vec::new();
    for part in &mut region.parts {
        let home = NoteHome::Track(part.track);
        let inside = project.notes(home)?.iter();
        let inside: Vec<&Note> = inside.filter(|n| span.contains(&n.start.0)).collect();
        if inside.is_empty() {
            continue;
        }
        let ids = inside.iter().map(|n| n.id).collect();
        commands.push(Box::new(RemoveNotes::new(home, ids)));
        let notes = Arc::make_mut(&mut part.notes);
        notes.extend(inside.into_iter().map(|n| Note {
            start: TickTime(n.start.0 - instance.start.0),
            ..n.clone()
        }));
        crate::notes::sort(notes);
    }
    let edits = vec![
        RegionEdit::AddRegion(Arc::new(region)),
        RegionEdit::AddInstance(instance),
    ];
    commands.push(Box::new(EditRegions::new(LABEL, edits)));
    Ok(Batch::new(LABEL, commands))
}

/// Turns one instance into plain notes, as it sounds with its exceptions,
/// and removes its box. The other instances stay linked; the region goes
/// with its last one. The notes of a muted instance become muted notes.
pub fn unlink(project: &Project, id: InstanceId) -> Result<Batch, ModelError> {
    const LABEL: &str = "Unlink";
    let instance = project.instance(id);
    let instance = instance.ok_or(ModelError::InstanceNotFound(id))?;
    let region = project.region(instance.region);
    let region = region.ok_or(ModelError::RegionNotFound(instance.region))?;
    let edits = vec![RegionEdit::RemoveInstance(id)];
    let mut commands: Vec<Box<dyn Command>> = vec![Box::new(EditRegions::new(LABEL, edits))];
    for track in region.tracks() {
        let notes = project.instance_notes(instance, track);
        commands.extend(add_plain(track, notes.into_iter().map(|h| (instance, h))));
    }
    Ok(Batch::new(LABEL, commands))
}

/// Sets the length of a region's box, in every instance. Linked notes
/// that start past a shorter box become plain notes wherever they sound,
/// and exceptions are cut to the box.
///
/// Refused when the step runs if a box would then touch another, or a
/// nested box would be left outside.
pub fn resize_region(
    project: &Project,
    id: RegionId,
    length: TickTime,
) -> Result<Batch, ModelError> {
    const LABEL: &str = "Resize Linked Region";
    let region = project.region(id).ok_or(ModelError::RegionNotFound(id))?;
    let mut commands: Vec<Box<dyn Command>> = Vec::new();
    let mut plain: Vec<Box<dyn Command>> = Vec::new();
    for part in &region.parts {
        let outside = part.notes.iter().filter(|n| n.start >= length);
        let outside: HashSet<NoteUid> = outside.map(|n| n.id).collect();
        if outside.is_empty() {
            continue;
        }
        let home = NoteHome::Region(id, part.track);
        // Through every instance: the region may also be nested in others.
        let soundings = project.instances.iter().flat_map(|instance| {
            let notes = project.instance_notes(instance, part.track);
            notes.into_iter().map(move |h| (instance, h))
        });
        let soundings = soundings.filter(|(_, h)| h.home == home && outside.contains(&h.stored));
        plain.extend(add_plain(part.track, soundings));
        let ids = outside.into_iter().collect();
        commands.push(Box::new(RemoveNotes::new(home, ids)));
    }
    let mut edits = vec![RegionEdit::SetRegion(id, RegionField::Length(length))];
    let instances = project.instances.iter().filter(|i| i.region == id);
    for e in instances.flat_map(|i| &i.exceptions) {
        if e.start >= length {
            edits.push(RegionEdit::RemoveException(e.id));
        } else if e.start.0 + e.length.0 > length.0 {
            edits.push(RegionEdit::SetException(Exception {
                length: TickTime(length.0 - e.start.0),
                ..e.clone()
            }));
        }
    }
    commands.push(Box::new(EditRegions::new(LABEL, edits)));
    commands.extend(plain);
    Ok(Batch::new(LABEL, commands))
}

/// The command that adds soundings of linked notes to `track` as plain
/// notes, each under its sounding's ID and muted if its instance is; no
/// command without soundings.
fn add_plain<'a>(
    track: TrackId,
    soundings: impl Iterator<Item = (&'a Instance, HeardNote)>,
) -> Option<Box<dyn Command>> {
    let plain = |(instance, heard): (&Instance, HeardNote)| Note {
        muted: heard.note.muted || instance.muted,
        ..heard.note
    };
    let notes: Vec<Note> = soundings.map(plain).collect();
    let home = NoteHome::Track(track);
    (!notes.is_empty()).then(|| Box::new(AddNotes { home, notes }) as Box<dyn Command>)
}
