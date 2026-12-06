//! The application's one clock: what is polled, how often and in which
//! order.
//!
//! A front end keeps a timer of its toolkit's that fires every
//! [`Clock::interval`] and calls [`Clock::trigger`], which runs the
//! state's beat ([`AppState::tick`]) and returns the [`Step`]s the front
//! end takes after it, in order. A step names something the front end
//! shows or polls; the clock decides when and in which order, so every
//! front end polls alike.

use std::time::{Duration, Instant};

use crate::state::AppState;

/// One thing a front end does on a trigger of its timer, after the state
/// has run its beat. [`Clock::trigger`] returns them in the order to take
/// them in.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Step {
    /// The state ran a beat: show the project, the transport and the
    /// plugin scan again.
    Refresh,
    /// An export is running: poll it ([`AppState::poll_export`]).
    Export,
    /// A beat, this many seconds after the last one: for meters and
    /// controls that follow playback.
    Beat(f64),
    /// Every few beats, for state that changes behind the app's back and
    /// need not look live (a plugin's own window).
    Slow,
    /// About once a second: look at the audio system again
    /// ([`AudioControl::poll`](crate::audio::AudioControl::poll)).
    Audio,
    /// Right after [`Audio`](Self::Audio), so that MIDI ports are made on
    /// the audio that is left after a restart: MIDI devices plugged in or
    /// out ([`AppState::refresh_midi`]).
    Midi,
    /// The transport runs: draw the playhead. After the beat's own steps,
    /// so a view draws what the beat read.
    Frame,
}

/// Counts the front end's timer into beats and the slower turns.
#[derive(Debug)]
pub struct Clock {
    // Counted, not timed: the beat must go on whatever the time does.
    triggers: u64,
    beats: u64,
    last_beat: Instant,
}

impl Clock {
    /// A beat: about 30 a second.
    pub const BEAT: Duration = Duration::from_millis(33);
    /// How many beats make a [`Step::Slow`].
    pub const SLOW_BEATS: u64 = 3;
    /// How many beats pass between looks at the audio and MIDI devices.
    pub const DEVICE_BEATS: u64 = 30;
    /// The longest time a beat says has passed, so that meters do not leap
    /// after a stall.
    pub const LONGEST_BEAT: Duration = Duration::from_millis(250);

    /// A clock whose first beat is counted from `now`.
    pub fn new(now: Instant) -> Self {
        Self {
            triggers: 0,
            beats: 0,
            last_beat: now,
        }
    }

    /// How long the front end's timer waits between triggers: a beat, or
    /// half of one (in whole milliseconds) while the transport is
    /// `playing`, for [`Step::Frame`].
    pub fn interval(playing: bool) -> Duration {
        if playing {
            Duration::from_millis(Self::BEAT.as_millis() as u64 / 2)
        } else {
            Self::BEAT
        }
    }

