//! What the tests of older file versions share.

use serde_json::{Map, Value, json};

/// Turns a current project file into the one version 4 wrote for the same
/// song, so tests of older versions can start from a project of today:
/// a clip's audio fields go under `content`, and an instrument track's
/// notes into one MIDI clip from the song's start (a second, muted one for
/// its muted notes), and linked regions are left out. The caller sets the
/// version.
pub fn as_version_4(file: &mut Value) {
    let project = &mut file["project"];
    // Linked regions came with version 6.
    for key in ["regions", "instances"] {
        project.as_object_mut().unwrap().remove(key);
    }
    version_4_track(&mut project["master"]);
    for track in project["tracks"].as_array_mut().unwrap() {
        version_4_track(track);
    }
}

fn version_4_track(track: &mut Value) {
    let track = track.as_object_mut().unwrap();
    let mut clips = match track.remove("clips") {
        Some(Value::Array(clips)) => clips,
        _ => Vec::new(),
    };
    for clip in &mut clips {
        let clip = clip.as_object_mut().unwrap();
        let mut content = Map::new();
        content.insert("type".into(), "audio".into());
        for key in ["source", "offset", "gain_db", "fade_in", "fade_out"] {
            if let Some(value) = clip.remove(key) {
                content.insert(key.into(), value);
            }
        }
        clip.insert("content".into(), content.into());
    }
    let notes = match track.remove("notes") {
        Some(Value::Array(notes)) => notes,
        _ => Vec::new(),
    };
    let is_muted = |note: &Value| note["muted"].as_bool().unwrap_or(false);
    let (muted, heard): (Vec<Value>, Vec<Value>) = notes.into_iter().partition(is_muted);
    for (mut notes, muted) in [(heard, false), (muted, true)] {
        if notes.is_empty() {
            continue;
        }
        for note in &mut notes {
            let note = note.as_object_mut().unwrap();
            note.remove("muted");
            note.remove("lyric");
        }
        let end = notes.iter().map(note_end).max().unwrap_or(0);
        clips.push(json!({
            "id": uuid::Uuid::new_v4(),
            "name": "Part",
            "start": 0,
            "length": end,
            "muted": muted,
            "content": { "type": "midi", "notes": notes },
        }));
    }
    track.insert("clips".into(), clips.into());
}

fn note_end(note: &Value) -> i64 {
    note["start"].as_i64().unwrap() + note["length"].as_i64().unwrap()
}
