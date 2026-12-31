//! Linked regions: notes that are stored once and heard in several places.
//!
//! A [`Region`] holds notes for a set of instrument tracks, timed from the
//! region's start. Each [`Instance`] plays them at one place in the song,
//! so the instances cannot drift apart: an edit of a region's note is an
//! edit of every instance. A region may also hold instances of other
//! regions ([`NestedInstance`]), which repeat with each of its own.
//!
//! What only one place has is kept on its top-level instance: whether it
//! is muted, its [`Exception`]s (rectangles of time and pitch whose linked
//! notes are left out there) and single [`RemovedNote`]s.
//!
//! The rules that hold in every project ([`Project::check_regions`]):
//!
//! - A region has at least one instrument track, and every region is used
//!   by an instance, directly or through nesting.
//! - A region's note starts inside the region. It may end past it.
//! - On one instrument, the boxes of two instances are apart, or one is
//!   nested in the other's region. A nested box lies fully inside its
//!   outer region, on instruments the outer region has too.
//! - Nesting goes at most [`MAX_REGION_DEPTH`] deep and never in a circle,
//!   and all instances together come to at most [`MAX_LINKED_ITEMS`]
//!   boxes and notes.
//!
//! What a track plays, with the linked notes of every instance, is
//! [`Project::heard_notes`].

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use daw_core::time::TickTime;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::change::{Change, ChangeSet};
use crate::error::ModelError;
use crate::id::{ExceptionId, InstanceId, NestedId, NoteUid, RegionId, TrackId};
use crate::model::{Color, Note, Project, check_length, check_tick, invalid};
use crate::notes::{self, HeardNote, Linked, NoteHome};

/// How deep regions may nest, counting the outermost one: a region in a
/// region in a region in a region.
pub const MAX_REGION_DEPTH: usize = 4;

/// The most boxes and linked notes the instances of a project may come
/// to together, a nested one counted in every place it shows. Nesting
/// multiplies: without a limit a small file could ask for more notes than
/// there is memory.
pub const MAX_LINKED_ITEMS: u64 = 1 << 20;

/// A named, coloured stretch of notes for a set of instruments.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Region {
    pub id: RegionId,
    pub name: String,
    pub color: Color,
    /// The length of the box each instance draws.
    pub length: TickTime,
    /// The notes, one part per member instrument.
    pub parts: Vec<RegionPart>,
    /// Instances of other regions inside this one, sorted by start.
    #[serde(default)]
    pub nested: Vec<NestedInstance>,
}

/// A region's notes for one instrument track.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RegionPart {
    pub track: TrackId,
    /// Timed from the region's start, sorted by start, then key. Commands
    /// reach them through [`NoteHome::Region`].
    /// Shared, so a copy of the region for an edit of another part, or
    /// for the engine's snapshot, does not copy them.
    #[serde(default)]
    pub notes: Arc<Vec<Note>>,
}

impl RegionPart {
    pub fn new(track: TrackId, mut notes: Vec<Note>) -> Self {
        notes::sort(&mut notes);
        Self {
            track,
            notes: notes.into(),
        }
    }
}

/// A use of a region inside another region. It is stored once and shows
/// in every instance of the outer region, so it has nothing of its own:
/// what one place leaves out is kept on the top-level [`Instance`].
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct NestedInstance {
    pub id: NestedId,
    pub region: RegionId,
    /// Timed from the outer region's start.
    pub start: TickTime,
}

impl NestedInstance {
    pub fn new(region: RegionId, start: TickTime) -> Self {
        Self {
            id: NestedId::new(),
            region,
            start,
        }
    }
}

/// One use of a region on the song's timeline.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Instance {
    pub id: InstanceId,
    pub region: RegionId,
    pub start: TickTime,
    /// Shown, but none of its linked notes are played.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub muted: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exceptions: Vec<Exception>,
    /// Linked notes left out of this instance one by one. An entry whose
    /// note is gone does nothing.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub removed: Vec<RemovedNote>,
}

impl Instance {
    pub fn new(region: RegionId, start: TickTime) -> Self {
        Self {
            id: InstanceId::new(),
            region,
            start,
            muted: false,
            exceptions: Vec::new(),
            removed: Vec::new(),
        }
    }

