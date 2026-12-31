#!/usr/bin/env python3
"""Check that only the Plasma front end depends on Qt.

Everything below the UI (the engine, the editors and `daw-frontend`, the
application logic) has to build and test without a UI toolkit, so that
another front end can use it; see docs/toolkit-neutrality.md. This fails
when a workspace crate other than the ones in FRONT_ENDS

- depends, directly or through other crates, on a crate that binds a
  toolkit (by the crate's name, from `cargo metadata`),
- is built with a build script, its own or a dependency's, that links a
  toolkit's library or searches a toolkit's folder for libraries (from
  `cargo check` with every feature, which runs the build scripts), or
- names a toolkit's library in a `link` attribute in the source of a
  crate kept in this repository.

    ci/check-toolkit-free.py [MANIFEST]

MANIFEST is the workspace's Cargo.toml by default. It needs what a build
without the front ends needs. What this cannot see: a library named only
in linker arguments, a `link` attribute a macro writes, and logic that
sits in a front end where it belongs below it (the other half of the
rule, which is a reviewer's to check). ci/test-check-toolkit-free.py
tests the rules.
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
# name: what binds C++ (cxx, cxx-qt, cxxbridge-macro, autocxx, ritual and,
# below, the cpp crates), Qt and KDE Frameworks, GTK and what it stands
# on (glib, gio, pango, cairo, ...), the window makers and the Rust
# toolkits. A binding under a name not listed here passes the name rule;
# add it when one appears.
#
# Each of these names counts alone or followed by `-` or `_` and more
# (cxx-qt-lib, gtk4-sys, vizia_core).
TOOLKIT_FAMILIES = (
    r"cxx|cxxbridge|autocxx|ritual"
    r"|qt\d*|qml|qmetaobject|qttypes"
    r"|ki18n|kconfig|kcoreaddons|kwidgetsaddons|kxmlgui"
    r"|gtk\d*|gdk\d*|gsk\d*|libadwaita|adw|libhandy|sourceview\d*|relm4"
    r"|glib|gio|gobject|pango|pangocairo|cairo|graphene"
    r"|winit|tao|wry|tauri"
    r"|slint|iced|egui|eframe|druid|fltk|wx"
    r"|gpui|xilem|masonry|floem|vizia|libcosmic|dioxus|makepad"
)
TOOLKIT = re.compile(rf"({TOOLKIT_FAMILIES})([-_].*)?")
# These count under exactly these names: other crates begin alike
# (cpp_demangle, kiosk).
TOOLKIT_CRATES = {"cpp", "cpp_macros", "cpp_build", "cpp_common", "cpp_syn", "cpp_synmap", "kio"}
# Crates the family rule would take for a binding and that are none.
NOT_TOOLKIT = {"iced-x86", "iced_x86"}

# A toolkit's library, by the start of its name as a linker is given it,
# drawn where the crate names above are: Qt's (Qt6Core), KDE's (KF6I18n,
# Kirigami, PlasmaQuick), GTK's (gtk-4, gdk-3, gsk-4, adw-1, adwaita-1,
# handy-1, webkitgtk-6.0) and what GTK stands on (glib-2.0, gobject-2.0,
# gio-2.0, pango-1.0, cairo, ...), or a library made for Qt or GTK
# (poppler-qt6, canberra-gtk3). The glib family counts on purpose, as its
# crates do: a crate below the front ends that needs it (GStreamer, say)
# is a decision to make here, not to slip in.
TOOLKIT_LIBRARY = re.compile(
    r"(lib)?(Qt\d|KF\d|Kirigami|Plasma|gtk|gdk[-_]|gsk-|adw-|adwaita|handy-|webkit"
    r"|glib-|gobject-|gio-|gmodule-|gthread-|girepository-|graphene-|atk-|pango|cairo"
    r"|.*(qt|gtk)-?\d)",
    re.IGNORECASE,
)
# A folder a linker searches that is a toolkit's own (/usr/lib/qt6,
# ~/Qt/6.7.0/gcc_64/lib).
TOOLKIT_FOLDER = re.compile(r"(qt\d?|kf\d|gtk-\d.*)", re.IGNORECASE)

# A string, or a Rust comment, which may quote an attribute without
# being one. Strings are matched so that what looks like a comment
# inside one ("src/*.rs", a URL) is not taken for one.
STRING_OR_COMMENT = re.compile(r'(?P<string>"(?:\\.|[^"\\])*")|//[^\n]*|/\*.*?\*/', re.DOTALL)
# `link(…)` in an attribute: `#[link(…)]`, `#![link(…)]` and
# `#[cfg_attr(…, link(…))]`.
LINK_ATTRIBUTE = re.compile(r"#\s*!?\s*\[[^\]]*?\blink\s*\((?P<body>[^)]*)\)")
LINK_NAME = re.compile(r"\bname\s*=\s*r?#*\"(?P<name>[^\"]*)\"")
LINK_FRAMEWORK = re.compile(r"\bkind\s*=\s*\"framework\"")


def is_toolkit(name):
    """Whether a crate of this name binds a toolkit."""
    if name in NOT_TOOLKIT:
        return False
    return name in TOOLKIT_CRATES or TOOLKIT.fullmatch(name) is not None


def toolkit_library(spec):
    """The library a linker flag names, if it is a toolkit's. `spec` is as
    cargo reports it: `Qt6Core`, `dylib=Qt6Core`,
    `static:+whole-archive=gtk-4`, `framework=QtCore`."""
    name = spec.rsplit("=", 1)[-1]
    if TOOLKIT_LIBRARY.match(name) or (spec.startswith("framework=") and name.startswith("Qt")):
        return name
    return None


def toolkit_folder(spec):
    """The folder a linker search path names, if one of its parts is a
    toolkit's. `spec` is as cargo reports it: `native=/usr/lib/qt6`."""
    folder = spec.split("=", 1)[-1]
    if any(TOOLKIT_FOLDER.fullmatch(part) for part in folder.replace("\\", "/").split("/")):
        return folder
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


