# Code rules

## Quality comes first

Clean, DRY, explorable, manageable code is a priority of the project, not
a nice-to-have. In practice:

- **Rewrite properly instead of patching around.** When a component no
  longer fits what it must do, replace it; do not add a special case that
  makes today's test pass.
- **Cleanup before feature.** When a feature needs a shared piece changed
  (a model type, a drawing helper, a QML component), restructure that
  piece in its own PR, with no behaviour change, and build the feature on
  the result. Large layout changes done any other way pile up cruft.
- **One place for each decision.** Before writing a helper, look for the
  one that exists; if two places need the same logic, move it to where
  both can reach it. A second copy is a review finding.
- **Explorable.** Modules are named for what they hold, public items have
  doc comments that say what they are for, and a file that has grown
  several jobs is split.
- **Follow-ups are issues.** What a PR knowingly leaves out is written
  down as an issue and named in the PR description.

## Where logic goes

The engine and everything below the UI must build and test without a UI
toolkit, so that another front end (GNOME, for one) can reuse it.
[docs/toolkit-neutrality.md](../toolkit-neutrality.md) has the full
picture.

- **`daw-frontend`** holds the application's decisions: app state, audio
  settings, mixer, tracks, transport actions, recording, export, recovery,
  clipboard, the UI clock. New app logic goes here and is tested here,
  against the stub engine, with no Qt (`cargo test -p daw-frontend --lib`).
- **`daw-arrange`, `daw-pianoroll`, `daw-midi`** hold the editors:
  geometry, hit testing, gestures, edit commands and display lists.
- **`daw-app`** binds those to Qt: CXX-Qt bridges, painting of display
  lists, list models, QML. A bridge method converts types and calls into
  `daw-frontend`; it does not decide anything. QML lays out and words
  things; it does not hold rules either.
- `ci/check-toolkit-free.py` fails CI when any crate other than a front
  end reaches a toolkit binding or links a toolkit's library. Do not add
  a crate to its `FRONT_ENDS` to get past it.
  `ci/test-check-toolkit-free.py` tests the script; run it after
  changing it.

Real-time code (anything the audio callback runs) must not allocate, lock
or block. Tests prove it with `daw_test_support::no_alloc`; see
[docs/testing.md](../testing.md).

## User interface

- Follow the KDE Human Interface Guidelines: Kirigami components, Breeze
  icons and metrics, standard shortcuts, standard dialogs. No custom
  widget where Kirigami or Qt Quick Controls has one.
- It must work on any Plasma setup: light and dark schemes, 100% and 200%
  scaling (CI takes screenshots of all four), mouse, keyboard and touch.
- Keep the window as simple as it is. When a control is missing, find it
  a place in the existing layout (a toolbar action, a row menu, a drawer)
  before adding a new panel.
- Look at the screenshots your change produces before asking for review.

## Messages, names and translation

Rust never holds an English sentence for the user. The QML files named
here are in `crates/daw-app/qml/`.

- Errors carry data, not text. The app reports with
  `AppState::report(Message)`; a `Message` becomes `Fields` (a context, a
  reason, and names or numbers), and `qml/ProjectMessageText.qml` writes
  the sentence with `i18nc`. Engine errors work the same way through
  `qml/EngineErrorText.qml`.
- To add a message: add a `Reason` (and a `Context` if needed) in
  `daw-frontend/src/message.rs`, the matching qenum value in the bridge,
  name for name, and the QML case.
- Undo and redo step names are translated through `qml/EditNames.qml`,
  and device and parameter names through `qml/DeviceNames.qml`. Two tests
  scan every crate and fail on a missing or a stale entry. They are in
  `daw-app` (`tests/edit_names.rs`, `tests/device_names.rs`), so they need
  Qt: `cargo test -p daw-app --test edit_names --test device_names`.
  Without Qt, a new step name in `daw-model` or a new parameter in
  `daw-devices` looks green locally and fails on the Arch and neon jobs.
  `tests/menus.rs` is a third scan there, of the QML files, for a menu
  that shows an action and is not a `LazyMenu` (see the gotchas).
- Default names (project, master, new tracks, clips) are worded in QML
  and stored empty or passed in; never store an English default in the
  model.
- `po/kadence.pot` is checked in CI: run `po/extract-messages.sh` in any
  PR that adds or changes an i18n string.

## File format and other versions

The project file rules are in
[docs/project-format.md](../project-format.md#versioning-and-migration).
The short form:

- Any change an older build could not read or write back correctly raises
  `daw_model::SCHEMA_VERSION` by one, even an optional field with a
  default.
- Each bump appends one migration to `MIGRATIONS`, adds
  `tests/schema/v<N>.keys` (never edit an old list), and adds a row to the
  history table in the format document.
- Versions are taken in merge order. Two open PRs that both bump the
  version conflict by design: do them one after another, and the later one
  appends after the earlier.
- View state that is not part of the song (which instruments an editor
  shows, for example) does not belong in the project file.

Other formats have their own version constant next to their code: the
clipboard (`daw_model::clipboard`), the sandbox's shared memory
(`daw-plugin-host`), the plugin scan cache (`daw-plugins`), built-in
device state (`daw-devices`) and peak files (`daw-media`). Raise the one
you change.

## Dependencies

`cargo deny` checks licenses and sources on every PR and advisories
weekly. The project is MIT; a new dependency must have a license on the
allow list in `deny.toml` (permissive, or file-level copyleft such as
MPL-2.0; nothing that would put the binary under the GPL or LGPL), and
must be worth its weight. The minimum Rust version (1.95, in
`Cargo.toml`) is checked by a CI job; raising it is its own decision, said
in the PR.
