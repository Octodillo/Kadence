# Kadence

A DAW for KDE Plasma: Rust engine, Qt 6 / Kirigami front end through CXX-Qt.
See [README.md](README.md) for the overview and [docs/](docs/) for the user
guide, testing, packaging and releasing.

## Where things live

| Area | Crates |
|---|---|
| Contract types, project model | `daw-core`, `daw-model` |
| Engine, session, audio and MIDI | `daw-engine`, `daw-session`, `daw-backend`, `daw-midi`, `daw-media`, `daw-devices` |
| Plugins | `daw-plugin*` |
| Editors (scene and input) | `daw-arrange`, `daw-pianoroll` |
| Application logic, no toolkit | `daw-frontend` |
| Qt bridges and QML | `daw-app` |

Only `daw-app` may depend on Qt (`ci/check-toolkit-free.py`). Decisions go in
`daw-frontend` or below, where they can be tested; bridges and QML show them.
See [docs/toolkit-neutrality.md](docs/toolkit-neutrality.md).

## Building and checking

```sh
cargo build --release -p daw-app       # target/release/kadence
cargo test --workspace                 # CI uses cargo nextest run
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
ci/check-toolkit-free.py
po/extract-messages.sh --check         # run without --check to update
target/release/kadence --smoke-test    # drives the UI (qml/SelfTest.qml)
```

- Full runs are slow, so they are occasional. While working, run only the
  tests for what changed (`cargo test -p <crate> --lib <name>`), plus a
  build for QML or bridge changes. Run the whole list above when a larger
  piece of work is finished, or sooner when a change reaches widely.
- Leave incremental compilation on (`CARGO_INCREMENTAL` unset): after a Rust
  change the app rebuilds in about 3 s rather than 10. A change to any QML file
  takes about 100 s either way, as all the generated C++ is compiled again, so
  group QML edits before building.
- On SteamOS, build inside an Arch distrobox. A session may already be inside
  one (`/run/.containerenv` exists), where the `distrobox` command is absent.
- Run `--smoke-test` with `QT_QPA_PLATFORM=offscreen` when no window is
  wanted. `--screenshot-dir <dir>` added to it saves a picture of each page,
  which is how to check a layout change.
- Without a system `lld`, linking `daw-app`'s test binaries can fail with an
  undefined `cxx_qt_init_*` reference. Add
  `RUSTFLAGS='-C link-arg=-fuse-ld=lld'` to use the one Rust ships.
- JACK tests are `#[ignore]`d and need a server; see
  [docs/testing.md](docs/testing.md).

## Changing things

- Behaviour a user can see goes in [docs/user-guide.md](docs/user-guide.md)
  in the same change.
- New or changed UI text needs `po/kadence.pot` updated.
- A UI change that moves or removes something usually means updating
  `qml/SelfTest.qml`, which finds toolbar actions by index.
- New QML files are listed in `crates/daw-app/build.rs`.
- QML is compiled ahead of time and is stricter than at run time: no default
  parameter values in functions, no inline objects in an `actions: [...]` list.
- Kadence must work on any Plasma setup: no device-specific paths or
  assumptions.

## Changes to how we work

When a procedure for working on the project changes (how to test, build,
run or hand over), record it in this file.

While working with the maintainer: commit each settled change (built, checked,
and confirmed or plainly working) before starting the next, one feature per
commit. A later change to it gets its own commit. No need to ask; never push.

Bugs, requests and ideas live in the "Kadence issues" artifact
(https://claude.ai/artifact/FqksonuAgThMPj3vennHk5), which the maintainer edits.
Its data is one document, `tracker/issues`: `csv` (rows in priority order) and
`nextId` (ids are never reused). Read it (`db_get`) before changing it, write
with `ifVersion`, and copy the CSV to `../tracker/ISSUES.csv` after. Keep design decisions and the current state in `HANDOFF.md`.

## Running it for someone

- While working with the maintainer: when a new build is ready, save, close and
  reopen their Kadence without asking, then say what changed. Never close it
  without a successful save. Start it with `KADENCE_SAVE_ON_SIGUSR1=1`, so that
  `kill -USR1 <pid>` saves; check that the `.autosave` file is gone before
  closing it.
- Otherwise, ask before closing a running Kadence: it may hold unsaved work.
- A rebuild does not change a window that is already open.
