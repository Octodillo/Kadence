//! Recording: the Record action records every armed track, audio and
//! MIDI, and on stop adds the audio takes as one undoable edit and the
//! MIDI take as another.
//!
//! Audio takes are recorded by `daw-session` ([`AudioTakes`]) into the
//! project bundle's audio folder. A project that was never saved keeps them
//! the same way in the folder it lives in until then (see
//! [`AppState::media_root`]), and saving brings them into the bundle.
//!
//! MIDI arms the target track's note player and collects what it captures
//! while playing. The take is overdubbed onto that instrument's notes,
//! where it was played in the song. With nothing armed, Record records
//! MIDI on the current instrument (the one the Edit page shows), else the
//! selected track, else the first instrument track.

use std::path::PathBuf;

use std::ops::Range;

use daw_core::time::{SegmentTempoMap, TempoMap, TickTime};
use daw_midi::NoteData;
use daw_midi::model::{take_command, tempo_map};
use daw_midi::record::{RecordedNote, Recorder, take_notes};

use daw_model::{Command, MAX_PROJECT_TICK, NoteHome, Project, TrackId};
use daw_session::record::{AudioTakes, TakeProblem, armed_audio_tracks};

use crate::message::{Message, RecordProblem};
use crate::state::AppState;

/// A take in progress.
pub struct Recording {
    /// The instrument track the take goes to.
    track: TrackId,
    /// Whether dropped input was reported for this take.
    dropped: bool,
    recorder: Recorder,
    /// The tempo and rate the take's sample times were recorded under.
    tempo: SegmentTempoMap,
    sample_rate: f64,
}

/// Audio takes in progress.
pub struct AudioRecording {
    takes: AudioTakes,
    /// The audio system's xrun count when recording started.
    xruns: u64,
    /// Whether xruns were reported for this recording.
    xruns_reported: bool,
}

/// Where takes of a saved project go: its `audio/` folder. Not made anew
/// where the bundle used to be if its folder was moved since.
fn bundle_recordings_dir(bundle: &daw_model::Bundle) -> Result<PathBuf, Message> {
    bundle.audio_dir_for_writing().map_err(|e| {
        let (path, detail) = match e {
            daw_model::FormatError::Io { path, source } => (path, source.to_string()),
            e => (bundle.audio_dir(), e.to_string()),
        };
        Message::Record(RecordProblem::Take(TakeProblem::CannotCreate {
            path,
            detail,
        }))
    })
}

/// The stretch of the song an instrument's lane covers: all of it.
const LANE: Range<TickTime> = TickTime(0)..MAX_PROJECT_TICK;

impl Recording {
    /// `take` as notes of the recording's track, timed in the song.
    fn notes(&self, take: &[RecordedNote]) -> Vec<NoteData> {
        take_notes(take, &self.tempo, self.sample_rate, LANE)
    }

    /// The command that adds `take` to the track's notes, where it was
    /// played in the song; `None` when nothing of it is left to add.
    fn command(&self, take: &[RecordedNote]) -> Option<Box<dyn Command>> {
        take_command(NoteHome::Track(self.track), self.notes(take))
    }
}

/// The instrument tracks a take or live MIDI may go to when the user named
/// none by arming or recording, best first: the selected track, the
/// current instrument (the one the Edit page shows, which is another only
/// while the selected track is no instrument), the first instrument track.
fn instruments_in_reach(state: &AppState) -> impl Iterator<Item = TrackId> + '_ {
    let project = state.doc.project();
    let is_instrument = |id: &TrackId| project.track(*id).is_some_and(|t| t.kind.takes_notes());
    let first = project.tracks.iter().find(|t| t.kind.takes_notes());
    let preferred = [state.arrange.selected_track, state.piano.track(project)];
    let preferred = preferred.into_iter().flatten().filter(is_instrument);
    preferred.chain(first.map(|t| t.id))
}

