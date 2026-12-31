# Project format

Kadence projects are saved as a bundle: a directory that holds the project file
and everything it refers to. The `daw-model` crate reads and writes it
(`daw_model::Bundle`, `daw_model::bundle::{to_json, from_json}`).

## Bundle layout

```text
My Song/                      bundle directory
  My Song.kadence             project file (JSON), MIME application/x-kadence-project
  My Song.kadence.autosave    autosave, present only if there are unsaved changes
  view.json                   how the note editor shows the instruments (see View settings)
  audio/                      recorded and imported audio, plus peak caches
  backups/                    the 10 versions before the current one
    My Song-0001761766000123.kadence
    My Song-before-v5.kadence the file as an older Kadence left it (see History)
    My Song-before-v5-recovered.kadence  likewise its autosave, if that was recovered
```

- The project file is named after the bundle directory when the bundle is
  created. Opening accepts either the directory or the `.kadence` file.
  The extension is matched without regard to case. Backups are not bundles:
  read them with `bundle::read_project` and save the result into a bundle.
  Opening the autosave path, or a bundle whose project file is missing but
  whose autosave remains, resolves to the bundle so `Document::recover` works.
- A bundle directory holds exactly one `.kadence` file; creating a bundle in a
  directory that already has one, or has a `.kadence.autosave`, fails.
- Save As takes the bundle directory or, as a file dialog gives it, the
  project file `Name.kadence` for the directory `Name` around it. Choosing
  the open project's own bundle, by its folder or a file in it, is a plain
  save; choosing another project's file fails rather than write into its
  bundle. It copies the old bundle's `audio/` folder with its sub-folders,
  and any other file in the old bundle that a clip plays (never a project
  file, an autosave or anything in `backups/`), each to the same place in
  the new bundle, and fails rather than overwrite a file already there. A
  failed Save As removes what it copied.
- Saving copies the current project file into `backups/` as
  `<name>-<timestamp>.kadence`, where the timestamp is a zero-padded
  millisecond Unix time, always later than the newest backup's, then writes
  the new file atomically: write a new `.kadence-<pid>-<n>.tmp` beside it,
  fsync, rename, fsync the directory (`daw_core::atomic_file`, which exports
  and caches use too). A temporary file a killed Kadence left behind is
  removed by a later write into the same folder once it is an hour old. A
  crash never leaves a half-written project. The new file keeps the old
  one's permissions. Once it is written, that project's backups beyond the
  newest 10 are removed (backups under another name, from before the project
  file was renamed, are left alone). If the write fails, the backup just
  made is removed again.
- Saving a project whose file already holds exactly what would be written
  changes nothing, so repeated saves do not push earlier versions out of
  `backups/`.
- Only creating a bundle makes its directory. If the directory of an open
  bundle was moved, renamed or deleted, saving, autosaving, importing and
  recording fail with a not-found error naming it instead of starting a
  second bundle at the old place. So does Save As when clips play files of
  the bundle, since the new bundle would be without them.
- A symlinked project file is written through, and stays a link, only when
  the open project was read from it. After recovering an autosave or Save As
  the project file was not read, so a link there is replaced by the new file
  and what it pointed to is neither backed up nor changed.
- Temporary files and backups are only ever created new, never opened if the
  name is taken, so a link at such a name in a bundle from somewhere else
  cannot direct a write to another file.
- Autosave writes `<name>.kadence.autosave` the same atomic way and never
  touches the project file. A link at that name is replaced, not followed.
  Symlinked `audio/` and `backups/` folders are still followed. Saving
  deletes it, and so does undoing back to the saved state (an autosave of
  a schema before 5 is first copied into `backups/` when a save or a newer
  autosave replaces it, see History; choosing not to recover it deletes
  it); a
  save still succeeds if the autosave cannot be deleted. If one exists when a bundle is
  opened, `Document::open` fails with `FormatError::AutosavePending` instead
  of loading the older file: the
  app asks the user, then calls `Document::recover` (load the autosave) or
  `Document::open_discarding_autosave`. The open document therefore always owns
  its bundle's autosave. In a bundle that cannot be written, discarding
  still opens the saved version and the autosave stays to be offered again.
- `Clip.source` paths are relative to the bundle root (for example
  `audio/take1.wav`), always with `/` separators. Absolute paths are allowed
  for files left outside the bundle. `Bundle::import_audio` copies a file
  into `audio/` under a name that doesn't clash, and leaves nothing there if
  the copy fails.

## View settings

