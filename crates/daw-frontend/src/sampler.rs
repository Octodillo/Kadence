//! The samples of a sampler device, as edits of the document.
//!
//! A sampler lists the samples it was given, and its Sample parameter says
//! which of them new notes play, so automation can switch between them.
//! The list is part of the device's saved state
//! ([`Sampler::saved_choices`]); these functions change it, each as one
//! undo step that also keeps the Sample parameter (and a lane that
//! automates it) pointing at the same samples as before.
//!
//! Which sample an edit is about is the caller's to say, by its place on
//! the list: a row shows the sample its lane plays at the playhead, which
//! need not be the one the parameter is set to.
//!
//! A file is named as the project stores it (see
//! [`AppState::store_audio`](crate::state::AppState::store_audio)).
//! Bringing a file into the project and into the engine is
//! [`AppState::load_sample`](crate::state::AppState::load_sample)'s part.

use std::path::{Path, PathBuf};

use daw_devices::Sampler;
use daw_devices::devices::sampler::{MAX_CHOICES, SAMPLE, chosen_sample};
use daw_model::commands::{Batch, DeviceField, LaneField, SetDevice, SetLane, SetParam};
use daw_model::{AutomationTarget, Command, Device, DeviceId, Document, Project};

use crate::message::Message;

/// Where a file given to a sampler goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    /// In place of the sample at this place on its list; the rest of the
    /// list stays.
    At(usize),
    /// At the end of its list, for the Sample parameter to switch to.
    New,
}

impl Slot {
    /// In place of the sample `device`'s Sample parameter is set to, or
    /// the first on a list without one.
    pub fn of_parameter(device: &Device) -> Self {
        chosen(device, samples(device).len()).map_or(Self::New, Self::At)
    }
}

/// The samples the sampler `device` lists, in the order its Sample
/// parameter counts them. Empty for another device, a sampler without a
/// sample and one whose saved state can't be read.
pub fn samples(device: &Device) -> Vec<PathBuf> {
    if !daw_session::is_sampler(device) {
        return Vec::new();
    }
    device
        .state
        .as_ref()
        .and_then(|s| Sampler::saved_choices(&s.0).ok())
        .unwrap_or_default()
}

/// Which of its `count` samples the Sample parameter of `device` is set
/// to (what new notes play while no lane decides): see
/// [`chosen_sample`]. `None` without samples.
pub fn chosen(device: &Device, count: usize) -> Option<usize> {
    let at = device.params.get(&SAMPLE).copied().unwrap_or(0.0);
    chosen_sample(at, count)
}

/// The samples' names in a list: each file's name without its extension,
/// or with it where two files would otherwise read the same (`kick.wav`
/// and `kick.flac`).
pub fn names(samples: &[PathBuf]) -> Vec<String> {
    fn part(name: Option<&std::ffi::OsStr>) -> std::borrow::Cow<'_, str> {
        name.unwrap_or_default().to_string_lossy()
    }
    let stems: Vec<_> = samples.iter().map(|s| part(s.file_stem())).collect();
    samples
        .iter()
        .zip(&stems)
        .map(|(sample, stem)| {
            if stems.iter().filter(|s| *s == stem).count() > 1 {
                part(sample.file_name()).into_owned()
            } else {
                stem.clone().into_owned()
            }
        })
        .collect()
}

/// Whether the sampler `id` takes a file for `slot`. To ask before the
/// file is copied into the project: `Ok(false)` when nothing takes it (no
/// such sampler, or no sample at the place to fill), and `SampleListFull`
/// (naming `file`) when the list takes no other.
pub fn takes(project: &Project, id: DeviceId, slot: Slot, file: &Path) -> Result<bool, Message> {
    let Some(device) = sampler(project, id) else {
        return Ok(false);
    };
    let count = samples(device).len();
    match slot {
        Slot::At(at) => Ok(at < count),
        Slot::New if count >= MAX_CHOICES => Err(Message::SampleListFull(file.to_path_buf())),
        Slot::New => Ok(true),
    }
}