/// The instrument track that hears live MIDI while none is armed: the one
/// recording goes to, else the best of [`instruments_in_reach`]. It does
/// not depend on the playhead, so live input never jumps between tracks
/// (cutting held notes) during playback.
pub fn input_focus(state: &AppState) -> Option<TrackId> {
    if let Some(rec) = &state.recording {
        return Some(rec.track);
    }
    instruments_in_reach(state).next()
}

/// Whether any audio or instrument track is armed.
fn anything_armed(project: &Project) -> bool {
    project.tracks.iter().any(|t| t.armed && t.kind.records())
}

/// The track to record MIDI on: when anything is armed, the first armed
/// instrument track or none; otherwise the best of
/// [`instruments_in_reach`].
fn target(state: &AppState) -> Option<TrackId> {
    let project = state.doc.project();
    if anything_armed(project) {
        let armed = |t: &&std::sync::Arc<daw_model::Track>| t.armed && t.kind.takes_notes();
        return project.tracks.iter().find(armed).map(|t| t.id);
    }
    instruments_in_reach(state).next()
}

impl AppState {
    pub fn is_recording(&self) -> bool {
        self.recording.is_some() || self.audio_recording.is_some()
    }

    /// Starts recording every armed audio track and MIDI on the target
    /// track, then starts playback. Fails when there is nothing to record
    /// on or no running session; problems with single tracks are reported
    /// and the rest record.
    pub fn start_recording(&mut self) -> Result<(), Message> {
        if self.is_recording() {
            return Ok(());
        }
        let audio_armed = armed_audio_tracks(self.doc.project()).next().is_some();
        let audio = self.start_audio()?;
        let midi = match target(self) {
            Some(track) => self.start_midi(track),
            None if audio => Ok(()),
            // Every armed audio track failed, and each was reported.
            None if audio_armed => return Ok(()),
            None => Err(Message::Record(RecordProblem::NoInstrumentTrack)),
        };
        match midi {
            Ok(()) => {}
            // Audio is recording; say why MIDI isn't and go on.
            Err(e) if audio => self.report(e),
            Err(e) => return Err(e),
        }
        // Capture waits for the count-in: takes only record while the
        // transport moves.
        self.play_for_recording();
        Ok(())
    }

    /// Starts the audio takes. Returns whether any track records.
    fn start_audio(&mut self) -> Result<bool, Message> {
        let project = self.doc.project();
        if armed_audio_tracks(project).next().is_none() {
            return Ok(false);
        }
        // An unsaved project's takes go into the folder it lives in until
        // it is saved.
        let dir = match self.doc.bundle() {
            Some(bundle) => bundle_recordings_dir(bundle)?,
            None => crate::recovery::audio_dir(&self.media_root()),
        };
        let latency = self.engine.round_trip_latency();
        let xruns = self.engine.xruns();
        let Some(session) = self.engine.session_mut() else {
            return Err(Message::Record(RecordProblem::EngineNotRunning));
        };
        let (takes, problems) = AudioTakes::start(session, project, &dir, latency);
        for p in problems {
            self.report(Message::Record(RecordProblem::Take(p)));
        }
        if takes.is_empty() {
            return Ok(false);
        }
        self.audio_recording = Some(AudioRecording {
            takes,
            xruns,
            xruns_reported: false,
        });
        Ok(true)
    }

    /// Arms the MIDI player of `track` for a take.
    fn start_midi(&mut self, track: TrackId) -> Result<(), Message> {
        let sample_rate = self.sample_rate();
        let tempo = tempo_map(&self.doc.project().tempo);
        let Some(session) = self.engine.session_mut() else {
            return Err(Message::Record(RecordProblem::EngineNotRunning));
        };
        let Some(player) = session.midi_player(track) else {
            return Err(Message::Record(RecordProblem::NoMidiPlayer));
        };
        // Anything captured before arming belongs to no take.
        player.drain_captured().for_each(drop);
        player.set_armed(true);
        self.recording = Some(Recording {
            track,
            dropped: false,
            recorder: Recorder::new(),
            tempo,
            sample_rate,
        });
        Ok(())
    }

