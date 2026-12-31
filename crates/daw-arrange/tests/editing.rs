//! Drives the arrange view with pointer events and checks the document.

use std::time::Instant;

use daw_arrange::{
    Arrange, Button, Env, Hit, Input, Menu, Pointer, Prim, Reach, Slack, Snap, Surface,
    TouchSequence, Zone,
};
use daw_core::time::{PPQ, SampleTime, SegmentTempoMap, TickTime};
use daw_model::commands::{AddClip, AddTrack};
use daw_model::{Clip, ClipId, Document, Note, Project, Track, TrackId, TrackKind};

const BEAT: i64 = PPQ;
const BAR: i64 = 4 * PPQ;

struct Rig {
    doc: Document,
    arrange: Arrange,
    tempo: SegmentTempoMap,
    tracks: Vec<TrackId>,
}

impl Rig {
    /// Two audio tracks and an instrument track; 32 px per beat, so a bar is
    /// 128 px; 64 px tracks under a 24 px ruler.
    fn new() -> Self {
        let mut doc = Document::new(Project::new("t"));
        let mut tracks = Vec::new();
        for (i, kind) in [TrackKind::Audio, TrackKind::Audio, TrackKind::Instrument]
            .into_iter()
            .enumerate()
        {
            let t = Track::new(kind, format!("T{i}"));
            tracks.push(t.id);
            doc.execute(AddTrack::new(i, t)).unwrap();
        }
        doc.seal();
        let mut arrange = Arrange::new();
        arrange.resize(doc.project(), 1000.0, 400.0);
        Self {
            doc,
            arrange,
            tempo: SegmentTempoMap::new(120.0),
            tracks,
        }
    }

    fn audio(&mut self, row: usize, start: i64, len: i64, offset: i64) -> ClipId {
        let c = Clip::new(
            "audio",
            TickTime(start),
            TickTime(len),
            "missing.wav",
            SampleTime(offset),
        );
        let id = c.id;
        self.doc.execute(AddClip::new(self.tracks[row], c)).unwrap();
        self.doc.seal();
        id
    }

    fn x(&self, tick: i64) -> f64 {
        self.arrange.view.tick_to_x(TickTime(tick))
    }

    fn y(&self, row: usize) -> f64 {
        self.arrange.row_y(row) + self.arrange.track_height / 2.0
    }

    /// Press at `from`, move through a few points to `to`, release.
    fn drag(&mut self, from: (f64, f64), to: (f64, f64), shift: bool) {
        let tempo = self.tempo.clone();
        let env = Env {
            tempo: &tempo,
            sample_rate: 48_000.0,
            root: None,
            playhead: TickTime(0),
            loop_range: None,
        };
        let mk = |x, y| Pointer {
            shift,
            ..Pointer::left(x, y)
        };
        self.arrange.press(&mut self.doc, mk(from.0, from.1));
        for i in 1..=4 {
            let f = f64::from(i) / 4.0;
            let p = mk(from.0 + (to.0 - from.0) * f, from.1 + (to.1 - from.1) * f);
            self.arrange.motion(&mut self.doc, &env, p);
        }
        self.arrange.release(&mut self.doc, mk(to.0, to.1));
    }

    fn clip(&self, id: ClipId) -> (TrackId, Clip) {
        let p = self.doc.project();
        let (t, _) = p.clip_location(id).unwrap();
        (t, (**p.clip(id).unwrap()).clone())
    }
}

#[test]
fn hit_testing_finds_edges_and_body() {
    let mut r = Rig::new();
    let id = r.audio(0, BAR, BAR, 0);
    let p = r.doc.project();
    let y = r.y(0);
    let zone = |x| match r.arrange.hit(p, x, y) {
        Hit::Clip { clip, zone, .. } if clip == id => Some(zone),
        _ => None,
    };
    assert_eq!(zone(r.x(BAR) + 1.0), Some(Zone::Start));
    assert_eq!(zone(r.x(BAR + BAR / 2)), Some(Zone::Body));
    assert_eq!(zone(r.x(2 * BAR) - 1.0), Some(Zone::End));
    assert_eq!(zone(r.x(2 * BAR) + 1.0), None);
    assert!(matches!(r.arrange.hit(p, 10.0, 5.0), Hit::Ruler(_)));
    assert!(matches!(r.arrange.hit(p, 10.0, 399.0), Hit::Empty(_)));
}

#[test]
fn moving_snaps_and_undoes_in_one_step() {
    let mut r = Rig::new();
    let id = r.audio(0, BAR, BAR, 0);
    let before = r.doc.project().clone();
    let y = r.y(0);
    // Grab the middle and drag right by a beat and a bit.
    let from = r.x(BAR + BAR / 2);
    r.drag((from, y), (from + 32.0 + 3.0, y), false);
    let (_, c) = r.clip(id);
    // At 32 px per beat the adaptive grid is eighths; 35 px is just over a beat.
    assert_eq!(c.start, TickTime(BAR + BEAT));
    r.doc.undo().unwrap();
    assert_eq!(*r.doc.project(), before, "one undo restores the drag");
}

