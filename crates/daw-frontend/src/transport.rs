//! The transport over [`AppState`]: what a transport bar shows
//! ([`TransportView`]), play, stop, record and loop, moving the playhead
//! (to the start, the end, bar by bar), and tempo, time signature,
//! metronome and count-in.

use std::time::{Duration, Instant};

use daw_core::time::{Meter, PPQ, TickTime};
use daw_model::ModelError;
use daw_model::commands::{SetTempo, SetTimeSignature};

use crate::page::Page;
use crate::settings::{self, ClickSettings, SettingsStore};
use crate::state::AppState;

/// Tempo changes closer together than this, with nothing in between, are
/// one gesture (a drag, a scroll, typing) and one undo step.
const TEMPO_GESTURE: Duration = Duration::from_secs(2);

/// Tap tempo: the tempo is the average of the gaps between recent taps.
#[derive(Debug, Default)]
pub(crate) struct TapTempo {
    /// The taps that count, oldest first.
    taps: Vec<Instant>,
}

impl TapTempo {
    /// A pause this long starts over: the gap of the slowest tempo there
    /// is, 20 bpm.
    const LONGEST_GAP: Duration = Duration::from_secs(3);
    /// How many taps are averaged.
    const TAPS: usize = 8;

    /// A tap at `now`. Returns the tempo tapped so far, to a tenth of a
    /// beat per minute, from the second tap on.
    fn tap(&mut self, now: Instant) -> Option<f64> {
        self.taps
            .retain(|&t| now.saturating_duration_since(t) < Self::LONGEST_GAP);
        self.taps.push(now);
        let extra = self.taps.len().saturating_sub(Self::TAPS);
        self.taps.drain(..extra);
        let span = now.saturating_duration_since(*self.taps.first()?);
        let gaps = self.taps.len() - 1;
        if gaps == 0 || span.is_zero() {
            return None;
        }
        let gap = span.as_secs_f64() / gaps as f64;
        Some((60.0 / gap * 10.0).round() / 10.0)
    }
}

/// The transport as a front end shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct TransportView {
    pub playing: bool,
    pub recording: bool,
    pub looping: bool,
    /// The playhead as "bar.beat", both from 1.
    pub position: String,
    /// The playhead as "m:ss.s".
    pub time: String,
    /// The tempo and time signature at the playhead: see
    /// [`AppState::tempo_at_playhead`].
    pub tempo: (f64, u8, u8),
    pub click: ClickSettings,
    pub counting_in: bool,
}

/// What a [`TransportView`] was read at. It needs reading again when this
/// has changed: the view revision moved, the playhead moved, or playback
/// or a count-in started or ended (both can happen with the playhead
/// standing still).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TransportMark {
    view_revision: u64,
    playhead: TickTime,
    playing: bool,
    counting_in: bool,
}

/// A position as "bar.beat", from a bar and a beat in it counted from 0.
fn position_text(bar: i64, beat: i64) -> String {
    format!("{}.{}", bar + 1, beat + 1)
}

/// A time in seconds as "m:ss.s".
fn time_text(seconds: f64) -> String {
    // Rounded before the minutes are split off, or 59.97 reads "0:60.0".
    let tenths = (seconds.max(0.0) * 10.0).round() as i64;
    format!("{}:{:02}.{}", tenths / 600, tenths % 600 / 10, tenths % 10)
}

/// The bar line a step back from `at` goes to: the start of its bar, or
/// from there the bar before; never before the start. While `playing`,
/// the first beat of a bar still counts as its start, or the playhead
/// would have left the bar line before a second press could step further
/// back.
fn bar_line_before(meter: &Meter, at: TickTime, playing: bool) -> TickTime {
    let bar = meter.bar_at(at);
    let grace = if playing { bar.beat_ticks() } else { 0 };
    let line = if at.0 - bar.start.0 > grace {
        bar.start
    } else {
        meter.bar_start(bar.index - 1)
    };
    line.max(TickTime(0))
}

