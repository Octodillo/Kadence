#!/usr/bin/env python3
"""Check that only the Plasma front end depends on Qt.

Everything below the UI (the engine, the editors and `daw-frontend`, the
application logic) has to build and test without a UI toolkit, so that
another front end can use it; see docs/toolkit-neutrality.md. This fails
when a workspace crate other than the ones in FRONT_ENDS depends, directly
or through other crates, on a crate that binds a toolkit.

    ci/check-toolkit-free.py [MANIFEST]

Reads `cargo metadata` for MANIFEST (default: the workspace's Cargo.toml).
"""

import collections
import json
import os
import re
import subprocess
import sys

# The crates that are a front end for one toolkit.
FRONT_ENDS = {"daw-app"}

# Crates that bind a UI toolkit, or generate or build such bindings, by
# name: Qt's (cxx, cxx-qt, cxxbridge-macro, qt-build-utils, qmetaobject,
# ...), GTK's (gtk4, libadwaita, relm4, ...) and the Rust toolkits. A
# binding under a name not listed here passes; add it when one appears.
TOOLKIT = re.compile(
    r"(cxx|cxxbridge|qt\d*|qml|qmetaobject|qttypes"
    r"|gtk\d*|gdk\d*|gsk\d*|libadwaita|adw|libhandy|sourceview\d*|relm4"
    r"|slint|iced|egui|eframe|druid|fltk|wx)([-_].*)?"
)


def toolkit_paths(metadata):
    """A shortest dependency path to a toolkit crate for each workspace
    crate that has one, as {crate: [crate, ..., toolkit crate]}. Normal,
    build and dev dependencies all count, with every feature on."""
    names = {p["id"]: p["name"] for p in metadata["packages"]}
    deps = {n["id"]: [d["pkg"] for d in n["deps"]] for n in metadata["resolve"]["nodes"]}
    found = {}
    for member in metadata["workspace_members"]:
        paths = {member: [names[member]]}
        queue = collections.deque([member])
        while queue and names[member] not in found:
            crate = queue.popleft()
            for dep in deps[crate]:
                if dep in paths:
                    continue
                paths[dep] = paths[crate] + [names[dep]]
                if TOOLKIT.fullmatch(names[dep]):
                    found[names[member]] = paths[dep]
                    break
                queue.append(dep)
    return found


def main():
    here = os.path.dirname(os.path.abspath(__file__))
    manifest = sys.argv[1] if len(sys.argv) > 1 else os.path.join(here, "..", "Cargo.toml")
    cargo = os.environ.get("CARGO", "cargo")
    # Every feature, so a toolkit behind an optional one counts too.
    command = [cargo, "metadata", "--format-version", "1", "--locked", "--all-features"]
    command += ["--manifest-path", manifest]
    result = subprocess.run(command, stdout=subprocess.PIPE)
    if result.returncode != 0:
        # cargo has said why.
        return result.returncode
    metadata = json.loads(result.stdout)
    found = toolkit_paths(metadata)
    missing = FRONT_ENDS - found.keys()
    leaks = {crate: path for crate, path in found.items() if crate not in FRONT_ENDS}
    for crate, path in sorted(leaks.items()):
        print(f"error: {crate} depends on a UI toolkit: {' -> '.join(path)}", file=sys.stderr)
    for crate in sorted(missing):
        # Then this check has stopped seeing what it guards against.
        print(f"error: {crate} is listed as a front end but reaches no toolkit crate", file=sys.stderr)
    if leaks:
        print(
            "Only a front end may depend on a toolkit; see docs/toolkit-neutrality.md.",
            file=sys.stderr,
        )
    return 1 if leaks or missing else 0


if __name__ == "__main__":
    sys.exit(main())
