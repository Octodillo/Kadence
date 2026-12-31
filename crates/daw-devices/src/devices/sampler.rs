//! Sampler: plays in-memory sample buffers, either one-shot (drum style,
//! unpitched, ignores note-off) or key-mapped (pitched from a root key, with
//! a release on note-off). Zones choose a sample by key and velocity. When
//! every voice is busy the quietest releasing voice (else the oldest) is
//! stolen; it fades out over a few milliseconds instead of cutting off.
//!
//! Gain and Tune act on sounding voices; Velocity Sensitivity is read when a
//! note starts.
//!
//! Saved state holds the zone map with each sample's source path; loading it
//! decodes the files again (see [`Sampler::load_state_with`]).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use daw_core::event::{NoteId, ParamId};
use daw_core::node::{Node, PortLayout, ProcessContext};

use crate::dsp::{Adsr, DEVICE_FLOOR_DB, Smoother, device_gain};
use crate::events::{Note, Segmented, output, process_segmented};
use crate::param::{ParamSpec, ParamStore, ParamUnit};
use crate::state::{self, StateError};
use crate::voices::{self, VoicePool};
use crate::{DeviceCategory, DeviceInfo, impl_device};
use serde::{Deserialize, Serialize};

pub static INFO: DeviceInfo = DeviceInfo {
    id: "daw.sampler",
    name: "Sampler",
    category: DeviceCategory::Instrument,
    description: "One-shot and key-mapped sample playback",
};

pub const MODE: ParamId = 0;
pub const GAIN: ParamId = 1;
pub const ATTACK: ParamId = 2;
pub const RELEASE: ParamId = 3;
pub const TUNE: ParamId = 4;
/// How much a note's velocity scales its level. Read at note-on: changing it
/// leaves sounding voices as they are.
pub const VELOCITY: ParamId = 5;

/// Which of the sampler's listed samples new notes play, as an index into
/// the list ([`Sampler::saved_choices`]), so automation can switch between
/// them. Past the end of the list, its last sample plays. A sounding note
/// keeps the sample it started with.
pub const SAMPLE: ParamId = 6;
/// The most samples one sampler lists; each is held decoded.
pub const MAX_CHOICES: usize = 64;

pub const MODE_ONE_SHOT: f64 = 0.0;
pub const MODE_KEY_MAPPED: f64 = 1.0;

pub(crate) static PARAMS: &[ParamSpec] = &[
    ParamSpec::choice(MODE, "mode", "Mode", &["One-shot", "Key-mapped"], 1),
    ParamSpec::new(
        GAIN,
        "gain",
        "Gain",
        DEVICE_FLOOR_DB,
        12.0,
        0.0,
        ParamUnit::Decibels,
    ),
    ParamSpec::new(
        ATTACK,
        "attack",
        "Attack",
        0.0,
        5000.0,
        0.0,
        ParamUnit::Milliseconds,
    ),
    ParamSpec::new(
        RELEASE,
        "release",
        "Release",
        1.0,
        10000.0,
        100.0,
        ParamUnit::Milliseconds,
    )
    .log(),
    ParamSpec::new(TUNE, "tune", "Tune", -24.0, 24.0, 0.0, ParamUnit::Semitones),
    ParamSpec::new(
        VELOCITY,
        "velocity",
        "Velocity Sensitivity",
        0.0,
        1.0,
        1.0,
        ParamUnit::Percent,
    ),
    ParamSpec::new(
        SAMPLE,
        "sample",
        "Sample",
        0.0,
        (MAX_CHOICES - 1) as f64,
        0.0,
        ParamUnit::None,
    )
    .integer(),
];

