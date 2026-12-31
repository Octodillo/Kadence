#!/usr/bin/env python3
"""Tests of ci/check-toolkit-free.py: what counts as a toolkit crate, a
toolkit library and a leak, and what the script says of a workspace. They
need no cargo and no network: where the script runs cargo, a stand-in
answers.

    ci/test-check-toolkit-free.py
"""

import contextlib
import importlib.util
import io
import json
import os
import stat
import sys
import tempfile
import unittest
from unittest import mock

# Loading the script below would otherwise leave its bytecode beside it.
sys.dont_write_bytecode = True

HERE = os.path.dirname(os.path.abspath(__file__))
spec = importlib.util.spec_from_file_location("check", os.path.join(HERE, "check-toolkit-free.py"))
check = importlib.util.module_from_spec(spec)
spec.loader.exec_module(check)


def package(name, root, source=None):
    return {
        "id": f"{name} 0.1.0",
        "name": name,
        "source": source,
        "manifest_path": os.path.join(root, name, "Cargo.toml"),
    }


def metadata(dependencies, members, root="/nowhere", registry=()):
    """`cargo metadata` for crates given as {name: [dependency names]};
    those in `registry` come from one, the others are kept under `root`."""
    return {
        "packages": [
            package(name, root, "registry+https://example.invalid" if name in registry else None)
            for name in dependencies
        ],
        "workspace_members": [f"{name} 0.1.0" for name in members],
        "target_directory": os.path.join(root, "target"),
        "resolve": {
            "nodes": [
                {"id": f"{name} 0.1.0", "deps": [{"pkg": f"{dep} 0.1.0"} for dep in deps]}
                for name, deps in dependencies.items()
            ]
        },
    }


def write(path, text):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w", encoding="utf-8") as file:
        file.write(text)


QT = '#[link(name = "Qt6Core")] extern "C" {}'


class Names(unittest.TestCase):
    def test_every_family_counts_alone_and_with_more_after_it(self):
        families = [
            "cxx", "cxxbridge", "autocxx", "ritual",
            "qt", "qt6", "qml", "qmetaobject", "qttypes",
            "ki18n", "kconfig", "kcoreaddons", "kwidgetsaddons", "kxmlgui",
            "gtk", "gtk4", "gdk", "gdk4", "gsk", "gsk4", "libadwaita", "adw", "libhandy",
            "sourceview", "sourceview5", "relm4",
            "glib", "gio", "gobject", "pango", "pangocairo", "cairo", "graphene",
            "winit", "tao", "wry", "tauri",
            "slint", "iced", "egui", "eframe", "druid", "fltk", "wx",
            "gpui", "xilem", "masonry", "floem", "vizia", "libcosmic", "dioxus", "makepad",
        ]  # fmt: skip
        for name in families:
            for crate in [name, f"{name}-sys", f"{name}_core"]:
                self.assertTrue(check.is_toolkit(crate), crate)
            self.assertFalse(check.is_toolkit(f"{name}x"), f"{name}x")
            self.assertFalse(check.is_toolkit(f"my-{name}"), f"my-{name}")

    def test_bindings_are_known_by_the_names_they_have(self):
        for name in [
            "cxx-qt", "cxx-qt-lib", "cxxbridge-macro", "qt-build-utils", "qt_core",
            "cpp", "cpp_build", "cpp_macros", "cpp_common", "cpp_syn", "cpp_synmap", "kio",
            "autocxx-build", "ritual_build", "gtk4-sys", "gdk-pixbuf", "glib-sys", "gio-sys",
            "cairo-rs", "cairo-sys-rs", "vizia_core", "tao-macros",
        ]:  # fmt: skip
            self.assertTrue(check.is_toolkit(name), name)

    def test_crates_with_a_like_name_are_not_toolkits(self):
        for name in [
            "cpp_demangle", "cpp-demangle", "cpp_other", "kiosk", "kio_uring", "cc", "cxxfilt",
            "quote", "qoi", "glob", "global", "pangolin", "cairn", "taoism", "x11rb", "serde",
            "cosmic-text", "iced-x86", "iced_x86", "icedtea", "addr2line", "gimli",
        ]:  # fmt: skip
            self.assertFalse(check.is_toolkit(name), name)


