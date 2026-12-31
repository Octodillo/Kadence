# Packaging Kadence

Kadence installs the same way everywhere: Cargo builds the `kadence` binary
and CMake installs it with the desktop file, AppStream metadata, MIME type
and icon. App ID `io.github.octodillo.daw`, binary `kadence`.

There is no separate plugin host to install: each plugin runs in its own
`kadence --plugin-host <socket>` process, and plugin scans run as
`kadence --scan <format> <bundle>`. The binary answers both before Qt starts.

| Where | Recipe | Tested in CI (`.github/workflows/packaging.yml`, from source `install.yml`) |
|---|---|---|
| Arch Linux, SteamOS (distrobox), Manjaro | `arch/PKGBUILD` (`kadence-git`); `arch/release-pkgbuild.sh` writes the release one (`kadence`) | makepkg, namcap, install, smoke test |
| Fedora KDE | `fedora/kadence.spec` | offline rpmbuild, rpmlint, install, smoke test |
| KDE neon, Kubuntu | CMake from source, or the Flatpak | install to `/usr`, smoke test |
| Debian 13 and newer | CMake from source, or the Flatpak | install to `/usr`, smoke test (oldest supported: Qt 6.8, KF 6.13) |
| Any distribution | `flatpak/io.github.octodillo.daw.yml` | flatpak-builder, Flathub lint (advisory), smoke test in the sandbox |

Every native install is smoke-tested by `ci/smoke-matrix.sh`, which runs
`kadence --smoke-test` on X11 (Xvfb), Wayland (headless weston) and at 100%,
125%, 150% and 200% scale. The Flatpak job runs the smoke test offscreen
inside the sandbox, a second time saving its projects and exports to the
home directory outside `~/Music`, and checks that libjack is visible there.