impl AppState {
    /// The transport for showing, unless it stands as it did at `seen`,
    /// with the mark to pass next time.
    pub fn transport_view(
        &self,
        seen: Option<TransportMark>,
    ) -> Option<(TransportMark, TransportView)> {
        // Where the audio thread last reported it, as the bars and beats
        // below are: a move shows when it has happened, and marks the
        // view to be read again then.
        let playhead = self.engine.session().map_or(TickTime(0), |s| s.position());
        let mark = TransportMark {
            view_revision: self.view_revision,
            playhead,
            playing: self.engine.is_playing(),
            counting_in: self.is_counting_in(),
        };
        if seen == Some(mark) {
            return None;
        }
        // Bars and beats as the engine counts them (what the metronome
        // clicks), else from the document.
        let (bar, beat) = match self.engine.session() {
            Some(x) => {
                let m = x.music();
                (m.bar, m.bar_beat().floor() as i64)
            }
            None => {
                let bb = self.arrange.meter(self.doc.project()).bar_beat(playhead);
                (bb.bar, bb.beat)
            }
        };
        let seconds = self.engine.session().map_or(0.0, |x| {
            x.ticks_to_samples(playhead).0 as f64 / x.sample_rate()
        });
        let view = TransportView {
            playing: mark.playing,
            recording: self.is_recording(),
            looping: self.loop_range().is_some(),
            position: position_text(bar, beat),
            time: time_text(seconds),
            tempo: self.tempo_at_playhead(),
            click: self.click(),
            counting_in: mark.counting_in,
        };
        Some((mark, view))
    }

    /// Play or stop; while recording, ends the take.
    pub fn toggle_play(&mut self) {
        if self.is_recording() {
            self.stop_recording();
        } else if self.engine.is_playing() {
            self.stop_playback();
        } else {
            self.play_from = Some(self.playhead());
            self.engine.play();
        }
    }

    /// Stops, ending a take; what sounds rings out.
    pub fn stop_transport(&mut self) {
        self.stop_recording();
        self.stop_playback();
    }

    /// Stops, ending a take, and cuts off everything still sounding (see
    /// [`silence`](Self::silence)).
    pub fn stop_all_sound(&mut self) {
        self.stop_recording();
        self.silence();
    }

    /// Stops the transport. With
    /// [`return_on_stop`](crate::settings::GeneralSettings::return_on_stop),
    /// playback that was running leaves the playhead where it started, or
    /// where a take started or the user put it meanwhile, in view on both
    /// pages, ready for the next take.
    pub(crate) fn stop_playback(&mut self) {
        let back = self
            .play_from
            .take()
            .filter(|_| self.general.return_on_stop && self.engine.is_playing());
        self.engine.stop();
        if let Some(start) = back {
            self.go_to(start);
        }
    }

    /// Starts a take on the armed tracks, or ends the one running. A take
    /// that cannot start says why in the status line.
    pub fn toggle_record(&mut self) {
        if self.is_recording() {
            self.stop_recording();
        } else if let Err(e) = self.start_recording() {
            self.report(e);
        }
    }

    /// Moves the playhead to `t`, as the user asked: playback that is
    /// running returns there when it stops (see
    /// [`stop_playback`](Self::stop_playback)).
    pub fn locate(&mut self, t: TickTime) {
        if let Some(session) = self.engine.session_mut() {
            let _ = session.locate(t);
        }
        if let Some(from) = &mut self.play_from {
            *from = t;
        }
    }

    /// Moves the playhead to `t` and scrolls each view that doesn't show
    /// it there, the Edit page's as well as the Arrange page's. The views
    /// stay while the pointer is held down in one; the front ends end a
    /// drag before a command ([`AppState::edit`]).
    fn go_to(&mut self, t: TickTime) {
        self.locate(t);
        self.follow_in_views(t);
    }

    /// Moves the playhead, and both views, to the start.
    pub fn go_to_start(&mut self) {
        self.locate(TickTime(0));
        self.scroll_views_to_start();
    }

    /// Moves the playhead to the end of the song: of its last clip or note.
    pub fn go_to_end(&mut self) {
        self.go_to(self.doc.content_end());
    }

    /// Moves the playhead to the next bar line. While playing, a second
    /// press within the audio block of the first still starts from where
    /// the audio thread last was, and so goes to the same line.
    pub fn next_bar(&mut self) {
        let meter = self.arrange.meter(self.doc.project());
        let bar = meter.bar_at(self.playhead());
        self.go_to(meter.bar_start(bar.index + 1));
    }

    /// Moves the playhead back a bar line (see [`bar_line_before`]).
    pub fn previous_bar(&mut self) {
        let meter = self.arrange.meter(self.doc.project());
        let to = bar_line_before(&meter, self.playhead(), self.engine.is_playing());
        self.go_to(to);
    }