class Dependencies(unittest.TestCase):
    def test_a_path_to_a_toolkit_is_found_through_other_crates(self):
        found = check.toolkit_paths(
            metadata(
                {"app": ["logic", "cxx-qt"], "logic": ["helper"], "helper": ["glib"], "glib": [], "cxx-qt": []},
                members=["app", "logic"],
            )
        )
        self.assertEqual(found, {"app": ["app", "cxx-qt"], "logic": ["logic", "helper", "glib"]})

    def test_the_path_is_a_shortest_one(self):
        for first, second in [("far", "near"), ("near", "far")]:
            found = check.toolkit_paths(
                metadata(
                    {
                        "logic": [first, second],
                        "far": ["farther"],
                        "farther": ["cxx"],
                        "near": ["gtk4"],
                        "gtk4": [],
                        "cxx": [],
                    },
                    members=["logic"],
                )
            )
            self.assertEqual(found, {"logic": ["logic", "near", "gtk4"]})

    def test_a_crate_that_reaches_none_is_not_named(self):
        found = check.toolkit_paths(metadata({"logic": ["serde"], "serde": []}, members=["logic"]))
        self.assertEqual(found, {})


class Libraries(unittest.TestCase):
    def test_toolkit_libraries_are_known_however_they_are_linked(self):
        for flag, name in [
            ("Qt6Core", "Qt6Core"),
            ("dylib=Qt6Quick", "Qt6Quick"),
            ("static:+whole-archive=Qt5Gui", "Qt5Gui"),
            ("dylib:+verbatim=libQt6Core.so.6", "libQt6Core.so.6"),
            ("qt6core", "qt6core"),
            ("KF6I18n", "KF6I18n"),
            ("dylib=KF6ConfigCore", "KF6ConfigCore"),
            ("Kirigami", "Kirigami"),
            ("PlasmaQuick", "PlasmaQuick"),
            ("poppler-qt6", "poppler-qt6"),
            ("phonon4qt6", "phonon4qt6"),
            ("canberra-gtk3", "canberra-gtk3"),
            ("javascriptcoregtk-4.1", "javascriptcoregtk-4.1"),
            ("gdk_pixbuf-2.0", "gdk_pixbuf-2.0"),
            ("gmodule-2.0", "gmodule-2.0"),
            ("gthread-2.0", "gthread-2.0"),
            ("girepository-2.0", "girepository-2.0"),
            ("graphene-1.0", "graphene-1.0"),
            ("atk-1.0", "atk-1.0"),
            ("static=name=Qt6Core", "Qt6Core"),
            ("gtk-4", "gtk-4"),
            ("gtk4", "gtk4"),
            ("gtk-3", "gtk-3"),
            ("gtkmm-4.0", "gtkmm-4.0"),
            ("gdk-3", "gdk-3"),
            ("gsk-4", "gsk-4"),
            ("adw-1", "adw-1"),
            ("adwaita-1", "adwaita-1"),
            ("libadwaita-1", "libadwaita-1"),
            ("handy-1", "handy-1"),
            ("webkitgtk-6.0", "webkitgtk-6.0"),
            ("glib-2.0", "glib-2.0"),
            ("gobject-2.0", "gobject-2.0"),
            ("gio-2.0", "gio-2.0"),
            ("pango-1.0", "pango-1.0"),
            ("pangocairo-1.0", "pangocairo-1.0"),
            ("cairo", "cairo"),
            ("framework=QtCore", "QtCore"),
        ]:
            self.assertEqual(check.toolkit_library(flag), name, flag)

    def test_other_libraries_are_not(self):
        for flag in [
            "jack", "dylib=lilv-0", "asound", "stdc++", "static=livi", "X11", "xcb", "qtz", "kf",
            "kfr", "handyman", "glibc", "gion", "gobjects", "my-kf5", "name=with=Qt6Core=jack",
            "adwind", "gskit", "gdkit", "pipewire-0.3", "lilv-0", "suil-0", "sndfile", "fftw3",
            "webp", "websockets", "atkins", "qt",
            "framework=CoreAudio", "framework=Quartz", "dylib=QtCore",
        ]:  # fmt: skip
            self.assertIsNone(check.toolkit_library(flag), flag)

    def test_a_toolkits_own_folder_is_known_among_search_paths(self):
        for flag, folder in [
            ("native=/usr/lib/qt6", "/usr/lib/qt6"),
            ("/usr/lib/x86_64-linux-gnu/qt5/lib", "/usr/lib/x86_64-linux-gnu/qt5/lib"),
            ("native=/opt/kf6/lib", "/opt/kf6/lib"),
            ("native=/usr/lib/gtk-4.0", "/usr/lib/gtk-4.0"),
            ("native=C:\\Qt\\lib", "C:\\Qt\\lib"),
        ]:
            self.assertEqual(check.toolkit_folder(flag), folder, flag)
        self.assertEqual(check.toolkit_folder("native=/odd=name/qt6"), "/odd=name/qt6")
        for flag in ["native=/usr/lib", "native=/home/qt6fan/target/debug", "/usr/lib/quartz", "native=/opt/kf"]:
            self.assertIsNone(check.toolkit_folder(flag), flag)


