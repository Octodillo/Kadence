//! The samples of a sampler device, as edits of the document.
//!
//! A sampler lists the samples it was given, and its Sample parameter says
//! which of them new notes play, so automation can switch between them.
//! The list is part of the device's saved state
//! ([`Sampler::saved_choices`]); these functions change it, each as one
//! undo step that also keeps the Sample parameter (and a lane that
//! automates it) pointing at the same samples as before.
//!
//! A file is named as the project stores it (see
//! [`AppState::store_audio`](crate::state::AppState::store_audio)).
//! Bringing a file into the project and into the engine is
//! [`AppState::load_sample`](crate::state::AppState::load_sample)'s part.

use std::path::{Path, PathBuf};

use daw_devices::Sampler;
use daw_devices::devices::sampler::{MAX_CHOICES, SAMPLE};
use daw_model::commands::{Batch, DeviceField, LaneField, SetDevice, SetLane, SetParam};
use daw_model::{AutomationTarget, Command, Device, DeviceId, Document, Project};

use crate::message::Message;

/// Where a file given to a sampler goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    /// In place of the sample it plays now; the rest of its list stays.
    Current,
    /// At the end of its list, for the Sample parameter to switch to.
    New,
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

/// Which of its `count` samples new notes of `device` play: where its
/// Sample parameter is, or the last one when that is past the list.
/// `None` without samples.
pub fn chosen(device: &Device, count: usize) -> Option<usize> {
    let at = device.params.get(&SAMPLE).copied().unwrap_or(0.0);
    // `as` saturates, and takes NaN for 0.
    count.checked_sub(1).map(|last| (at as usize).min(last))
}