    /// Feeds what the player captured into the take and reports problems
    /// with the audio takes. Stops recording when playback stopped.
    pub fn poll_recording(&mut self) {
        self.poll_audio();
        self.poll_midi();
        if self.is_recording() && !self.engine.is_playing() {
            self.stop_recording();
        }
    }

    fn poll_audio(&mut self) {
        let xruns = self.engine.xruns();
        let Some(rec) = self.audio_recording.as_mut() else {
            return;
        };
        let mut messages: Vec<Message> = rec
            .takes
            .poll()
            .into_iter()
            .map(|p| Message::Record(RecordProblem::Take(p)))
            .collect();
        let missed = xruns.saturating_sub(rec.xruns);
        if missed > 0 && !rec.xruns_reported {
            rec.xruns_reported = true;
            messages.push(Message::Record(RecordProblem::Xruns(missed)));
        }
        for m in messages {
            self.report(m);
        }
    }

    fn poll_midi(&mut self) {
        let Some(rec) = self.recording.as_mut() else {
            return;
        };
        let mut dropped = false;
        if let Some(player) = self
            .engine
            .session_mut()
            .and_then(|s| s.midi_player(rec.track))
        {
            // A rebuild (a new bundle root, say) makes fresh, unarmed players.
            if !player.is_armed() {
                player.set_armed(true);
            }
            for c in player.drain_captured() {
                rec.recorder.feed(c);
            }
            if player.take_capture_overflows() > 0 {
                dropped = true;
            }
        }
        // Once per take, so a flood of input can't keep the message up.
        let first_drop = dropped && !rec.dropped;
        rec.dropped |= dropped;
        if first_drop {
            self.report(Message::Record(RecordProblem::InputDropped));
        }
        self.show_live_take();
    }

    /// Shows the take so far in the piano roll while the recorded track is
    /// its current instrument, held keys growing up to the playhead.
    fn show_live_take(&mut self) {
        let Some(rec) = self.recording.as_ref() else {
            return;
        };
        if self.piano.track(self.doc.project()) != Some(rec.track) {
            if !self.piano.live.is_empty() {
                self.piano.live.clear();
                self.touch();
            }
            return;
        }
        let now = rec.tempo.ticks_to_samples(self.playhead(), rec.sample_rate);
        let mut notes = rec.recorder.notes().to_vec();
        notes.extend(
            rec.recorder
                .held()
                .map(|(channel, key, start, velocity)| RecordedNote {
                    start,
                    end: now.max(start),
                    key,
                    channel,
                    velocity,
                }),
        );
        let live = rec.notes(&notes);
        if live != self.piano.live {
            self.piano.live = live;
            self.touch();
        }
    }

    /// Stops recording and playback and adds the takes: all audio takes as
    /// one undo step, the MIDI take as another.
    pub fn stop_recording(&mut self) {
        if !self.is_recording() {
            return;
        }
        let mut commands = Vec::new();
        if let Some(cmd) = self.stop_midi() {
            commands.push(cmd);
        }
        self.stop_playback();
        if let Some(mut rec) = self.audio_recording.take() {
            let root = self.media_root();
            // Port latencies settle a while after connections change; the
            // value now is more trustworthy than the one at the start.
            rec.takes.set_io_latency(self.engine.round_trip_latency());
            if let Some(session) = self.engine.session_mut() {
                let done = rec.takes.finish(session, self.doc.project(), Some(&root));
                commands.extend(done.command);
                for p in done.problems {
                    self.report(Message::Record(RecordProblem::Take(p)));
                }
            }
        }
        // Each kind of take is its own undo step, so a take the model
        // refuses can't take the other kind down with it.
        // A take can't be made again: don't leave it to the autosave timer.
        if !commands.is_empty() {
            self.autosave_soon();
        }
        for cmd in commands {
            if let Err(e) = self.doc.execute_boxed(cmd) {
                self.report(Message::Record(RecordProblem::Refused(e)));
            }
            self.doc.seal();
        }
        self.doc.seal();
    }

