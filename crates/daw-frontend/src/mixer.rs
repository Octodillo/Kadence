//! What the Mix page needs, without naming Qt.
//!
//! The mixer as the UI sees it: channel strips ([`StripInfo`]) with volume,
//! pan, mute, solo, sends and an insert chain, plus their meters. These are
//! plain Rust types, like [`EngineHandle`](crate::engine::EngineHandle)'s,
//! so another front end can share them.
//!
//! The mixer itself is [`SessionMixer`](crate::session_mixer::SessionMixer):
//! the open project's tracks, edited through model commands (so they undo)
//! and metered from the running session. The Mix page reaches it through
//! [`AppMixer`](crate::session_mixer::AppMixer).

use daw_core::level;

/// A strip's track id, as a number.
pub type StripId = u128;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum StripKind {
    Track,
    Bus,
    Master,
}

#[derive(Clone, Debug, PartialEq)]
pub struct InsertInfo {
    /// The model device's id, for the device panel.
    pub uid: String,
    /// Built-in device id, such as `daw.compressor`.
    pub device_id: String,
    /// Switched on; off is bypassed.
    pub enabled: bool,
    pub name: String,
    pub has_gain_reduction: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SendInfo {
    /// The send's own id: a strip may have two sends to one bus (the model
    /// allows it), so the bus does not say which send is meant.
    pub id: daw_model::SendId,
    pub target: StripId,
    pub target_name: String,
    pub level_db: f64,
    /// Taps the signal before the fader.
    pub pre_fader: bool,
}

/// A strip audio can be routed to: a bus or the master (whose name is empty
/// unless the user named it).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RouteTarget {
    pub id: StripId,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StripInfo {
    pub id: StripId,
    pub name: String,
    pub kind: StripKind,
    /// Fader level; [`FADER_FLOOR_DB`](level::FADER_FLOOR_DB) or lower is
    /// silence.
    pub volume_db: f64,
    /// Balance, -1 (left) to 1 (right).
    pub pan: f64,
    pub muted: bool,
    pub soloed: bool,
    /// Silent because of mute or someone else's solo.
    pub silenced: bool,
    /// Whether the strip is an instrument track's, with an instrument slot.
    pub has_instrument: bool,
    /// The instrument in that slot; it is not among `inserts`.
    pub instrument: Option<InsertInfo>,
    /// The instrument's index among the app's instrument choices.
    pub instrument_choice: Option<usize>,
    /// The effects, after the instrument.
    pub inserts: Vec<InsertInfo>,
    pub sends: Vec<SendInfo>,
    /// Where the strip's output goes; `None` on the master.
    pub output: Option<RouteTarget>,
    /// What the output can be switched to without a loop: the master, then
    /// buses. Includes the current output.
    pub output_choices: Vec<RouteTarget>,
    /// Buses a new send can go to: those that don't already have a send
    /// from this strip and wouldn't loop back into it.
    pub send_choices: Vec<RouteTarget>,
}

/// Meter readings since the last call to [`AppMixer::levels`](crate::session_mixer::AppMixer::levels).
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct StripLevels {
    /// Linear peak per channel (mono strips repeat channel 0).
    pub peak: [f32; 2],
    /// Highest gain reduction among the strip's dynamics inserts, in dB.
    pub gain_reduction_db: Option<f32>,
}

/// A device the user can insert on a strip.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EffectChoice {
    pub id: String,
    pub name: String,
}

/// What a meter shows: positions on the fader scale
/// ([`level::fader_position`]).
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct MeterDisplay {
    pub level: [f64; 2],
    /// Recent highest level, held for a moment.
    pub hold: [f64; 2],
    /// Gain reduction in dB, falling back smoothly; `None` without a
    /// dynamics insert.
    pub gain_reduction_db: Option<f64>,
}

/// Meter ballistics: levels rise at once, fall at [`FALL_DB_PER_S`], and
/// peaks are held for [`HOLD_S`]. Runs on every UI tick, whether or not new
/// audio arrived, so meters fall back to rest when playback stops.
#[derive(Default)]
pub struct MeterBallistics {
    shown: Vec<MeterDisplay>,
    held_for: Vec<[f64; 2]>,
}