/// Gives the sampler `id` the file `source` for `slot`, as one undo step.
/// A new sample is also what the Sample parameter is set to. A file is
/// listed as often as it is given: the list is the user's. Refuses, or
/// does nothing, as [`takes`] says.
pub fn load(doc: &mut Document, id: DeviceId, source: &Path, slot: Slot) -> Result<(), Message> {
    if !takes(doc.project(), id, slot, source)? {
        return Ok(());
    }
    let Some(device) = sampler(doc.project(), id) else {
        return Ok(());
    };
    let mut list = samples(device);
    // The names of the undo steps are spelled out where the list of edit
    // names finds them.
    let step = match slot {
        Slot::At(at) => {
            list[at] = source.to_path_buf();
            Batch::new("Replace Sample", vec![set_list(device, &list)])
        }
        Slot::New => {
            list.push(source.to_path_buf());
            let edits = vec![set_list(device, &list), choose(id, list.len() - 1)];
            Batch::new("Add Sample", edits)
        }
    };
    run(doc, step)
}

/// Takes the sample at place `at` off the list of the sampler `id`, as
/// one undo step. The samples after it move up one place; the Sample
/// parameter and the points of a lane that automates it move with them,
/// so each keeps choosing the sample it chose (one that chose the removed
/// sample chooses the next, or the last). Nothing happens without a
/// sample there.
pub fn remove(doc: &mut Document, id: DeviceId, at: usize) -> Result<(), Message> {
    let project = doc.project();
    let Some(device) = sampler(project, id) else {
        return Ok(());
    };
    let mut list = samples(device);
    let count = list.len();
    if at >= count {
        return Ok(());
    }
    list.remove(at);
    // Where a value of the Sample parameter points after the removal.
    let moved = |value: f64| {
        let index = chosen_sample(value, count).unwrap_or(0);
        (index - usize::from(index > at)).min(count.saturating_sub(2)) as f64
    };
    let set = device.params.get(&SAMPLE).copied().unwrap_or(0.0);
    let mut edits = vec![set_list(device, &list), choose(id, moved(set) as usize)];
    let target = AutomationTarget::DeviceParam {
        device: id,
        param: SAMPLE,
    };
    let lanes = project.all_tracks().flat_map(|t| t.automation.iter());
    for lane in lanes.filter(|l| l.target == target) {
        let mut points = lane.points.clone();
        for p in &mut points {
            p.value = moved(p.value);
        }
        if points != lane.points {
            edits.push(Box::new(SetLane {
                id: lane.id,
                field: LaneField::Points(points),
            }));
        }
    }
    run(doc, Batch::new("Remove Sample", edits))
}

fn sampler(project: &Project, id: DeviceId) -> Option<&Device> {
    project.device(id).filter(|d| daw_session::is_sampler(d))
}

/// Sets `device`'s list to `list`. Saved state that can't be read is
/// replaced by a new sampler's.
fn set_list(device: &Device, list: &[PathBuf]) -> Box<dyn Command> {
    let old = device.state.as_ref().map(|s| &s.0[..]);
    let state = Sampler::state_with_choices(old, list)
        .or_else(|_| Sampler::state_with_choices(None, list))
        .expect("a new sampler's state can be read");
    Box::new(SetDevice {
        id: device.id,
        field: DeviceField::State(Some(state.into())),
    })
}

/// Sets the Sample parameter of `device` to the sample at `at`.
fn choose(device: DeviceId, at: usize) -> Box<dyn Command> {
    Box::new(SetParam {
        device,
        param: SAMPLE,
        value: Some(at as f64),
    })
}

/// Runs `step` as an undo step of its own.
fn run(doc: &mut Document, step: Batch) -> Result<(), Message> {
    doc.seal();
    let r = doc.execute(step);
    doc.seal();
    r.map(|_| ()).map_err(Message::from)
}

#[cfg(test)]
mod tests {
    use super::*;
    use daw_core::time::TickTime;
    use daw_model::commands::{AddDevice, AddLane, AddTrack};
    use daw_model::{AutomationLane, AutomationPoint, DeviceSource, Track, TrackKind};

    /// A document with one instrument track holding `kind`, and the
    /// device's ID.
    fn rig(kind: &str) -> (Document, DeviceId) {
        let mut doc = Document::new(Project::new("Sampler"));
        let track = Track::new(TrackKind::Instrument, "Keys");
        let tid = track.id;
        doc.execute(AddTrack::new(0, track)).unwrap();
        let device = Device::new(kind, DeviceSource::Builtin { kind: kind.into() });
        let id = device.id;
        doc.execute(AddDevice {
            track: tid,
            index: 0,
            device,
        })
        .unwrap();
        doc.seal();
        (doc, id)
    }

