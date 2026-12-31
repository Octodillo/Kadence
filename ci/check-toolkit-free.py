#!/usr/bin/env python3
"""Check that only the Plasma front end depends on Qt.

Everything below the UI (the engine, the editors and `daw-frontend`, the
application logic) has to build and test without a UI toolkit, so that
another front end can use it; see docs/toolkit-neutrality.md. This fails
when a workspace crate other than the ones in FRONT_ENDS

- depends, directly or through other crates, on a crate that binds a
  toolkit (by the crate's name, from `cargo metadata`),
- is built with a build script, its own or a dependency's, that links a
  toolkit's library (from `cargo check`, which runs the build scripts), or
- names a toolkit's library in a `#[link]` attribute of its own source.

    ci/check-toolkit-free.py [MANIFEST]

MANIFEST is the workspace's Cargo.toml by default. What this cannot see:
a library named only in linker arguments, and logic that sits in a front
end where it belongs below it (the other half of the rule, which is a
reviewer's to check). ci/test-check-toolkit-free.py tests the rules.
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
# name. Each of these names, alone or followed by `-` or `_` and more:
# what binds C++ (cxx, cxx-qt, cxxbridge-macro, the cpp crates, autocxx,
# ritual), Qt and KDE Frameworks (qt-build-utils, qmetaobject, ki18n,
# kconfig, ...), GTK and what it stands on (gtk4, libadwaita, relm4, glib,
# gio, pango, cairo-rs, ...), the window makers (winit, tao) and the Rust
# toolkits. A binding under a name not listed here passes the name rule;
# add it when one appears.
TOOLKIT = re.compile(
    r"(cxx|cxxbridge|cpp|autocxx|ritual"
    r"|qt\d*|qml|qmetaobject|qttypes"
    r"|ki18n|kconfig|kcoreaddons|kwidgetsaddons|kxmlgui|kio"
    r"|gtk\d*|gdk\d*|gsk\d*|libadwaita|adw|libhandy|sourceview\d*|relm4"
    r"|glib|gio|gobject|pango|pangocairo|cairo|graphene"
    r"|winit|tao|wry|tauri"
    r"|slint|iced|egui|eframe|druid|fltk|wx"
    r"|gpui|xilem|masonry|floem|vizia|libcosmic|cosmic|dioxus|makepad)([-_].*)?"
)

# Crates the name rule would take for a binding and that are none.
NOT_TOOLKIT = {"cpp_demangle"}

# A toolkit's library, as a linker is given it: Qt's (Qt6Core, Qt5Gui),
# KDE Frameworks' (KF6I18n), GTK's (gtk-4, gtk4, gtk-3) and libadwaita's.
TOOLKIT_LIBRARY = re.compile(r"(lib)?(Qt\d|KF\d|gtk-?\d|adwaita)", re.IGNORECASE)

# `#[link(name = "…")]`, with whatever else the attribute holds.
LINK_ATTRIBUTE = re.compile(r"#\s*\[\s*link\s*\((?P<body>[^\]]*)\]", re.DOTALL)
LINK_NAME = re.compile(r"\bname\s*=\s*\"(?P<name>[^\"]*)\"")


def is_toolkit(name):
    """Whether a crate of this name binds a toolkit."""
    return name not in NOT_TOOLKIT and TOOLKIT.fullmatch(name) is not None


def toolkit_library(spec):
    """The library a linker flag names, if it is a toolkit's. `spec` is as
    cargo reports it: `Qt6Core`, `dylib=Qt6Core`,
    `static:+whole-archive=gtk-4`, `framework=QtCore`."""
    name = spec.rsplit("=", 1)[-1]
    if TOOLKIT_LIBRARY.match(name) or (spec.startswith("framework=") and name.startswith("Qt")):
        return name
    return None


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
                if is_toolkit(names[dep]):
                    found[names[member]] = paths[dep]
                    break
                queue.append(dep)
    return found


def linked_toolkits(messages, names):
    """The toolkit libraries that build scripts link, as
    {crate whose build script it is: [library, ...]}. `messages` are the
    JSON lines of a cargo build of everything but the front ends, so any
    crate named here is built for a crate that must stay toolkit-free;
    `names` maps package ids to crate names."""
    found = {}
    for line in messages:
        if not line.startswith("{"):
            continue
        message = json.loads(line)
        if message.get("reason") != "build-script-executed":
            continue
        libraries = sorted(filter(None, map(toolkit_library, message.get("linked_libs", []))))
        if libraries:
            crate = names.get(message["package_id"], message["package_id"])
            found.setdefault(crate, []).extend(libraries)
    return found


def link_attributes(source):
    """The toolkit libraries the `#[link]` attributes of Rust `source`
    name."""
    return [
        name.group("name")
        for attribute in LINK_ATTRIBUTE.finditer(source)
        for name in LINK_NAME.finditer(attribute.group("body"))
        if toolkit_library(name.group("name"))
    ]


def linking_sources(metadata):
    """Each Rust file of a workspace crate that is no front end and names
    a toolkit library in a `#[link]` attribute, as {path: [library, ...]}."""
    members = set(metadata["workspace_members"])
    found = {}
    for package in metadata["packages"]:
        if package["id"] not in members or package["name"] in FRONT_ENDS:
            continue
        root = os.path.dirname(package["manifest_path"])
        for folder, folders, files in os.walk(root):
            folders[:] = [f for f in folders if f != "target" and not f.startswith(".")]
            for file in files:
                if not file.endswith(".rs"):
                    continue
                path = os.path.join(folder, file)
                with open(path, encoding="utf-8", errors="replace") as source:
                    libraries = link_attributes(source.read())
                if libraries:
                    found[os.path.relpath(path)] = libraries
    return found


def cargo(arguments, manifest):
    """Runs cargo for `manifest` and returns its exit status and output;
    what it says on stderr is the user's to read."""
    command = [os.environ.get("CARGO", "cargo"), *arguments, "--locked", "--manifest-path", manifest]
    result = subprocess.run(command, stdout=subprocess.PIPE, text=True)
    return result.returncode, result.stdout