/// The most samples, over all channels, a zone's file may decode to: ten
/// minutes of stereo at 48 kHz, about 230 MB. A sampler plays short sounds;
/// this only stops a file from filling memory.
pub const MAX_SAMPLE_SAMPLES: u64 = 600 * 48_000 * 2;
/// The range a zone's gain is held to, in dB. A saved state can hold any
/// number; nothing useful lies outside this.
const ZONE_GAIN_DB: (f32, f32) = (DEVICE_FLOOR_DB as f32, 24.0);
const VOICES: usize = 32;
const POOL: usize = VOICES + voices::SPARE_VOICES;

/// Decoded audio held in memory. Mono or stereo; extra channels are ignored.
#[derive(Clone, Debug, Default)]
pub struct SampleBuffer {
    pub channels: Vec<Vec<f32>>,
    pub sample_rate: f64,
    /// The file the audio came from. [`Zone::full`] takes it as the zone's
    /// saved reference.
    pub source: Option<PathBuf>,
}

impl SampleBuffer {
    pub fn mono(data: Vec<f32>, sample_rate: f64) -> Self {
        Self {
            channels: vec![data],
            sample_rate,
            source: None,
        }
    }

    /// An empty buffer standing in for a sample whose file could not be
    /// loaded, remembering which file that was.
    pub fn missing(source: impl Into<PathBuf>) -> Self {
        Self {
            source: Some(source.into()),
            ..Self::default()
        }
    }

    /// Decode an audio file (WAV, AIFF, FLAC, OGG Vorbis, MP3) at its own rate. The
    /// sampler corrects for the rate difference when it plays. Not real-time safe.
    pub fn load(path: impl AsRef<Path>) -> Result<Self, daw_media::MediaError> {
        let path = path.as_ref();
        Self::loaded(
            path,
            daw_media::decode_file_within(path, MAX_SAMPLE_SAMPLES),
        )
    }

    /// Decode an audio file and resample it to `sample_rate` up front, which avoids
    /// the sampler's interpolation for unpitched one-shots. Not real-time safe.
    pub fn load_resampled(
        path: impl AsRef<Path>,
        sample_rate: u32,
    ) -> Result<Self, daw_media::MediaError> {
        let path = path.as_ref();
        Self::loaded(
            path,
            daw_media::load_file_within(path, sample_rate, MAX_SAMPLE_SAMPLES),
        )
    }

    fn loaded(
        path: &Path,
        decoded: Result<Option<daw_media::AudioData>, daw_media::MediaError>,
    ) -> Result<Self, daw_media::MediaError> {
        let data = decoded?.ok_or_else(|| {
            daw_media::MediaError::Unsupported("sample too long to hold in memory".into())
        })?;
        Ok(Self::from(data).with_source(path))
    }

    /// Record the file this audio came from.
    pub fn with_source(mut self, source: impl Into<PathBuf>) -> Self {
        self.source = Some(source.into());
        self
    }