    /// Whether this instance leaves out a linked note of `track` that
    /// starts `at` ticks after the instance's own start.
    fn leaves_out(&self, track: TrackId, at: TickTime, path: &[NestedId], note: &Note) -> bool {
        self.exceptions
            .iter()
            .any(|e| e.covers(track, at, note.key))
            || self
                .removed
                .iter()
                .any(|r| r.note == note.id && r.path == path)
    }
}

/// A rectangle of time and pitch in one instance. Linked notes that start
/// inside it, nested ones too, are neither played nor drawn there. It
/// stays where it is: a note moved into it from another instance is left
/// out as well.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Exception {
    pub id: ExceptionId,
    /// Timed from the instance's start.
    pub start: TickTime,
    pub length: TickTime,
    pub low_key: u8,
    /// The highest key covered; `low_key` when it covers one key.
    pub high_key: u8,
    /// The instruments it covers.
    pub tracks: Vec<TrackId>,
}

impl Exception {
    /// Whether a linked note of `track` on `key`, starting `at` ticks
    /// after the instance's start, is inside.
    pub fn covers(&self, track: TrackId, at: TickTime, key: u8) -> bool {
        (self.low_key..=self.high_key).contains(&key)
            && (self.start.0..self.start.0 + self.length.0).contains(&at.0)
            && self.tracks.contains(&track)
    }

    fn check(&self, region: &Region) -> Result<(), ModelError> {
        check_tick(self.start, "exception start")?;
        check_length(self.length, "exception length")?;
        if self.start.0 + self.length.0 > region.length.0 {
            return Err(invalid("an exception reaches out of its instance"));
        }
        if self.low_key > self.high_key || self.high_key > 127 {
            return Err(invalid("exception keys out of range"));
        }
        let mut seen = HashSet::new();
        if self.tracks.is_empty() || !self.tracks.iter().all(|t| seen.insert(*t)) {
            return Err(invalid("an exception needs instruments, each once"));
        }
        if !self.tracks.iter().all(|t| region.has_track(*t)) {
            return Err(invalid(
                "an exception covers an instrument outside its region",
            ));
        }
        Ok(())
    }
}

/// One linked note left out of one instance. It follows the note, where
/// an [`Exception`] stays in place.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct RemovedNote {
    /// The nested instances the note is reached through, outermost first.
    /// Empty for a note of the instance's own region.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub path: Vec<NestedId>,
    /// The note as it is stored in its region.
    pub note: NoteUid,
}

impl Region {
    /// An empty region for `tracks`.
    pub fn new(
        name: impl Into<String>,
        color: Color,
        length: TickTime,
        tracks: impl IntoIterator<Item = TrackId>,
    ) -> Self {
        Self {
            id: RegionId::new(),
            name: name.into(),
            color,
            length,
            parts: tracks
                .into_iter()
                .map(|track| RegionPart::new(track, Vec::new()))
                .collect(),
            nested: Vec::new(),
        }
    }

    pub fn part(&self, track: TrackId) -> Option<&RegionPart> {
        self.parts.iter().find(|p| p.track == track)
    }

    /// Whether `track` is one of the region's instruments.
    pub fn has_track(&self, track: TrackId) -> bool {
        self.part(track).is_some()
    }

    /// The region's instruments.
    pub fn tracks(&self) -> impl Iterator<Item = TrackId> + '_ {
        self.parts.iter().map(|p| p.track)
    }

    /// Every object ID in the region, including its notes'.
    pub(crate) fn ids(&self) -> impl Iterator<Item = Uuid> + '_ {
        let notes = self
            .parts
            .iter()
            .flat_map(|p| p.notes.iter())
            .map(|n| n.id.0);
        let nested = self.nested.iter().map(|n| n.id.0);
        std::iter::once(self.id.0).chain(notes).chain(nested)
    }

    /// Checks the region by itself: its length, its parts and the notes
    /// in them.
    fn check(&self) -> Result<(), ModelError> {
        check_length(self.length, "region length")?;
        let mut seen = HashSet::new();
        if self.parts.is_empty() || !self.tracks().all(|t| seen.insert(t)) {
            return Err(invalid("a region needs instruments, each once"));
        }
        for part in &self.parts {
            for n in part.notes.iter() {
                n.check()?;
                if n.start >= self.length {
                    return Err(invalid("a linked note must start inside its region"));
                }
            }
            if !part.notes.is_sorted_by_key(notes::sort_key) {
                return Err(invalid(format!(
                    "notes of region {} are not sorted",
                    self.id
                )));
            }
        }
        if !self.nested.is_sorted_by_key(|n| n.start) {
            return Err(invalid("nested instances are not sorted"));
        }
        Ok(())
    }
}

