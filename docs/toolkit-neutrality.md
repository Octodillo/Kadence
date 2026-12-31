# Toolkit neutrality

Kadence's Plasma app is one front end. A GNOME one (GTK 4 and libadwaita)
may follow, on the same engine. This page says where the line between the
two runs today, what is on the wrong side of it, and the order in which it
moves. It was written from `main` at `cd02d50` (2026-11-19).

**Where it stands (2026-12-05):** the move is made. The application logic
is the crate `daw-frontend`, which builds and is tested without Qt, and
`daw-app` holds only the Qt binding. CI refuses a dependency on a known
toolkit binding in any other crate (`ci/check-toolkit-free.py`, which
goes by a list of crate names), and a build script or a `link`
attribute there that links a toolkit's library. Of the logic that sat in Qt-bound
code, all nine items of the audit have moved, and of what a later
review found (issue #325) the items after them. The sections below are the audit
as written, with notes where something has been done.

## Summary

Nothing below the app knows about Qt. The engine crates (`daw-core`,
`daw-model`, `daw-engine`, `daw-session`, `daw-arrange`, `daw-pianoroll`,
the plugin and backend crates) have no Qt dependency, and their APIs take
and return plain Rust types. The arrange view and piano roll already hand
the front end a toolkit-neutral `daw_arrange::Scene` to paint, and take
neutral `Pointer` input.

The problem is one level up. About 12,000 lines of application logic that
use no Qt type at all live inside `daw-app`, the Qt crate: the app state,
the audio start-up policy, the mixer, automation lanes, device parameters,
tracks, transport, recording, export, recovery and settings. A second front
end cannot depend on `daw-app`, since that crate cannot be built without Qt
6, KDE Frameworks and `qmake` (`build.rs`). Every one of those modules would
have to be copied. They also cannot be tested where Qt is missing, which is
why `tests/song.rs`, the end-to-end song test, lives in `daw-app` even
though "No Qt runs here".

So the plan is to move that layer into a new toolkit-neutral crate,
`daw-frontend`, and leave `daw-app` as the Qt binding: `cxx-qt` objects
that turn its state into Qt types and back, the QML, and the C++ start-up.

## The layers

| Layer | Crates | Toolkit |
|---|---|---|
| Engine, model, plugins, audio | `daw-core`, `daw-model`, `daw-engine`, `daw-session`, `daw-backend`, `daw-devices`, `daw-media`, `daw-midi`, `daw-plugin*` | none |
| Editors (scene + input) | `daw-arrange`, `daw-pianoroll` | none |
| Application logic | `daw-frontend` (inside `daw-app` when this was written) | none |
| Bridge objects | `daw-app/src/`: `bridge.rs`, `*_bridge.rs`, `project.rs`, `arrange_view.rs`, `piano_roll.rs`, `test_helper.rs`, `paint.rs`, `qt_lists.rs`, `ffi.rs`, `kconfig.rs`, `lib.rs` | Qt (`cxx-qt`; `ffi.rs` is plain `cxx`) |
| Views | `daw-app/qml/*.qml`, `daw-app/src/cpp/*` | Qt Quick, Kirigami, KF6 |

## What was in `daw-app` and uses no Qt

*Done: these are now `daw-frontend/src/`, with `tests/song.rs` and
`run_plugin_child`.*

These modules import no Qt type and no bridge module. Lines include their
unit tests, as counted when this audit was written:

| Module | Lines | What it is |
|---|---|---|
| `state.rs`, `state/tests.rs` | 1,859 | `AppState`: the open document, engine, views, autosave, recovery, plugin catalog; the GUI-thread `with` |
| `session_mixer.rs`, `session_mixer/automation_write.rs` | 2,035 | `AppMixer`: strips, sends, inserts, touch-write automation |
| `device_panel.rs` (since then `device_params.rs`, without the panel) | 1,394 | The device panel's parameters and their values |
| `lanes.rs` | 1,072 | Automation lane modes, parameter names and ranges |
| `audio.rs` | 780 | `AudioControl`: the audio settings, start-up fallbacks, restarts and the problem on show (added by item 3 below) |
| `engine.rs` | 869 | `EngineHandle`, `SessionEngine`, `StubEngine`, plugin loading |
| `settings.rs` | 672 | Settings and their stores (`KConfigStore` is in `kconfig.rs`, on the Qt side) |
| `message.rs` | 664 | `Message` and its `Fields` (context, reason, arguments) |
| `recording.rs` | 611 | MIDI and audio takes |
| `recovery.rs` | 550 | Scratch folders, locks, recovery candidates |
| `instrument.rs` | 520 | The instrument choices |
| `tracks.rs` | 503 | Track rows and their edits |
| `export.rs` | 491 | Export Song |
| `transport.rs` | 267 | Play, stop, record, tempo, count-in |
| `mixer.rs` | 231 | Strip ids, kinds, meter ballistics |
| `demo.rs`, `paths.rs`, `double_click.rs` | 364 | Demo song, data paths, undoing a slider's clicks when a double-click resets it |

`tests/song.rs` uses only these modules and would move with them.
`run_plugin_child` in `lib.rs` uses no Qt either, and every front end needs
it: the neutral code starts plugin hosts and scans by running the current
executable again (`HostLauncher::current_exe`, `Scanner::current_exe`), so
the binary must answer `--plugin-host` and `--scan` before anything else.
`tests/edit_names.rs` and `tests/device_names.rs` check the QML translation
tables and stay.

## Logic that sits in Qt-bound code

These are the places where a second front end would have to write the same
decision again, because it is made in a bridge object or in QML rather
than in the neutral layer. All nine are done; they are kept here
as found, each with a note on where the logic is now.

1. **The frame tick** (`project.rs`, `Project::tick`). The order in which
   each frame ticks the engine, mixer and plugins, resyncs a refused
   update, polls peaks, routes live MIDI, follows the playhead, polls the
   recording and autosaves is app policy written inside a `cxx-qt`
   invokable. It belongs in `AppState::tick`, with the bridge only
   refreshing its properties after it. *Done: `AppState::tick`.*
2. **The beat's schedule** (`qml/UiClock.qml`). Each beat QML calls
   `Project.tick`, `Transport.sync`, `Plugins.tick` and, while one runs,
   `Exporter.poll`; every few beats `Engine.poll` and then
   `AppSettings.refreshMidi`, in that order so MIDI ports are made on the
   audio left after a restart. Meters tick from `MeterClock.qml`.
   `Plugins.tick` also calls `tick_plugins` a second time after
   `Project::tick` has. The schedule belongs in the neutral layer, which
   says each beat what changed; a front end only refreshes what it shows.
   *Done: `clock.rs`. A front end's timer triggers `Clock::trigger`, which
   runs `AppState::tick` when a beat is due and returns the `Step`s to
   take after it, in order, and `Clock::interval` says how long the timer
   waits next; `UiClock.qml` keeps the timer and passes each step to the
   bridge that shows it. `Plugins` no longer ticks the scan
   itself.*
3. **Audio start-up and restart** (`bridge.rs`). `start_audio` (the
   fallback order when saved settings are refused), `replacing_session`,
   `poll_audio`, and `status_error` (which error stays on show) are all
   neutral decisions; `status_error` compares raw `qenum` numbers to do it.
   They should move next to `EngineHandle`, with a neutral enum for the
   context (named apart from the bridge's `ErrorContext` qenum) that the
   bridge maps to its `qenum`. *Done: `audio.rs`, whose `AudioControl`
   the `Engine` bridge shows; the context is `NoticeContext`.*
4. **Settings storage** (`settings.rs`). The module is neutral apart from
   `KConfigStore`, which calls KConfig through `ffi.rs`. The
   `SettingsStore` trait already separates them: `KConfigStore` moves to
   the Qt side, and a GNOME front end would implement `SettingsStore` over
   GSettings or a key file. *Done: `kconfig.rs`. The front end also
   tells the state where the saved settings are
   (`state::start_at_settings`), so `state.rs` names no store.*
5. **Plugin browser folders** (`plugins_bridge.rs`). `display_folder`,
   `shown_folders`, `home_folder`, `same_rows`, `format_at` and the filter
   construction (`filter_for`) are decisions inside the bridge.
   *Done: `plugin_browser.rs`, which also has the edits of the user's own
   folders (`AppState::add_plugin_folder`, `remove_plugin_folder`) and
   `shown_format_folders`. The bridge turns QML's numbers and its kind
   `qenum` into theirs.*
6. **Device and instrument lists** (`settings_bridge.rs`,
   `instruments_bridge.rs`, `plugin_editors_bridge.rs`). `midi_label`,
   `source_rows`, `choice_at` and the plugin-device lookups are only called
   from bridges.
   *Done: `midi_sources.rs` (the label, the rows, and the edits of which
   sources are listened to) and `plugin_editors.rs`
   (`AppState::poll_plugin_editors`); `AppState::device_by_id` is the one
   lookup of a device by the id views name it with. `choice_at` stays in
   the bridge: all it does is compare QML's `int` revision and call
   `InstrumentChoices::get`.*
7. **The transport display** (`transport_bridge.rs`, `Shown::of`): whether
   bar and beat come from the engine or the document, and the "bar.beat"
   and "m:ss.s" texts. Also the window title's fallback from the project's
   name to the bundle's (`project.rs`, `shown_name`).
   *Done: `transport.rs` has `TransportView` and
   `AppState::transport_view`, and the transport's actions that were
   written in the bridge too (play, stop, record, go to start, loop, the
   click settings); `AppState::shown_name` is the title's name.*

   Some of these were Qt-shaped: `filter_for` took a `qenum`, the
   editor lookup took a `QString` (and repeated the device panel's), and
   `choice_at` takes `i32` rows and revisions. Those that moved have
   neutral signatures (`usize`, `&str`, a Rust enum) and the bridge
   converts; `choice_at` is such a conversion and stays (see item 6).

8. **Tap tempo** (`TransportBar.qml`, `tap`). The averaging and reset
   rules are in JavaScript. They belong in `transport.rs`.
   *Done: `AppState::tap_tempo`, over the taps the state keeps; the
   button calls `Transport.tap`.*
9. **Closing with unsaved work** (`Main.qml`, `hasUnsavedWork`). Stopping a
   take before asking about unsaved changes is policy; the dialogs around
   it are view code and stay.
   *Done: `AppState::has_unsaved_work`, which `Project.hasUnsavedWork`
   calls and shows the result of.*

A later review (issue #325) found decisions that had stayed in bridges or
come back with new features. Those moved so far:

10. **How saved settings reach the state** (`settings_bridge.rs`,
    `transport_bridge.rs`). Two bridges loaded the MIDI, general and click
    settings in their own start-up code, and `AppSettings` decided what a
    general setting does (the autosave interval, the note preview, return
    on stop, follow) and held the longest autosave interval to a rule of
    its own. *Done: `saved_settings.rs`. The state takes the saved MIDI,
    general and click settings when it is created
    (`AppState::load_settings`; the `Engine` bridge still hands the saved
    audio settings to `AudioControl::start`, and plugin folders and the
    recent list are read where they are used),
    `AppState::change_general` brings a change into range
    (`GeneralSettings::in_range`, which loading uses too), saves it and
    puts it in effect, and the bridges show `AppState::general`. A chosen
    tempo or time signature that cannot be set is reported by
    `AppState::choose_bpm` and `choose_meter`, as a tapped one is.*
11. **What the window's commands do** (`arrangement_bridge.rs`,
    `project.rs`, `piano_roll.rs`). The bridges chose what Zoom In and Out
    keep in place, put the first file picked to import on the selected
    track and the rest on new ones, at the playhead, selected a track by
    writing the view's field, dropped a recent project that is gone,
    ordered the session's start and the plugin scan, and reported a
    failed Undo or Redo. *Done: `actions.rs` (`AppState::zoom`,
    `import_picked_audio`, `open_recent`, `undo`, `redo`),
    `AppState::start`,
    `AppState::select_track` beside `select_track_by`, and
    `Arrange::has_selection`.*
12. **The note editor's bridge** (`piano_roll.rs`). It ordered what brings
    the editor up to date before it paints, picked Humanize's seed, and
    spelled the three ways an instrument's notes show as the numbers 0, 1
    and 2, which `InstrumentList.qml` spelled again as an enum of its own
    (an unknown number meant shown). *Done:
    `AppState::prepare_notes_view` and `humanize_notes`; the numbers are
    the bridge's `PianoRoll.NoteView` enum, which QML uses too, and a
    value that names no view is ignored.*
13. **What QML still ordered and limited** (`UiClock.qml`,
    `TransportBar.qml`, `RowHeader.qml`, `TrackHeader.qml`). QML spelled
    the order a change to the project is shown in (track list, transport,
    arrangement, then the views), ran the state's whole beat after an edit
    through the Mixer to show it, and wrote the limits of tempo and time
    signature a second time. *Done: `Clock::REVISION` is the order, taken
    by `Clock.revise`; the rows call `Project.sync`, which shows an edit
    without a beat; the transport bar reads its limits and its beat note
    values from `Transport`, which has them from `TempoData`, and leaves
    holding a dragged tempo to them to `choose_bpm`. Left in QML as how
    the control is shown: a step of the wheel, an arrow key or a third of
    a grid unit of drag is one beat per minute. Still each caller's own:
    showing a Mixer edit at once (the rows do, the Mix page waits for the
    beat), where `Tracks`, `Transport` and `Arrangement` say `edited` and
    the clock shows it (#326).*

14. **Which context menu opens** (`ArrangePage.qml`, `EditPage.qml`). The
    views told QML where a right click landed and QML picked the menu;
    for the Menu key QML picked again from the selection, and looked up
    the selected points' shape for the point menu. The Arrange page also
    switched its timeline menu's Delete off for clips selected elsewhere.
    *Done: `daw_arrange::Menu` and `daw_pianoroll::Menu` name the menu,
    with the points' shape; a press asks for one in its outcome, the Menu
    key through `selection_menu`, and the views pass it on as one signal
    per menu. A right click beside the clips now deselects them, so the
    shared Delete is right there without a second rule.*

15. **Which tracks the note editor lists** (`InstrumentList.qml`,
    `InstrumentStrip.qml`, `EditPage.qml`). The list, its strip and a
    function of the page each compared the track's kind with the
    instrument kind. *Done: the `takesNotes` role of `Tracks`, from
    `TrackKind::takes_notes`, is the one answer; the list and the strip
    show the rows that have it, the track header shows its MIDI input by
    it, and the page's function, which only the self test called, is the
    self test's. The rows of other tracks are still made and kept out of
    sight, and of assistive tools by `Accessible.ignored` (their contents
    are still there, as invisible): both views take a track's row in
    `Tracks` as their own. Since the audio clips show behind the notes,
    the list has the audio tracks too: which rows it shows is the
    `besideNotes` role, from `daw_frontend::page::beside_notes`, and
    `takesNotes` stays the answer to what an instrument's row has (the
    eye, the MIDI input).*

16. **What a finger means** (`CanvasPointer.qml`). Whether a finger
    scrolls or edits, when its slide stops being a tap, when holding it
    becomes a right click and the click a tap on empty space is replayed
    as were a state machine in JavaScript, which no test without Qt
    could drive. *Done: `daw_arrange::TouchSequence` follows one finger
    from press to lift and answers the `Input`s the view gets; the views
    hold one each and pass QML's `touchPress`, `touchMove`,
    `touchRelease`, `touchHeld`, `touchDoubleTap` and `touchCancel` to
    it. QML keeps what is Qt's: telling a finger from a mouse, the
    long-press timer (it runs while the view's `touchHolding` says so),
    the drag distance, and the middle button's drag of the view.*

## Leaks in the other direction

No Qt type appears in an engine API. A few names were shaped for Qt and are
fine to keep, but are worth knowing:

- Bridges pass row indices and revisions as `i32` because QML numbers are
  `int`; the neutral types use `usize` and `u64`, and the conversions
  (`instruments_bridge::revision_i32`) belong on the Qt side (see item 6).
- `daw_core::plugin` documents a format id as "QML's `formatId`"; the id
  itself is neutral.
- `daw_arrange::Palette` names Breeze colours as defaults for tests and
  headless rendering. A GNOME front end passes its own theme's colours.

## User-facing words

Messages reach the view as a structured `message::Fields` (context, reason,
file, numbers), and the sentences are written in QML with KI18n. That keeps
translation in the toolkit's own system, but every sentence would be
written again for GNOME, and so would the number formatting rules in
`ValueText.qml` (rounding, when Hz becomes kHz, how silence is worded;
the silence threshold itself comes from Rust).

Edit names in the undo history and built-in device names work the same way:
English keys in Rust, translated by tables in `EditNames.qml` and
`DeviceNames.qml`.

That is a choice to make when a GNOME front end starts, not now: either
each front end keeps its own wording, or wording moves into Rust behind
gettext (KI18n reads the same catalogues) and both front ends share it. The
move below keeps `Fields` exactly as it is, so either choice stays open.

## Paint, input and timers

- **Paint**: `paint.rs` and `cpp/scenepainter.cpp` turn a `Scene` into
  `QPainter` calls. A GNOME front end would do the same with GSK or Cairo
  in a `GtkWidget::snapshot`.
- **Input**: `paint.rs` (`pointer`, `cursor_shape`) turns Qt pointer
  events and cursors into `daw_arrange`'s, and the views get double-clicks
  from Qt through their `double_click` invokables.
- **Timers**: QML's `UiClock` is the only clock that polls app state (other
  QML timers are view details: the long press, whose meaning is
  `TouchSequence`'s, a debounce before saving a layout). GTK would use a frame clock tick callback. Once the
  beat's schedule is neutral (items 1 and 2, both done), a front end
  only calls it.
- **Plugin editors** open in their own X11 windows through
  `daw-plugin-window`, which is toolkit-neutral but names Kadence's
  `WM_CLASS` itself; a front end with another app id would pass its own.

## The move, in order

Each step is its own pull request, and each leaves the app working.

1. **This audit.** *Done.*
2. **Cleanup inside `daw-app`** (items 1 to 9 above, in one or two PRs):
   move the neutral logic out of bridges and QML into the neutral
   modules, with tests; move `KConfigStore` next to `ffi.rs`. No behaviour
   change. *All nine are done: items 1, 3 and 4 before the move, the
   rest after it, from a bridge or QML straight into `daw-frontend`.*
3. **Create `daw-frontend`** and move the neutral modules, `tests/song.rs`
   and `run_plugin_child` into it with `git mv`, so history follows.
   `daw-app` depends on it and re-exports nothing; bridges import from
   `daw_frontend`, and `main.rs` calls `daw_frontend::run_plugin_child`.
   The private modules (`demo`, `paths`, `recording`, `transport`) and the
   `pub(crate)` items bridges use become public; the `#[cfg(test)]` hooks
   that bridge tests use (`StubEngine`'s, `AppState::with_engine`) go
   behind a `test-support` feature. Doc links to `crate::run_plugin_child`
   and `crate::tracks_bridge` are rewritten. This is done once the open
   pull requests that touch `lanes.rs`, `message.rs`, `engine.rs` and
   `project.rs` have merged, so they do not have to follow a rename.
   *Done, with two differences. Of the private modules only `demo` and
   `transport` became public (`transport` for a doc link at first; since
   item 7 the bridge uses its types); nothing outside the crate uses `paths` or `recording`.
   And no `test-support` feature was needed: once the audio policy
   tests had moved with `audio.rs`, no bridge test used those hooks, and
   no `pub(crate)` item was used from a bridge.*
4. **Guard the line**: a CI check that no crate except `daw-app` depends on
   `cxx-qt` or `cxx`. The fast job's `--workspace --exclude daw-app` then
   builds and tests `daw-frontend` without Qt as it is. The Arch job's
   song-test filters (`package(daw-app) and binary(song)`) move to
   `daw-frontend`, and the fast job leaves the song test to that step.
   *Done: `ci/check-toolkit-free.py`, which follows dependencies through
   other crates too and also names GTK's bindings, so the line holds when
   a second front end arrives (it is then added to the script's
   `FRONT_ENDS`). Since #325 it also knows the other C++ binders, KDE
   Frameworks' crates, what GTK stands on (glib, gio, pango, cairo), the
   window makers and more Rust toolkits by name. It also builds
   everything below the front ends (`cargo check`, every feature) and
   fails when a build script that runs for it links a library of Qt, KDE,
   GTK or what GTK stands on, or has the linker search a toolkit's folder;
   and it fails when the source of a crate kept in this repository
   (`third_party/livi` too) names such a library in a `link` attribute.
   It cannot see a library that is named only in linker arguments, a
   `link` attribute a macro writes, nor logic left in a bridge or in QML:
   that half of the rule is a reviewer's. `ci/test-check-toolkit-free.py`
   tests its rules.*

After that a GNOME front end is a new crate beside `daw-app` that depends on
`daw-frontend`, implements `SettingsStore`, paints `Scene`, runs the beat,
and words `Fields`. It is not planned yet.