#[test]
fn shift_turns_snapping_off() {
    let mut r = Rig::new();
    let id = r.audio(0, BAR, BAR, 0);
    let y = r.y(0);
    let from = r.x(BAR + BAR / 2);
    r.drag((from, y), (from + 37.0, y), true);
    let (_, c) = r.clip(id);
    assert_eq!(c.start.0, BAR + (37.0 * PPQ as f64 / 32.0).round() as i64);
}

#[test]
fn clips_move_between_tracks_of_the_same_kind_only() {
    let mut r = Rig::new();
    let id = r.audio(0, 0, BAR, 0);
    let x = r.x(BAR / 2);
    let (y0, y1, y2) = (r.y(0), r.y(1), r.y(2));
    r.drag((x, y0), (x, y1), false);
    assert_eq!(r.clip(id).0, r.tracks[1]);
    // The instrument track doesn't take audio: the clip stays where it was.
    r.drag((x, y1), (x, y2), false);
    assert_eq!(r.clip(id).0, r.tracks[1]);
}

#[test]
fn trimming_audio_keeps_the_sound_in_place() {
    let mut r = Rig::new();
    let id = r.audio(0, BAR, BAR, 48_000);
    let y = r.y(0);
    // Pull the left edge right by one beat: start, length and offset move.
    r.drag((r.x(BAR) + 1.0, y), (r.x(BAR + BEAT) + 1.0, y), false);
    let (_, c) = r.clip(id);
    assert_eq!(c.start, TickTime(BAR + BEAT));
    assert_eq!(c.length, TickTime(BAR - BEAT));
    let a = &c;
    // One beat at 120 bpm is 24000 samples.
    assert_eq!(a.offset, SampleTime(48_000 + 24_000));

    // Pull it far left: it stops where the file starts (offset 0).
    r.drag((r.x(BAR + BEAT) + 1.0, y), (r.x(0) + 1.0, y), false);
    let (_, c) = r.clip(id);
    let a = &c;
    assert_eq!(a.offset, SampleTime(0));
    assert_eq!(c.start, TickTime(BAR - 2 * BEAT));

    // The right edge.
    let end = c.start.0 + c.length.0;
    r.drag((r.x(end) - 1.0, y), (r.x(end + BAR) - 1.0, y), false);
    assert_eq!(r.clip(id).1.length.0, c.length.0 + BAR);
}

#[test]
fn rubber_band_selects_and_delete_removes() {
    let mut r = Rig::new();
    let a = r.audio(0, 0, BAR, 0);
    let b = r.audio(1, 2 * BAR, BAR, 0);
    let c = r.audio(1, 6 * BAR, BAR, 0);
    // From an empty spot in track 0 to past `b`.
    r.drag(
        (r.x(BAR + BEAT), r.y(0)),
        (r.x(3 * BAR - BEAT), r.y(1)),
        false,
    );
    assert_eq!(
        r.arrange.selection,
        [b].into_iter().collect(),
        "only b intersects"
    );
    r.arrange.delete_selection(&mut r.doc);
    assert!(r.doc.project().clip(b).is_none());
    assert!(r.doc.project().clip(a).is_some() && r.doc.project().clip(c).is_some());
}

#[test]
fn split_and_duplicate() {
    let mut r = Rig::new();
    let a = r.audio(0, 0, 2 * BAR, 1000);
    let before = r.doc.project().clone();
    r.arrange.selection = [a].into_iter().collect();
    let tempo = r.tempo.clone();
    let env = Env {
        tempo: &tempo,
        sample_rate: 48_000.0,
        root: None,
        playhead: TickTime(0),
        loop_range: None,
    };
    let out = r.arrange.split_at(&mut r.doc, &env, TickTime(BAR));
    assert!(out.document, "{out:?}");
    let p = r.doc.project();
    assert_eq!(p.tracks[0].clips.len(), 2);
    let right = &p.tracks[0].clips[1];
    assert_eq!((right.start, right.length), (TickTime(BAR), TickTime(BAR)));
    assert_eq!(right.offset, SampleTime(1000 + 4 * 24_000));
    r.doc.undo().unwrap();
    assert_eq!(*r.doc.project(), before);

    r.arrange.selection = [a].into_iter().collect();
    r.arrange.duplicate_selection(&mut r.doc);
    let p = r.doc.project();
    assert_eq!(p.tracks[0].clips.len(), 2);
    assert_eq!(p.tracks[0].clips[1].start, TickTime(2 * BAR));
    assert!(!r.arrange.selection.contains(&a));
}