impl Instance {
    pub(crate) fn ids(&self) -> impl Iterator<Item = Uuid> + '_ {
        std::iter::once(self.id.0).chain(self.exceptions.iter().map(|e| e.id.0))
    }
}

/// The ID of one sounding of a linked note: a hash of the instances it is
/// reached through, outermost first, and the stored note's ID. It is the
/// same on every run, and differs between two outer instances that share
/// a nested one.
///
/// A sounding that becomes a plain note ([`unlink`], [`resize_region`])
/// keeps this ID, so that a held note goes on sounding. Heard notes
/// therefore have IDs of their own only as long as new instances, nested
/// instances and notes get new IDs, which is what every caller does:
/// nothing checks a file or a command for a stored note under an ID that
/// a linked note also sounds under, as that takes unfolding every
/// instance. Two such notes play, but a note-off or a held voice may go
/// to the wrong one.
///
/// [`unlink`]: crate::commands::linking::unlink
/// [`resize_region`]: crate::commands::linking::resize_region
pub fn sounding_id(instance: InstanceId, path: &[NestedId], note: NoteUid) -> NoteUid {
    // FNV-1a over the IDs' bytes. The inputs are random IDs, so any mixing
    // that reads every byte in order keeps soundings apart.
    const PRIME: u128 = 0x0000_0000_0100_0000_0000_0000_0000_013B;
    let mut hash: u128 = 0x6C62_272E_07BB_0142_62B8_2175_6295_C58D;
    let chain = std::iter::once(instance.0)
        .chain(path.iter().map(|n| n.0))
        .chain(std::iter::once(note.0));
    for id in chain {
        for byte in id.as_bytes() {
            hash = (hash ^ u128::from(*byte)).wrapping_mul(PRIME);
        }
    }
    NoteUid(uuid::Builder::from_custom_bytes(hash.to_be_bytes()).into_uuid())
}

/// The regions and instances of a project, as one value: what a region
/// command works on, and keeps to put back.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct RegionState {
    pub(crate) regions: Vec<Arc<Region>>,
    pub(crate) instances: Vec<Instance>,
}

fn find(regions: &[Arc<Region>], id: RegionId) -> Option<&Arc<Region>> {
    regions.iter().find(|r| r.id == id)
}

impl RegionState {
    pub(crate) fn of(project: &Project) -> Self {
        Self {
            regions: project.regions.clone(),
            instances: project.instances.clone(),
        }
    }

    /// Exchanges this with the project's regions and instances.
    pub(crate) fn swap(&mut self, project: &mut Project) {
        std::mem::swap(&mut self.regions, &mut project.regions);
        std::mem::swap(&mut self.instances, &mut project.instances);
    }

    pub(crate) fn region(&self, id: RegionId) -> Option<&Arc<Region>> {
        find(&self.regions, id)
    }

    /// Mutable access to a region. Copies it if a snapshot still shares it.
    pub(crate) fn region_mut(&mut self, id: RegionId) -> Result<&mut Region, ModelError> {
        let region = self.regions.iter_mut().find(|r| r.id == id);
        Ok(Arc::make_mut(region.ok_or(ModelError::RegionNotFound(id))?))
    }

    pub(crate) fn instance_mut(&mut self, id: InstanceId) -> Result<&mut Instance, ModelError> {
        let instance = self.instances.iter_mut().find(|i| i.id == id);
        instance.ok_or(ModelError::InstanceNotFound(id))
    }

    /// Puts an instance where it belongs to keep the list sorted by
    /// start: after those that start there already.
    pub(crate) fn insert_instance(&mut self, instance: Instance) {
        let at = self
            .instances
            .partition_point(|i| i.start <= instance.start);
        self.instances.insert(at, instance);
    }

    /// Removes regions with their instances and every nested use of them.
    pub(crate) fn remove_regions(&mut self, ids: &[RegionId]) {
        self.regions.retain(|r| !ids.contains(&r.id));
        self.instances.retain(|i| !ids.contains(&i.region));
        for region in &mut self.regions {
            if region.nested.iter().any(|n| ids.contains(&n.region)) {
                let nested = &mut Arc::make_mut(region).nested;
                nested.retain(|n| !ids.contains(&n.region));
            }
        }
    }