/// A sample's name in a list: its file's name without the extension.
pub fn name(source: &Path) -> String {
    source
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

/// Whether the sampler `device` can list another sample. To ask before
/// a file for a new place on its list is copied into the project.
pub fn has_room(device: &Device) -> bool {
    samples(device).len() < MAX_CHOICES
}

/// Gives the sampler `id` the file `source` to play, as one undo step:
/// in place of its current sample or as a new one at the end of its list
/// (`slot`). A file it lists already is only switched to. Nothing happens
/// for a device that is no sampler.
pub fn load(doc: &mut Document, id: DeviceId, source: &Path, slot: Slot) -> Result<(), Message> {
    let Some(device) = sampler(doc.project(), id) else {
        return Ok(());
    };
    let mut list = samples(device);
    let at = match (list.iter().position(|s| s == source), slot) {
        (Some(at), _) => at,
        (None, Slot::Current) => match chosen(device, list.len()) {
            Some(at) => {
                list[at] = source.to_path_buf();
                at
            }
            None => {
                list.push(source.to_path_buf());
                0
            }
        },
        (None, Slot::New) => {
            if list.len() >= MAX_CHOICES {
                return Err(Message::SampleListFull(source.to_path_buf()));
            }
            list.push(source.to_path_buf());
            list.len() - 1
        }
    };
    let edits = vec![set_list(device, &list), choose(id, at)];
    // The names of the undo steps, spelled out where the list of edit
    // names finds them.
    let step = match slot {
        Slot::Current => Batch::new("Load Sample", edits),
        Slot::New => Batch::new("Add Sample", edits),
    };
    run(doc, step)
}

/// Takes the sample the sampler `id` plays now off its list, as one undo
/// step. The samples after it move up one place; the Sample parameter and
/// the points of a lane that automates it move with them, so each keeps
/// choosing the sample it chose (one that chose the removed sample
/// chooses the next, or the last). Nothing happens without a sample.
pub fn remove(doc: &mut Document, id: DeviceId) -> Result<(), Message> {
    let project = doc.project();
    let Some(device) = sampler(project, id) else {
        return Ok(());
    };
    let mut list = samples(device);
    let Some(at) = chosen(device, list.len()) else {
        return Ok(());
    };
    list.remove(at);
    let last = list.len().saturating_sub(1);
    // Where a value of the Sample parameter points after the removal.
    let moved = |value: f64| {
        let index = value as usize;
        (index - usize::from(index > at)).min(last) as f64
    };
    let mut edits = vec![
        set_list(device, &list),
        choose(id, moved(at as f64) as usize),
    ];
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

    fn listed(doc: &Document, id: DeviceId) -> (Vec<String>, Option<usize>) {
        let d = doc.project().device(id).unwrap();
        let list = samples(d);
        let at = chosen(d, list.len());
        let names = list.iter().map(|s| name(s)).collect();
        (names, at)
    }

    fn names(of: &[&str]) -> Vec<String> {
        of.iter().map(|n| (*n).to_owned()).collect()
    }

    #[test]
    fn a_load_replaces_the_sample_and_is_an_undo_step_that_brings_it_back() {
        let (mut doc, id) = rig("daw.sampler");
        assert_eq!(listed(&doc, id), (Vec::new(), None), "a new sampler");
        load(&mut doc, id, Path::new("audio/kick.wav"), Slot::Current).unwrap();
        assert_eq!(doc.history().undo_label().as_deref(), Some("Load Sample"));
        assert_eq!(listed(&doc, id), (names(&["kick"]), Some(0)));
        // The state the session restores: one zone over every key.
        let device = doc.project().device(id).unwrap();
        assert_eq!(
            device.state.as_ref().unwrap().0[..],
            Sampler::state_with_sample("audio/kick.wav")[..]
        );

        load(&mut doc, id, Path::new("audio/snare.wav"), Slot::Current).unwrap();
        assert_eq!(
            listed(&doc, id),
            (names(&["snare"]), Some(0)),
            "the list does not grow"
        );
        doc.undo().unwrap();
        assert_eq!(listed(&doc, id).0, names(&["kick"]), "each load is a step");
        doc.undo().unwrap();
        assert_eq!(listed(&doc, id), (Vec::new(), None));
        doc.redo().unwrap();
        assert_eq!(listed(&doc, id).0, names(&["kick"]));
    }

    #[test]
    fn an_added_sample_goes_last_and_is_switched_to() {
        let (mut doc, id) = rig("daw.sampler");
        for file in ["audio/a.wav", "audio/b.wav", "audio/c.wav"] {
            load(&mut doc, id, Path::new(file), Slot::New).unwrap();
        }
        assert_eq!(doc.history().undo_label().as_deref(), Some("Add Sample"));
        assert_eq!(listed(&doc, id), (names(&["a", "b", "c"]), Some(2)));
        // One it lists already is switched to, wherever it was to go.
        let steps = doc.history().undo_len();
        load(&mut doc, id, Path::new("audio/a.wav"), Slot::New).unwrap();
        assert_eq!(listed(&doc, id), (names(&["a", "b", "c"]), Some(0)));
        load(&mut doc, id, Path::new("audio/b.wav"), Slot::Current).unwrap();
        assert_eq!(listed(&doc, id), (names(&["a", "b", "c"]), Some(1)));
        assert_eq!(doc.history().undo_len(), steps + 2);
        // A load replaces the one that plays, in its place.
        load(&mut doc, id, Path::new("audio/z.wav"), Slot::Current).unwrap();
        assert_eq!(listed(&doc, id), (names(&["a", "z", "c"]), Some(1)));
        doc.undo().unwrap();
        assert_eq!(listed(&doc, id), (names(&["a", "b", "c"]), Some(1)));
    }

    #[test]
    fn a_full_list_refuses_another_sample_and_stays_as_it_is() {
        let (mut doc, id) = rig("daw.sampler");
        for i in 0..MAX_CHOICES {
            let file = format!("audio/{i}.wav");
            load(&mut doc, id, Path::new(&file), Slot::New).unwrap();
        }
        let device = doc.project().device(id).unwrap();
        assert!(!has_room(device));
        let revision = doc.revision();
        let refused = load(&mut doc, id, Path::new("audio/more.wav"), Slot::New);
        assert!(
            matches!(&refused, Err(Message::SampleListFull(f)) if f == Path::new("audio/more.wav")),
            "{refused:?}"
        );
        assert_eq!(doc.revision(), revision);
        assert_eq!(listed(&doc, id).0.len(), MAX_CHOICES);
        // In place of one it has, and one it lists, still go.
        load(&mut doc, id, Path::new("audio/more.wav"), Slot::Current).unwrap();
        load(&mut doc, id, Path::new("audio/3.wav"), Slot::New).unwrap();
        assert_eq!(listed(&doc, id).1, Some(3));
    }

    #[test]
    fn removing_a_sample_keeps_the_parameter_and_its_lane_on_their_samples() {
        let (mut doc, id) = rig("daw.sampler");
        for file in ["audio/a.wav", "audio/b.wav", "audio/c.wav", "audio/d.wav"] {
            load(&mut doc, id, Path::new(file), Slot::New).unwrap();
        }
        // A lane that plays a, b, c, d in turn.
        let target = AutomationTarget::DeviceParam {
            device: id,
            param: SAMPLE,
        };
        let mut lane = AutomationLane::new(target);
        lane.points = (0..4)
            .map(|i| AutomationPoint::new(TickTime(i * 960), i as f64))
            .collect();
        let lane_id = lane.id;
        let track = doc.project().tracks[0].id;
        doc.execute(AddLane { track, lane }).unwrap();
        let played = |doc: &Document| -> Vec<String> {
            let (names, _) = listed(doc, id);
            let lanes = doc.project().tracks[0].automation.iter();
            let lane = lanes.clone().find(|l| l.id == lane_id).unwrap();
            let points = lane.points.iter();
            points.map(|p| names[p.value as usize].clone()).collect()
        };
        assert_eq!(played(&doc), names(&["a", "b", "c", "d"]));

        // Remove b, the one chosen.
        load(&mut doc, id, Path::new("audio/b.wav"), Slot::New).unwrap();
        remove(&mut doc, id).unwrap();
        assert_eq!(doc.history().undo_label().as_deref(), Some("Remove Sample"));
        assert_eq!(
            listed(&doc, id),
            (names(&["a", "c", "d"]), Some(1)),
            "the next one plays"
        );
        assert_eq!(
            played(&doc),
            names(&["a", "c", "c", "d"]),
            "the others keep their samples"
        );
        doc.undo().unwrap();
        assert_eq!(listed(&doc, id), (names(&["a", "b", "c", "d"]), Some(1)));
        assert_eq!(played(&doc), names(&["a", "b", "c", "d"]), "one undo step");

        // Remove the last: the one before it plays.
        load(&mut doc, id, Path::new("audio/d.wav"), Slot::New).unwrap();
        remove(&mut doc, id).unwrap();
        assert_eq!(listed(&doc, id), (names(&["a", "b", "c"]), Some(2)));
        assert_eq!(played(&doc), names(&["a", "b", "c", "c"]));
        // Down to none.
        for left in (0..3).rev() {
            remove(&mut doc, id).unwrap();
            assert_eq!(listed(&doc, id).0.len(), left);
        }
        assert_eq!(listed(&doc, id), (Vec::new(), None));
        let revision = doc.revision();
        remove(&mut doc, id).unwrap();
        assert_eq!(doc.revision(), revision, "nothing left to remove");
    }

    #[test]
    fn only_a_sampler_takes_a_sample() {
        let (mut doc, id) = rig("daw.eq");
        let before = doc.revision();
        load(&mut doc, id, Path::new("audio/kick.wav"), Slot::Current).unwrap();
        remove(&mut doc, id).unwrap();
        assert_eq!(doc.revision(), before, "an EQ is left alone");
        assert!(samples(doc.project().device(id).unwrap()).is_empty());
    }
}
