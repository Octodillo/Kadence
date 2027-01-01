#!/bin/sh
# Configure, build and install with CMake into a staging directory, then
# check that the desktop integration files land where Plasma looks and pass
# the freedesktop validators.
#
# What is checked is the layout, not the optimised binary (the Install and
# Packaging workflows build that), so this asks Cargo for the build the tests
# made: the dev profile, in the workspace's target directory, of the whole
# workspace and its tests. Run after the tests, it compiles nothing, installs
# the binary the smoke test ran, and leaves target/debug/kadence for the
# screenshots. Asked for the app alone, as a package build asks, Cargo would
# compile most of the workspace a second time (see CMakeLists.txt); that
# build is not made here, so the CI jobs check it compiles in a step of
# their own. Run on its own, this script builds what it needs.
set -eu

build=${BUILD_DIR:-build-ci}
mkdir -p "$build"
build=$(cd "$build" && pwd)
stage=$build/stage
id=io.github.octodillo.daw

cmake -S . -B "$build" -DCMAKE_INSTALL_PREFIX=/usr \
    -DKADENCE_CARGO_PROFILE=dev -DKADENCE_CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$PWD/target}" \
    "-DKADENCE_CARGO_BUILD_ARGS=--workspace;--tests;--bins"
# Through a file, so that a failed build fails the script (sh has no pipefail).
cmake --build "$build" > "$build/build.log" 2>&1 || { cat "$build/build.log"; exit 1; }
cat "$build/build.log"
# CI runs this after its tests, which must have built everything asked for
# here: if Cargo compiled something, the two builds have drifted apart (a
# flag added to one of them) and the job has gone back to building twice.
if [ -n "${KADENCE_EXPECT_BUILT:-}" ] && grep -q 'Compiling' "$build/build.log"; then
    echo "check-install: Cargo compiled crates the test build should have left built"
    exit 1
fi
DESTDIR="$stage" cmake --install "$build"

for f in \
    usr/share/applications/$id.desktop \
    usr/share/metainfo/$id.metainfo.xml \
    usr/share/mime/packages/$id.mime.xml \
    usr/share/icons/hicolor/scalable/apps/$id.svg \
    usr/share/licenses/kadence/LICENSE \
    usr/share/licenses/kadence/THIRD-PARTY-LICENSES
do
    test -f "$stage/$f" || { echo "missing: $f"; exit 1; }
    echo "ok: $f"
done

# symphonia is the MPL-2.0 code whose notice must ship with the binary.
grep -q '^symphonia .*: MPL-2.0$' "$stage/usr/share/licenses/kadence/THIRD-PARTY-LICENSES" ||
    { echo "THIRD-PARTY-LICENSES lacks the symphonia notice"; exit 1; }

# The spec's License tag and the PKGBUILD's license array cover what was linked.
packaging/check-license-fields.py "$stage/usr/share/licenses/kadence/THIRD-PARTY-LICENSES"

desktop-file-validate "$stage/usr/share/applications/$id.desktop"
appstreamcli validate --no-net --pedantic "$stage/usr/share/metainfo/$id.metainfo.xml"
