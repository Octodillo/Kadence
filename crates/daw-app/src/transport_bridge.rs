//! `Transport`: the QML-facing playhead, playback and recording, tempo,
//! time signature and click, over [`daw_frontend::state`] (the Qt-free half is
//! [`daw_frontend::transport`]).
//!
//! Its properties follow the state when [`sync`](qobject::Transport::sync)
//! is called, which only the UI clock (`UiClock.qml`) does: on every beat
//! (the playhead moves) and on every revision of the project. Its own edits
//! emit `edited`, on which the clock moves the project's revision, and so
//! these properties too.

use std::pin::Pin;

use cxx_qt::CxxQtType;
use cxx_qt_lib::{QList, QString};

use crate::kconfig::KConfigStore;
use crate::qt_lists::list;
use daw_frontend::page::Page;
use daw_frontend::settings::{ClickSettings, SettingsStore};
use daw_frontend::state::{self, AppState};
use daw_frontend::transport::TransportMark;
use daw_model::TempoData;

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;
        include!("cxx-qt-lib/qlist.h");
        type QList_i32 = cxx_qt_lib::QList<i32>;
    }

    #[auto_cxx_name]
    extern "RustQt" {
        #[qobject]
        #[qml_element]
        #[qml_singleton]
        #[qproperty(bool, playing)]
        /// Takes are being recorded.
        #[qproperty(bool, recording)]
        #[qproperty(bool, looping)]
        /// Bar.beat of the playhead, like "12.3".
        #[qproperty(QString, position_text)]
        /// Minutes:seconds of the playhead.
        #[qproperty(QString, time_text)]
        /// The tempo in effect at the playhead, in beats per minute.
        #[qproperty(f64, bpm)]
        /// The time signature in effect at the playhead.
        #[qproperty(i32, meter_numerator)]
        #[qproperty(i32, meter_denominator)]
        /// The slowest and the fastest tempo on offer; `setTempo` holds a
        /// tempo to them.
        #[qproperty(f64, min_bpm, READ = min_bpm, CONSTANT)]
        #[qproperty(f64, max_bpm, READ = max_bpm, CONSTANT)]
        /// The fewest and the most beats a bar may have.
        #[qproperty(i32, min_meter_numerator, READ = min_meter_numerator, CONSTANT)]
        #[qproperty(i32, max_meter_numerator, READ = max_meter_numerator, CONSTANT)]
        /// The beat note values on offer, smallest number first.
        #[qproperty(QList_i32, meter_denominators, READ = meter_denominators, CONSTANT)]
        /// The click sounds while playing.
        #[qproperty(bool, metronome)]
        /// The click's level in dB.
        #[qproperty(f64, metronome_volume)]
        /// Bars counted in before recording, 0 for none.
        #[qproperty(i32, count_in_bars)]
        /// A count-in is under way.
        #[qproperty(bool, counting_in)]
        type Transport = super::TransportRust;

        fn min_bpm(self: &Transport) -> f64;
        fn max_bpm(self: &Transport) -> f64;
        fn min_meter_numerator(self: &Transport) -> i32;
        fn max_meter_numerator(self: &Transport) -> i32;
        fn meter_denominators(self: &Transport) -> QList_i32;

        /// Copies the state into the properties if the project or the
        /// playhead moved since the last time. Called by the UI's clock
        /// (`UiClock.qml`).
        #[qinvokable]
        fn sync(self: Pin<&mut Transport>);

        #[qinvokable]
        fn toggle_play(self: Pin<&mut Transport>);
        /// Stops playback; effects and instruments ring out.
        #[qinvokable]
        fn stop(self: Pin<&mut Transport>);
        /// Stops playback and recording and cuts off everything still
        /// sounding: effect tails, held voices, plugins.
        #[qinvokable]
        fn stop_all_sound(self: Pin<&mut Transport>);
        /// Starts recording every armed track (with none armed, notes on the
        /// selected instrument track, else the one the Edit page shows or
        /// the first),
        /// or stops and keeps the takes.
        #[qinvokable]
        fn toggle_record(self: Pin<&mut Transport>);
        #[qinvokable]
        fn go_to_start(self: Pin<&mut Transport>);
        /// Moves the playhead to the end of the song: of its last clip or note.
        #[qinvokable]
        fn go_to_end(self: Pin<&mut Transport>);
        /// Moves the playhead back to the start of its bar, or from there
        /// to the bar before.
        #[qinvokable]
        fn previous_bar(self: Pin<&mut Transport>);
        /// Moves the playhead to the next bar line.
        #[qinvokable]
        fn next_bar(self: Pin<&mut Transport>);
        /// Turns looping on (over the selection, or the four bars from the
        /// playhead) or off. The selection is the note editor's time range
        /// with `in_notes`, for the Edit page, and else the selected clips.
        #[qinvokable]
        fn toggle_loop(self: Pin<&mut Transport>, in_notes: bool);
        /// Sets the tempo at the playhead. Calls in a row are one undo step.
        #[qinvokable]
        fn set_tempo(self: Pin<&mut Transport>, bpm: f64);
        /// A tap of the tap-tempo button: from the second tap on, sets the
        /// tempo to the one tapped.
        #[qinvokable]
        fn tap(self: Pin<&mut Transport>);
        /// Sets the time signature at the playhead; the denominator is
        /// rounded down to a power of two.
        #[qinvokable]
        fn set_time_signature(self: Pin<&mut Transport>, numerator: i32, denominator: i32);
        #[qinvokable]
        fn set_metronome_enabled(self: Pin<&mut Transport>, enabled: bool);
        /// Saves the setting only when `save`, so a slider can save once it
        /// is let go.
        #[qinvokable]
        fn set_metronome_level(self: Pin<&mut Transport>, volume_db: f64, save: bool);
        #[qinvokable]
        fn set_count_in(self: Pin<&mut Transport>, bars: i32);

        /// One of the calls above changed the state: the project shows it
        /// now (see `UiClock.qml`).
        #[qsignal]
        fn edited(self: Pin<&mut Transport>);
    }

    impl cxx_qt::Initialize for Transport {}
}