def linked_toolkits(messages, names, built_in):
    """The toolkit libraries that build scripts link and the toolkit
    folders they have the linker search, as
    {crate whose build script it is: [library or folder, ...]}. `messages`
    are the JSON lines of a cargo build of everything but the front ends,
    so any crate named here is built for a crate that must stay
    toolkit-free; `names` maps package ids to crate names. A search
    folder under `built_in`, where cargo builds, is the build's own
    whatever the folders above it are called."""
    built_in = os.path.join(built_in, "")
    found = {}
    for line in messages:
        if not line.startswith("{"):
            continue
        message = json.loads(line)
        if message.get("reason") != "build-script-executed":
            continue
        linked = [toolkit_library(spec) for spec in message.get("linked_libs", [])]
        linked += [
            toolkit_folder(spec)
            for spec in message.get("linked_paths", [])
            if not spec.split("=", 1)[-1].startswith(built_in)
        ]
        linked = sorted(filter(None, linked))
        if linked:
            crate = names.get(message["package_id"], message["package_id"])
            found.setdefault(crate, []).extend(linked)
    return found


def link_attributes(source):
    """The toolkit libraries the `link` attributes of Rust `source` name."""
    found = []
    code = STRING_OR_COMMENT.sub(lambda found: found.group("string") or "", source)
    for attribute in LINK_ATTRIBUTE.finditer(code):
        body = attribute.group("body")
        kind = "framework=" if LINK_FRAMEWORK.search(body) else ""
        for name in LINK_NAME.finditer(body):
            if toolkit_library(kind + name.group("name")):
                found.append(name.group("name"))
    return found


def linking_sources(metadata):
    """Each Rust file that names a toolkit library in a `link` attribute,
    as {path: [library, ...]}, of the crates kept in this repository (the
    workspace's and the vendored ones) that are no front end."""
    found = {}
    for package in metadata["packages"]:
        # A crate from a registry or from git has a source; its build
        # script is seen when it runs.
        if package["source"] is not None or package["name"] in FRONT_ENDS:
            continue
        root = os.path.dirname(package["manifest_path"])
        for folder, folders, files in os.walk(root):
            folders[:] = [
                f for f in folders if not f.startswith(".") and not (folder == root and f == "target")
            ]
            for file in files:
                if not file.endswith(".rs"):
                    continue
                path = os.path.join(folder, file)
                with open(path, encoding="utf-8", errors="replace") as source:
                    libraries = link_attributes(source.read())
                if libraries:
                    found[path] = libraries
    return found


def cargo(arguments, manifest):
    """Runs cargo for `manifest` and returns its exit status and what it
    wrote to stdout; what it says on stderr is the user's to read."""
    command = [os.environ.get("CARGO", "cargo"), *arguments, "--locked", "--manifest-path", manifest]
    result = subprocess.run(command, stdout=subprocess.PIPE, encoding="utf-8", errors="replace")
    return result.returncode, result.stdout


def main(arguments):
    here = os.path.dirname(os.path.abspath(__file__))
    manifest = arguments[0] if arguments else os.path.join(here, "..", "Cargo.toml")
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
        print(f"error: {os.path.relpath(path)} links a UI toolkit: {', '.join(libraries)}", file=sys.stderr)

    # Everything below the front ends: `cargo check` runs every build
    # script and says what each one links. Compiler errors and warnings
    # are rendered to stderr, the rest stays JSON.
    build = ["check", "--workspace", "--all-targets", "--all-features"]
    build += ["--message-format", "json-render-diagnostics"]
    for front_end in sorted(FRONT_ENDS):
        build += ["--exclude", front_end]
    status, output = cargo(build, manifest)
    if status != 0:
        return status
    names = {p["id"]: p["name"] for p in metadata["packages"]}
    linked = linked_toolkits(output.splitlines(), names, metadata["target_directory"])
    for crate, libraries in sorted(linked.items()):
        print(
            f"error: the build script of {crate} links or searches a UI toolkit: {', '.join(libraries)}",
            file=sys.stderr,
        )

    if leaks or sources or linked:
        print(
            "Only a front end may depend on a toolkit; see docs/toolkit-neutrality.md.",
            file=sys.stderr,
        )
    return 1 if leaks or missing or sources or linked else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
