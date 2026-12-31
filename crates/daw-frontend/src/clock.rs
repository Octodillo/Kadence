//! The application's one clock: what is polled, how often and in which
//! order.
//!
//! A front end keeps a timer of its toolkit's and calls [`Clock::trigger`]
//! when it fires, which runs the state's beat ([`AppState::tick`]) and
//! returns the [`Step`]s the front end takes after it, in order. A step
//! names one thing the front end shows or polls; the clock decides when
//! and in which order, so every front end polls alike. The timer then
//! waits [`Clock::interval`].
//!
//! The clock also says in which order a change to the project is shown,
//! whenever it comes: [`Clock::REVISION`].

use std::time::{Duration, Instant};

use crate::state::AppState;

/// One thing a front end does on a trigger of its timer, after the state
/// has run its beat, or to show a change to the project.
/// [`Clock::trigger`] and [`Clock::REVISION`] give them in the order to
/// take them in.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Step {
    /// The state ran a beat: show the project again.
    Project,
    /// The transport follows: after the project on a beat (the playhead
    /// moved), after the track list on a change,
    Transport,
    /// and on a beat the plugin scan.
    Plugins,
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
    /// The project changed: the track list follows it.
    Tracks,
    /// After the track list and the transport: the arrangement's rows,
    /// lanes and selection follow the project.
    Arrangement,
    /// Last: every view lays out and draws again, against what the steps
    /// before it brought up to date.
    Views,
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
    /// The timer's wait while the transport runs: half a beat, in whole
    /// milliseconds.
    pub const FRAME: Duration = Duration::from_millis(16);
    /// How many beats make a [`Step::Slow`].
    pub const SLOW_BEATS: u64 = 3;
    /// How many beats pass between looks at the audio and MIDI devices.
    pub const DEVICE_BEATS: u64 = 30;
    /// The longest time a beat says has passed, so that meters do not leap
    /// after a stall.
    pub const LONGEST_BEAT: Duration = Duration::from_millis(250);
    /// How a change to the project is shown, whoever made it and whenever
    /// (a front end takes these steps when the project's or the lanes'
    /// revision moves): what views lay out against comes first, the track
    /// list before the arrangement that counts its rows, and the views
    /// last.
    pub const REVISION: [Step; 4] = [
        Step::Tracks,
        Step::Transport,
        Step::Arrangement,
        Step::Views,
    ];

    /// A clock whose first beat is counted from `now`.
    pub fn new(now: Instant) -> Self {
        Self {
            triggers: 0,
            beats: 0,
            last_beat: now,
        }
    }

    /// How long the front end's timer waits before the next trigger: a
    /// [`BEAT`](Self::BEAT), or a [`FRAME`](Self::FRAME) while the
    /// transport runs, for [`Step::Frame`]. Read it after each
    /// [`trigger`](Self::trigger).
    pub fn interval(s: &AppState) -> Duration {
        if s.engine.is_playing() {
            Self::FRAME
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
            steps.extend([Step::Project, Step::Transport, Step::Plugins]);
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

    /// What every beat starts with.
    const REFRESH: [Step; 3] = [Step::Project, Step::Transport, Step::Plugins];

    fn state() -> AppState {
        AppState::with_engine(Box::new(StubEngine::default()))
    }

    /// A beat's steps: the refresh, then `rest`.
    fn beat(rest: &[Step]) -> Vec<Step> {
        [&REFRESH, rest].concat()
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
    fn a_change_shows_in_the_tracks_the_transport_the_arrangement_then_the_views() {
        assert_eq!(
            Clock::REVISION,
            [
                Step::Tracks,
                Step::Transport,
                Step::Arrangement,
                Step::Views
            ]
        );
    }

    #[test]
    fn the_timer_waits_a_beat_or_half_of_one_while_playing() {
        let mut s = state();
        assert_eq!(Clock::interval(&s), Duration::from_millis(33));
        s.engine.play();
        assert_eq!(Clock::interval(&s), Duration::from_millis(16));
        assert_eq!(Clock::FRAME.as_millis(), Clock::BEAT.as_millis() / 2);
    }

    #[test]
    fn every_trigger_is_a_beat_while_stopped() {
        let (mut s, start) = (state(), Instant::now());
        let mut clock = Clock::new(start);
        let turns = run(&mut clock, &mut s, start, Clock::BEAT, 2);
        assert_eq!(turns[0], beat(&[Step::Beat(0.033)]));
        assert_eq!(turns[1], beat(&[Step::Beat(0.033)]));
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
            assert_eq!(steps.contains(&Step::Midi), beat % 30 == 0, "beat {beat}");
        }
        // Audio before MIDI, both after the views' turns.
        assert_eq!(
            turns[29],
            beat(&[Step::Beat(0.033), Step::Slow, Step::Audio, Step::Midi])
        );
    }

    #[test]
    fn while_playing_every_trigger_is_a_frame_and_every_second_one_a_beat() {
        let (mut s, start) = (state(), Instant::now());
        let mut clock = Clock::new(start);
        s.engine.play();
        let turns = run(&mut clock, &mut s, start, Clock::FRAME, 4);
        assert_eq!(turns[0], [Step::Frame]);
        assert_eq!(turns[1], beat(&[Step::Beat(0.032), Step::Frame]));
        assert_eq!(turns[2], [Step::Frame]);
        assert_eq!(turns[3], beat(&[Step::Beat(0.032), Step::Frame]));
    }

    #[test]
    fn the_beat_that_sees_playback_stop_draws_no_frame() {
        let (mut s, start) = (state(), Instant::now());
        let mut clock = Clock::new(start);
        s.engine.play();
        run(&mut clock, &mut s, start, Clock::FRAME, 2);
        s.engine.stop();
        // An odd trigger, but nothing plays: a beat again, and no frame.
        let steps = clock.trigger(&mut s, start + Duration::from_millis(48));
        assert_eq!(steps, beat(&[Step::Beat(0.016)]));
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
        assert_eq!(steps[..4], beat(&[Step::Export]));
    }

    /// The state's own beat ends a take once playback has stopped.
    #[test]
    fn a_beat_runs_the_states_beat_and_a_frame_alone_does_not() {
        use crate::state::tests::{arm_audio_track, record_a_moment};
        let (mut s, start) = (state(), Instant::now());
        let mut clock = Clock::new(start);
        arm_audio_track(&mut s);
        record_a_moment(&mut s);
        assert!(s.engine.is_playing());
        // The first trigger while playing is a frame alone.
        assert_eq!(clock.trigger(&mut s, start + Clock::FRAME), [Step::Frame]);
        s.engine.stop();
        assert!(s.is_recording());
        clock.trigger(&mut s, start + Clock::FRAME * 2);
        assert!(!s.is_recording());
    }
}