    /// Ends the loop, or loops what is selected on the page the user is
    /// on (a time range, or else on the Arrange page the selected clips),
    /// or four bars from the playhead when nothing is selected there or
    /// the selection is too short to loop.
    pub fn toggle_loop(&mut self, page: Page) {
        let playhead = self.playhead();
        let p = self.doc.project();
        let looping = self.loop_range().is_some();
        let selected = match page {
            Page::Notes => self.piano.time_range(),
            Page::Arrange => self.arrange.time_range().or_else(|| {
                let clips = p.tracks.iter().flat_map(|t| t.clips.iter());
                let selected = clips.filter(|c| self.arrange.selection.contains(&c.id));
                let (lo, hi) = selected.fold((i64::MAX, i64::MIN), |(lo, hi), c| {
                    (lo.min(c.start.0), hi.max(c.start.0 + c.length.0))
                });
                (lo < hi).then_some((TickTime(lo), TickTime(hi)))
            }),
        };
        let bar = self.arrange.meter(p).bar_at(playhead);
        let bars = (bar.start, TickTime(bar.start.0 + 4 * bar.len.max(PPQ)));
        let Some(session) = self.engine.session_mut() else {
            return;
        };
        if looping {
            let _ = session.set_loop(None);
            return;
        }
        if let Some(range) = selected {
            let _ = session.set_loop(Some(range));
        }
        if session.loop_range().is_none() {
            let _ = session.set_loop(Some(bars));
        }
    }

    /// Changes the click settings with `f` and applies them; with a
    /// `store`, saves them there too.
    pub fn change_click(
        &mut self,
        store: Option<&mut dyn SettingsStore>,
        f: impl FnOnce(&mut ClickSettings),
    ) {
        let mut click = self.click();
        f(&mut click);
        self.set_click(click);
        if let Some(store) = store {
            settings::save_click_settings(store, &self.click());
        }
    }

    /// A tap of a tap-tempo button at `now`. From the second tap on, sets
    /// the tempo at the playhead to the one tapped, as an edit like
    /// [`set_bpm`](Self::set_bpm) (a tempo that cannot be set says why in
    /// the status line). Returns whether it made that edit; a first tap
    /// changes nothing.
    pub fn tap_tempo(&mut self, now: Instant) -> bool {
        let Some(bpm) = self.taps.tap(now) else {
            return false;
        };
        self.edit(|s| s.choose_bpm(bpm));
        true
    }

    /// The tempo and time signature in effect at the playhead, as
    /// (bpm, numerator, denominator).
    pub fn tempo_at_playhead(&self) -> (f64, u8, u8) {
        let at = self.playhead();
        let tempo = &self.doc.project().tempo;
        let (numerator, denominator) = tempo.meter_at(at);
        (tempo.bpm_at(at), numerator, denominator)
    }

    /// Sets the tempo in effect at the playhead. Changes in a row (see
    /// `TEMPO_GESTURE`) are one undo step.
    pub fn set_bpm(&mut self, bpm: f64) -> Result<(), ModelError> {
        let tempo = self.doc.project().tempo.with_bpm_at(self.playhead(), bpm);
        if tempo == self.doc.project().tempo {
            return Ok(());
        }
        // Merge into the last tempo change only while the document is where
        // it left it (the history top is that change) and it was moments ago.
        let in_a_row = self
            .tempo_edit
            .is_some_and(|(rev, at)| rev == self.doc.revision() && at.elapsed() < TEMPO_GESTURE);
        if !in_a_row {
            self.doc.seal();
        }
        self.doc.execute(SetTempo { tempo })?;
        self.tempo_edit = Some((self.doc.revision(), Instant::now()));
        Ok(())
    }

    /// Sets the time signature in effect at the playhead, as its own undo
    /// step.
    pub fn set_meter(&mut self, numerator: u8, denominator: u8) -> Result<(), ModelError> {
        let tempo = self
            .doc
            .project()
            .tempo
            .with_meter_at(self.playhead(), numerator, denominator);
        if tempo == self.doc.project().tempo {
            return Ok(());
        }
        self.doc.seal();
        let result = self.doc.execute(SetTimeSignature { tempo }).map(drop);
        self.doc.seal();
        self.tempo_edit = None;
        result
    }

    /// [`set_bpm`](Self::set_bpm) for a tempo the user chose: it is held
    /// to the model's limits, and should the document refuse the edit all
    /// the same, the status line says why.
    pub fn choose_bpm(&mut self, bpm: f64) {
        if let Err(e) = self.set_bpm(bpm) {
            self.report(e.into());
        }
    }