/// Issue #204 item 3: a selection that holds only clips that are gone (the
/// copy an undone Duplicate made) counts as none.
#[test]
fn split_falls_back_to_the_selected_track_when_the_selection_is_gone() {
    let mut r = Rig::new();
    let a = r.audio(0, 0, 2 * BAR, 0);
    let tempo = r.tempo.clone();
    let env = Env {
        tempo: &tempo,
        sample_rate: 48_000.0,
        root: None,
        playhead: TickTime(0),
        loop_range: None,
    };
    // Click the clip (which selects its track), duplicate, undo.
    let (x, y) = (r.x(BAR / 2), r.y(0));
    r.arrange.press(&mut r.doc, Pointer::left(x, y));
    r.arrange.release(&mut r.doc, Pointer::left(x, y));
    r.arrange.duplicate_selection(&mut r.doc);
    r.doc.undo().unwrap();
    assert!(!r.arrange.selection.contains(&a));
    assert!(!r.arrange.clips_selected(r.doc.project()));
    assert!(!r.arrange.has_selection(r.doc.project()));

    // The selection is kept, not pruned, so that redo selects the copy again.
    r.doc.redo().unwrap();
    assert!(r.arrange.clips_selected(r.doc.project()));
    // A clip alone is a selection for the edit commands.
    assert!(r.arrange.has_selection(r.doc.project()));
    let copy = r.doc.project().tracks[0].clips[1].id;
    assert!(r.arrange.selection.contains(&copy));
    r.doc.undo().unwrap();

    let out = r.arrange.split_at(&mut r.doc, &env, TickTime(BAR));
    assert!(out.document, "{out:?}");
    assert_eq!(r.doc.project().tracks[0].clips.len(), 2);
}

#[test]
fn double_click_on_an_instrument_row_opens_its_notes_at_that_bar() {
    let mut r = Rig::new();
    let before = r.doc.project().clone();
    let (x, y) = (r.x(BAR + BEAT), r.y(2));
    let out = r.arrange.double_click(&mut r.doc, Pointer::left(x, y));
    assert_eq!(out.open_notes, Some((r.tracks[2], TickTime(BAR))));
    // An audio track has no notes to open.
    let y0 = r.y(0);
    let out = r.arrange.double_click(&mut r.doc, Pointer::left(x, y0));
    assert_eq!(out.open_notes, None);
    assert_eq!(*r.doc.project(), before, "and neither changes the song");
}

#[test]
fn ruler_locates_and_shift_drag_sets_loop() {
    let mut r = Rig::new();
    let env_tempo = r.tempo.clone();
    let env = Env {
        tempo: &env_tempo,
        sample_rate: 48_000.0,
        root: None,
        playhead: TickTime(0),
        loop_range: None,
    };
    let (x1, x3) = (r.x(BAR), r.x(3 * BAR));
    // A click: the playhead moves when the button comes up, since a drag
    // from here would select a time range instead.
    let out = r.arrange.press(&mut r.doc, Pointer::left(x1, 5.0));
    assert_eq!(out.locate, None);
    let out = r.arrange.release(&mut r.doc, Pointer::left(x1, 5.0));
    assert_eq!(out.locate, Some(TickTime(BAR)));
    let shift = |x| Pointer {
        shift: true,
        ..Pointer::left(x, 5.0)
    };
    r.arrange.press(&mut r.doc, shift(x1 + 2.0));
    let out = r.arrange.motion(&mut r.doc, &env, shift(x3 - 2.0));
    assert_eq!(out.set_loop, Some(Some((TickTime(BAR), TickTime(3 * BAR)))));
}

#[test]
fn right_click_asks_for_a_menu() {
    let mut r = Rig::new();
    let id = r.audio(0, 0, BAR, 0);
    let p = Pointer {
        button: Button::Right,
        ..Pointer::left(r.x(BAR / 2), r.y(0))
    };
    let out = r.arrange.press(&mut r.doc, p);
    assert_eq!(out.context_menu, Some(Menu::Clips));
    assert!(r.arrange.selection.contains(&id));
}

/// A menu is about what is under the pointer: one opened beside the
/// selected clips is not about them, so its Delete must not take them.
#[test]
fn a_right_click_beside_the_selected_clips_deselects_them() {
    for beside in [Beside::Lane, Beside::BelowTheTracks, Beside::Ruler] {
        let mut r = Rig::new();
        let id = r.audio(0, 0, BAR, 0);
        r.arrange.selection.insert(id);
        let (x, y) = match beside {
            Beside::Lane => (r.x(BAR * 3), r.y(0)),
            Beside::BelowTheTracks => (r.x(BAR / 2), r.y(40)),
            Beside::Ruler => (r.x(BAR / 2), 2.0),
        };
        let p = Pointer {
            button: Button::Right,
            ..Pointer::left(x, y)
        };
        let out = r.arrange.press(&mut r.doc, p);
        assert_eq!(out.context_menu, Some(Menu::Timeline), "{beside:?}");
        assert!(!r.arrange.has_selection(r.doc.project()), "{beside:?}");
    }
}

#[derive(Debug)]
enum Beside {
    Lane,
    BelowTheTracks,
    Ruler,
}

/// The time range stays for a menu opened anywhere beside a clip: the
/// menu's Delete, Insert Time and Delete Time are about it.
#[test]
fn a_right_click_keeps_the_time_range() {
    let mut r = Rig::new();
    r.audio(0, 0, BAR, 0);
    r.arrange.select_time_range(TickTime(0), TickTime(BAR));
    let p = Pointer {
        button: Button::Right,
        ..Pointer::left(r.x(BAR * 3), r.y(0))
    };
    let out = r.arrange.press(&mut r.doc, p);
    assert_eq!(out.context_menu, Some(Menu::Timeline));
    assert!(r.arrange.time_range().is_some());
}