`view.json` holds how the note editor shows the project: nothing that
plays. It is not part of the project file, has no version, and changing it
is neither an undo step nor an unsaved change. The app reads it when it
opens the bundle and writes it (atomically, as the project file) when the
project is saved and when it is closed, and only if the settings changed
since: a project that was only looked at is not written to (selecting
another instrument changes them: the current instrument is one of them).
Save As writes it into the new folder in any case. Closing a
project whose unsaved changes are dropped does not write it either, since
the settings may name tracks the saved project does not have. A missing or
unreadable file means the defaults, and unknown fields are ignored.

| Field | Type | Meaning |
| --- | --- | --- |
| `current` | track ID or null | The instrument track that takes new notes. |
| `views` | map of track ID to `"faded"` or `"hidden"` | Instrument tracks whose notes do not show in full. Tracks left out are shown. The current one shows while it is current, whatever is set for it here. |
| `focused` | list of track IDs | Instrument tracks in focus. While there are any, the tracks that are not in focus and are set to be shown are drawn faded; `views` is not changed for it. Left out while nothing is in focus. A track is never both here and in `views`. |
| `hidden_lanes` | list of automation lane IDs | Lanes of instrument tracks that have no row under the notes of the note editor. They play all the same, and the Arrange page draws them. Left out while there are none. |

Entries for tracks that are gone are dropped the next time it is written;
lanes that are gone, when it is next read (a lane that Undo brings back
is kept out as it was).

## Project file

UTF-8 JSON, pretty-printed so that projects diff well in version control.

```json
{
  "format": "kadence-project",
  "version": 6,
  "generator": "daw-model 0.1.0",
  "project": { ... }
}
```

| Field       | Meaning                                                        |
|-------------|----------------------------------------------------------------|
| `format`    | Always `kadence-project`. Anything else is rejected.           |
| `version`   | Schema version (`daw_model::SCHEMA_VERSION`, currently 6).     |
| `generator` | What wrote the file. Informational only.                       |
| `project`   | The `Project` tree below.                                      |

### Units and conventions

- Musical time is in ticks at 960 PPQ (`daw_core::time::PPQ`), as a JSON
  integer. Sample offsets are integers in samples. No position or length
  may be past tick 2^40 (`MAX_PROJECT_TICK`, about 18 years at 120 BPM), and no
  audio offset past sample 2^48; a file that says otherwise does not load.
- Gains are in dB, pan is -1 (left) to 1 (right), velocity is 0 to 1.
- Floating-point values are written with the shortest representation that
  reads back to the same `f64`, so save→load is bit-exact. NaN and infinity are
  never written; commands reject them.
- Every object (track, clip, note, device, send, automation lane, region,
  instance, nested instance, exception) has a UUID
  `id` that is unique within the project and stable across saves.
- Enums are tagged: `{"type": "builtin", ...}` for devices and automation
  targets; plain strings for track kinds; `"master"` or
  `{"bus": "<track id>"}` for outputs.

### Project

| Field         | Type                      | Notes                                   |
|---------------|---------------------------|-----------------------------------------|
| `name`        | string                    | empty: the UI shows the bundle name, or "Untitled" |
| `sample_rate` | integer                   | preferred rate; the engine may differ   |
| `tempo`       | TempoData                 |                                         |
| `master`      | Track                     | kind `master`; not in `tracks`          |
| `tracks`      | Track[]                   | display order                           |
| `regions`     | Region[]                  | linked regions, see below               |
| `instances`   | Instance[]                | where regions are used, sorted by `start` |

### TempoData

`tempos`: `[{tick, bpm, ramp}]`, strictly increasing, first at tick 0, `bpm`
from 1 to 100000. `ramp` means a linear change to the next point. `meters`:
`[{tick, numerator, denominator}]`, strictly increasing, first at tick 0,
denominator a power of two.

### Track

| Field        | Type                 | Notes                                          |
|--------------|----------------------|------------------------------------------------|
| `id`         | uuid                 |                                                |
| `kind`       | `audio` \| `instrument` \| `bus` \| `master` |                        |
| `name`       | string               | the master's is empty unless renamed; the UI words it |
| `color`      | `[r, g, b]` or null  |                                                |
| `volume_db`  | number               | fader                                          |
| `pan`        | number               |                                                |
| `mute`, `solo` | bool               |                                                |
| `armed`      | bool                 | optional, default false; armed for recording (audio and instrument tracks only) |
| `audio_input` | `{channels, monitor}` | optional; audio tracks only. `channels` is `{"mono": n}` or `{"stereo": n}` (inputs `n`, `n+1`), counted from 0, default `{"mono": 0}`; `monitor` is `"off"` (default) or `"auto"` |
| `midi_input` | `{device, channel}`  | live MIDI an instrument track takes: `device` is a source port name (`client:port`) or `null` for all; `channel` is 0–15 or `null` for all. Default: all |
| `output`     | `"master"` or `{"bus": id}` | target must be a bus; no loops          |
| `clips`      | Clip[]               | audio tracks only; sorted by `start`           |
| `notes`      | Note[]               | instrument tracks only; sorted by `(start, key, id)` |
| `devices`    | Device[]             | processing order                               |
| `sends`      | Send[]               |                                                |
| `automation` | AutomationLane[]     | at most one lane per target                    |