The Packaging and Release workflows run the same scripts (`ci/arch-package.sh`,
`ci/fedora-package.sh`, `ci/flatpak-package.sh`), so a release is built the
way `main` was tested. The package jobs run for `main` and for pull requests
that change what a package is made from, not for every pull request (see
[How often CI runs](../docs/process/pull-requests.md#how-often-ci-runs)). One
part runs only for a release: the Arch package built from the release tarball
(CI builds `kadence-git` and only lints the generated release PKGBUILD).

## Runtime requirements

- Qt 6.8 or newer: QtBase (Gui, Widgets), QtDeclarative (Quick,
  QuickControls2, Quick Dialogs; on Debian and Ubuntu the last is the
  separate `qml6-module-qtquick-dialogs`). Before Qt 6.10 the Wayland client plugin is a separate
  package (`qt6-wayland`), needed for native Wayland windows.
- KDE Frameworks 6.13 or newer: Kirigami, qqc2-desktop-style, KCoreAddons,
  KI18n, KCrash, KConfig, KColorScheme, KIconThemes. Breeze icons are
  recommended outside Plasma.
- libjack (`libjack.so.0`), loaded at run time. On Plasma this is normally
  PipeWire's (`pipewire-jack`); JACK2's works too.
- lilv 0.24.2 or newer, for LV2 plugins.

Kirigami and qqc2-desktop-style are QML modules and libjack is loaded with
`dlopen`, so automatic shared-library dependency scanners miss them. Each
recipe lists them by hand.

## Build requirements

Rust 1.95 or newer (`rust-version` in `Cargo.toml`, which CI builds with), a C++ compiler, clang (bindgen), `lld` (CXX-Qt picks
it over the deprecated gold linker), CMake, Ninja, extra-cmake-modules,
the `-dev` packages of everything above (`lilv-0.pc` for lilv), and `jack.pc` (from
`pipewire-jack` or JACK2's development package).

## Arch Linux

```sh
cd packaging/arch
makepkg -si
```

`arch/PKGBUILD` (`kadence-git`) builds from git. The release package
(`kadence`) builds offline from the vendored source tarball; its PKGBUILD is
written from the git one by `arch/release-pkgbuild.sh VERSION [TARBALL]`, so
the two share their dependencies and build steps. The release workflow
attaches it, with the tarball's checksum, to each release.

To build a local checkout with the git PKGBUILD:

```sh
KADENCE_SOURCE="git+file://$PWD/../..#commit=$(git rev-parse HEAD)" makepkg -si
```

## Fedora

```sh
packaging/make-dist.sh ~/rpmbuild/SOURCES   # tarball with vendored crates
sudo dnf builddep packaging/fedora/kadence.spec
rpmbuild -ba packaging/fedora/kadence.spec
```

The spec is good for COPR and local builds. An official Fedora package
would also need a `Provides: bundled(crate(...))` line for each crate.

## From source (any distribution)

```sh
cmake -B build -G Ninja -DCMAKE_INSTALL_PREFIX=/usr
cmake --build build
sudo cmake --install build
```

The build also writes `THIRD-PARTY-LICENSES`, the license and notice files
of every crate linked into `kadence`, collected by
`packaging/third-party-licenses.py` from `cargo metadata` after the build
(offline when the build is, so it works from vendored sources). CMake installs it with `LICENSE` to
`share/licenses/kadence`; set `-DKADENCE_LICENSE_DIR=` to move both, or
`-DKADENCE_INSTALL_LICENSES=OFF` when the packaging installs them itself
(Fedora's `%license`). It needs Python 3.

## Flatpak

```sh
packaging/flatpak/cargo-sources.py      # crate list from Cargo.lock
flatpak-builder --user --install --force-clean build-flatpak \
    packaging/flatpak/io.github.octodillo.daw.yml
flatpak run io.github.octodillo.daw
```

The manifest uses the KDE 6.11 runtime with the Rust and LLVM (for `lld`)
SDK extensions. Audio goes through PipeWire's JACK interface; the sandbox
gets the PipeWire socket and nothing else for audio.

A project is a folder, but Save As and Open ask for its `.kadence` file, and
for a file the chooser portal hands over only that file. So the sandbox can
read and write the home directory, the music folder and removable drives
(`/run/media`, `/media`, `/mnt`). That is a wide grant: the sandbox no
longer keeps Kadence, or a plugin it loads, away from the rest of the home
directory. Narrowing it needs Save As and Open to ask for the project's
folder instead, which the portal can grant.
Projects, exports and imported samples work anywhere there; other places,
such as a second internal disk mounted elsewhere, need
`flatpak override --user --filesystem=/path io.github.octodillo.daw`.

Plugins come from two places:

- The Flatpak plugin extension point `org.freedesktop.LinuxAudio.Plugins`,
  mounted at `/app/extensions/Plugins`, which Flathub's packaged CLAP, LV2 and
  VST3 plugins install into (as for Ardour and Zrythm).
- `~/.clap`, `~/.lv2` and `~/.vst3`, read only.

The manifest sets no `CLAP_PATH`, `LV2_PATH` or `VST3_PATH`. When Kadence runs
inside Flatpak (`/.flatpak-info` exists) every plugin host adds the
extension's directory for its format (`/app/extensions/Plugins/clap`, `lv2`,
`vst3`) and the app's own (`/app/lib/<format>`) to its search paths itself
(`daw_core::plugin::default_search_paths`). They come after the home
directory, so a copy of a plugin in `~/.clap`, `~/.lv2` or `~/.vst3` wins over
the extension's.

Plugins installed system-wide (`/usr/lib/{clap,lv2,vst3}`) are not visible
inside the sandbox, so the native packages remain the better choice for
users with many distro-packaged plugins.

Plugin interfaces are X11 windows (XWayland under Wayland), so the sandbox
gets the `x11` socket as well as `wayland`: with only `fallback-x11` a
Wayland session would get no X11, and "Show Plugin Interface" would say that
no X11 display is available. Kadence's own window still uses Wayland.

### Submitting to Flathub

Flathub builds from a separate `flathub/io.github.octodillo.daw` repository.
Copy the manifest there, change the `dir` source to a `git` source with a
release tag and commit, and commit the generated `cargo-sources.json` next
to it. Regenerate it whenever `Cargo.lock` changes.
Flathub's linter rejects `x11` together with `wayland`; ask for an
exception, with plugin interfaces as the reason.

## Checking an install

`kadence --smoke-test` drives the real UI through every page and dialog and
exits 0 when it passes. Run it with `QT_QPA_PLATFORM=offscreen` on a machine
without a display.
It changes the audio settings to check that they are saved, so it runs
against a throwaway config directory and leaves your `kadencerc` alone; set
`KADENCE_SMOKE_TEST_CONFIG` to a directory to keep what it writes there.