/// The Menu key opens what a right click on the selection would.
#[test]
fn the_menu_for_the_selection() {
    let mut r = Rig::new();
    let id = r.audio(0, 0, BAR, 0);
    assert_eq!(r.arrange.selection_menu(r.doc.project()), Menu::Timeline);
    r.arrange.selection.insert(id);
    assert_eq!(r.arrange.selection_menu(r.doc.project()), Menu::Clips);
}

#[test]
fn escape_cancels_a_drag() {
    let mut r = Rig::new();
    let id = r.audio(0, BAR, BAR, 0);
    let y = r.y(0);
    let x = r.x(BAR + BAR / 2);
    let tempo = r.tempo.clone();
    let env = Env {
        tempo: &tempo,
        sample_rate: 48_000.0,
        root: None,
        playhead: TickTime(0),
        loop_range: None,
    };
    r.arrange.press(&mut r.doc, Pointer::left(x, y));
    r.arrange
        .motion(&mut r.doc, &env, Pointer::left(x + 200.0, y));
    assert_ne!(r.clip(id).1.start, TickTime(BAR));
    r.arrange.cancel(&mut r.doc);
    assert_eq!(r.clip(id).1.start, TickTime(BAR));
}

#[test]
fn touch_pans_on_empty_lanes_only() {
    let mut r = Rig::new();
    r.audio(0, BAR, BAR, 0);
    let p = r.doc.project();
    let y = r.y(0);
    assert!(r.arrange.touch_pans(p, r.x(BAR / 2), y));
    assert!(!r.arrange.touch_pans(p, r.x(BAR + BAR / 2), y));
    assert!(!r.arrange.touch_pans(p, 10.0, 5.0));
    assert!(r.arrange.touch_pans(p, 10.0, 399.0));
}

#[test]
fn zoom_and_scroll_stay_in_range() {
    let mut r = Rig::new();
    let p = r.doc.project().clone();
    let ctrl = Pointer {
        ctrl: true,
        ..Pointer::left(500.0, 100.0)
    };
    let before = r.arrange.view.x_to_tick(500.0);
    r.arrange.wheel(&p, ctrl, 0.0, 240.0);
    assert_eq!(r.arrange.view.px_per_beat, 64.0);
    assert!((r.arrange.view.x_to_tick(500.0).0 - before.0).abs() <= 1);
    // Three tracks fit in the view, so there is nothing to scroll.
    r.arrange.wheel(&p, Pointer::left(0.0, 100.0), 0.0, -500.0);
    assert_eq!(r.arrange.scroll_y, 0.0);
    r.arrange.snap = Snap::Off;
    assert_eq!(r.arrange.drop_tick(&p, r.x(BEAT) + 3.0).0, BEAT + 45);
}

/// The plan's budget: 200 tracks of 50 bars, clips on every other one and
/// sixteenth notes on the rest, must redraw fast enough to scroll at 60
/// fps. Building the display list is the Rust share of that.
#[test]
fn big_project_scene_is_cheap() {
    let mut doc = Document::new(Project::new("big"));
    for i in 0..200 {
        let instrument = i % 2 == 1;
        let kind = if instrument {
            TrackKind::Instrument
        } else {
            TrackKind::Audio
        };
        let mut t = Track::new(kind, format!("Track {i}"));
        for j in 0..50 {
            if !instrument {
                let (start, source) = (TickTime(j * BAR), "missing.wav");
                let clip = Clip::new(format!("c{j}"), start, TickTime(BAR), source, SampleTime(0));
                t.clips.push(clip.into());
                continue;
            }
            for k in 0..16 {
                let start = TickTime(j * BAR + k * BEAT / 4);
                let key = 60 + (k % 12) as u8;
                std::sync::Arc::make_mut(&mut t.notes).push(Note::new(
                    start,
                    TickTime(BEAT / 4),
                    key,
                    0.7,
                ));
            }
        }
        doc.execute(AddTrack::new(i, t)).unwrap();
    }
    let mut a = Arrange::new();
    a.resize(doc.project(), 1280.0, 800.0);
    a.scroll_y = 3000.0;
    a.view.scroll_x = 2_000.0;
    let tempo = SegmentTempoMap::new(120.0);
    let env = Env {
        tempo: &tempo,
        sample_rate: 48_000.0,
        root: None,
        playhead: TickTime(0),
        loop_range: Some((TickTime(0), TickTime(8 * BAR))),
    };
    let start = Instant::now();
    let mut prims = 0;
    for _ in 0..60 {
        a.view.scroll_x += 5.0;
        prims = a.scene(doc.project(), &env).prims.len();
    }
    let per_frame = start.elapsed() / 60;
    eprintln!("{prims} primitives, {per_frame:?} per frame");
    assert!(prims < 5_000, "{prims} primitives for one screen");
    // Generous for debug builds on slow CI; release is far below this.
    assert!(per_frame.as_millis() < 8, "{per_frame:?} per frame");
    let clips = a
        .scene(doc.project(), &env)
        .prims
        .iter()
        .filter(|p| matches!(p, Prim::RoundRect { .. }))
        .count();
    // About 12 tracks by 10 bars are on screen, half of them with clips.
    assert!((50..=100).contains(&clips), "{clips} clips drawn");
}