    /// [`set_meter`](Self::set_meter) for a time signature the user
    /// chose, as [`choose_bpm`](Self::choose_bpm) for a tempo.
    pub fn choose_meter(&mut self, numerator: u8, denominator: u8) {
        if let Err(e) = self.set_meter(numerator, denominator) {
            self.report(e.into());
        }
    }

    pub fn click(&self) -> ClickSettings {
        self.click
    }

    /// Changes the click; the engine hears it at once.
    pub fn set_click(&mut self, click: ClickSettings) {
        self.click = click.clamped();
        self.apply_click();
    }

    /// Gives the session the click settings, if it doesn't have them (a
    /// restarted engine starts with the defaults).
    pub fn apply_click(&mut self) {
        let metronome = self.click.metronome;
        if let Some(session) = self.engine.session_mut()
            && session.metronome() != metronome
            && let Err(e) = session.set_metronome(metronome)
        {
            self.report(crate::message::Message::Playback(e));
        }
    }

    /// Stops the transport and cuts off everything still sounding:
    /// effect tails, held voices, plugins. A plain stop lets them ring out.
    pub fn silence(&mut self) {
        self.stop_playback();
        if let Some(session) = self.engine.session_mut()
            && let Err(e) = session.silence()
        {
            self.report(crate::message::Message::Playback(e));
        }
    }

    /// Whether the transport is counting in before recording.
    pub fn is_counting_in(&self) -> bool {
        self.engine
            .session()
            .is_some_and(daw_session::Session::is_counting_in)
    }

    /// Starts playback for a take: after the count-in, when one is set.
    /// Stop returns to where the take starts, also when playback was
    /// running already.
    pub(crate) fn play_for_recording(&mut self) {
        self.play_from = Some(self.playhead());
        let bars = self.click.count_in_bars;
        match self.engine.session_mut() {
            Some(session) if bars > 0 => {
                let _ = session.play_with_count_in(bars);
            }
            _ => self.engine.play(),
        }
    }
}

#[cfg(test)]
mod tests {
    use daw_core::time::{PPQ, TickTime};
    use daw_model::{Document, Project, Track, TrackKind};
    use daw_session::MetronomeSettings;

    use super::*;
    use crate::engine::StubEngine;

    fn state() -> AppState {
        AppState::with_engine(Box::new(StubEngine::default()))
    }

    /// Taps at these milliseconds after a start, and what each gave.
    fn tap_at(millis: &[u64]) -> Vec<Option<f64>> {
        let (mut taps, start) = (TapTempo::default(), Instant::now());
        millis
            .iter()
            .map(|&ms| taps.tap(start + Duration::from_millis(ms)))
            .collect()
    }

    #[test]
    fn a_chosen_tempo_and_meter_are_set_within_the_models_limits() {
        use daw_model::TempoData;
        let mut s = state();
        s.choose_bpm(121.0);
        s.choose_meter(3, 4);
        assert_eq!(s.tempo_at_playhead(), (121.0, 3, 4));
        s.choose_bpm(0.0);
        s.choose_meter(200, 3);
        let held = (TempoData::MIN_BPM, TempoData::MAX_NUMERATOR, 2);
        assert_eq!(s.tempo_at_playhead(), held);
        assert_eq!(s.status, None, "held to the limits, not refused");
    }

    #[test]
    fn taps_give_the_tempo_from_the_second_on() {
        assert_eq!(tap_at(&[0, 500, 1000]), [None, Some(120.0), Some(120.0)]);
        // The average of the gaps, to a tenth.
        assert_eq!(tap_at(&[0, 500, 900])[2], Some(133.3));
        assert_eq!(tap_at(&[0, 0]), [None, None]);
    }

    #[test]
    fn a_pause_of_three_seconds_starts_the_taps_over() {
        assert_eq!(tap_at(&[0, 500, 3500, 4000])[2..], [None, Some(120.0)]);
        // Just short of it, the slow tap counts.
        assert_eq!(tap_at(&[0, 2999])[1], Some(20.0));
        // Each tap is weighed against now, not the tap before: the first
        // has left by the third.
        assert_eq!(tap_at(&[0, 2000, 4000])[2], Some(30.0));
    }

