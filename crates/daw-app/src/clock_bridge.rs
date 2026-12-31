//! `Clock`: the QML-facing side of the application's clock (see
//! [`daw_frontend::clock`]). `UiClock.qml` owns the timer that triggers
//! it, asks it to show each change to the project, and passes each step on
//! to the object that shows it.

use std::pin::Pin;
use std::time::{Duration, Instant};

use cxx_qt::CxxQtType;

use daw_frontend::clock::{Clock, Step};
use daw_frontend::state;

#[cxx_qt::bridge]
pub mod qobject {
    #[auto_cxx_name]
    extern "RustQt" {
        #[qobject]
        #[qml_element]
        #[qml_singleton]
        /// Milliseconds the timer waits before the next trigger.
        #[qproperty(i32, interval)]
        type Clock = super::ClockRust;

        /// The timer fired: runs the state's beat if one is due, then
        /// emits the signals below for what is to be done after it, in
        /// their order.
        #[qinvokable]
        fn trigger(self: Pin<&mut Clock>);
        /// The project changed: emits the signals for showing it, in their
        /// order (`tracksTurn`, `transportTurn`, `arrangementTurn`,
        /// `viewsTurn`). Keeps no state, so it may be called while
        /// `trigger` is emitting.
        #[qinvokable]
        fn revise(self: Pin<&mut Clock>);

        /// The state ran a beat: show the project again.
        #[qsignal]
        fn project_turn(self: Pin<&mut Clock>);
        /// The transport follows: after the project on a beat, after the
        /// track list on a change (`revise`),
        #[qsignal]
        fn transport_turn(self: Pin<&mut Clock>);
        /// and on a beat the plugin scan.
        #[qsignal]
        fn plugins_turn(self: Pin<&mut Clock>);
        /// An export is running: poll it.
        #[qsignal]
        fn export_turn(self: Pin<&mut Clock>);
        /// A beat, `seconds` after the last one.
        #[qsignal]
        fn beat(self: Pin<&mut Clock>, seconds: f64);
        /// Every few beats, after `beat`.
        #[qsignal]
        fn slow(self: Pin<&mut Clock>);
        /// About once a second: look at the audio system again.
        #[qsignal]
        fn audio_turn(self: Pin<&mut Clock>);
        /// After `audioTurn`: look at the MIDI devices again.
        #[qsignal]
        fn midi_turn(self: Pin<&mut Clock>);
        /// The transport runs: draw the playhead.
        #[qsignal]
        fn frame(self: Pin<&mut Clock>);
        /// The project changed: the track list follows it.
        #[qsignal]
        fn tracks_turn(self: Pin<&mut Clock>);
        /// After the track list and the transport: the arrangement.
        #[qsignal]
        fn arrangement_turn(self: Pin<&mut Clock>);
        /// Last: the views lay out and draw again.
        #[qsignal]
        fn views_turn(self: Pin<&mut Clock>);
    }
}

pub struct ClockRust {
    clock: Clock,
    interval: i32,
}

fn millis(interval: Duration) -> i32 {
    i32::try_from(interval.as_millis()).unwrap_or(i32::MAX)
}

impl Default for ClockRust {
    fn default() -> Self {
        Self {
            clock: Clock::new(Instant::now()),
            interval: millis(Clock::BEAT),
        }
    }
}

impl qobject::Clock {
    fn trigger(mut self: Pin<&mut Self>) {
        let (steps, interval) = {
            let mut rust = self.as_mut().rust_mut();
            state::with(|s| {
                let steps = rust.clock.trigger(s, Instant::now());
                (steps, Clock::interval(s))
            })
        };
        self.as_mut().set_interval(millis(interval));
        self.take(steps);
    }

    fn revise(self: Pin<&mut Self>) {
        self.take(Clock::REVISION);
    }

    /// Emits the signal of each step, in order.
    fn take(mut self: Pin<&mut Self>, steps: impl IntoIterator<Item = Step>) {
        for step in steps {
            let this = self.as_mut();
            match step {
                Step::Project => this.project_turn(),
                Step::Transport => this.transport_turn(),
                Step::Plugins => this.plugins_turn(),
                Step::Export => this.export_turn(),
                Step::Beat(seconds) => this.beat(seconds),
                Step::Slow => this.slow(),
                Step::Audio => this.audio_turn(),
                Step::Midi => this.midi_turn(),
                Step::Frame => this.frame(),
                Step::Tracks => this.tracks_turn(),
                Step::Arrangement => this.arrangement_turn(),
                Step::Views => this.views_turn(),
            }
        }
    }
}