#[test]
fn waveforms_draw_for_clips_anywhere() {
    use daw_media::{AudioData, WavFormat, write_wav};
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("tone.wav");
    let data = AudioData {
        sample_rate: 48_000,
        channels: vec![
            (0..96_000)
                .map(|i| ((i as f32) * 0.05).sin() * 0.5)
                .collect(),
        ],
    };
    write_wav(&file, &data, WavFormat::Float32).unwrap();
    let mut r = Rig::new();
    r.arrange.resize(r.doc.project(), 576.0, 560.0);
    for start in [0, BAR, 3 * BAR, 4 * BAR] {
        let c = Clip::new(
            "tone",
            TickTime(start),
            TickTime(BAR),
            file.clone(),
            SampleTime(0),
        );
        r.doc.execute(AddClip::new(r.tracks[0], c)).unwrap();
    }
    let tempo = r.tempo.clone();
    let env = Env {
        tempo: &tempo,
        sample_rate: 48_000.0,
        root: None,
        playhead: TickTime(0),
        loop_range: None,
    };
    r.arrange.scene(r.doc.project(), &env);
    r.arrange.peaks.wait();
    let scene = r.arrange.scene(r.doc.project(), &env);
    let waves: Vec<_> = scene
        .prims
        .iter()
        .filter_map(|p| match p {
            Prim::Wave { r, columns, .. } => Some((r.x, columns.len())),
            _ => None,
        })
        .collect();
    assert_eq!(waves.len(), 4, "{waves:?}");
    assert!(waves.iter().all(|&(_, n)| n > 40), "{waves:?}");
}

#[test]
fn cancelling_a_drag_that_edited_nothing_undoes_nothing() {
    let mut r = Rig::new();
    let a = r.audio(0, BAR, BAR, 0);
    let b = r.audio(1, BAR, BAR, 0); // the user's last edit
    let tempo = r.tempo.clone();
    let env = Env {
        tempo: &tempo,
        sample_rate: 48_000.0,
        root: None,
        playhead: TickTime(0),
        loop_range: None,
    };
    let (x, y) = (r.x(BAR + BAR / 2), r.y(0));
    // Click selects A; ctrl-press toggles it off; drag; Escape.
    r.arrange.press(&mut r.doc, Pointer::left(x, y));
    r.arrange.release(&mut r.doc, Pointer::left(x, y));
    let ctrl = Pointer {
        ctrl: true,
        ..Pointer::left(x, y)
    };
    r.arrange.press(&mut r.doc, ctrl);
    r.arrange.motion(
        &mut r.doc,
        &env,
        Pointer {
            ctrl: true,
            ..Pointer::left(x + 40.0, y)
        },
    );
    r.arrange.cancel(&mut r.doc);
    assert!(r.doc.project().clip(a).is_some());
    assert!(
        r.doc.project().clip(b).is_some(),
        "Escape on a no-op drag undid adding clip B"
    );
}

#[test]
fn deleting_a_clip_while_pressed_on_it_does_not_panic() {
    let mut r = Rig::new();
    let _a = r.audio(0, BAR, BAR, 0);
    let tempo = r.tempo.clone();
    let env = Env {
        tempo: &tempo,
        sample_rate: 48_000.0,
        root: None,
        playhead: TickTime(0),
        loop_range: None,
    };
    let (x, y) = (r.x(BAR) + 1.0, r.y(0)); // left edge
    r.arrange.press(&mut r.doc, Pointer::left(x, y));
    r.arrange.delete_selection(&mut r.doc); // Delete shortcut while the button is held
    r.arrange
        .motion(&mut r.doc, &env, Pointer::left(x + 20.0, y));
    r.arrange.release(&mut r.doc, Pointer::left(x + 20.0, y));
    assert!(r.doc.project().tracks[0].clips.is_empty());
}

#[test]
fn a_finger_takes_a_clips_end_from_beside_it_and_a_mouse_does_not() {
    let mut r = Rig::new();
    let id = r.audio(0, BAR, BAR, 0);
    let y = r.y(0);
    // 20 px left of the clip's start.
    let beside = (r.x(BAR) - 20.0, y);
    assert!(matches!(
        r.arrange.hit(r.doc.project(), beside.0, beside.1),
        Hit::Lane { .. }
    ));
    // The Steam Deck's screen: 8.4 px to the millimetre, so 25 px of reach.
    r.arrange.reach = Reach::finger(8.4);
    assert!(matches!(
        r.arrange.hit(r.doc.project(), beside.0, beside.1),
        Hit::Clip { clip, zone: Zone::Start, .. } if clip == id
    ));
    // Too far away, and in another row: the lane as before.
    for (x, y) in [(r.x(BAR) - 30.0, y), (beside.0, r.y(1))] {
        assert!(matches!(
            r.arrange.hit(r.doc.project(), x, y),
            Hit::Lane { .. }
        ));
    }
    // Inside, the end zones are 4 mm wide.
    let inside = r.arrange.hit(r.doc.project(), r.x(BAR) + 30.0, y);
    assert!(matches!(
        inside,
        Hit::Clip {
            zone: Zone::Start,
            ..
        }
    ));
    // Dragging from beside the start trims it.
    r.drag(beside, (beside.0 + r.x(BEAT) - r.x(0), y), false);
    assert_eq!(r.clip(id).1.start, TickTime(BAR + BEAT));
}