### Clip

A stretch of an audio file on an audio track:
`{id, name, start, length, muted, source, offset, gain_db, fade_in, fade_out}`,
with `start >= 0` and `length > 0`. `source` is the file's path, `offset` the
sample in the file where playback starts. A Fade is `{length, shape}`:
`length` in ticks (0 is no fade, never negative) and `shape` one of `linear`,
`equal_power` (quarter sine) or `s_curve` (raised cosine). Both default to no
fade. If the two lengths add up to more than the clip (after a trim), playback
shortens both in proportion.

### Note

`{id, start, length, channel, key, velocity, muted, lyric}`. `start` is the
note's position in the song, in ticks, and never negative. An instrument
track's notes are one endless lane: nothing groups them, and they may
overlap. `muted` is written only when true; a muted note is kept and shown
but not played.

`lyric` is `{text, ipa}`, the syllable sung on the note: `text` is its
spelling, shown on the note, and `ipa` its sounds in the International
Phonetic Alphabet, which an instrument that sings reads. Neither is made
from the other. Each is written only when it holds something, and `lyric`
only when one of them does; it is never `null`. Each is at most 256 bytes
of UTF-8 on one line: no control characters, no U+2028 or U+2029, and no
white space at its start or end. Any instrument's notes may hold a lyric; one that does
not sing keeps it and plays the note as it is.

### Device

`{id, name, enabled, source, params, state}`.

- `source` is `{"type": "builtin", "kind": "<catalog id>"}` or
  `{"type": "plugin", "format": "Clap" | "Lv2" | "Vst3", "id": "<PluginDescriptor id>"}`.
- `params` maps parameter IDs (as JSON object keys) to plain values. Only
  values that differ from the default need to be present.