def main():
    here = os.path.dirname(os.path.abspath(__file__))
    manifest = sys.argv[1] if len(sys.argv) > 1 else os.path.join(here, "..", "Cargo.toml")
    # Every feature, so a toolkit behind an optional one counts too.
    status, output = cargo(["metadata", "--format-version", "1", "--all-features"], manifest)
    if status != 0:
        # cargo has said why.
        return status
    metadata = json.loads(output)
    found = toolkit_paths(metadata)
    missing = FRONT_ENDS - found.keys()
    leaks = {crate: path for crate, path in found.items() if crate not in FRONT_ENDS}
    for crate, path in sorted(leaks.items()):
        print(f"error: {crate} depends on a UI toolkit: {' -> '.join(path)}", file=sys.stderr)
    for crate in sorted(missing):
        # Then this check has stopped seeing what it guards against.
        print(f"error: {crate} is listed as a front end but reaches no toolkit crate", file=sys.stderr)

    sources = linking_sources(metadata)
    for path, libraries in sorted(sources.items()):
        print(f"error: {path} links a UI toolkit: {', '.join(libraries)}", file=sys.stderr)

    # What CI builds below the front ends, as it builds it (the default
    # features): `cargo check` runs every build script and says what each
    # one links.
    build = ["check", "--workspace", "--all-targets", "--message-format", "json"]
    for front_end in sorted(FRONT_ENDS):
        build += ["--exclude", front_end]
    status, output = cargo(build, manifest)
    if status != 0:
        return status
    names = {p["id"]: p["name"] for p in metadata["packages"]}
    linked = linked_toolkits(output.splitlines(), names)
    for crate, libraries in sorted(linked.items()):
        print(
            f"error: the build script of {crate} links a UI toolkit: {', '.join(libraries)}",
            file=sys.stderr,
        )

    if leaks or sources or linked:
        print(
            "Only a front end may depend on a toolkit; see docs/toolkit-neutrality.md.",
            file=sys.stderr,
        )
    return 1 if leaks or missing or sources or linked else 0


if __name__ == "__main__":
    sys.exit(main())