class BuildScripts(unittest.TestCase):
    def test_a_build_script_that_links_a_toolkit_is_named_with_what_it_links(self):
        def ran(crate, **linked):
            return json.dumps({"reason": "build-script-executed", "package_id": f"{crate} 0.1.0", **linked})

        messages = [
            "   Compiling something",
            json.dumps({"reason": "compiler-artifact", "package_id": "a 0.1.0", "linked_libs": ["Qt6Core"]}),
            ran("a", linked_libs=["jack"], linked_paths=["native=/usr/lib"]),
            ran("b", linked_libs=["dylib=Qt6Core", "stdc++", "KF6I18n"]),
            ran("b", linked_libs=["gtk-4"]),
            ran("c"),
            ran("d", linked_paths=["native=/usr/lib/qt6"]),
            # Its own output, in a checkout that happens to be under qt/.
            ran("e", linked_paths=["native=/home/me/qt/app/target/debug/build/e-1/out"]),
            ran("f", linked_paths=["native=/home/me/qt/app/target-of-another/qt6"]),
            "",
        ]
        names = {f"{crate} 0.1.0": crate for crate in "abcf"}
        self.assertEqual(
            check.linked_toolkits(messages, names, "/home/me/qt/app/target"),
            {
                "b": ["KF6I18n", "Qt6Core", "gtk-4"],
                "d 0.1.0": ["/usr/lib/qt6"],
                "f": ["/home/me/qt/app/target-of-another/qt6"],
            },
        )


class LinkAttributes(unittest.TestCase):
    def test_link_attributes_that_name_a_toolkit_are_found(self):
        source = """
            #[link(name = "jack")]
            extern "C" {}
            #[link(name = "Qt6Core", kind = "dylib")]
            extern "C" {}
            # [ link (
                kind = "static",
                name="gtk-4",
            ) ]
            extern "C" {}
            #![link(name = "KF6I18n")]
            #[cfg_attr(unix, link(name = "Qt6Quick"))]
            extern "C" {}
            #[link(name = r"Qt6Gui")]
            #[link(name = r#"Qt6Qml"#)]
            #[link(name /* which */ = "adwaita-1")]
            #[link(name = "QtCore", kind = "framework")]
            #[link(name = "QtCore")]
            #[link(rename = "Qt6Widgets")]
            // #[link(name = "Qt6Test")] in a comment is no attribute
            /* nor is
               #[link(name = "Qt6Svg")] */
            let name = "Qt6Network"; // outside an attribute, only text
            builder.link(name = "Qt6Xml");
            #[derive(Debug)] fn f() { a.link(name = "Qt6Pdf") }
            let x = y[#z].unlink(name = "Qt6Help");
            const GLOB: &str = "src/*.rs";
            #[link(name = "Qt6Dbus")]
            const URL: &str = "https://example.invalid/*/"; #[link(name = "Qt6Charts")]
            const QUOTED: &str = "a \\" /* still the string";
            #[link(name = "Qt6Scxml")]
        """
        self.assertEqual(
            check.link_attributes(source),
            [
                "Qt6Core", "gtk-4", "KF6I18n", "Qt6Quick", "Qt6Gui", "Qt6Qml", "adwaita-1", "QtCore",
                "Qt6Dbus", "Qt6Charts", "Qt6Scxml",
            ],  # fmt: skip
        )

    def test_the_crates_kept_here_are_read_but_for_the_front_ends(self):
        with tempfile.TemporaryDirectory() as root:
            for crate in ["daw-app", "logic", "vendored", "fetched"]:
                write(os.path.join(root, crate, "src", "lib.rs"), QT)
            write(os.path.join(root, "clean", "src", "lib.rs"), '#[link(name = "jack")] extern "C" {}')
            # Not this crate's source: what was built, a hidden folder,
            # a file that is no Rust.
            write(os.path.join(root, "logic", "target", "copy.rs"), QT)
            write(os.path.join(root, "logic", ".cache", "copy.rs"), QT)
            write(os.path.join(root, "logic", "src", "notes.md"), QT)
            # Its source all the same: a module called target.
            write(os.path.join(root, "logic", "src", "target", "mod.rs"), QT)
            found = check.linking_sources(
                metadata(
                    {"daw-app": [], "logic": [], "clean": [], "vendored": [], "fetched": []},
                    members=["daw-app", "logic", "clean"],
                    root=root,
                    registry=["fetched"],
                )
            )
            self.assertEqual(
                found,
                {
                    os.path.join(root, "logic", "src", "lib.rs"): ["Qt6Core"],
                    os.path.join(root, "logic", "src", "target", "mod.rs"): ["Qt6Core"],
                    os.path.join(root, "vendored", "src", "lib.rs"): ["Qt6Core"],
                },
            )