    #[test]
    fn only_the_last_eight_taps_count() {
        // Eight taps 300 ms apart, then one 100 ms later: the first tap
        // has left, or the tempo would be 218.2.
        let mut at: Vec<u64> = (0..8).map(|i| i * 300).collect();
        at.push(2200);
        let tempos = tap_at(&at);
        assert_eq!(tempos[7], Some(200.0));
        assert_eq!(tempos[8], Some(221.1));
    }

    #[test]
    fn the_second_tap_sets_the_tempo_and_the_first_changes_nothing() {
        let (mut s, start) = (state(), Instant::now());
        let revision = s.view_revision;
        assert!(!s.tap_tempo(start));
        assert_eq!(s.view_revision, revision);
        assert_eq!(s.tempo_at_playhead().0, 120.0);

        assert!(s.tap_tempo(start + Duration::from_millis(400)));
        assert_eq!(s.tempo_at_playhead().0, 150.0);
        assert!(s.view_revision > revision);
    }

    #[test]
    fn positions_count_from_one_and_times_keep_a_tenth() {
        assert_eq!(position_text(0, 0), "1.1");
        assert_eq!(position_text(2, 3), "3.4");
        assert_eq!(time_text(0.0), "0:00.0");
        assert_eq!(time_text(65.5), "1:05.5");
        assert_eq!(time_text(600.0), "10:00.0");
        // The tenth is rounded before the minutes are split off.
        assert_eq!(time_text(59.94), "0:59.9");
        assert_eq!(time_text(59.97), "1:00.0");
        assert_eq!(time_text(119.99), "2:00.0");
        assert_eq!(time_text(-0.5), "0:00.0");
    }

    /// A project with one instrument whose only note ends at `beat`.
    fn with_a_note_ending_at(s: &mut AppState, beat: i64) {
        let mut doc = Document::new(Project::new("t"));
        let mut track = Track::new(TrackKind::Instrument, "keys");
        let note = daw_model::Note::new(TickTime((beat - 1) * PPQ), TickTime(PPQ), 60, 0.8);
        track.notes = vec![note].into();
        doc.execute(daw_model::commands::AddTrack::new(0, track))
            .unwrap();
        s.replace_document(doc);
    }

    /// The Edit page's roll has its own zoom: a place the arrange view
    /// shows without scrolling can be far outside it.
    #[test]
    fn a_key_that_moves_the_playhead_shows_it_on_the_edit_page_too() {
        // Zoomed in further on the one page, then on the other.
        for (arrange, piano) in [(20.0, 80.0), (80.0, 20.0)] {
            let mut s = state();
            with_a_note_ending_at(&mut s, 32);
            s.arrange.resize(s.doc.project(), 800.0, 400.0);
            s.piano.resize(800.0, 400.0);
            s.arrange.view.px_per_beat = arrange;
            s.piano.view.px_per_beat = piano;
            s.share_position();
            s.sync_piano();
            let shown = |s: &mut AppState, after: &str| {
                // What a front end does before it draws either view.
                s.share_position();
                let at = s.playhead();
                let x = |view: &daw_arrange::TimelineView| view.tick_to_x(at);
                let at = (x(&s.arrange.view), x(&s.piano.view));
                let in_view = |x: f64| (0.0..=800.0).contains(&x);
                assert!(in_view(at.0) && in_view(at.1), "after {after}: {at:?}");
            };

            s.go_to_end();
            assert_eq!(s.playhead(), TickTime(32 * PPQ));
            shown(&mut s, "Go to End");
            for _ in 0..6 {
                s.previous_bar();
            }
            shown(&mut s, "Previous Bar");
            for _ in 0..6 {
                s.next_bar();
            }
            shown(&mut s, "Next Bar");
            s.go_to_start();
            shown(&mut s, "Go to Start");
            assert_eq!((s.arrange.view.scroll_x, s.piano.view.scroll_x), (0.0, 0.0));
        }
    }