#[test]
fn a_finger_still_moves_a_selected_clip_by_its_body() {
    let mut r = Rig::new();
    let id = r.audio(0, BAR, BAR, 0);
    r.arrange.reach = Reach::finger(8.4);
    // Selected, the clip shows its fade and gain handles.
    r.arrange.selection = [id].into();
    let handles = r.arrange.active_handles(0, &r.clip(id).1).unwrap();
    let zone = |x, y| match r.arrange.hit(r.doc.project(), x, y) {
        Hit::Clip { zone, .. } => Some(zone),
        _ => None,
    };
    let gain = handles.gain;
    let (gx, gy) = (gain.x + gain.w / 2.0, gain.y + gain.h / 2.0);
    // The handle is taken from a millimetre beside it, no further.
    assert_eq!(zone(gx + gain.w / 2.0 + 6.0, gy), Some(Zone::Gain));
    assert_eq!(zone(gx + 15.0, r.y(0)), Some(Zone::Body));
    assert_eq!(zone(gx, r.y(0)), Some(Zone::Body));
    // Most of the clip moves it or trims it.
    let rect = r.arrange.clip_rect(0, &r.clip(id).1);
    let (mut handle, mut all) = (0, 0);
    for x in 0..rect.w as i32 {
        for y in 0..rect.h as i32 {
            let z = zone(rect.x + f64::from(x), rect.y + f64::from(y)).unwrap();
            handle += i32::from(matches!(z, Zone::Gain | Zone::FadeIn | Zone::FadeOut));
            all += 1;
        }
    }
    assert!(handle * 6 < all, "{handle} of {all}");
}

#[test]
fn between_two_clips_a_finger_takes_the_nearer_end() {
    let mut r = Rig::new();
    // A beat (32 px) apart.
    let first = r.audio(0, 0, BAR, 0);
    let second = r.audio(0, BAR + BEAT, BAR, 0);
    r.arrange.reach = Reach::finger(8.4);
    let y = r.y(0);
    let end = |x| match r.arrange.hit(r.doc.project(), x, y) {
        Hit::Clip { clip, zone, .. } => Some((clip, zone)),
        _ => None,
    };
    assert_eq!(end(r.x(BAR) + 8.0), Some((first, Zone::End)));
    assert_eq!(end(r.x(BAR) + 24.0), Some((second, Zone::Start)));
}

#[test]
fn a_double_tap_and_a_menu_are_about_what_is_under_the_finger() {
    let mut r = Rig::new();
    let id = r.audio(0, BAR, BAR, 0);
    r.arrange.reach = Reach::finger(8.4);
    // 20 px past the clip's end: in reach of a press.
    let (x, y) = (r.x(2 * BAR) + 20.0, r.y(0));
    assert!(matches!(
        r.arrange.hit(r.doc.project(), x, y),
        Hit::Clip { clip, zone: Zone::End, .. } if clip == id
    ));
    assert!(matches!(
        r.arrange.under(r.doc.project(), x, y),
        Hit::Lane { .. }
    ));
    // A long press (a right press) asks for the lane's menu and selects
    // nothing.
    let right = Pointer {
        button: Button::Right,
        ..Pointer::left(x, y)
    };
    let out = r.arrange.press(&mut r.doc, right);
    assert_eq!(out.context_menu, Some(Menu::Timeline));
    assert!(r.arrange.selection.is_empty());
    r.arrange.release(&mut r.doc, right);
    // A double tap is about the empty lane there too: it resets none of
    // the neighbour's handles.
    let before = r.doc.project().clone();
    let out = r.arrange.double_click(&mut r.doc, Pointer::left(x, y));
    assert!(!out.document);
    assert_eq!(*r.doc.project(), before);
}

#[test]
fn a_tap_beside_a_clip_that_slides_a_little_trims_nothing() {
    let mut r = Rig::new();
    r.arrange.snap = Snap::Off;
    let id = r.audio(0, BAR, BAR, 0);
    let before = r.clip(id).1;
    let y = r.y(0);
    let beside = (r.x(BAR) - 20.0, y);
    // A mouse's 3 px would make this slide of 5 px a drag.
    r.arrange.reach = Reach::finger(8.4);
    r.drag(beside, (beside.0 + 5.0, y), false);
    assert_eq!(r.clip(id).1, before);
    // 1.5 mm is a drag.
    r.drag(beside, (beside.0 + 16.0, y), false);
    assert!(r.clip(id).1.start > before.start);
}