# Stands in for cargo: notes how it was called and answers with what the
# test left for the subcommand.
CARGO = """#!/usr/bin/env python3
import os, sys
here = os.path.dirname(os.path.abspath(__file__))
with open(os.path.join(here, "calls"), "a") as calls:
    calls.write(" ".join(sys.argv[1:]) + "\\n")
with open(os.path.join(here, sys.argv[1] + ".out")) as out:
    sys.stdout.write(out.read())
with open(os.path.join(here, sys.argv[1] + ".status")) as status:
    sys.exit(int(status.read()))
"""


class Script(unittest.TestCase):
    """The whole script, on a workspace of an app that uses Qt and its
    logic that must not."""

    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = folder.name
        write(os.path.join(self.root, "cargo"), CARGO)
        os.chmod(os.path.join(self.root, "cargo"), stat.S_IRWXU)
        write(os.path.join(self.root, "daw-app", "src", "lib.rs"), QT)
        write(os.path.join(self.root, "logic", "src", "lib.rs"), "")
        self.answer_metadata({"daw-app": ["logic", "cxx-qt"], "logic": [], "cxx-qt": []})
        self.answer("check", "")

    def answer(self, subcommand, output, status=0):
        write(os.path.join(self.root, f"{subcommand}.out"), output)
        write(os.path.join(self.root, f"{subcommand}.status"), str(status))

    def answer_metadata(self, dependencies):
        workspace = metadata(dependencies, members=["daw-app", "logic"], root=self.root, registry=["cxx-qt"])
        self.answer("metadata", json.dumps(workspace))

    def run_script(self):
        """The script's exit status, what it said and how it called cargo."""
        said = io.StringIO()
        manifest = os.path.join(self.root, "Cargo.toml")
        with mock.patch.dict(os.environ, {"CARGO": os.path.join(self.root, "cargo")}):
            with contextlib.redirect_stderr(said):
                status = check.main([manifest])
        with open(os.path.join(self.root, "calls"), encoding="utf-8") as calls:
            return status, said.getvalue(), calls.read().splitlines()

    def test_a_clean_workspace_passes_and_cargo_builds_all_but_the_front_end(self):
        status, said, calls = self.run_script()
        self.assertEqual((status, said), (0, ""))
        manifest = os.path.join(self.root, "Cargo.toml")
        self.assertEqual(
            calls,
            [
                f"metadata --format-version 1 --all-features --locked --manifest-path {manifest}",
                "check --workspace --all-targets --all-features --message-format json-render-diagnostics"
                f" --exclude daw-app --locked --manifest-path {manifest}",
            ],
        )

    def test_a_toolkit_among_the_dependencies_fails(self):
        self.answer_metadata({"daw-app": ["logic", "cxx-qt"], "logic": ["cxx-qt"], "cxx-qt": []})
        status, said, _ = self.run_script()
        self.assertEqual(status, 1)
        self.assertIn("error: logic depends on a UI toolkit: logic -> cxx-qt", said)

    def test_a_front_end_that_reaches_no_toolkit_fails(self):
        self.answer_metadata({"daw-app": ["logic"], "logic": [], "cxx-qt": []})
        status, said, _ = self.run_script()
        self.assertEqual(status, 1)
        self.assertIn("error: daw-app is listed as a front end but reaches no toolkit crate", said)

    def test_a_link_attribute_fails(self):
        write(os.path.join(self.root, "logic", "src", "lib.rs"), QT)
        status, said, _ = self.run_script()
        self.assertEqual(status, 1)
        self.assertIn(f"error: {os.path.relpath(self.root)}/logic/src/lib.rs links a UI toolkit: Qt6Core", said)
        self.assertNotIn("daw-app", said)
        self.assertTrue(said.endswith("see docs/toolkit-neutrality.md.\n"), said)

    def test_a_build_script_that_links_a_toolkit_fails(self):
        ran = {"reason": "build-script-executed", "package_id": "logic 0.1.0", "linked_libs": ["Qt6Core"]}
        self.answer("check", json.dumps(ran) + "\n")
        status, said, _ = self.run_script()
        self.assertEqual(status, 1)
        self.assertIn("error: the build script of logic links or searches a UI toolkit: Qt6Core", said)

    def test_a_build_that_fails_fails_with_cargos_status(self):
        self.answer("check", "", status=101)
        self.assertEqual(self.run_script()[0], 101)
        self.answer("metadata", "", status=3)
        self.assertEqual(self.run_script()[0], 3)


if __name__ == "__main__":
    unittest.main()
