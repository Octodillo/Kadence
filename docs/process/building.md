# Building and testing

[README.md](../../README.md) has the two-line version and
[docs/testing.md](../testing.md) the test helpers and the `KADENCE_`
switches. This page is what an agent needs on a machine that is not set
up yet.

## Toolchain

- Current stable Rust, with rustfmt and clippy. Run `rustup update stable`
  first: CI uses the newest stable, and an older clippy fails or passes
  differently.
- Minimum supported Rust is 1.95:
  `cargo +1.95 check --workspace --exclude daw-app --all-targets --locked`.
- CI runs tests with `cargo nextest run`; `cargo test` runs the same tests
  where nextest is not installed.

## Without Qt (everything except `daw-app`)

On Debian or Ubuntu:

```sh
sudo apt-get install -y --no-install-recommends \
    pkg-config libjack-jackd2-dev liblilv-dev lv2-dev lv2-examples xvfb gettext
```

```sh
cargo fmt --all --check
ci/check-toolkit-free.py   # builds all but daw-app with cargo check
cargo clippy --workspace --exclude daw-app --all-targets -- -D warnings
xvfb-run -a -s "-noreset" cargo test --workspace --exclude daw-app --no-fail-fast
cargo test --manifest-path third_party/livi/Cargo.toml
```

`third_party/livi` is a vendored LV2 host library with Kadence's fixes, a
workspace of its own; `third_party/livi/KADENCE.md` says what was changed
and why.

While working, run only the tests of what changed
(`cargo test -p <crate> --lib <name>`). Run the whole list before opening
a PR, or sooner when a change reaches widely.

- Tests that need LV2 test plugins (`mda-lv2`, `x42-plugins`) skip
  themselves when the plugins are missing. CI sets
  `KADENCE_REQUIRE_LV2_PLUGINS=1` to make that an error; set it locally
  only when the plugins are installed.
- A lilv line `error: (string):1:12: expected prefixed name` in test
  output is harmless.
- The JACK tests are `#[ignore]`d. `ci/pipewire-jack-tests.sh` runs them
  on a private, headless PipeWire with a null sink and source; it needs
  `pipewire pipewire-jack wireplumber dbus` and `cargo-nextest`.
- CI also runs clippy with `--release`; code behind `debug_assertions`
  can pass one and fail the other.

A change to `daw-app` made on a machine without Qt is untested until CI
builds it. Prefer the container below to pushing and waiting.

## With Qt (`daw-app`)

`ci/arch-build-deps.sh` holds the Arch Linux package list, and the `neon`
job in `.github/workflows/ci.yml` the KDE neon one. The script is for a
fresh container or CI image only: it upgrades the whole system without
asking and changes the default Rust toolchain. On a machine someone uses,
install the packages it lists by hand. Then the commands above work
without `--exclude daw-app`.

Without a system `lld`, linking `daw-app`'s test binaries can fail with an
undefined `cxx_qt_init_*` reference; `RUSTFLAGS='-C link-arg=-fuse-ld=lld'`
uses the one Rust ships.

Running the app in tests or without a display:

```sh
export QT_QPA_PLATFORM=offscreen QT_QUICK_BACKEND=software QT_FORCE_STDERR_LOGGING=1
cargo test -p daw-app
target/debug/kadence --smoke-test
target/debug/kadence --color-scheme BreezeDark --screenshot-dir shots
target/debug/kadence --test-script probe.qml     # see docs/testing.md
```

These modes use the stub or a quiet audio setup: nothing is heard and no
hardware port is linked.

### An Arch container on a machine without Qt

When the host has Docker but no Qt (a cloud sandbox, for example):

1. Start `dockerd` if it is not running.
2. If Docker Hub refuses pulls (HTTP 429), import the Arch bootstrap
   tarball instead: download `archlinux-bootstrap-x86_64.tar.zst` from an
   Arch mirror, unpack it with `--strip-components=1`, and
   `tar -c . | docker import - archboot`.
3. Build an image on it: set a mirror, `pacman-key --init` and
   `--populate`, then run `ci/arch-build-deps.sh stable rustfmt clippy`.
   Behind a TLS-inspecting proxy, add its CA to
   `/etc/ca-certificates/trust-source/anchors/` and run `update-ca-trust`
   first.
4. Run it with the repository mounted, and `CARGO_TARGET_DIR` and
   `CARGO_HOME` on mounted host folders so they survive a restart.

Setup takes about ten minutes and a cold `daw-app` build about fifteen on
four cores.

## Pitfalls

- **Disk.** One `target/` grows past 13 GB with debug info. On a small
  disk build with
  `CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0`
  and delete `target/debug` when short. A full disk shows up as compile
  errors that make no sense, or as commands with no output.
- **One target directory per worktree.** The CXX-Qt build script caches
  absolute paths, so a target shared by two worktrees compiles files from
  the wrong tree ("method not found" for a method that exists). The same
  can happen in one tree after resets and merges back and forth:
  `cargo clean -p <crate>` when an error names something that is there.
- **Do not switch branches under a running build or test.** It tests a
  mix of trees.
- **Proxy settings change.** Where the network goes through a session
  proxy, pass the proxy variables to each `docker exec`, not once at
  `docker run`; nested cargo builds (the smoke test builds the CLAP test
  plugin) otherwise fail to download.
- **Screenshots are not byte-reproducible.** Two runs of the same binary
  differ in many files (paths with process ids, timing-dependent
  notices). To show that a change is not visible, compare the pixel
  difference against the difference between two runs of `main`.
- **Known noise in the offscreen self test:** lines saying
  `kf.kirigami.layouts: Could not create delegate for ToolBarLayout` are
  on `main` too.
- **CMake and cargo share a build** in CI: `ci/check-install.sh` asks
  Cargo for the workspace and its tests, which the test step has built, and
  installs that binary from `target/`. `QMAKE=qmake6` is set for both so
  they share fingerprints. Asked for `-p daw-app` alone, Cargo gives some
  dependencies fewer features and compiles most of the workspace again.
- **daw-app's build script is the slow part of a build**: it compiles
  some 120 C++ files (bridges, compiled QML), over a minute on four
  cores, and Cargo runs it once for `cargo clippy` and once more for
  `cargo build` or `cargo test`. `PATH=/usr/lib/ccache/bin:$PATH` (Arch's
  ccache package) makes every later run of either a matter of seconds; the
  Arch CI job does this. The two commands give the script different
  output directories, so each needs one run to fill the cache; in the
  container, point `CCACHE_DIR` at a mounted folder or the cache goes
  with the container.