    /// Disarms the MIDI player and returns the command that adds its take.
    fn stop_midi(&mut self) -> Option<Box<dyn Command>> {
        let mut rec = self.recording.take()?;
        let stop_at = self
            .engine
            .session()
            .map(|s| s.ticks_to_samples(self.playhead()));
        if let Some(player) = self
            .engine
            .session_mut()
            .and_then(|s| s.midi_player(rec.track))
        {
            player.set_armed(false);
            for c in player.drain_captured() {
                rec.recorder.feed(c);
            }
        }
        self.piano.live.clear();
        let take = rec.recorder.finish(stop_at);
        if take.is_empty() {
            return None;
        }
        let cmd = rec.command(&take);
        if cmd.is_none() {
            self.report(Message::Record(RecordProblem::NothingRecorded));
        }
        cmd
    }

    /// Ends a take without keeping it, for when the document or the engine
    /// is about to be replaced.
    pub fn discard_recording(&mut self) {
        if let Some(rec) = self.audio_recording.take()
            && let Some(session) = self.engine.session_mut()
        {
            rec.takes.discard(session);
        }
        let Some(rec) = self.recording.take() else {
            return;
        };
        self.piano.live.clear();
        if let Some(player) = self
            .engine
            .session_mut()
            .and_then(|s| s.midi_player(rec.track))
        {
            player.set_armed(false);
            player.drain_captured().for_each(drop);
        }
    }
}

#[cfg(test)]
mod tests {
    use daw_core::time::{PPQ, SampleTime};
    use daw_model::commands::AddTrack;
    use daw_model::{Document, Track, TrackKind};

    use super::*;

    const SR: f64 = 48_000.0;

    /// At the default 120 bpm a beat is half a second.
    fn beat(b: f64) -> SampleTime {
        SampleTime((b * SR / 2.0) as i64)
    }

    fn note(from: f64, to: f64, key: u8) -> RecordedNote {
        RecordedNote {
            start: beat(from),
            end: beat(to),
            key,
            channel: 0,
            velocity: 0.5,
        }
    }

    fn doc() -> (Document, TrackId) {
        let mut doc = Document::new(Project::new("t"));
        let track = Track::new(TrackKind::Instrument, "keys");
        let id = track.id;
        doc.execute(AddTrack::new(0, track)).unwrap();
        (doc, id)
    }

    #[test]
    fn a_take_lands_on_the_instruments_lane_beside_what_is_there() {
        let (mut doc, track) = doc();
        let home = NoteHome::Track(track);
        let existing = vec![daw_model::Note::new(TickTime(0), TickTime(PPQ), 48, 0.8)];
        let add = daw_model::commands::AddNotes {
            home,
            notes: existing,
        };
        doc.execute(add).unwrap();
        doc.seal();
        let rec = Recording {
            track,
            dropped: false,
            recorder: Recorder::new(),
            tempo: SegmentTempoMap::default(),
            sample_rate: SR,
        };
        // Far from the notes already there, and a note that began before
        // the song did.
        let take = [
            note(41.0, 42.5, 60),
            note(41.0, 41.5, 64),
            note(-1.0, 0.5, 72),
        ];
        doc.execute_boxed(rec.command(&take).unwrap()).unwrap();
        let notes = doc.project().notes(home).unwrap();
        let got: Vec<_> = notes
            .iter()
            .map(|n| (n.start.0, n.length.0, n.key))
            .collect();
        assert_eq!(
            got,
            [
                (0, PPQ, 48),
                (0, PPQ / 2, 72),
                (41 * PPQ, 3 * PPQ / 2, 60),
                (41 * PPQ, PPQ / 2, 64),
            ]
        );
        assert!(doc.project().track(track).unwrap().clips.is_empty());
        assert_eq!(doc.history().undo_label().as_deref(), Some("Record Notes"));
        doc.undo().unwrap();
        assert_eq!(doc.project().notes(home).unwrap().len(), 1);

        // A take with nothing in it adds nothing.
        assert!(rec.command(&[]).is_none());
    }
}