    /// Gives the sampler `file` for `slot`.
    fn give(doc: &mut Document, id: DeviceId, file: &str, slot: Slot) -> Result<(), Message> {
        load(doc, id, Path::new(file), slot)
    }

    /// A sampler listing `files`.
    fn sampler_with(files: &[&str]) -> (Document, DeviceId) {
        let (mut doc, id) = rig("daw.sampler");
        for file in files {
            give(&mut doc, id, file, Slot::New).unwrap();
        }
        (doc, id)
    }

    fn listed(doc: &Document, id: DeviceId) -> (Vec<String>, Option<usize>) {
        let d = doc.project().device(id).unwrap();
        let list = samples(d);
        (names(&list), chosen(d, list.len()))
    }

    fn strings(of: &[&str]) -> Vec<String> {
        of.iter().map(|n| (*n).to_owned()).collect()
    }

    /// A lane on the Sample parameter with a point of each of `values`, a
    /// beat apart; and what its points play, by name.
    fn lane(
        doc: &mut Document,
        id: DeviceId,
        values: &[f64],
    ) -> impl Fn(&Document) -> Vec<String> + use<> {
        let target = AutomationTarget::DeviceParam {
            device: id,
            param: SAMPLE,
        };
        let mut lane = AutomationLane::new(target);
        lane.points = values
            .iter()
            .enumerate()
            .map(|(i, v)| AutomationPoint::new(TickTime(i as i64 * 960), *v))
            .collect();
        let lane_id = lane.id;
        let track = doc.project().tracks[0].id;
        doc.execute(AddLane { track, lane }).unwrap();
        doc.seal();
        move |doc: &Document| {
            let (names, _) = listed(doc, id);
            let mut lanes = doc.project().tracks[0].automation.iter();
            let lane = lanes.find(|l| l.id == lane_id).unwrap();
            let points = lane.points.iter();
            points
                .map(|p| names[chosen_sample(p.value, names.len()).unwrap()].clone())
                .collect()
        }
    }

    #[test]
    fn the_first_sample_is_an_undo_step_that_leaves_a_plain_one_zone_sampler() {
        let (mut doc, id) = rig("daw.sampler");
        assert_eq!(listed(&doc, id), (Vec::new(), None), "a new sampler");
        give(&mut doc, id, "audio/kick.wav", Slot::New).unwrap();
        assert_eq!(doc.history().undo_label().as_deref(), Some("Add Sample"));
        assert_eq!(listed(&doc, id), (strings(&["kick"]), Some(0)));
        // The state the session restores: one zone over every key.
        let device = doc.project().device(id).unwrap();
        assert_eq!(
            device.state.as_ref().unwrap().0[..],
            Sampler::state_with_sample("audio/kick.wav")[..]
        );
        doc.undo().unwrap();
        assert_eq!(listed(&doc, id), (Vec::new(), None));
        doc.redo().unwrap();
        assert_eq!(listed(&doc, id).0, strings(&["kick"]));
    }

    #[test]
    fn an_added_sample_goes_last_and_is_switched_to() {
        let (mut doc, id) = sampler_with(&["audio/a.wav", "audio/b.wav", "audio/c.wav"]);
        assert_eq!(listed(&doc, id), (strings(&["a", "b", "c"]), Some(2)));
        // A file is listed as often as it is given.
        give(&mut doc, id, "audio/a.wav", Slot::New).unwrap();
        assert_eq!(listed(&doc, id).1, Some(3));
        assert_eq!(samples(doc.project().device(id).unwrap()).len(), 4);
    }

    #[test]
    fn a_replaced_sample_keeps_its_place_and_what_plays() {
        let (mut doc, id) = sampler_with(&["audio/a.wav", "audio/b.wav", "audio/c.wav"]);
        // Not the one the parameter is set to (c): the one asked for.
        give(&mut doc, id, "audio/z.wav", Slot::At(1)).unwrap();
        assert_eq!(
            doc.history().undo_label().as_deref(),
            Some("Replace Sample")
        );
        assert_eq!(listed(&doc, id), (strings(&["a", "z", "c"]), Some(2)));
        doc.undo().unwrap();
        assert_eq!(listed(&doc, id), (strings(&["a", "b", "c"]), Some(2)));
        // A place the list does not have takes nothing.
        let revision = doc.revision();
        give(&mut doc, id, "audio/z.wav", Slot::At(3)).unwrap();
        assert_eq!(doc.revision(), revision);
        assert!(!takes(doc.project(), id, Slot::At(3), Path::new("z")).unwrap());
        assert!(takes(doc.project(), id, Slot::At(2), Path::new("z")).unwrap());
    }

