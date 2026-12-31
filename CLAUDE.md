# Working on Kadence

Kadence is a digital audio workstation for KDE Plasma, written in Rust
(see [README.md](README.md)). It is built by AI coding agents, often
several at once. This file is the short version of how that work is done;
read it before changing anything. The details are in
[docs/process/](docs/process/README.md).

## The rules that matter most

1. **Every change goes through a pull request, and every pull request gets
   an independent adversarial review before it merges.** The review is by a
   reviewer that did not write the code (a separate agent, or
   `/code-review` at high effort), posted on the PR as a formal GitHub review with one
   inline comment per finding. Answer each finding with the fixing commit
   or the reason it is not a bug, resolve every thread, then merge. Your
   own read-through, passing tests and green CI are not a review.
   [docs/process/pull-requests.md](docs/process/pull-requests.md)
2. **Clean, DRY, explorable code comes before speed.** Prefer a proper
   rewrite of a component over a hack that makes it work. When a feature
   needs a shared piece reshaped, reshape it in its own cleanup PR first,
   then build on it.
   [docs/process/code-rules.md](docs/process/code-rules.md)
3. **App logic is toolkit-free.** Decisions go in `crates/daw-frontend` (or
   a crate below it), which builds and tests without Qt. `crates/daw-app`
   only binds that logic to Qt and QML. CI enforces this with
   `ci/check-toolkit-free.py`.
4. **The UI follows the KDE HIG** (Kirigami and Breeze) and stays as simple
   as it is now: add a missing control without adding clutter.
5. **No English sentences in Rust.** Errors and messages are data
   (`daw_frontend::message::Message`), worded in QML with `i18nc`.
6. **Small PRs, one subject each**, with tests for what they change.
7. **Never test on someone's working copy or through their speakers.** See
   [docs/process/real-machine-tests.md](docs/process/real-machine-tests.md).

## Where things are

| Crates | What lives there |
| --- | --- |
| `daw-core` | Contract types every crate builds against: time, events, the graph `Node` trait, plugin traits, real-time safe building blocks |
| `daw-engine`, `daw-backend`, `daw-media`, `daw-devices` | Audio graph and transport, JACK/PipeWire I/O, audio files, built-in instruments and effects |
| `daw-plugins`, `daw-plugins-clap`, `-lv2`, `-vst3`, `daw-plugin-host`, `daw-plugin-window` | Plugin scanning and hosting, the sandbox process, editor windows |
| `daw-model` | The project, undo history and the file format (`SCHEMA_VERSION`) |
| `daw-session` | Plays a `daw-model` project on the engine |
| `daw-midi`, `daw-arrange`, `daw-pianoroll` | Editing logic, gestures and display lists of the two editors, without a toolkit |
| `daw-frontend` | Application logic shared by every front end |
| `daw-app` | The Plasma front end: CXX-Qt bridges, painting, QML (binary `kadence`) |
| `daw-test-support`, `daw-clap-test-plugin` | Test helpers |

`third_party/livi` is a vendored LV2 host library with local fixes. Open
work is in the GitHub issues; the labels `adversarial-review` and
`user-story` mark findings of the whole-project review and wishes from
the user research in `docs/user-research/`.

Other documents: [user guide](docs/user-guide.md),
[project file format](docs/project-format.md), [testing](docs/testing.md),
[toolkit neutrality](docs/toolkit-neutrality.md),
[releasing](docs/releasing.md), [packaging](packaging/README.md).

## Commands

Rust is current stable (run `rustup update stable` first); the minimum
supported version is 1.95.

```sh
cargo fmt --all --check
ci/check-toolkit-free.py              # builds all but daw-app (cargo check)
cargo clippy --workspace --exclude daw-app --all-targets -- -D warnings
xvfb-run -a -s "-noreset" cargo test --workspace --exclude daw-app --no-fail-fast
cargo test -p daw-frontend --lib      # app logic alone, quick
po/extract-messages.sh --check        # after touching any i18n string
```

While working, run only the tests of what changed; run the whole list
before opening a PR. `daw-app` needs Qt 6 and KDE Frameworks 6; drop `--exclude daw-app` where
they are installed. Without them, build it in an Arch container:
[docs/process/building.md](docs/process/building.md).

## Before you open a PR

- The independent review has run on the branch and its fixes are in, so
  the PR needs one push and one CI run
  ([How often CI runs](docs/process/pull-requests.md#how-often-ci-runs)).
- The commands above pass, for every crate you touched.
- A file format change follows
  [the versioning rules](docs/project-format.md#versioning-and-migration):
  bump `SCHEMA_VERSION`, append a migration, add the keys file, document it.
- New undo step names have an entry in `crates/daw-app/qml/EditNames.qml`
  (its test needs Qt, see the code rules); new i18n strings are in
  `po/kadence.pot`.
- The user guide is updated when behaviour a user sees changes.
- You have read [docs/process/gotchas.md](docs/process/gotchas.md) if you
  touched QML or a CXX-Qt bridge.