/// An instrument's row shows its notes along the whole song: one small
/// rectangle a note, inside the row, the muted ones fainter, and none for
/// what is outside the view.
#[test]
fn zoom_to_fit_takes_in_the_notes() {
    let mut r = Rig::new();
    let home = daw_model::NoteHome::Track(r.tracks[2]);
    let notes = vec![Note::new(TickTime(200 * BAR), TickTime(BEAT), 60, 0.8)];
    r.doc
        .execute(daw_model::commands::AddNotes { home, notes })
        .unwrap();
    r.arrange.zoom_to_fit(r.doc.project());
    let end = r.arrange.view.tick_to_x(r.doc.project().content_end());
    assert!(end <= r.arrange.width, "the last note is in view ({end})");
}

#[test]
fn an_instrument_row_pictures_its_notes() {
    let mut r = Rig::new();
    let note = |start: i64, key: u8| Note::new(TickTime(start), TickTime(BEAT), key, 0.8);
    let mut muted = note(BAR, 64);
    muted.muted = true;
    let far = note(400 * BAR, 67);
    let notes = vec![note(0, 60), muted, note(2 * BAR, 72), far];
    let home = daw_model::NoteHome::Track(r.tracks[2]);
    r.doc
        .execute(daw_model::commands::AddNotes { home, notes })
        .unwrap();
    let tempo = r.tempo.clone();
    let env = Env {
        tempo: &tempo,
        sample_rate: 48_000.0,
        root: None,
        playhead: TickTime(0),
        loop_range: None,
    };
    let (top, bottom) = (
        r.arrange.row_y(2),
        r.arrange.row_y(2) + r.arrange.track_height,
    );
    let beat = r.x(BEAT) - r.x(0);
    let pictured = |r: &mut Rig| -> Vec<(f64, f64, daw_arrange::Rgba)> {
        let scene = r.arrange.scene(r.doc.project(), &env);
        let rects = scene.prims.iter().filter_map(|p| match p {
            Prim::Rect { r, fill } if (r.w - beat).abs() < 0.01 => Some((r.x, r.y, *fill)),
            _ => None,
        });
        rects.collect()
    };
    let shown = pictured(&mut r);
    let xs: Vec<f64> = shown.iter().map(|n| n.0).collect();
    assert_eq!(xs, [r.x(0), r.x(BAR), r.x(2 * BAR)]);
    assert!(shown.iter().all(|n| n.1 > top && n.1 < bottom), "{shown:?}");
    assert!(shown[0].1 > shown[2].1, "higher keys are drawn higher");
    assert_eq!(shown[0].2, shown[2].2);
    assert_ne!(shown[0].2, shown[1].2, "a muted note is fainter");

    // Scrolled to the far note, only that one is drawn.
    r.arrange.view.scroll_x += r.x(400 * BAR) - 100.0;
    let shown = pictured(&mut r);
    assert_eq!(shown.len(), 1, "{shown:?}");
}

/// A clip's frame: its track's colour mixed into the background, grey
/// when muted, the highlight around a selected one, and its name inside
/// the left edge.
#[test]
fn a_clip_is_framed_in_its_tracks_colour_grey_when_muted_and_outlined_when_selected() {
    let mut r = Rig::new();
    let plain = r.audio(0, 0, BAR, 0);
    let selected = r.audio(0, 2 * BAR, BAR, 0);
    let mut c = Clip::new(
        "m",
        TickTime(4 * BAR),
        TickTime(BAR),
        "missing.wav",
        SampleTime(0),
    );
    c.muted = true;
    let muted = c.id;
    r.doc.execute(AddClip::new(r.tracks[0], c)).unwrap();
    r.arrange.selection.insert(selected);

    let project = r.doc.project().clone();
    let tempo = r.tempo.clone();
    let env = Env {
        tempo: &tempo,
        sample_rate: 48_000.0,
        root: None,
        playhead: TickTime(0),
        loop_range: None,
    };
    let scene = r.arrange.scene(&project, &env);
    let pal = r.arrange.palette;
    let color = daw_arrange::track_colors(&project).next().unwrap().1;
    let frame = |id: ClipId| {
        let clip = project.tracks[0].clips.iter().find(|c| c.id == id).unwrap();
        let rect = r.arrange.clip_rect(0, clip);
        let found = scene.prims.iter().find_map(|p| match p {
            Prim::RoundRect {
                r,
                radius,
                fill,
                stroke,
                stroke_width,
            } if *r == rect => Some((*radius, *fill, *stroke, *stroke_width)),
            _ => None,
        });
        found.expect("the clip is drawn")
    };
    let bg = pal.background;
    assert_eq!(
        frame(plain),
        (3.0, bg.mix(color, 0.30), bg.mix(color, 0.85), 1.0)
    );
    assert_eq!(
        frame(selected),
        (3.0, bg.mix(color, 0.30), pal.highlight, 2.0)
    );
    let grey = pal.disabled_text;
    assert_eq!(
        frame(muted),
        (3.0, bg.mix(grey, 0.30), bg.mix(grey, 0.85), 1.0)
    );
    let name_x = scene.prims.iter().find_map(|p| match p {
        Prim::Text { r, text, .. } if text == "audio" => Some(r.x),
        _ => None,
    });
    // A pixel of frame, the inset, and the room of the fade handle.
    let handle = r.arrange.handle_px + 2.0;
    assert_eq!(name_x, Some(r.x(0) + 1.0 + 4.0 + handle));
}

