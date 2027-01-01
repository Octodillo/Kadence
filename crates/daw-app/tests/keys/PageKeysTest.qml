// SPDX-License-Identifier: MIT

import QtQuick
import QtTest

import io.github.octodillo.daw

import "../script"

// Presses the keys of the Arrange page and of the note editor that edit
// what is selected, while a dialog is open over the page (`kadence
// --test-script` loads this file; see tests/smoke.rs): none of them acts
// on the clips or notes behind the dialog, whichever of the dialog's
// controls has the keyboard. These are keys of actions that the pages'
// context menus show, and no such menu has been opened: a menu that
// exists unopened keeps the keys of its actions working under a dialog
// (see docs/process/gotchas.md).
ScriptedTest {
    id: test

    name: "page key test"
    property Item arrange
    property int clips: 0
    property Item edit
    property Item roll
    property var exporting

    TestEvent {
        id: events
    }

    function press(key: int, modifiers: int): void {
        events.keyClick(key, modifiers, -1);
    }

    // Keys of the page, each of which would leave a mark on the selected
    // notes: muted, moved up, copied and pasted, deleted, quantized.
    function pressUnderDialog(): void {
        press(Qt.Key_M, Qt.NoModifier);
        press(Qt.Key_Up, Qt.NoModifier);
        press(Qt.Key_C, Qt.ControlModifier);
        press(Qt.Key_V, Qt.ControlModifier);
        press(Qt.Key_D, Qt.ControlModifier);
        press(Qt.Key_Q, Qt.NoModifier);
        press(Qt.Key_Delete, Qt.NoModifier);
        press(Qt.Key_Z, Qt.ControlModifier);
    }

    function marks(): string {
        return "notes " + TestHelper.pianoNoteCount() + ", keys " + TestHelper.pianoKeySum() + ", muted "
                + roll?.selectionMuted + ", selection " + roll?.hasSelection + ", undo " + Project.undoText
                + ", clips " + TestHelper.clipCount() + ", clips selected " + Arrangement.hasSelection + ", focus "
                + window.activeFocusItem;
    }

    property int notes: 0
    property int keys: 0
    property string undo: ""

    function untouched(): bool {
        return TestHelper.pianoNoteCount() === notes && TestHelper.pianoKeySum() === keys && !roll.selectionMuted
                && roll.hasSelection && Project.undoText === undo;
    }

    steps: [
        {
            act: () => {
                check(TestHelper.loadDemoProject(), "load the demo project");
                arrange = window.pageStack.currentItem;
                // A click gives the clips the keyboard.
                const view = arrange.view;
                events.mouseClick(view, view.width - 20, view.rulerHeight / 2, Qt.LeftButton, Qt.NoModifier, -1);
                press(Qt.Key_A, Qt.ControlModifier);
            }
        },
        {
            what: "Ctrl+A selects the clips with no dialog open",
            more: marks,
            expect: () => Arrangement.hasSelection && TestHelper.clipCount() > 0
        },
        {
            act: () => {
                clips = TestHelper.clipCount();
                undo = Project.undoText;
                exporting = window.openExport();
            }
        },
        {
            what: "the Export dialog opens over the Arrange page",
            expect: () => exporting.opened
        },
        {
            // Duplicate, Cut and Delete.
            act: () => {
                press(Qt.Key_D, Qt.ControlModifier);
                press(Qt.Key_X, Qt.ControlModifier);
                press(Qt.Key_Delete, Qt.NoModifier);
            }
        },
        {
            what: "keys pressed under the dialog leave the clips alone",
            more: marks,
            expect: () => TestHelper.clipCount() === clips && Arrangement.hasSelection && Project.undoText === undo
        },
        {
            act: () => exporting.close()
        },
        {
            what: "the Export dialog closes",
            expect: () => !exporting.visible
        },
        {
            act: () => {
                window.pageActions[2].trigger();
                check(TestHelper.openFirstNotes(), "show the demo's notes");
            }
        },
        {
            what: "the demo's notes show on the Edit page",
            expect: () => {
                edit = window.pageStack.currentItem;
                roll = edit.roll ?? null;
                roll?.refresh();
                return roll !== null && TestHelper.pianoNoteCount() > 2 && roll.hasInstrument;
            }
        },
        {
            act: () => {
                // A click gives the notes the keyboard.
                events.mouseClick(roll, roll.width - 20, roll.rulerHeight / 2, Qt.LeftButton, Qt.NoModifier, -1);
                press(Qt.Key_A, Qt.ControlModifier);
            }
        },
        {
            what: "Ctrl+A selects the notes with no dialog open",
            more: marks,
            expect: () => roll.hasSelection
        },
        {
            act: () => {
                notes = TestHelper.pianoNoteCount();
                keys = TestHelper.pianoKeySum();
                undo = Project.undoText;
                exporting = window.openExport();
            }
        },
        {
            what: "the Export dialog opens",
            expect: () => exporting.opened
        },
        {
            act: pressUnderDialog
        },
        {
            what: "keys pressed under the dialog leave the notes alone",
            more: marks,
            expect: untouched
        },
        {
            // The keyboard on one of the dialog's buttons.
            act: () => {
                press(Qt.Key_Tab, Qt.NoModifier);
                press(Qt.Key_Tab, Qt.NoModifier);
                pressUnderDialog();
            }
        },
        {
            what: "and so with the keyboard on another of the dialog's controls",
            more: marks,
            expect: untouched
        },
        {
            act: () => exporting.close()
        },
        {
            what: "the Export dialog closes",
            expect: () => !exporting.visible
        },
        {
            act: () => press(Qt.Key_M, Qt.NoModifier)
        },
        {
            what: "the keys are the notes' again after it",
            more: marks,
            expect: () => roll.selectionMuted
        }
    ]
}