    /// The front end's timer fired at `now`. Runs the state's beat if one
    /// is due (every trigger, or every second one while playing) and
    /// returns what the front end does next, in order.
    pub fn trigger(&mut self, s: &mut AppState, now: Instant) -> Vec<Step> {
        self.triggers += 1;
        let mut steps = Vec::new();
        if !s.engine.is_playing() || self.triggers.is_multiple_of(2) {
            // Never backwards, and no leap after a stall.
            let seconds = now
                .saturating_duration_since(self.last_beat)
                .min(Self::LONGEST_BEAT)
                .as_secs_f64();
            self.last_beat = now;
            self.beats += 1;
            s.tick();
            steps.push(Step::Refresh);
            if s.export.is_some() {
                steps.push(Step::Export);
            }
            steps.push(Step::Beat(seconds));
            if self.beats.is_multiple_of(Self::SLOW_BEATS) {
                steps.push(Step::Slow);
            }
            if self.beats.is_multiple_of(Self::DEVICE_BEATS) {
                steps.extend([Step::Audio, Step::Midi]);
            }
        }
        if s.engine.is_playing() {
            steps.push(Step::Frame);
        }
        steps
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::StubEngine;
    use crate::export::{FORMATS, Range, Request};

    fn state() -> AppState {
        AppState::with_engine(Box::new(StubEngine::default()))
    }

    /// Triggers `clock` every `interval` from `start`, `count` times.
    fn run(
        clock: &mut Clock,
        s: &mut AppState,
        start: Instant,
        interval: Duration,
        count: u32,
    ) -> Vec<Vec<Step>> {
        (1..=count)
            .map(|i| clock.trigger(s, start + interval * i))
            .collect()
    }

    fn seconds(steps: &[Step]) -> Option<f64> {
        steps.iter().find_map(|step| match step {
            Step::Beat(seconds) => Some(*seconds),
            _ => None,
        })
    }

    #[test]
    fn the_timer_waits_a_beat_or_half_of_one_while_playing() {
        assert_eq!(Clock::interval(false), Duration::from_millis(33));
        assert_eq!(Clock::interval(true), Duration::from_millis(16));
    }

    #[test]
    fn every_trigger_is_a_beat_while_stopped() {
        let (mut s, start) = (state(), Instant::now());
        let mut clock = Clock::new(start);
        let turns = run(&mut clock, &mut s, start, Clock::BEAT, 2);
        assert_eq!(turns[0], [Step::Refresh, Step::Beat(0.033)]);
        assert_eq!(turns[1], [Step::Refresh, Step::Beat(0.033)]);
    }

    #[test]
    fn every_third_beat_is_slow_and_every_thirtieth_looks_at_the_devices() {
        let (mut s, start) = (state(), Instant::now());
        let mut clock = Clock::new(start);
        let turns = run(&mut clock, &mut s, start, Clock::BEAT, 60);
        for (i, steps) in turns.iter().enumerate() {
            let beat = i + 1;
            assert_eq!(steps.contains(&Step::Slow), beat % 3 == 0, "beat {beat}");
            assert_eq!(steps.contains(&Step::Audio), beat % 30 == 0, "beat {beat}");
        }
        // Audio before MIDI, both after the views' turns.
        let beat = Step::Beat(0.033);
        assert_eq!(
            turns[29],
            [Step::Refresh, beat, Step::Slow, Step::Audio, Step::Midi]
        );
    }

    #[test]
    fn while_playing_every_trigger_is_a_frame_and_every_second_one_a_beat() {
        let (mut s, start) = (state(), Instant::now());
        let mut clock = Clock::new(start);
        s.engine.play();
        let turns = run(&mut clock, &mut s, start, Clock::interval(true), 4);
        assert_eq!(turns[0], [Step::Frame]);
        assert_eq!(turns[1], [Step::Refresh, Step::Beat(0.032), Step::Frame]);
        assert_eq!(turns[2], [Step::Frame]);
        assert_eq!(turns[3], [Step::Refresh, Step::Beat(0.032), Step::Frame]);
    }

    #[test]
    fn the_beat_that_sees_playback_stop_draws_no_frame() {
        let (mut s, start) = (state(), Instant::now());
        let mut clock = Clock::new(start);
        s.engine.play();
        run(&mut clock, &mut s, start, Clock::interval(true), 2);
        s.engine.stop();
        // An odd trigger, but nothing plays: a beat again, and no frame.
        let steps = clock.trigger(&mut s, start + Duration::from_millis(48));
        assert_eq!(steps, [Step::Refresh, Step::Beat(0.016)]);
    }

    #[test]
    fn a_stall_counts_as_a_quarter_second_and_a_step_back_as_none() {
        let (mut s, start) = (state(), Instant::now() + Duration::from_secs(10));
        let mut clock = Clock::new(start);
        let late = clock.trigger(&mut s, start + Duration::from_secs(5));
        assert_eq!(seconds(&late), Some(0.25));
        let early = clock.trigger(&mut s, start);
        assert_eq!(seconds(&early), Some(0.0));
        // Counted from the trigger before, wherever that was.
        let next = clock.trigger(&mut s, start + Duration::from_millis(40));
        assert_eq!(seconds(&next), Some(0.04));
    }

    #[test]
    fn a_running_export_is_polled_after_the_refresh() {
        let (mut s, start) = (state(), Instant::now());
        let mut clock = Clock::new(start);
        let dir = tempfile::tempdir().unwrap();
        s.replace_document(crate::demo::build().unwrap());
        let request = Request {
            range: Range::Song,
            tail_seconds: 0.0,
            format: FORMATS[0],
            sample_rate: 48_000,
            dither: false,
        };
        s.start_export(dir.path().join("song"), &request).unwrap();
        let steps = clock.trigger(&mut s, start + Clock::BEAT);
        assert_eq!(steps[..2], [Step::Refresh, Step::Export]);
    }
}
