#!/usr/bin/env python3
"""Tests of ci/check-toolkit-free.py: what counts as a toolkit crate, a
toolkit library and a leak. They need no cargo and no network.

    ci/test-check-toolkit-free.py
"""

import importlib.util
import json
import os
import sys
import tempfile
import unittest

# Loading the script below would otherwise leave its bytecode beside it.
sys.dont_write_bytecode = True

HERE = os.path.dirname(os.path.abspath(__file__))
spec = importlib.util.spec_from_file_location("check", os.path.join(HERE, "check-toolkit-free.py"))
check = importlib.util.module_from_spec(spec)
spec.loader.exec_module(check)


def package(name, root="/nowhere"):
    return {"id": f"{name} 0.1.0", "name": name, "manifest_path": os.path.join(root, name, "Cargo.toml")}


def metadata(dependencies, members, root="/nowhere"):
    """`cargo metadata` for crates given as {name: [dependency names]}."""
    return {
        "packages": [package(name, root) for name in dependencies],
        "workspace_members": [f"{name} 0.1.0" for name in members],
        "resolve": {
            "nodes": [
                {"id": f"{name} 0.1.0", "deps": [{"pkg": f"{dep} 0.1.0"} for dep in deps]}
                for name, deps in dependencies.items()
            ]
        },
    }


class Names(unittest.TestCase):
    def test_bindings_and_toolkits_are_known_by_name(self):
        for name in [
            "cxx", "cxx-qt", "cxx-qt-lib", "cxxbridge-macro", "qt-build-utils", "qmetaobject",
            "cpp", "cpp_build", "cpp_macros", "autocxx", "autocxx-build", "ritual", "ritual_build",
            "ki18n", "kconfig", "gtk4", "gtk4-sys", "libadwaita", "relm4", "glib", "glib-sys",
            "gio", "gio-sys", "pango", "pangocairo", "cairo-rs", "cairo-sys-rs",
            "winit", "tao", "gpui", "xilem", "floem", "vizia", "vizia_core", "libcosmic",
            "slint", "iced", "egui", "eframe",
        ]:  # fmt: skip
            self.assertTrue(check.is_toolkit(name), name)

    def test_crates_with_a_like_name_are_not_toolkits(self):
        for name in [
            "cpp_demangle", "cc", "cxxfilt", "quote", "qoi", "giow", "global", "glob",
            "pangolin", "cairn", "taoism", "winitial", "x11rb", "serde", "kcov", "icedtea",
            "wxyz", "addr2line", "gimli",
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

    def test_a_crate_that_reaches_none_is_not_named(self):
        found = check.toolkit_paths(metadata({"logic": ["serde"], "serde": []}, members=["logic"]))
        self.assertEqual(found, {})


class Libraries(unittest.TestCase):
    def test_toolkit_libraries_are_known_however_they_are_linked(self):
        for flag, name in [
            ("Qt6Core", "Qt6Core"),
            ("dylib=Qt6Quick", "Qt6Quick"),
            ("static:+whole-archive=Qt5Gui", "Qt5Gui"),
            ("KF6I18n", "KF6I18n"),
            ("dylib=KF6ConfigCore", "KF6ConfigCore"),
            ("gtk-4", "gtk-4"),
            ("gtk4", "gtk4"),
            ("gtk-3", "gtk-3"),
            ("adwaita-1", "adwaita-1"),
            ("libadwaita-1", "libadwaita-1"),
            ("framework=QtCore", "QtCore"),
        ]:
            self.assertEqual(check.toolkit_library(flag), name, flag)

    def test_other_libraries_are_not(self):
        for flag in ["jack", "dylib=lilv-0", "asound", "stdc++", "static=livi", "X11", "xcb", "qtz", "kf", "framework=CoreAudio"]:
            self.assertIsNone(check.toolkit_library(flag), flag)


class BuildScripts(unittest.TestCase):
    def test_a_build_script_that_links_a_toolkit_is_named_with_what_it_links(self):
        messages = [
            "   Compiling something",
            json.dumps({"reason": "compiler-artifact", "package_id": "a 0.1.0"}),
            json.dumps({"reason": "build-script-executed", "package_id": "a 0.1.0", "linked_libs": ["jack"]}),
            json.dumps(
                {
                    "reason": "build-script-executed",
                    "package_id": "b 0.1.0",
                    "linked_libs": ["dylib=Qt6Core", "stdc++", "KF6I18n"],
                }
            ),
            json.dumps({"reason": "build-script-executed", "package_id": "c 0.1.0"}),
            "",
        ]
        self.assertEqual(
            check.linked_toolkits(messages, {"a 0.1.0": "a", "b 0.1.0": "b"}),
            {"b": ["KF6I18n", "Qt6Core"]},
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
            // name = "Qt6Gui" outside an attribute is only text
        """
        self.assertEqual(check.link_attributes(source), ["Qt6Core", "gtk-4"])

    def test_only_crates_below_the_front_ends_are_read(self):
        with tempfile.TemporaryDirectory() as root:
            for crate, text in [
                ("daw-app", '#[link(name = "Qt6Core")] extern "C" {}'),
                ("logic", '#[link(name = "Qt6Core")] extern "C" {}'),
                ("clean", '#[link(name = "jack")] extern "C" {}'),
                ("outside", '#[link(name = "Qt6Core")] extern "C" {}'),
            ]:
                os.makedirs(os.path.join(root, crate, "src"))
                with open(os.path.join(root, crate, "src", "lib.rs"), "w", encoding="utf-8") as file:
                    file.write(text)
            # A built copy of a front end's source is not this crate's.
            os.makedirs(os.path.join(root, "logic", "target"))
            with open(os.path.join(root, "logic", "target", "copy.rs"), "w", encoding="utf-8") as file:
                file.write('#[link(name = "Qt6Gui")] extern "C" {}')
            found = check.linking_sources(
                metadata(
                    {"daw-app": [], "logic": [], "clean": [], "outside": []},
                    members=["daw-app", "logic", "clean"],
                    root=root,
                )
            )
            self.assertEqual(
                {os.path.abspath(path): libraries for path, libraries in found.items()},
                {os.path.join(os.path.realpath(root), "logic", "src", "lib.rs"): ["Qt6Core"]},
            )


if __name__ == "__main__":
    unittest.main()