/// A finger on the timeline, as a front end drives it: each thing the
/// toolkit sees goes to the [`TouchSequence`], and what that answers to
/// the view.
struct Finger {
    touch: TouchSequence,
    /// The menus the view asked for.
    menus: Vec<Menu>,
}

impl Finger {
    const SLACK: Slack = Slack {
        hold: 10.0,
        tap: 25.0,
    };

    fn new() -> Self {
        Self {
            touch: TouchSequence::default(),
            menus: Vec::new(),
        }
    }

    fn route(&mut self, r: &mut Rig, inputs: Vec<Input>) {
        let tempo = r.tempo.clone();
        let env = Env {
            tempo: &tempo,
            sample_rate: 48_000.0,
            root: None,
            playhead: TickTime(0),
            loop_range: None,
        };
        for input in inputs {
            let out = r.arrange.input(&mut r.doc, &env, input);
            self.menus.extend(out.context_menu);
        }
    }

    fn down(&mut self, r: &mut Rig, x: f64, y: f64) {
        let pans = r.arrange.touch_pans(r.doc.project(), x, y);
        let menu = Surface::has_menu_at(&r.arrange, x, y);
        let inputs = self
            .touch
            .press(Pointer::left(x, y), pans, menu, Self::SLACK);
        self.route(r, inputs);
    }

    fn slide(&mut self, r: &mut Rig, x: f64, y: f64) {
        let inputs = self.touch.slide(Pointer::left(x, y), Some((x, y)));
        self.route(r, inputs);
    }

    fn up(&mut self, r: &mut Rig, x: f64, y: f64) {
        let inputs = self.touch.lift(Pointer::left(x, y));
        self.route(r, inputs);
    }

    fn held(&mut self, r: &mut Rig) {
        let inputs = self.touch.held();
        self.route(r, inputs);
    }
}

#[test]
fn a_finger_scrolls_taps_drags_and_holds_on_the_timeline() {
    let mut r = Rig::new();
    let id = r.audio(0, 0, BAR, 0);
    let mut finger = Finger::new();
    let (clip, empty) = ((r.x(BAR / 2), r.y(0)), (r.x(BAR * 3), r.y(1)));

    // A tap on the clip selects it, as a click does.
    finger.down(&mut r, clip.0, clip.1);
    finger.up(&mut r, clip.0, clip.1);
    assert!(r.arrange.selection.contains(&id));

    // A slide over empty space scrolls the view and leaves the selection.
    let before = r.arrange.view.scroll_x;
    finger.down(&mut r, empty.0, empty.1);
    finger.slide(&mut r, empty.0 - 60.0, empty.1);
    finger.up(&mut r, empty.0 - 60.0, empty.1);
    assert_eq!(r.arrange.view.scroll_x, before + 60.0);
    assert!(r.arrange.selection.contains(&id));
    finger.down(&mut r, empty.0, empty.1);
    finger.slide(&mut r, empty.0 + 60.0, empty.1);
    finger.up(&mut r, empty.0 + 60.0, empty.1);
    assert_eq!(r.arrange.view.scroll_x, before);

    // A tap there deselects, as a click does.
    finger.down(&mut r, empty.0, empty.1);
    finger.slide(&mut r, empty.0 + 12.0, empty.1);
    finger.up(&mut r, empty.0 + 12.0, empty.1);
    assert!(r.arrange.selection.is_empty());

    // A slide from the clip drags it.
    finger.down(&mut r, clip.0, clip.1);
    let bar = r.x(BAR) - r.x(0);
    finger.slide(&mut r, clip.0 + bar, clip.1);
    finger.up(&mut r, clip.0 + bar, clip.1);
    assert_eq!(r.clip(id).1.start, TickTime(BAR));
    assert!(finger.menus.is_empty());

    // A held finger opens the menu of what is under it, and the lift
    // that follows leaves the clip where it is.
    let on = (r.x(BAR + BAR / 2), r.y(0));
    finger.down(&mut r, on.0, on.1);
    assert!(finger.touch.awaits_hold());
    finger.held(&mut r);
    finger.up(&mut r, on.0, on.1);
    assert_eq!(finger.menus, [Menu::Clips]);
    assert_eq!(r.clip(id).1.start, TickTime(BAR));
    // Held over empty space: the timeline's, and nothing stays selected.
    finger.down(&mut r, empty.0, empty.1);
    finger.held(&mut r);
    finger.up(&mut r, empty.0, empty.1);
    assert_eq!(finger.menus, [Menu::Clips, Menu::Timeline]);
    assert!(r.arrange.selection.is_empty());
}