    pub fn len(&self) -> usize {
        self.channels.iter().map(Vec::len).min().unwrap_or(0)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl From<daw_media::AudioData> for SampleBuffer {
    fn from(data: daw_media::AudioData) -> Self {
        Self {
            channels: data.channels,
            sample_rate: f64::from(data.sample_rate),
            source: None,
        }
    }
}

/// Maps a key and velocity range to a sample.
#[derive(Clone, Debug)]
pub struct Zone {
    pub sample: Arc<SampleBuffer>,
    /// The sample's file as saved in the sampler's state, for example relative
    /// to a project. A zone without one is saved as a silent placeholder.
    /// Update it along with `sample`, or the saved state names the old file.
    pub source: Option<PathBuf>,
    /// Key at which the sample plays at its recorded pitch (key-mapped mode).
    pub root_key: u8,
    pub key_lo: u8,
    pub key_hi: u8,
    /// Velocity range in `0..=1`.
    pub velocity_lo: f32,
    pub velocity_hi: f32,
    /// Held to -70..=24 dB when the zone is put in a sampler.
    pub gain_db: f32,
}

impl Zone {
    /// A zone that covers every key and velocity, rooted at middle C, saved
    /// with the sample's own source path.
    pub fn full(sample: Arc<SampleBuffer>) -> Self {
        Self {
            source: sample.source.clone(),
            sample,
            root_key: 60,
            key_lo: 0,
            key_hi: 127,
            velocity_lo: 0.0,
            velocity_hi: 1.0,
            gain_db: 0.0,
        }
    }

    pub fn keys(mut self, lo: u8, hi: u8, root: u8) -> Self {
        self.key_lo = lo;
        self.key_hi = hi;
        self.root_key = root;
        self
    }

    /// Clamp keys to MIDI range, velocities to `0..=1` and the gain to its
    /// range, and replace non-finite numbers, so the zone saves and plays
    /// predictably.
    fn sanitized(mut self) -> Self {
        let unit = |v: f32, default: f32| {
            if v.is_finite() {
                v.clamp(0.0, 1.0)
            } else {
                default
            }
        };
        self.root_key = self.root_key.min(127);
        self.key_lo = self.key_lo.min(127);
        self.key_hi = self.key_hi.min(127);
        self.velocity_lo = unit(self.velocity_lo, 0.0);
        self.velocity_hi = unit(self.velocity_hi, 1.0);
        self.gain_db = if self.gain_db.is_finite() {
            self.gain_db.clamp(ZONE_GAIN_DB.0, ZONE_GAIN_DB.1)
        } else {
            0.0
        };
        self
    }

    fn matches(&self, key: u8, velocity: f32) -> bool {
        (self.key_lo..=self.key_hi).contains(&key)
            && velocity >= self.velocity_lo
            && velocity <= self.velocity_hi
    }
}

#[derive(Clone, Copy, Default)]
struct Voice {
    zone: usize,
    /// The listed sample it started with; without a list the zone's plays.
    choice: Option<usize>,
    key: u8,
    id: NoteId,
    pos: f64,
    /// Source samples per output sample, before Tune.
    rate: f64,
    /// Zone gain and velocity; the Gain parameter scales the summed voices.
    gain: f32,
    env: Adsr,
}

impl voices::Stealable for Voice {
    fn is_releasing(&self) -> bool {
        self.env.is_releasing()
    }

    fn level(&self) -> f32 {
        self.env.level() * self.gain
    }
}

pub struct Sampler {
    params: ParamStore,
    zones: Vec<Zone>,
    /// The samples [`SAMPLE`] picks from, with their files as saved. Empty
    /// when the zones' own samples play: a zone map, or one sample alone.
    choices: Vec<(PathBuf, Arc<SampleBuffer>)>,
    voices: VoicePool<Voice, POOL>,
    sample_rate: f64,
    gain: Smoother,
    /// The Tune parameter as a playback rate ratio.
    tune: f64,
}

impl Default for Sampler {
    fn default() -> Self {
        Self::new()
    }
}

/// 4-point, 3rd-order Hermite interpolation.
#[inline]
fn hermite(data: &[f32], pos: f64) -> f32 {
    let i = pos as usize;
    let t = (pos - i as f64) as f32;
    let at = |j: isize| -> f32 {
        let k = i as isize + j;
        if k < 0 {
            0.0
        } else {
            data.get(k as usize).copied().unwrap_or(0.0)
        }
    };
    let (xm1, x0, x1, x2) = (at(-1), at(0), at(1), at(2));
    let c1 = 0.5 * (x1 - xm1);
    let c2 = xm1 - 2.5 * x0 + 2.0 * x1 - 0.5 * x2;
    let c3 = 0.5 * (x2 - xm1) + 1.5 * (x0 - x1);
    ((c3 * t + c2) * t + c1) * t + x0
}

impl Sampler {
    pub fn new() -> Self {
        let mut s = Self {
            params: ParamStore::new(PARAMS),
            zones: Vec::new(),
            choices: Vec::new(),
            voices: VoicePool::new(48000.0),
            sample_rate: 48000.0,
            gain: Smoother::new(1.0),
            tune: 1.0,
        };
        s.prepare(48000.0, 0);
        s
    }

    /// Replace the zone map. Call off the real-time thread; stops all voices.
    pub fn set_zones(&mut self, zones: Vec<Zone>) {
        self.voices.clear();
        self.choices.clear();
        self.zones = zones.into_iter().map(Zone::sanitized).collect();
    }

    pub fn zones(&self) -> &[Zone] {
        &self.zones
    }

    /// Voices currently sounding, not counting stolen ones fading out.
    pub fn active_voices(&self) -> usize {
        self.voices.playing()
    }

    fn one_shot(&self) -> bool {
        self.params.get(MODE) == MODE_ONE_SHOT
    }

    fn apply_param(&mut self, id: ParamId) {
        match id {
            ATTACK | RELEASE => {
                let sr = self.sample_rate;
                let (a, r) = (self.params.get(ATTACK), self.params.get(RELEASE));
                for v in self.voices.iter_all_mut() {
                    v.env.set(a, 1.0, 1.0, r, sr);
                }
            }
            GAIN => self
                .gain
                .set_target(device_gain(self.params.get(GAIN)) as f32),
            TUNE => self.tune = (self.params.get(TUNE) / 12.0).exp2(),
            _ => {}
        }
    }

    fn note_on(&mut self, key: u8, velocity: f32, id: NoteId) {
        let Some(zone_index) = self.zones.iter().position(|z| z.matches(key, velocity)) else {
            return;
        };
        let zone = &self.zones[zone_index];
        let choice = chosen_sample(self.params.get(SAMPLE), self.choices.len());
        let sample = choice.map_or(&zone.sample, |i| &self.choices[i].1);
        // A rate of 0 or NaN would leave a voice stuck on one sample forever.
        let source_rate = sample.sample_rate;
        if sample.is_empty() || !(source_rate.is_finite() && source_rate > 0.0) {
            return;
        }
        let semis = if self.one_shot() {
            0.0
        } else {
            key as f64 - zone.root_key as f64
        };
        let rate = source_rate / self.sample_rate * (semis / 12.0).exp2();
        let sens = self.params.get_f32(VELOCITY);
        let gain = device_gain(zone.gain_db as f64) as f32 * (1.0 - sens + sens * velocity);

        let (a, r) = (self.params.get(ATTACK), self.params.get(RELEASE));
        let v = self.voices.start(VOICES);
        *v = Voice {
            zone: zone_index,
            choice,
            key,
            id,
            pos: 0.0,
            rate,
            gain,
            env: Adsr::default(),
        };
        v.env.set(a, 1.0, 1.0, r, self.sample_rate);
        v.env.gate_on();
    }

    fn note_off(&mut self, key: Option<u8>, id: NoteId) {
        if self.one_shot() {
            return;
        }
        for v in self
            .voices
            .iter_playing_mut()
            .filter(|v| !v.env.is_releasing())
        {
            if crate::events::releases(key, id, v.key, v.id) {
                v.env.gate_off();
            }
        }
    }

    /// Restore state saved by [`Device::save_state`](crate::Device::save_state),
    /// getting each zone's sample from `resolve`. It is called once per distinct
    /// source path, so callers can resolve paths relative to a project and
    /// share buffers. Each zone's [`Zone::source`] keeps the path as saved, so
    /// a load and save round-trip keeps relative paths relative; set it the
    /// same way for samples added to a project. A sample it returns `None` for becomes
    /// [`SampleBuffer::missing`]: the zone keeps its mapping but stays silent.
    ///
    /// State without a zone map (from before zones were saved) keeps the
    /// current zones. Nothing changes if `data` is invalid. Not real-time safe.
    pub fn load_state_with(
        &mut self,
        data: &[u8],
        mut resolve: impl FnMut(&Path) -> Option<Arc<SampleBuffer>>,
    ) -> Result<(), StateError> {
        let (values, saved) = load_saved(data)?;
        let mut choices = Vec::new();
        let zones = saved.map(|saved| {
            let mut cache: HashMap<PathBuf, Arc<SampleBuffer>> = HashMap::new();
            let zones: Vec<Zone> = saved
                .zones
                .into_iter()
                .map(|z| {
                    // The zone keeps the reference exactly as saved (for example
                    // relative to a project), not wherever the resolver found
                    // the file, so saving again writes it back.
                    let source = z.sample.map(PathBuf::from);
                    let sample = match &source {
                        Some(path) => cache
                            .entry(path.clone())
                            .or_insert_with_key(|path| {
                                resolve(path)
                                    .unwrap_or_else(|| Arc::new(SampleBuffer::missing(path)))
                            })
                            .clone(),
                        None => Arc::new(SampleBuffer::default()),
                    };
                    Zone {
                        sample,
                        source,
                        root_key: z.root_key,
                        key_lo: z.key_lo,
                        key_hi: z.key_hi,
                        velocity_lo: z.velocity_lo,
                        velocity_hi: z.velocity_hi,
                        gain_db: z.gain_db,
                    }
                })
                .collect();
            for path in saved
                .choices
                .into_iter()
                .take(MAX_CHOICES)
                .map(PathBuf::from)
            {
                let sample = cache
                    .entry(path.clone())
                    .or_insert_with_key(|path| {
                        resolve(path).unwrap_or_else(|| Arc::new(SampleBuffer::missing(path)))
                    })
                    .clone();
                choices.push((path, sample));
            }
            zones
        });
        for (id, value) in values.into_iter().enumerate() {
            crate::Device::set_param(self, id as ParamId, value);
        }
        if let Some(zones) = zones {
            self.set_zones(zones);
            self.choices = choices;
        }
        crate::Device::snap_smoothing(self);
        Ok(())
    }

    fn saved_zones(&self) -> SavedZones {
        let zones = self.zones.iter().map(SavedZone::from).collect();
        let choices = self
            .choices
            .iter()
            .map(|(path, _)| path.to_string_lossy().into_owned())
            .collect();
        SavedZones { zones, choices }
    }

    /// Saved state for a sampler that plays one file over every key and
    /// velocity ([`Zone::full`]), with its parameters at their defaults.
    /// `source` is saved as given; relative paths are relative to the
    /// project (see [`load_state_with`](Self::load_state_with)). Nothing
    /// is read from disk.
    pub fn state_with_sample(source: impl Into<PathBuf>) -> Vec<u8> {
        Self::state_with_choices(None, &[source.into()]).expect("a new sampler's state can be read")
    }

    /// `data` (or a new sampler's state, for `None`) with `choices` as the
    /// samples [`SAMPLE`] picks from. The parameters keep their values,
    /// and so does a single zone's mapping (its keys, root key and gain);
    /// otherwise the samples play over every key and velocity. No choices
    /// leave a sampler without a sample. Those past [`MAX_CHOICES`] are left out.
    /// Paths are saved as given (see [`state_with_sample`](Self::state_with_sample)),
    /// and nothing is read from disk.
    ///
    /// One choice is saved as the plain one-sample state, which
    /// [`saved_choices`](Self::saved_choices) reads back as a list of one.
    pub fn state_with_choices(
        data: Option<&[u8]>,
        choices: &[PathBuf],
    ) -> Result<Vec<u8>, StateError> {
        let (values, old) = match data {
            Some(data) => load_saved(data)?,
            None => (PARAMS.iter().map(|p| p.default).collect(), None),
        };
        let choices: Vec<String> = choices
            .iter()
            .take(MAX_CHOICES)
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
        // The zone says how a sample is played: over which keys, at its
        // own pitch on which key, how loud. One zone keeps saying so;
        // without one (or with a map of several) it is every key.
        let zone = match old.map(|s| s.zones) {
            Some(mut zones) if zones.len() == 1 => zones.remove(0),
            _ => SavedZone::from(&Zone::full(Arc::default())),
        };
        let zones = choices
            .first()
            .map(|first| SavedZone {
                sample: Some(first.clone()),
                ..zone
            })
            .into_iter()
            .collect();
        let saved = SavedZones {
            zones,
            choices: if choices.len() > 1 {
                choices
            } else {
                Vec::new()
            },
        };
        Ok(saved.save(|id| param_value(&values, id)))
    }

    /// The samples [`SAMPLE`] picks from, as saved, in index order: the
    /// list, or the one sample of a sampler that plays one file over its
    /// keys. Empty for a sampler without a sample, and for a map of
    /// several zones without a list, where the key picks the sample.
    pub fn saved_choices(data: &[u8]) -> Result<Vec<PathBuf>, StateError> {
        let (_, saved) = load_saved(data)?;
        let choices = match saved {
            Some(s) if !s.choices.is_empty() => s.choices,
            Some(s) if s.zones.len() == 1 => s.zones.into_iter().filter_map(|z| z.sample).collect(),
            _ => Vec::new(),
        };
        Ok(choices.into_iter().map(PathBuf::from).collect())
    }

    /// The files the zones of saved state play, in zone order and as saved,
    /// each once. Nothing is read from disk. Empty for state without a zone
    /// map.
    pub fn saved_samples(data: &[u8]) -> Result<Vec<PathBuf>, StateError> {
        let (_, saved) = load_saved(data)?;
        let mut samples: Vec<PathBuf> = Vec::new();
        let zoned = saved.into_iter().flat_map(|s| {
            let zoned = s.zones.into_iter().filter_map(|z| z.sample);
            zoned.chain(s.choices)
        });
        for path in zoned.map(PathBuf::from) {
            if !samples.contains(&path) {
                samples.push(path);
            }
        }
        Ok(samples)
    }

    /// `data` with each zone's file replaced by what `to` gives for it, as
    /// saved; files it gives `None` for stay, and so do those it gives a
    /// path for that is not text, which saved state cannot hold. `None` when no file changes.
    /// Nothing is read from disk, and everything else in the state stays.
    pub fn relinked_state(
        data: &[u8],
        to: impl Fn(&Path) -> Option<PathBuf>,
    ) -> Result<Option<Vec<u8>>, StateError> {
        let (values, saved) = load_saved(data)?;
        let Some(mut saved) = saved else {
            return Ok(None);
        };
        let mut changed = false;
        let zoned = saved.zones.iter_mut().filter_map(|z| z.sample.as_mut());
        for sample in zoned.chain(saved.choices.iter_mut()) {
            if let Some(new) = to(Path::new(sample.as_str()))
                && let Some(new) = new.to_str().map(str::to_owned)
            {
                changed |= new != *sample;
                *sample = new;
            }
        }
        if !changed {
            return Ok(None);
        }
        Ok(Some(saved.save(|id| param_value(&values, id))))
    }
}

/// `id`'s value among `values`, which [`load_saved`] gives in [`PARAMS`] order.
fn param_value(values: &[f64], id: ParamId) -> f64 {
    PARAMS
        .iter()
        .zip(values)
        .find_map(|(spec, v)| (spec.id == id).then_some(*v))
        .unwrap_or_default()
}

/// The parameter values and, if it has one, the zone map of saved state.
fn load_saved(data: &[u8]) -> Result<(Vec<f64>, Option<SavedZones>), StateError> {
    let (values, extra) = state::load_with(&INFO, PARAMS, data)?;
    let saved = extra.map(serde_json::from_value).transpose()?;
    Ok((values, saved))
}

/// The zone map in saved state. Sample audio is referenced by path.
#[derive(Serialize, Deserialize)]
struct SavedZones {
    zones: Vec<SavedZone>,
    /// See [`SAMPLE`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    choices: Vec<String>,
}

#[derive(Serialize, Deserialize)]
struct SavedZone {
    /// Absent for a zone whose buffer had no source file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sample: Option<String>,
    root_key: u8,
    key_lo: u8,
    key_hi: u8,
    velocity_lo: f32,
    velocity_hi: f32,
    gain_db: f32,
}

impl SavedZones {
    /// The sampler's saved state with these zones and the parameter
    /// values `value` gives. A list of samples raises the state's
    /// version, so a build from before the list refuses it.
    fn save(self, value: impl Fn(ParamId) -> f64) -> Vec<u8> {
        let version = if self.choices.is_empty() {
            None
        } else {
            Some(state::VERSION_SAMPLE_LIST)
        };
        let extra = serde_json::to_value(self).expect("serializing plain data cannot fail");
        match version {
            Some(v) => state::save_as_version(&INFO, PARAMS, value, Some(extra), v),
            None => state::save_with(&INFO, PARAMS, value, Some(extra)),
        }
    }
}

/// Which of `count` listed samples a value of [`SAMPLE`] chooses: the
/// nearest whole number, as the parameter itself takes it, and the last
/// sample when that is past the list. `None` without a list.
pub fn chosen_sample(value: f64, count: usize) -> Option<usize> {
    let last = count.checked_sub(1)?;
    // `as` saturates: negative and NaN are the first sample.
    Some((value.round() as usize).min(last))
}

impl From<&Zone> for SavedZone {
    fn from(z: &Zone) -> Self {
        Self {
            // JSON strings must be UTF-8; a path that isn't is saved lossily
            // and will show up as a missing sample rather than failing the save.
            sample: z
                .source
                .as_deref()
                .map(|p| p.to_string_lossy().into_owned()),
            root_key: z.root_key,
            key_lo: z.key_lo,
            key_hi: z.key_hi,
            velocity_lo: z.velocity_lo,
            velocity_hi: z.velocity_hi,
            gain_db: z.gain_db,
        }
    }
}

impl_device!(Sampler, INFO, PARAMS, {
    fn snap_smoothing(&mut self) {
        self.gain.reset(self.gain.target());
    }

    fn save_state(&self) -> Vec<u8> {
        self.saved_zones().save(|id| self.params.get(id))
    }

    /// Decodes each zone's sample from its saved path; see
    /// [`Sampler::load_state_with`] to resolve paths another way.
    fn load_state(&mut self, data: &[u8]) -> Result<(), StateError> {
        self.load_state_with(data, |path| SampleBuffer::load(path).ok().map(Arc::new))
    }
});

impl Segmented for Sampler {
    fn note_event(&mut self, note: Note) {
        match note {
            Note::On { key, velocity, id } => self.note_on(key, velocity, id),
            Note::Off { key, id } => self.note_off(key, id),
            Note::AllOff => {
                for v in self.voices.iter_all_mut() {
                    v.env.gate_off();
                }
            }
            Note::SoundOff => self.voices.sound_off(),
            Note::Bend(_) => {}
        }
    }

    fn render(&mut self, ctx: &mut ProcessContext, start: usize, end: usize) {
        let zones = &self.zones;
        let choices = &self.choices;
        let tune = self.tune;
        for i in start..end {
            let (mut l, mut r) = (0.0, 0.0);
            self.voices.render(|v, fade| {
                let sample = v.choice.map_or(&zones[v.zone].sample, |i| &choices[i].1);
                if v.pos >= sample.len() as f64 {
                    return false;
                }
                let g = v.env.tick() * v.gain * fade;
                if !v.env.is_active() {
                    return false;
                }
                let left = &sample.channels[0];
                let right = sample.channels.get(1).unwrap_or(left);
                l += hermite(left, v.pos) * g;
                r += hermite(right, v.pos) * g;
                v.pos += v.rate * tune;
                true
            });
            // Gain multiplies the mix rather than adding dB per voice, so its
            // -inf minimum stays silent whatever the zones' own gains.
            let gain = self.gain.tick();
            output(ctx, i, l * gain, r * gain);
        }
    }
}

impl Node for Sampler {
    fn ports(&self) -> PortLayout {
        PortLayout {
            audio_in: 0,
            audio_out: 2,
            event_in: true,
            event_out: false,
        }
    }

    fn prepare(&mut self, sample_rate: f64, _max_frames: u32) {
        self.sample_rate = sample_rate;
        self.voices.set_sample_rate(sample_rate);
        self.gain.set_time(10.0, sample_rate);
        self.gain.reset(device_gain(self.params.get(GAIN)) as f32);
        self.reset();
    }

    fn process(&mut self, ctx: &mut ProcessContext) {
        process_segmented(self, ctx);
    }

    fn reset(&mut self) {
        self.voices.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_the_decoder_gave_up_on_as_too_long_is_an_error() {
        let err = SampleBuffer::loaded(Path::new("long.wav"), Ok(None)).unwrap_err();
        assert!(err.to_string().contains("too long"), "{err}");
    }

    #[test]
    fn hermite_passes_through_samples() {
        let d = [0.0, 1.0, 4.0, 9.0, 16.0];
        assert_eq!(hermite(&d, 2.0), 4.0);
        assert!((hermite(&d, 2.5) - 6.25).abs() < 0.01);
    }

    #[test]
    fn steals_releasing_voices_before_the_oldest_held_one() {
        let mut s = Sampler::new();
        s.set_zones(vec![Zone::full(Arc::new(SampleBuffer::mono(
            vec![0.5; 48000],
            48000.0,
        )))]);
        for k in 0..VOICES as u8 {
            s.note_on(k, 1.0, -1);
        }
        s.note_off(Some(5), -1);
        s.note_on(100, 1.0, -1);
        let held = |s: &Sampler| -> Vec<u8> { s.voices.iter_playing().map(|v| v.key).collect() };
        assert_eq!(s.active_voices(), VOICES);
        assert!(!held(&s).contains(&5));
        assert!(held(&s).contains(&0));
        // No releasing voices left: the oldest (0) goes next.
        s.note_on(101, 1.0, -1);
        assert!(!held(&s).contains(&0));
        assert!(held(&s).contains(&101));
    }

    /// Issue #27: the bound test only counted voices. Check which survive a
    /// burst and that the stolen ones fade rather than stop.
    #[test]
    fn burst_keeps_the_newest_voices_and_fades_the_rest() {
        let mut s = Sampler::new();
        s.set_zones(vec![Zone::full(Arc::new(SampleBuffer::mono(
            vec![0.5; 48000],
            48000.0,
        )))]);
        for k in 0..(VOICES + 4) as u8 {
            s.note_on(k, 1.0, -1);
        }
        let held: Vec<u8> = s.voices.iter_playing().map(|v| v.key).collect();
        let mut sorted = held.clone();
        sorted.sort();
        assert_eq!(sorted, (4..(VOICES + 4) as u8).collect::<Vec<_>>());
        let fading: Vec<u8> = s.voices.iter_fading().map(|v| v.key).collect();
        assert_eq!(fading.len(), 4);
        assert!(fading.iter().all(|&k| k < 4));
    }

    #[test]
    fn zone_selection_by_key_and_velocity() {
        let s = Arc::new(SampleBuffer::mono(vec![1.0; 10], 48000.0));
        let mut z = Zone::full(s).keys(36, 47, 36);
        z.velocity_lo = 0.5;
        assert!(z.matches(40, 0.7));
        assert!(!z.matches(48, 0.7));
        assert!(!z.matches(40, 0.2));
    }
}