#[derive(Default)]
pub struct TransportRust {
    playing: bool,
    recording: bool,
    looping: bool,
    position_text: QString,
    time_text: QString,
    bpm: f64,
    meter_numerator: i32,
    meter_denominator: i32,
    metronome: bool,
    metronome_volume: f64,
    count_in_bars: i32,
    counting_in: bool,
    /// What the properties were last copied at.
    seen: Option<TransportMark>,
}

impl cxx_qt::Initialize for qobject::Transport {
    fn initialize(self: Pin<&mut Self>) {
        // The state took the saved click when it was created.
        self.sync();
    }
}

impl qobject::Transport {
    fn min_bpm(&self) -> f64 {
        TempoData::MIN_BPM
    }

    fn max_bpm(&self) -> f64 {
        TempoData::MAX_BPM
    }

    fn min_meter_numerator(&self) -> i32 {
        i32::from(TempoData::MIN_NUMERATOR)
    }

    fn max_meter_numerator(&self) -> i32 {
        i32::from(TempoData::MAX_NUMERATOR)
    }

    fn meter_denominators(&self) -> QList<i32> {
        list(TempoData::denominators().map(i32::from))
    }

    fn sync(mut self: Pin<&mut Self>) {
        let seen = self.seen;
        let Some((at, shown)) = state::with(|s| s.transport_view(seen)) else {
            return;
        };
        self.as_mut().rust_mut().seen = Some(at);
        let (bpm, numerator, denominator) = shown.tempo;
        let mut this = self.as_mut();
        this.as_mut().set_playing(shown.playing);
        this.as_mut().set_recording(shown.recording);
        this.as_mut().set_looping(shown.looping);
        this.as_mut()
            .set_position_text(QString::from(shown.position.as_str()));
        this.as_mut()
            .set_time_text(QString::from(shown.time.as_str()));
        this.as_mut().set_bpm(bpm);
        this.as_mut().set_meter_numerator(i32::from(numerator));
        this.as_mut().set_meter_denominator(i32::from(denominator));
        this.as_mut().set_metronome(shown.click.metronome.enabled);
        this.as_mut()
            .set_metronome_volume(shown.click.metronome.volume_db);
        this.as_mut()
            .set_count_in_bars(i32::try_from(shown.click.count_in_bars).unwrap_or(0));
        this.set_counting_in(shown.counting_in);
    }

    /// Runs `f` on the state as an edit and says so. The properties here
    /// follow with everything else's, through the project's revision (see
    /// `UiClock.qml`), so QML sees them all change together.
    fn edit(self: Pin<&mut Self>, f: impl FnOnce(&mut AppState)) {
        state::with(|s| s.edit(f));
        self.edited();
    }

    fn toggle_play(self: Pin<&mut Self>) {
        self.edit(AppState::toggle_play);
    }

    fn stop(self: Pin<&mut Self>) {
        self.edit(AppState::stop_transport);
    }

    fn stop_all_sound(self: Pin<&mut Self>) {
        self.edit(AppState::stop_all_sound);
    }

    fn toggle_record(self: Pin<&mut Self>) {
        self.edit(AppState::toggle_record);
    }

    fn go_to_start(self: Pin<&mut Self>) {
        self.edit(AppState::go_to_start);
    }

    fn go_to_end(self: Pin<&mut Self>) {
        self.edit(AppState::go_to_end);
    }

    fn previous_bar(self: Pin<&mut Self>) {
        self.edit(AppState::previous_bar);
    }

    fn next_bar(self: Pin<&mut Self>) {
        self.edit(AppState::next_bar);
    }

    fn toggle_loop(self: Pin<&mut Self>, in_notes: bool) {
        let page = if in_notes { Page::Notes } else { Page::Arrange };
        self.edit(|s| s.toggle_loop(page));
    }

    fn tap(self: Pin<&mut Self>) {
        if state::with(|s| s.tap_tempo(std::time::Instant::now())) {
            self.edited();
        }
    }

    fn set_tempo(self: Pin<&mut Self>, bpm: f64) {
        self.edit(|s| s.choose_bpm(bpm));
    }

    fn set_time_signature(self: Pin<&mut Self>, numerator: i32, denominator: i32) {
        let to_u8 = |n: i32| u8::try_from(n.clamp(0, 255)).unwrap_or(0);
        self.edit(|s| s.choose_meter(to_u8(numerator), to_u8(denominator)));
    }

    /// Changes the click settings with `f` and applies them, saving them
    /// when `save`.
    fn change_click(self: Pin<&mut Self>, save: bool, f: impl FnOnce(&mut ClickSettings)) {
        self.edit(|s| {
            let mut store = KConfigStore;
            s.change_click(save.then_some(&mut store as &mut dyn SettingsStore), f);
        });
    }

    fn set_metronome_enabled(self: Pin<&mut Self>, enabled: bool) {
        self.change_click(true, |c| c.metronome.enabled = enabled);
    }

    fn set_metronome_level(self: Pin<&mut Self>, volume_db: f64, save: bool) {
        self.change_click(save, |c| c.metronome.volume_db = volume_db);
    }

    fn set_count_in(self: Pin<&mut Self>, bars: i32) {
        self.change_click(true, |c| {
            c.count_in_bars = u32::try_from(bars).unwrap_or(0);
        });
    }
}