    #[test]
    fn the_slot_of_the_parameter_is_the_sample_it_is_set_to() {
        let (doc, id) = sampler_with(&["audio/a.wav", "audio/b.wav"]);
        assert_eq!(
            Slot::of_parameter(doc.project().device(id).unwrap()),
            Slot::At(1)
        );
        let (doc, id) = rig("daw.sampler");
        assert_eq!(
            Slot::of_parameter(doc.project().device(id).unwrap()),
            Slot::New
        );
    }

    #[test]
    fn a_full_list_refuses_another_sample_and_stays_as_it_is() {
        let files: Vec<String> = (0..MAX_CHOICES).map(|i| format!("audio/{i}.wav")).collect();
        let files: Vec<&str> = files.iter().map(String::as_str).collect();
        let (mut doc, id) = sampler_with(&files);
        let revision = doc.revision();
        let refused = give(&mut doc, id, "audio/more.wav", Slot::New);
        assert!(
            matches!(&refused, Err(Message::SampleListFull(f)) if f == Path::new("audio/more.wav")),
            "{refused:?}"
        );
        assert_eq!(doc.revision(), revision);
        assert_eq!(listed(&doc, id).0.len(), MAX_CHOICES);
        // In place of one it has still goes.
        give(&mut doc, id, "audio/more.wav", Slot::At(5)).unwrap();
        assert_eq!(listed(&doc, id).0[5], "more");
    }

    #[test]
    fn removing_a_sample_keeps_the_parameter_and_its_lane_on_their_samples() {
        let (mut doc, id) =
            sampler_with(&["audio/a.wav", "audio/b.wav", "audio/c.wav", "audio/d.wav"]);
        // A lane that plays a, b, c, d in turn (the values as a drawn
        // lane has them: near the whole numbers, not on them).
        let played = lane(&mut doc, id, &[0.2, 0.8, 2.4, 2.6]);
        assert_eq!(played(&doc), strings(&["a", "b", "c", "d"]));

        // Remove b, while the parameter is set to d.
        remove(&mut doc, id, 1).unwrap();
        assert_eq!(doc.history().undo_label().as_deref(), Some("Remove Sample"));
        assert_eq!(
            listed(&doc, id),
            (strings(&["a", "c", "d"]), Some(2)),
            "the parameter stays on d"
        );
        assert_eq!(
            played(&doc),
            strings(&["a", "c", "c", "d"]),
            "the others keep their samples, b's point plays the next"
        );
        doc.undo().unwrap();
        assert_eq!(listed(&doc, id), (strings(&["a", "b", "c", "d"]), Some(3)));
        assert_eq!(
            played(&doc),
            strings(&["a", "b", "c", "d"]),
            "one undo step"
        );

        // Remove the last: what chose it plays the one before.
        remove(&mut doc, id, 3).unwrap();
        assert_eq!(listed(&doc, id), (strings(&["a", "b", "c"]), Some(2)));
        assert_eq!(played(&doc), strings(&["a", "b", "c", "c"]));
        // Down to none.
        for left in (0..3).rev() {
            remove(&mut doc, id, 0).unwrap();
            assert_eq!(listed(&doc, id).0.len(), left);
        }
        assert_eq!(listed(&doc, id), (Vec::new(), None));
        let revision = doc.revision();
        remove(&mut doc, id, 0).unwrap();
        assert_eq!(doc.revision(), revision, "nothing left to remove");
    }

    #[test]
    fn files_that_would_read_the_same_are_named_with_their_extension() {
        let list: Vec<PathBuf> = ["audio/kick.wav", "other/kick.flac", "audio/snare.wav"]
            .iter()
            .map(PathBuf::from)
            .collect();
        assert_eq!(names(&list), strings(&["kick.wav", "kick.flac", "snare"]));
    }

    #[test]
    fn only_a_sampler_takes_a_sample() {
        let (mut doc, id) = rig("daw.eq");
        let before = doc.revision();
        give(&mut doc, id, "audio/kick.wav", Slot::New).unwrap();
        remove(&mut doc, id, 0).unwrap();
        assert_eq!(doc.revision(), before, "an EQ is left alone");
        assert!(samples(doc.project().device(id).unwrap()).is_empty());
    }
}
