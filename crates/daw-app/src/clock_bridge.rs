//! `Clock`: the QML-facing side of the application's clock (see
//! [`daw_frontend::clock`]). `UiClock.qml` owns the timer that triggers it
//! and passes each step on to the object that shows it.

use std::pin::Pin;
use std::time::Instant;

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
        type Clock = super::ClockRust;

        /// Milliseconds the timer waits between triggers, by whether the
        /// transport is `playing`.
        #[qinvokable]
        fn interval(self: &Clock, playing: bool) -> i32;

        /// The timer fired: runs the state's beat if one is due, then
        /// emits the signals below for what is to be done after it, in
        /// their order.
        #[qinvokable]
        fn trigger(self: Pin<&mut Clock>);

        /// The state ran a beat: show the project, the transport and the
        /// plugin scan again.
        #[qsignal]
        fn refresh(self: Pin<&mut Clock>);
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
    }
}

pub struct ClockRust {
    clock: Clock,
}

impl Default for ClockRust {
    fn default() -> Self {
        Self {
            clock: Clock::new(Instant::now()),
        }
    }
}

impl qobject::Clock {
    fn interval(&self, playing: bool) -> i32 {
        i32::try_from(Clock::interval(playing).as_millis()).unwrap_or(i32::MAX)
    }

    fn trigger(mut self: Pin<&mut Self>) {
        let steps = {
            let mut rust = self.as_mut().rust_mut();
            state::with(|s| rust.clock.trigger(s, Instant::now()))
        };
        for step in steps {
            let this = self.as_mut();
            match step {
                Step::Refresh => this.refresh(),
                Step::Export => this.export_turn(),
                Step::Beat(seconds) => this.beat(seconds),
                Step::Slow => this.slow(),
                Step::Audio => this.audio_turn(),
                Step::Midi => this.midi_turn(),
                Step::Frame => this.frame(),
            }
        }
    }
}