pub const FALL_DB_PER_S: f64 = 20.0;
pub const HOLD_S: f64 = 1.5;

/// A linear peak as a meter position.
pub fn meter_position(linear: f32) -> f64 {
    level::fader_position(level::gain_to_db_above(
        f64::from(linear),
        level::FADER_FLOOR_DB,
    ))
}

impl MeterBallistics {
    pub fn update(&mut self, levels: &[StripLevels], seconds: f64) -> &[MeterDisplay] {
        self.shown.resize(levels.len(), MeterDisplay::default());
        self.held_for.resize(levels.len(), [0.0; 2]);
        let fall = FALL_DB_PER_S * seconds.max(0.0);
        let fall_pos = fall / level::FADER_SPAN_DB;
        for ((shown, held_for), l) in self.shown.iter_mut().zip(&mut self.held_for).zip(levels) {
            for (ch, held) in held_for.iter_mut().enumerate() {
                let level = meter_position(l.peak[ch])
                    .max(shown.level[ch] - fall_pos)
                    .max(0.0);
                shown.level[ch] = level;
                *held += seconds.max(0.0);
                if level >= shown.hold[ch] || *held > HOLD_S {
                    shown.hold[ch] = level;
                    *held = 0.0;
                }
            }
            shown.gain_reduction_db = l.gain_reduction_db.map(|gr| {
                let prev = shown.gain_reduction_db.unwrap_or(0.0);
                f64::from(gr).max(prev - fall).max(0.0)
            });
        }
        &self.shown
    }
}

/// A strip control that can be automated.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Control {
    Volume,
    Pan,
    /// The level of this send.
    Send(daw_model::SendId),
    /// A parameter of a device on the strip (from the device panel).
    Param {
        device: daw_model::DeviceId,
        param: daw_core::event::ParamId,
    },
}

/// Built-in devices that process their input: effects and utilities with
/// audio inputs, not instruments or generators like the metronome.
pub fn effect_choices() -> Vec<EffectChoice> {
    daw_devices::devices()
        .iter()
        .filter(|e| {
            e.info.category != daw_devices::DeviceCategory::Instrument
                && (e.create)().ports().audio_in > 0
        })
        .map(|e| EffectChoice {
            id: e.info.id.to_owned(),
            name: e.info.name.to_owned(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn effects_list_only_has_effects() {
        let effects = effect_choices();
        assert!(effects.iter().any(|e| e.id == "daw.compressor"));
        assert!(effects.iter().all(|e| e.id != "daw.synth"));
        assert!(effects.iter().all(|e| e.id != "daw.metronome"));
        assert!(effects.iter().any(|e| e.id == "daw.utility"));
    }

    #[test]
    fn meters_fall_back_and_hold_peaks() {
        let mut b = MeterBallistics::default();
        let loud = StripLevels {
            peak: [1.0, 0.5],
            gain_reduction_db: Some(6.0),
        };
        let quiet = StripLevels {
            peak: [0.0, 0.0],
            gain_reduction_db: Some(0.0),
        };
        let first = b.update(&[loud], 0.03)[0];
        assert!((first.level[0] - meter_position(1.0)).abs() < 1e-9);
        let after = b.update(&[quiet], 1.0)[0];
        // 20 dB in a second, out of a 66 dB scale.
        assert!((first.level[0] - after.level[0] - 20.0 / 66.0).abs() < 1e-9);
        assert_eq!(after.hold, first.level, "peak held");
        assert_eq!(after.gain_reduction_db, Some(0.0));
        // Silence keeps falling to rest, and the hold drops after it expires.
        for _ in 0..10 {
            b.update(&[quiet], 1.0);
        }
        let rest = b.update(&[quiet], 0.03)[0];
        assert_eq!(rest.level, [0.0, 0.0]);
        assert_eq!(rest.hold, [0.0, 0.0]);
    }
}