    /// The guide: "The playhead returns to where the take started".
    #[test]
    fn stop_after_recording_began_while_playing_returns_to_the_takes_start() {
        let mut s = state();
        with_a_note_ending_at(&mut s, 4);
        let play_start = TickTime(4 * PPQ);
        s.locate(play_start);
        s.toggle_play();
        let begun = Instant::now();
        while s.playhead() <= play_start && begun.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(10));
        }
        s.start_recording().unwrap();
        let take_start = s.play_from.expect("playing");
        assert!(take_start > play_start, "{take_start:?}");
        s.stop_transport();
        assert_eq!(s.playhead(), take_start);
    }

    #[test]
    fn the_view_is_read_again_only_when_the_transport_moved() {
        let mut s = state();
        let (mark, view) = s.transport_view(None).unwrap();
        assert_eq!(
            (view.position.as_str(), view.time.as_str()),
            ("1.1", "0:00.0")
        );
        assert_eq!(view.tempo, (120.0, 4, 4));
        assert!(!view.playing && !view.recording && !view.looping && !view.counting_in);
        assert_eq!(s.transport_view(Some(mark)), None);

        s.toggle_play();
        let (playing, view) = s.transport_view(Some(mark)).unwrap();
        assert!(view.playing);
        s.toggle_play();
        assert!(!s.engine.is_playing());
        assert!(s.transport_view(Some(playing)).is_some());

        // Standing still, nothing is read; a view revision alone is enough.
        let (stopped, _) = s.transport_view(None).unwrap();
        assert_eq!(s.transport_view(Some(stopped)), None);
        s.touch();
        assert!(s.transport_view(Some(stopped)).is_some());
    }

    #[test]
    fn stopping_ends_playback_and_going_to_the_start_scrolls_back() {
        let mut s = state();
        s.toggle_play();
        s.arrange.view.scroll_x = 300.0;
        s.stop_transport();
        assert!(!s.engine.is_playing());
        s.go_to_start();
        assert_eq!(s.playhead(), TickTime(0));
        assert_eq!(s.arrange.view.scroll_x, 0.0);

        s.toggle_play();
        s.stop_all_sound();
        assert!(!s.engine.is_playing());
    }

    #[test]
    fn stopping_returns_to_where_playback_started() {
        let mut s = state();
        let bar = TickTime(4 * PPQ);
        // Stop, and Stop All Sound, return like the Play key; stopped
        // already, they leave the playhead alone.
        for stop in [
            AppState::toggle_play,
            AppState::stop_transport,
            AppState::stop_all_sound,
        ] {
            s.locate(bar);
            s.toggle_play();
            assert_eq!(s.play_from, Some(bar));
            stop(&mut s);
            assert!(!s.engine.is_playing());
            assert_eq!((s.playhead(), s.play_from), (bar, None));
        }
        s.locate(TickTime(2 * PPQ));
        s.stop_transport();
        assert_eq!(s.playhead(), TickTime(2 * PPQ));
    }

    #[test]
    fn stopping_returns_to_where_the_user_put_the_playhead_meanwhile() {
        let mut s = state();
        s.toggle_play();
        s.locate(TickTime(8 * PPQ));
        assert_eq!(s.play_from, Some(TickTime(8 * PPQ)));
        s.stop_transport();
        assert_eq!(s.playhead(), TickTime(8 * PPQ));
    }

    #[test]
    fn stopping_leaves_the_view_alone_with_return_on_stop_off() {
        let mut s = state();
        s.general.return_on_stop = false;
        s.arrange.resize(s.doc.project(), 800.0, 400.0);
        s.toggle_play();
        s.arrange.view.scroll_x = 5000.0;
        s.toggle_play();
        // Returning would have scrolled the start into view (see the
        // next test).
        assert_eq!(s.arrange.view.scroll_x, 5000.0);
    }

    #[test]
    fn returning_on_stop_scrolls_the_start_back_into_view() {
        let mut s = state();
        s.arrange.resize(s.doc.project(), 800.0, 400.0);
        s.toggle_play();
        s.arrange.view.scroll_x = 5000.0;
        s.stop_transport();
        assert!(s.arrange.view.scroll_x < 1.0);
    }

    #[test]
    fn the_bar_keys_step_along_the_bar_lines() {
        let mut s = state();
        let bar = 4 * PPQ;
        // Presses in a row each start from where the last one went.
        s.next_bar();
        s.next_bar();
        assert_eq!(s.playhead(), TickTime(2 * bar));
        s.locate(TickTime(bar + PPQ / 2));
        s.next_bar();
        assert_eq!(s.playhead(), TickTime(2 * bar));

        // Back: to the start of the bar first, then a bar at a time, and
        // not past the start.
        s.locate(TickTime(2 * bar + 1));
        s.previous_bar();
        assert_eq!(s.playhead(), TickTime(2 * bar));
        s.previous_bar();
        assert_eq!(s.playhead(), TickTime(bar));
        s.previous_bar();
        s.previous_bar();
        assert_eq!(s.playhead(), TickTime(0));
    }

    #[test]
    fn stepping_back_while_playing_gets_past_the_bar_line() {
        let (meter, bar) = (Meter::constant(4, 4), 4 * PPQ);
        let before = |at, playing| bar_line_before(&meter, TickTime(at), playing).0;
        // Half a beat into the third bar: still its start, so back a bar.
        assert_eq!(before(2 * bar + PPQ / 2, true), bar);
        assert_eq!(before(2 * bar + PPQ / 2, false), 2 * bar);
        // Two beats in: back to this bar's own start.
        assert_eq!(before(bar + 2 * PPQ, true), bar);
        assert_eq!(before(PPQ / 2, true), 0);
    }

    #[test]
    fn the_bar_keys_follow_the_time_signature() {
        let mut s = state();
        s.set_meter(3, 4).unwrap();
        s.next_bar();
        s.next_bar();
        assert_eq!(s.playhead(), TickTime(6 * PPQ));
    }

    #[test]
    fn going_to_the_end_finds_the_end_of_the_last_clip() {
        let mut s = state();
        s.locate(TickTime(PPQ));
        s.go_to_end();
        assert_eq!(s.playhead(), TickTime(0), "an empty song ends at its start");

        s.replace_document(crate::demo::build().unwrap());
        let clips = s.doc.project().tracks.iter().flat_map(|t| t.clips.iter());
        let end = clips.map(|c| c.start.0 + c.length.0).max().unwrap();
        s.go_to_end();
        assert_eq!(s.playhead(), TickTime(end));
        // Far to the right of a narrow view: it scrolled there.
        assert!(s.arrange.view.scroll_x > 0.0);
    }

    #[test]
    fn the_loop_is_four_bars_from_the_playhead_when_nothing_is_selected() {
        let mut s = state();
        s.toggle_loop(Page::Arrange);
        assert_eq!(s.loop_range(), Some((TickTime(0), TickTime(16 * PPQ))));
        assert!(s.transport_view(None).unwrap().1.looping);
        s.toggle_loop(Page::Arrange);
        assert_eq!(s.loop_range(), None);
    }

    #[test]
    fn the_loop_spans_the_selected_clips() {
        let mut s = state();
        s.replace_document(crate::demo::build().unwrap());
        let clips: Vec<_> = s
            .doc
            .project()
            .tracks
            .iter()
            .flat_map(|t| t.clips.iter())
            .map(|c| (c.id, c.start.0, c.start.0 + c.length.0))
            .collect();
        assert!(clips.len() > 1, "the demo has several clips");
        for (id, ..) in &clips {
            s.arrange.selection.insert(*id);
        }
        let start = clips.iter().map(|c| c.1).min().unwrap();
        let end = clips.iter().map(|c| c.2).max().unwrap();
        s.toggle_loop(Page::Arrange);
        assert_eq!(s.loop_range(), Some((TickTime(start), TickTime(end))));
    }

    #[test]
    fn a_click_change_is_saved_only_with_a_store() {
        use crate::settings::{MemoryStore, load_click_settings};
        let mut s = state();
        let mut store = MemoryStore::default();
        let before = load_click_settings(&store);
        s.change_click(None, |c| c.count_in_bars = 2);
        assert_eq!(s.click().count_in_bars, 2);
        assert_eq!(load_click_settings(&store), before);
        s.change_click(Some(&mut store), |c| c.count_in_bars = 1);
        assert_eq!(load_click_settings(&store).count_in_bars, 1);
    }

    #[test]
    fn tempo_edits_in_a_row_are_one_undo_step() {
        let mut s = state();
        for bpm in [121.0, 122.0, 140.0] {
            s.set_bpm(bpm).unwrap();
        }
        assert_eq!(s.tempo_at_playhead().0, 140.0);
        s.set_meter(6, 8).unwrap();
        assert_eq!(s.tempo_at_playhead(), (140.0, 6, 8));
        // Another drag after the meter edit is a step of its own.
        s.set_bpm(100.0).unwrap();

        s.doc.undo().unwrap();
        assert_eq!(s.tempo_at_playhead(), (140.0, 6, 8));
        s.doc.undo().unwrap();
        assert_eq!(s.tempo_at_playhead(), (140.0, 4, 4));
        s.doc.undo().unwrap();
        assert_eq!(s.tempo_at_playhead(), (120.0, 4, 4));
        assert!(!s.doc.history().can_undo());
    }

    #[test]
    fn a_pause_starts_a_new_undo_step() {
        let mut s = state();
        s.set_bpm(130.0).unwrap();
        // As if the last change were long ago.
        s.tempo_edit = s
            .tempo_edit
            .map(|(rev, at)| (rev, at - TEMPO_GESTURE - Duration::from_millis(1)));
        s.set_bpm(90.0).unwrap();
        s.doc.undo().unwrap();
        assert_eq!(s.tempo_at_playhead().0, 130.0);
    }

    #[test]
    fn a_tempo_edit_after_undo_does_not_merge_into_an_older_one() {
        let mut s = state();
        s.set_bpm(130.0).unwrap();
        s.set_bpm(131.0).unwrap();
        s.doc.undo().unwrap();
        // The history top is no longer a tempo change made just now.
        s.doc.redo().unwrap();
        s.set_bpm(90.0).unwrap();
        s.doc.undo().unwrap();
        assert_eq!(s.tempo_at_playhead().0, 131.0);
    }

    #[test]
    fn edits_reach_the_engine_and_keep_clips_in_ticks() {
        let mut s = state();
        let mut doc = Document::new(Project::new("t"));
        let mut track = Track::new(TrackKind::Audio, "take");
        track.clips.push(std::sync::Arc::new(daw_model::Clip::new(
            "c",
            TickTime(4 * PPQ),
            TickTime(PPQ),
            "c.wav",
            daw_core::time::SampleTime(0),
        )));
        doc.execute(daw_model::commands::AddTrack::new(0, track))
            .unwrap();
        s.replace_document(doc);
        s.set_bpm(60.0).unwrap();
        s.set_meter(3, 4).unwrap();
        s.sync();
        let clip = &s.doc.project().tracks[0].clips[0];
        assert_eq!(clip.start, TickTime(4 * PPQ));
        let session = s.engine.session().unwrap();
        assert_eq!(
            daw_core::time::TempoMap::bpm_at(&session.controller().timeline().tempo, TickTime(0)),
            60.0
        );
        // Beat 4 is four seconds in at 60 bpm.
        assert_eq!(session.ticks_to_samples(clip.start).0, 4 * 48_000);
        assert_eq!(
            session.controller().timeline().meter.points()[0].numerator,
            3
        );
    }

    #[test]
    fn click_settings_reach_the_session_and_survive_a_restart() {
        let mut s = state();
        let click = ClickSettings {
            metronome: MetronomeSettings {
                enabled: true,
                volume_db: -100.0,
            },
            count_in_bars: 7,
        };
        s.set_click(click);
        // Clamped.
        assert_eq!(s.click().count_in_bars, 2);
        assert_eq!(s.click().metronome.volume_db, -40.0);
        assert_eq!(s.engine.session().unwrap().metronome(), s.click().metronome);
        // A restarted engine brings a session with the defaults; the next
        // full sync hands it the settings again.
        s.engine
            .session_mut()
            .unwrap()
            .set_metronome(MetronomeSettings::default())
            .unwrap();
        s.resync();
        assert_eq!(s.engine.session().unwrap().metronome(), s.click().metronome);
    }

    #[test]
    fn recording_counts_in_first() {
        let mut s = state();
        let mut doc = Document::new(Project::new("t"));
        doc.execute(daw_model::commands::AddTrack::new(
            0,
            Track::new(TrackKind::Instrument, "keys"),
        ))
        .unwrap();
        s.replace_document(doc);
        s.set_click(ClickSettings {
            count_in_bars: 1,
            ..ClickSettings::default()
        });
        s.locate(TickTime(4 * PPQ));
        s.start_recording().unwrap();
        assert!(s.is_recording() && s.engine.is_playing());
        // The silent backend runs in real time: the count-in (two seconds at
        // 120 bpm) holds the playhead at the start for a while.
        let start = Instant::now();
        while !s.is_counting_in() && start.elapsed() < Duration::from_secs(1) {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(s.is_counting_in());
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(s.playhead(), TickTime(4 * PPQ));
        s.poll_recording();
        assert!(s.is_recording(), "still recording during the count-in");
        s.stop_recording();
        assert!(
            !s.engine.is_playing(),
            "stopping the take stops the count-in"
        );
        // Ready for the next take, where this one started.
        assert_eq!((s.playhead(), s.play_from), (TickTime(4 * PPQ), None));
    }
}