    /// Takes away the regions no instance uses, directly or nested.
    pub(crate) fn drop_unused(&mut self) {
        let used = Linking::new(&self.regions, &self.instances).used();
        self.regions.retain(|r| used.contains(&r.id));
    }

    /// Takes `track` out of every region and exception. A region left
    /// without instruments goes with its instances, and so does an
    /// exception left without any. Says whether anything changed.
    pub(crate) fn remove_track(&mut self, track: TrackId) -> bool {
        if !self.regions.iter().any(|r| r.has_track(track)) {
            return false;
        }
        for region in &mut self.regions {
            if region.has_track(track) {
                Arc::make_mut(region).parts.retain(|p| p.track != track);
            }
        }
        let emptied = self.regions.iter().filter(|r| r.parts.is_empty());
        let emptied: Vec<RegionId> = emptied.map(|r| r.id).collect();
        self.remove_regions(&emptied);
        for instance in &mut self.instances {
            for e in &mut instance.exceptions {
                e.tracks.retain(|t| *t != track);
            }
            instance.exceptions.retain(|e| !e.tracks.is_empty());
        }
        self.drop_unused();
        true
    }

    /// What differs between this state and `other`, in either direction:
    /// each region that is not the same in both, the instance list if it
    /// differs, and the notes of each track that plays differently.
    pub(crate) fn changes(&self, other: &Self) -> ChangeSet {
        let mut changes = ChangeSet::new();
        // The tracks whose notes an edit may have reached.
        let mut tracks: Vec<TrackId> = Vec::new();
        let sides = [
            (self, Linking::new(&other.regions, &other.instances)),
            (other, Linking::new(&self.regions, &self.instances)),
        ];
        for (a, b) in &sides {
            let instances: HashMap<InstanceId, &Instance> =
                b.instances.iter().map(|i| (i.id, i)).collect();
            for region in &a.regions {
                if !b.region(region.id).is_some_and(|r| Arc::ptr_eq(r, region)) {
                    changes.push(Change::Region(region.id));
                    tracks.extend(region.tracks());
                }
            }
            for instance in &a.instances {
                if instances.get(&instance.id) != Some(&instance) {
                    let region = a.region(instance.region);
                    tracks.extend(region.iter().flat_map(|r| r.tracks()));
                }
            }
        }
        if self.instances != other.instances {
            changes.push(Change::InstanceList);
        }
        tracks.sort();
        tracks.dedup();
        let [(_, theirs), (_, mine)] = &sides;
        for track in tracks {
            if !mine.source(track).same(&theirs.source(track)) {
                changes.push(Change::Notes(track));
            }
        }
        changes
    }
}

/// What a track's heard notes were worked out from. Two that are the
/// [same](Self::same) give the same notes, and telling is cheap, so a
/// player or a picture is only made again after a change that reaches
/// its track: an edit of a region's notes for another instrument does
/// not, and neither does a new name or colour.
#[derive(Clone, Debug)]
pub struct NoteSource {
    /// The track's own notes.
    notes: Arc<Vec<Note>>,
    linked: LinkedSource,
}

impl NoteSource {
    /// Whether both hold the very same note lists (compared as pointers)
    /// and equal instances, top-level and nested.
    pub fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.notes, &other.notes) && self.linked.same(&other.linked)
    }
}

/// Where the [`NoteSource`] of each track of a project comes from.
pub struct NoteSources<'a> {
    project: &'a Project,
    linking: Linking<'a>,
}

impl NoteSources<'_> {
    /// What the heard notes of `track` come from; `None` for a track that
    /// is not there.
    pub fn of(&self, track: TrackId) -> Option<NoteSource> {
        let notes = self.project.track(track)?.notes.clone();
        let linked = self.linking.source(track);
        Some(NoteSource { notes, linked })
    }
}

/// What a track's linked notes were worked out from.
#[derive(Clone, Debug)]
struct LinkedSource {
    /// What each region that plays on the track has for it.
    parts: Vec<PartSource>,
    /// The instances that play on the track, each with the exceptions
    /// that cover the track.
    instances: Vec<Instance>,
}

impl LinkedSource {
    fn same(&self, other: &Self) -> bool {
        let mut parts = self.parts.iter().zip(&other.parts);
        self.parts.len() == other.parts.len()
            && parts.all(|(a, b)| a.same(b))
            && self.instances == other.instances
    }
}