- `state` is the device's own state blob, base64, or null. A plugin's is
  the plugin's business. A built-in device's is a JSON object
  `{device, version, params, extra}` with a version of its own, apart from
  the project's `schema_version`: 1 with parameters only, 2 with `extra`
  data (a sampler's `zones`), 3 when a sampler also lists `choices`, the
  samples its Sample parameter switches between. A build that does not
  know a version leaves the device without its state (a sampler silent)
  and says so, and keeps the blob as it is when it saves.

### Send

`{id, target, level_db, pre_fader}`. `target` must be a bus or the master and
must not create a routing loop.

### AutomationLane

`{id, target, enabled, points}`. `target` is one of `{"type": "volume"}`,
`{"type": "pan"}`, `{"type": "send_level", "send": id}` or
`{"type": "device_param", "device": id, "param": n}`, and must refer to a send
or device on the same track. `points` are `{tick, value, curve, step}`,
strictly increasing in tick. `curve` bends the segment to the next point
(0 is linear); `step` holds the value and jumps at the next point.

### Linked regions

A linked region holds notes once and plays them in several places, so the
places cannot drift apart. The code is `daw_model::regions`.

**Region**

| Field    | Type             | Notes                                              |
|----------|------------------|----------------------------------------------------|
| `id`     | UUID             |                                                    |
| `name`   | string           |                                                    |
| `color`  | `[r, g, b]`      | of the box each instance draws                     |
| `length` | integer          | length of the box in ticks, positive               |
| `parts`  | RegionPart[]     | one per member instrument track, at least one      |
| `nested` | NestedInstance[] | uses of other regions inside this one, sorted by `start` |

**RegionPart**: `track` (the instrument track's ID) and `notes`, a Note
list like a track's, timed from the region's start. A note starts inside
the region (`start < length`) and may end past it.

**NestedInstance**: `id`, `region` and `start`, timed from the outer
region's start. It is stored once and shows in every instance of the outer
region, so it has no mute or exceptions of its own.

**Instance** (in `Project.instances`)

| Field        | Type          | Notes                                            |
|--------------|---------------|--------------------------------------------------|
| `id`         | UUID          |                                                  |
| `region`     | UUID          |                                                  |
| `start`      | integer       | song position in ticks                           |
| `muted`      | boolean       | left out when false                              |
| `exceptions` | Exception[]   | left out when empty                              |
| `removed`    | RemovedNote[] | left out when empty                              |

**Exception**: `id`, `start` and `length` (timed from the instance's
start, inside its box), `low_key` and `high_key` (inclusive), and `tracks`,
the member instruments it covers. Linked notes of those tracks that start
inside the rectangle, nested ones too, are not played in this instance.

**RemovedNote**: `note`, the ID of a region's note, and `path`, the IDs of
the nested instances it is reached through, outermost first (left out for
a note of the instance's own region). That one note is not played in this
instance, wherever it is moved. An entry whose note no longer exists does
nothing.

What a track plays is its own notes plus, for every instance that is not
muted, the notes of the region and of the regions nested in it at the
instance's start plus their own, less what the instance leaves out
(`Project::heard_notes`). A linked note has no ID of its own per place: the
player's ID for one sounding is a hash of the instance's ID, the nested
instances' IDs and the note's ID (`regions::sounding_id`), so it is the
same on every load.

## Validation

`from_json` checks the whole tree after parsing (`Project::validate`): unique
IDs, valid ranges, sorted lists, clips only on audio tracks and notes only on
instrument tracks, routing targets
existing and loop-free, automation targets on their own track. A file that
fails is rejected rather than half-loaded.

Linked regions have rules of their own (`Project::check_regions`): a
region's instruments are instrument tracks, each once; every region is
used by an instance, directly or nested; on one instrument the boxes of
two instances never overlap, and neither do two nested boxes in one
region; a nested box lies inside its outer region and has only instruments
the outer region has; nesting is at most 4 deep and never circular; an
exception lies inside its instance's box and covers member instruments; an
instance's box ends by the last tick of a project (2^40); the path of a
removed note has at most 3 entries; and all instances together, a nested
box counted in every place it shows, come to at most 2^20 boxes and linked
notes (`MAX_LINKED_ITEMS`), so that a small file cannot unfold into a song
too large to play. A linked note sounds under an ID worked out from its
instance, the nested instances it is reached through and its own
(`sounding_id`), and a sounding that becomes a plain note keeps that ID:
heard notes have IDs of their own as long as every new object gets a new
ID. A file is not checked for a stored note under a sounding's ID.

## Versioning and migration

- `SCHEMA_VERSION` goes up by one for any change an older build couldn't read
  or write back correctly. That includes adding a field, even an optional one
  with a default (`#[serde(default)]`): an older build ignores fields it
  doesn't know and would drop them on its next save, so it must reject the
  file with `TooNew` instead. Give the new field a default and its
  migration can return the JSON unchanged.
- Each bump appends one function to `daw_model::bundle::MIGRATIONS`;
  `MIGRATIONS[i]` turns the `project` JSON of schema `i + 1` into `i + 2`.
  Loading runs every step from the file's version up to the current one, then
  deserializes. Files at the current version skip the migration path.
- A file with a newer version than the build supports is rejected with
  `FormatError::TooNew`, never silently downgraded.
- `crates/daw-model/tests/schema/v<N>.keys` lists every key a version `N`
  file can hold, and a test compares it with what the build writes. When it
  fails, a field was added or renamed: raise the version and add the new
  list instead of editing the old one.

### History

| Version | Change |
|---------|--------|
| 1       | First schema. |
| 2       | Default names are no longer saved in English: a project name of `"Untitled"` and a master named `"Master"` become `""`, and the UI words them in the user's language. |
| 3       | Audio clips get `fade_in` and `fade_out`. Missing fades mean no fade, so version 2 files load unchanged. Tracks later gained `armed` and `audio_input` without a version of their own, so a version 3 file may or may not hold them; missing means not armed and the first input, mono, monitoring off. |
| 4       | Instrument tracks gain `midi_input` (`device`: a source port name or `null` for every input; `channel`: 0–15 or `null` for every channel). Missing means every input, so version 3 files load unchanged. |
| 5       | Notes live on the instrument track at song positions (`Track.notes`) and can be `muted`; a clip is audio only, with the fields of the old `content` directly in it. MIDI clips are gone: each one's notes move to the track at the clip's start plus their own, without the notes the clip's end left unheard and cut where the clip cut them, and a muted clip's notes become muted notes. Clip names and edges are lost, so the first save of an older file also keeps it as `backups/<name>-before-v5.kadence`, which is never rotated out. An older autosave is kept the same way, when the first autosave or save of the recovered work replaces it, as `backups/<name>-before-v5-recovered.kadence`. |
| 6       | Linked regions: the project gains `regions` and `instances`. A version 5 file has neither, which loads as none. |
| 7       | Notes gain `lyric` (`text` and `ipa`), on tracks and in regions. A version 6 file has none, which loads as notes without lyrics. |
