# Pitfalls that have cost time before

Each of these compiled, or looked right, and was wrong. Add to the list
when you find another; remove an entry when the code makes it impossible.

Paths without a crate are in `crates/daw-app/`.

## QML

- **Bindings on a revision counter.** A binding written as a block,
  `{ revision; return x }`, may not be evaluated again when `revision`
  changes. Write `revision >= 0 ? x : fallback`.
- **One polling timer.** `UiClock.qml` owns the only timer that polls.
  Polled state listens to `UiClock.onTicked` (about 30 a second), `onSlow`
  or `onFrame` (while playing); views redraw on `UiClock.revised`. Do not
  add a repeating `Timer` to a view. A one-shot delay (a long press, a
  debounced save) is fine.
- **Singleton state follows the app through `sync()`,** which `UiClock`
  calls on every revision. A property that looks stale is usually missing
  from a `sync()`.
- **Callbacks that outlive their item.** A callback handed to something
  that lives longer than the menu or delegate that made it (the plugin
  browser's pick, for example) must live in the window, and find its
  target by a stable id, never by row.
- **Modifier-clicks on controls.** A `TapHandler` on a button or delegate
  does not stop the control's own click, and a child with `z < 0` gets
  events after its parent. Use a `MouseArea` that accepts only that press.
- **List literals** cannot mix ids with inline objects or use spread.
- **New QML files** are listed in `QML_FILES` in `build.rs`; singletons
  are registered there with `.singleton(true)` instead.
- **QML is compiled ahead of time,** which is stricter than at run time:
  no default parameter values in functions, no inline objects in an
  `actions: [...]` list.
- **Two QML files must not name each other as property types.** Qt 6.8
  (the Debian 13 job) refuses to load both ("Cyclic dependency
  detected"); newer Qt loads them, so only that job shows it. Give the
  inner one what it needs as properties and signals, and type the outer
  one's reference to it as `Item`. Using the other file's enum, or
  making it in a delegate, is fine.
- **An action with a shortcut belongs to an item.** An open popup that is
  modal or closes on Escape (a dialog, a menu, a modal drawer; not a
  tooltip) blocks the shortcut of an action whose parents lead to an
  `Item`. An action that is a property of the window or of a `QtObject`
  is blocked only while a visible button shows it, and otherwise acts on
  the project behind the dialog. `Main.qml` keeps the window's actions in
  its `windowActions` item. A popup under which the keys must go on
  working (the metronome's settings) is not modal and closes on Escape by
  its own key handler. `tests/keys/KeysTest.qml` presses keys under both.
- **A menu that shows an action is a `LazyMenu`.** While a menu with an
  item that has `action:` exists and was never opened, a dialog does not
  block that action's shortcut: Delete, Cut, Paste, M and the arrows
  edited the clips and notes behind every dialog until each context
  menu of the page had been opened once (not every key did: Duplicate
  never acted). Why is not established. A `LazyMenu` builds its menu
  when it opens and drops it when it closes, so no such menu exists
  meanwhile. `tests/menus.rs` finds the usual spellings of a plain menu
  with an action (it says which); `tests/keys/PageKeysTest.qml` presses
  the keys. Still open (issue #406): while such a menu is open, its keys
  act on every second press in a row, under a dialog too.
- **A control's own change leaves its binding.** A click toggles a
  checkable button, check box, switch, menu item or action from C++, and
  that does not remove `checked: something`: when `something` changes,
  the control follows. So a handler whose setter always stores the value
  and notifies (a setting, the metronome) needs nothing more. Only where
  the change can be refused (an edit of the project), or picking the
  checked entry of a menu again unchecks it, nothing notifies and the
  control stays wrong: there the handler ends with
  `checked = Qt.binding(() => something)`, which reads the value again
  (a plain `checked = something` would remove the binding). The same
  holds for a spin box's `value` and a combo box's `currentIndex`, which
  a new model also puts back without a notice (`onModelChanged`).
- **A button is drawn as switched on only when it is `checkable`.** The
  desktop style ignores `checked` otherwise. A button that shows an
  action without taking it as `action` is checkable, binds `checked` and
  `enabled` to the action's and triggers it in `onClicked`.
- **`SelfTest.qml` finds toolbar actions by index.** A change that moves,
  adds or removes an action usually means updating it.
- **Pointer and touch** on the timeline and piano roll go through
  `CanvasPointer.qml` and the toolkit-free `daw_arrange::{Surface, Input}`;
  do not add a second path. What a finger means (scroll, tap, drag, held
  for the menu) is `daw_arrange::TouchSequence`'s to say, not QML's. Touch needs larger reach than a mouse; see the
  scripted touch test in [docs/testing.md](../testing.md).

## CXX-Qt bridges

- **Names.** Only an `extern "RustQt"` block with `#[auto_cxx_name]`
  turns `row_of` into `rowOf`. Elsewhere add `#[cxx_name = "rowOf"]`, or
  the method compiles and QML throws at run time.
- **Qenums mirror Rust enums name for name** (message contexts and
  reasons, for example). Add the value on both sides in the same change.
- **One bridge per file.**
- **Do not name a method `label`, in any crate,** unless it gives an undo
  step name: `crates/daw-app/tests/edit_names.rs` scans every crate's
  `src/` and reads `fn label(&self)` and lines starting `let label = ` as
  step names.
- **KDE Frameworks calls without Rust bindings** live in
  `src/cpp/kadence.cpp`, reached through plain `cxx`.
- **The integration tests link the library,** so `daw-app` is a lib and a
  bin; test-only bridges live in `test_helper.rs`.
- `qqc2-desktop-style` needs a `QApplication`, not a `QGuiApplication`.

## Editing and undo

- **A drag is one undo step.** Gestures record through
  `daw_arrange::DragStep`, and Escape ends them with `Document::abandon`.
  A drag built from separate commands leaves several steps behind.
- **View state that edits move** (a time range, a selection) must say
  what happens to it on undo, and have a test for it.
- **Ids of sounding notes are unique and stable;** the player keys on
  them. Anything that makes one stored note sound more than once must
  derive an id per sounding.

## Audio tests

- **Never link `system:` ports in a test.** On PipeWire's JACK they are
  the default sink and source, which means real speakers and a real
  microphone. Tests use the fake hardware client. Mind the default:
  `HostConfig::default()` in `daw-session` connects to the physical ports
  on start, as the app should. A test or tool starts from
  `HostConfig::quiet(name)`, which connects to nothing; the app's test
  modes do.
- **PipeWire shows other clients' ports and links asynchronously.** Wait
  until a port is visible before connecting to it.
- **Client names carry the process id:** PipeWire does not rename
  duplicates, and tests run in parallel processes.
- **JACK tests run with `--test-threads 1`;** jackd under parallel load
  sometimes never runs a client's callback.
- **`assert_no_alloc` called directly only warns** in this workspace; use
  `daw_test_support::no_alloc`, which fails the test.
- **Golden audio files:** set `KADENCE_UPDATE_GOLDEN` only after an
  intended change, and listen to or diff the result before committing.

## Tooling

- **Clippy** rejects `to_*(&self)` on `Copy` types; take `self`.
- **`Cargo.lock` conflicts:** regenerate, do not hand-merge.
- **Generating files by slicing line ranges** out of others breaks at the
  seams; compile after every such step.
- **A renamed CI job** needs the branch ruleset updated with it; see
  [pull-requests.md](pull-requests.md#required-checks).