/// What one region gives a track's heard notes.
#[derive(Clone, Debug)]
struct PartSource {
    notes: Arc<Vec<Note>>,
    nested: Vec<NestedInstance>,
}

impl PartSource {
    fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.notes, &other.notes) && self.nested == other.nested
    }
}

impl Project {
    pub fn region(&self, id: RegionId) -> Option<&Arc<Region>> {
        find(&self.regions, id)
    }

    pub fn instance(&self, id: InstanceId) -> Option<&Instance> {
        self.instances.iter().find(|i| i.id == id)
    }

    /// The project's regions and instances, for a pass over them.
    pub(crate) fn linking(&self) -> Linking<'_> {
        Linking::new(&self.regions, &self.instances)
    }

    /// What `track`'s [heard notes](Self::heard_notes) come from; `None`
    /// for a track that is not there.
    pub fn note_source(&self, track: TrackId) -> Option<NoteSource> {
        self.note_sources().of(track)
    }

    /// The [note sources](Self::note_source) of the project's tracks, for
    /// asking after several of them: the regions are put in order once.
    pub fn note_sources(&self) -> NoteSources<'_> {
        NoteSources {
            project: self,
            linking: self.linking(),
        }
    }

    /// Every linked note `instance` puts on `track`, at song positions,
    /// in no particular order: muted notes too, but not what the instance
    /// leaves out. Whether the instance is muted is not looked at.
    pub fn instance_notes(&self, instance: &Instance, track: TrackId) -> Vec<HeardNote> {
        self.linking().instance_notes(instance, track)
    }

    /// Checks the rules of linked regions (see the [module](self) text).
    /// Every command keeps them true, and loading a file checks them.
    pub fn check_regions(&self) -> Result<(), ModelError> {
        if self.regions.is_empty() && self.instances.is_empty() {
            return Ok(());
        }
        self.linking().check(self)
    }
}

/// Whether the regions nested in a region at `depth` are looked at, where
/// an instance's own region is at depth 1. Every pass asks this, so a
/// file that nests deeper, or in a circle, cannot make one run on, and
/// all of them see the same regions.
fn nests_at(depth: usize) -> bool {
    depth < MAX_REGION_DEPTH
}

/// The regions and instances of a project (or of a [`RegionState`]), with
/// the regions found by ID: what every pass over them reads.
pub(crate) struct Linking<'a> {
    regions: &'a [Arc<Region>],
    by_id: HashMap<RegionId, &'a Arc<Region>>,
    instances: &'a [Instance],
}

impl<'a> Linking<'a> {
    pub(crate) fn new(regions: &'a [Arc<Region>], instances: &'a [Instance]) -> Self {
        Self {
            regions,
            by_id: regions.iter().map(|r| (r.id, r)).collect(),
            instances,
        }
    }

    fn region(&self, id: RegionId) -> Option<&'a Arc<Region>> {
        self.by_id.get(&id).copied()
    }

    fn find(&self, id: RegionId) -> Result<&'a Arc<Region>, ModelError> {
        self.region(id).ok_or(ModelError::RegionNotFound(id))
    }

    /// The regions an instance uses, directly or nested. Ends on a
    /// circle of regions too.
    fn used(&self) -> HashSet<RegionId> {
        let mut next: Vec<RegionId> = self.instances.iter().map(|i| i.region).collect();
        let mut used = HashSet::new();
        while let Some(id) = next.pop() {
            if used.insert(id) {
                let nested = self.region(id).into_iter().flat_map(|r| &r.nested);
                next.extend(nested.map(|n| n.region));
            }
        }
        used
    }

    /// The regions that play on `track` through `region`: it and those
    /// nested in it, each once, outermost first. A region without the
    /// track has nothing for it, nested or not, as a nested region's
    /// instruments are all in the outer one.
    fn family(&self, region: RegionId, track: TrackId) -> Vec<&'a Arc<Region>> {
        let mut found: Vec<&Arc<Region>> = Vec::new();
        let mut level = vec![region];
        let mut depth = 1;
        loop {
            let mut next = Vec::new();
            for id in level {
                let region = self.region(id).filter(|r| r.has_track(track));
                let Some(region) = region.filter(|_| !found.iter().any(|r| r.id == id)) else {
                    continue;
                };
                found.push(region);
                next.extend(region.nested.iter().map(|n| n.region));
            }
            if next.is_empty() || !nests_at(depth) {
                return found;
            }
            level = next;
            depth += 1;
        }
    }

    /// What `track`'s linked notes come from.
    fn source(&self, track: TrackId) -> LinkedSource {
        let mut regions: Vec<&Arc<Region>> = Vec::new();
        let mut instances = Vec::new();
        // The IDs of the notes each region has for the track, for the
        // regions a removed note was looked up in.
        let mut ids = HashMap::new();
        // The family of each region, found once for all its instances.
        let mut families: HashMap<RegionId, Vec<&Arc<Region>>> = HashMap::new();
        for instance in self.instances {
            let family = families
                .entry(instance.region)
                .or_insert_with(|| self.family(instance.region, track));
            if family.is_empty() {
                continue;
            }
            let covers = |e: &&Exception| e.tracks.contains(&track);
            let mut reaches = |r: &&RemovedNote| self.removes_from(instance, r, track, &mut ids);
            instances.push(Instance {
                exceptions: instance.exceptions.iter().filter(covers).cloned().collect(),
                removed: instance
                    .removed
                    .iter()
                    .filter(&mut reaches)
                    .cloned()
                    .collect(),
                ..instance.clone()
            });
        }
        // Each region once, in the order of the instances that bring it.
        let mut listed = HashSet::new();
        for instance in self.instances {
            let family = families.get(&instance.region).into_iter().flatten();
            for region in family {
                if listed.insert(region.id) {
                    regions.push(region);
                }
            }
        }
        // A nested region without the track has nothing for it.
        let plays = |n: &&NestedInstance| self.region(n.region).is_some_and(|r| r.has_track(track));
        let part = |r: &&Arc<Region>| {
            Some(PartSource {
                notes: r.part(track)?.notes.clone(),
                nested: r.nested.iter().filter(plays).cloned().collect(),
            })
        };
        LinkedSource {
            parts: regions.iter().filter_map(part).collect(),
            instances,
        }
    }

    /// Whether `removed`, of `instance`, takes a note away from `track`:
    /// its path leads to a region that has the note for that track. `ids`
    /// keeps what each region has for the track between calls.
    fn removes_from(
        &self,
        instance: &Instance,
        removed: &RemovedNote,
        track: TrackId,
        ids: &mut HashMap<RegionId, HashSet<NoteUid>>,
    ) -> bool {
        let mut region = self.region(instance.region);
        for step in &removed.path {
            let nested = region.and_then(|r| r.nested.iter().find(|n| n.id == *step));
            region = nested.and_then(|n| self.region(n.region));
        }
        let Some((region, part)) = region.and_then(|r| Some((r, r.part(track)?))) else {
            return false;
        };
        let of_part = || part.notes.iter().map(|n| n.id).collect();
        ids.entry(region.id)
            .or_insert_with(of_part)
            .contains(&removed.note)
    }

    fn instance_notes(&self, instance: &Instance, track: TrackId) -> Vec<HeardNote> {
        let mut walk = Walk {
            linking: self,
            track,
            instance,
            path: Vec::new(),
            out: Vec::new(),
        };
        walk.region(instance.region, instance.start);
        walk.out
    }

    /// The linked notes `track` plays, unsorted: those of every instance
    /// that is not muted.
    pub(crate) fn heard(&self, track: TrackId) -> impl Iterator<Item = HeardNote> + '_ {
        let playing = self.instances.iter().filter(|i| !i.muted);
        playing
            .flat_map(move |i| self.instance_notes(i, track))
            .filter(|h| notes::sounds(&h.note))
    }

    /// The tick after everything an instance of `region` at tick 0 shows
    /// or plays: the box, its notes that run past it, and nested ones.
    /// Worked out once per region, in `ends`.
    fn region_end(&self, region: &Region, depth: usize, ends: &mut HashMap<RegionId, i64>) -> i64 {
        if let Some(end) = ends.get(&region.id) {
            return *end;
        }
        let notes = region.parts.iter().flat_map(|p| p.notes.iter());
        let mut end = notes.fold(region.length.0, |end, n| end.max(n.start.0 + n.length.0));
        for nested in region.nested.iter().filter(|_| nests_at(depth)) {
            if let Some(inner) = self.region(nested.region) {
                end = end.max(nested.start.0 + self.region_end(inner, depth + 1, ends));
            }
        }
        ends.insert(region.id, end);
        end
    }

    /// The tick after the last region box or linked note, muted and left
    /// out ones too: 0 without instances.
    pub(crate) fn end(&self) -> TickTime {
        let mut region_ends = HashMap::new();
        let ends = self.instances.iter().filter_map(|i| {
            let region = self.region(i.region)?;
            Some(i.start.0 + self.region_end(region, 1, &mut region_ends))
        });
        TickTime(ends.max().unwrap_or(0))
    }

    fn check(&self, project: &Project) -> Result<(), ModelError> {
        if self.by_id.len() != self.regions.len() {
            return Err(invalid("two regions share an ID"));
        }
        // Each region by itself first, so that what follows adds up
        // lengths and starts that are in range.
        for region in self.regions {
            region.check()?;
            for track in region.tracks() {
                let found = project.track(track);
                let found = found.ok_or(ModelError::TrackNotFound(track))?;
                if !found.kind.takes_notes() {
                    return Err(invalid("only an instrument track can be in a region"));
                }
            }
        }
        for region in self.regions {
            let mut boxes = Vec::new();
            for nested in &region.nested {
                let inner = self.find(nested.region)?;
                check_tick(nested.start, "nested instance start")?;
                if nested.start.0 + inner.length.0 > region.length.0 {
                    return Err(invalid("a nested region must lie inside the outer one"));
                }
                if !inner.tracks().all(|t| region.has_track(t)) {
                    return Err(invalid(
                        "a nested region's instruments must all be in the outer region",
                    ));
                }
                boxes.extend(inner.tracks().map(|t| (t, nested.start, inner.length)));
            }
            check_apart(boxes)?;
        }
        self.check_depth()?;

        if !self.instances.is_sorted_by_key(|i| i.start) {
            return Err(invalid("region instances are not sorted"));
        }
        let mut boxes = Vec::new();
        for instance in self.instances {
            let region = self.find(instance.region)?;
            check_tick(instance.start, "instance start")?;
            let end = TickTime(instance.start.0 + region.length.0);
            check_tick(end, "instance end")?;
            for e in &instance.exceptions {
                e.check(region)?;
            }
            let long = |r: &RemovedNote| r.path.len() >= MAX_REGION_DEPTH;
            if instance.removed.iter().any(long) {
                return Err(invalid("a removed note's path is too long"));
            }
            boxes.extend(region.tracks().map(|t| (t, instance.start, region.length)));
        }
        check_apart(boxes)?;
        check_items(self.items())?;
        if self.used().len() != self.regions.len() {
            return Err(invalid("a region has no instance"));
        }
        Ok(())
    }

    /// Checks that no region nests deeper than [`MAX_REGION_DEPTH`],
    /// which also rules out a region inside itself.
    fn check_depth(&self) -> Result<(), ModelError> {
        // A region's depth is one more than its deepest nested region's.
        // Each round carries that one level further up, until nothing
        // rises. In a circle of regions the depths rise for ever, so they
        // pass the limit.
        let mut depth: HashMap<RegionId, usize> = self.by_id.keys().map(|id| (*id, 1)).collect();
        loop {
            let mut raised = false;
            for region in self.regions {
                let inner = region.nested.iter().filter_map(|n| depth.get(&n.region));
                let deep = 1 + inner.max().copied().unwrap_or(0);
                if deep > MAX_REGION_DEPTH {
                    return Err(invalid(format!(
                        "regions nest more than {MAX_REGION_DEPTH} deep, or one is inside itself"
                    )));
                }
                if deep > depth[&region.id] {
                    depth.insert(region.id, deep);
                    raised = true;
                }
            }
            if !raised {
                return Ok(());
            }
        }
    }

    /// How many boxes and notes all instances come to, nested ones too.
    /// Only for regions whose [depth is checked](Self::check_depth).
    fn items(&self) -> u64 {
        let mut sizes = HashMap::new();
        let regions = self.instances.iter().filter_map(|i| self.region(i.region));
        regions.fold(0, |sum: u64, r| {
            sum.saturating_add(self.size(r, &mut sizes))
        })
    }

    /// How many boxes of the region `of` all instances come to: how often
    /// a note of it sounds. Only for regions whose depth is checked.
    fn boxes_of(&self, of: RegionId) -> u64 {
        let mut counts = HashMap::new();
        let regions = self.instances.iter().filter_map(|i| self.region(i.region));
        regions.fold(0, |sum: u64, r| {
            sum.saturating_add(self.count(r, of, &mut counts))
        })
    }

    /// How many boxes of the region `of` one instance of `region` comes
    /// to. Worked out once per region, in `counts`.
    fn count(&self, region: &Region, of: RegionId, counts: &mut HashMap<RegionId, u64>) -> u64 {
        if let Some(count) = counts.get(&region.id) {
            return *count;
        }
        let inner = region.nested.iter().filter_map(|n| self.region(n.region));
        let count = inner.fold(u64::from(region.id == of), |sum, r| {
            sum.saturating_add(self.count(r, of, counts))
        });
        counts.insert(region.id, count);
        count
    }

    /// Checks that `added` more notes in `region` leave the project within
    /// [`MAX_LINKED_ITEMS`]: each sounds in every box of the region.
    pub(crate) fn check_room(&self, region: RegionId, added: usize) -> Result<(), ModelError> {
        let more = (added as u64).saturating_mul(self.boxes_of(region));
        check_items(self.items().saturating_add(more))
    }

    /// How many boxes and notes one instance of `region` comes to, with
    /// everything nested in it. Worked out once per region, in `sizes`.
    /// Only for regions whose [depth is checked](Self::check_depth).
    fn size(&self, region: &Region, sizes: &mut HashMap<RegionId, u64>) -> u64 {
        if let Some(size) = sizes.get(&region.id) {
            return *size;
        }
        let notes: usize = region.parts.iter().map(|p| p.notes.len()).sum();
        let mut size = 1 + notes as u64;
        for nested in &region.nested {
            if let Some(inner) = self.region(nested.region) {
                size = size.saturating_add(self.size(inner, sizes));
            }
        }
        sizes.insert(region.id, size);
        size
    }
}

/// Checks that `items` boxes and linked notes are no more than a project
/// may hold.
fn check_items(items: u64) -> Result<(), ModelError> {
    if items > MAX_LINKED_ITEMS {
        return Err(invalid(format!(
            "the region instances come to more than {MAX_LINKED_ITEMS} boxes and notes"
        )));
    }
    Ok(())
}

/// Checks that on each track the boxes `(track, start, length)` are apart.
fn check_apart(mut boxes: Vec<(TrackId, TickTime, TickTime)>) -> Result<(), ModelError> {
    boxes.sort();
    let overlap = boxes
        .windows(2)
        .any(|w| w[0].0 == w[1].0 && w[0].1.0 + w[0].2.0 > w[1].1.0);
    if overlap {
        return Err(invalid(
            "two regions overlap on an instrument without one being nested in the other",
        ));
    }
    Ok(())
}

/// Collects one track's linked notes of one top-level instance.
struct Walk<'a> {
    linking: &'a Linking<'a>,
    track: TrackId,
    instance: &'a Instance,
    /// The nested instances gone through to get here.
    path: Vec<NestedId>,
    out: Vec<HeardNote>,
}

impl Walk<'_> {
    /// Adds the notes of `region` starting at song position `origin`, and
    /// those nested in it. A region without the track has nothing for it,
    /// nested or not, as a nested region's instruments are all in the
    /// outer one.
    fn region(&mut self, region: RegionId, origin: TickTime) {
        let Some(region) = self.linking.region(region) else {
            return;
        };
        let Some(part) = region.part(self.track) else {
            return;
        };
        let home = NoteHome::Region(region.id, self.track);
        let path: Arc<[NestedId]> = self.path.as_slice().into();
        for note in part.notes.iter() {
            let start = TickTime(origin.0 + note.start.0);
            let at = TickTime(start.0 - self.instance.start.0);
            if self.instance.leaves_out(self.track, at, &self.path, note) {
                continue;
            }
            let id = sounding_id(self.instance.id, &self.path, note.id);
            self.out.push(HeardNote {
                home,
                stored: note.id,
                linked: Some(Linked {
                    instance: self.instance.id,
                    path: path.clone(),
                    origin,
                }),
                note: Note {
                    id,
                    start,
                    ..note.clone()
                },
            });
        }
        // This region is as deep as the path to it is long, and one more.
        if !nests_at(self.path.len() + 1) {
            return;
        }
        for nested in &region.nested {
            self.path.push(nested.id);
            self.region(nested.region, TickTime(origin.0 + nested.start.0));
            self.path.pop();
        }
    }
}
