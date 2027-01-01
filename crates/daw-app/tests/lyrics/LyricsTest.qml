// SPDX-License-Identifier: MIT

import QtQuick
import QtTest

import io.github.octodillo.daw

import "../script"

// Types lyrics onto the demo's notes with real key presses (`kadence
// --test-script` loads this file; see tests/smoke.rs): Enter opens the
// two fields at the first selected note, letters that are keys of the
// page elsewhere are text in them, Tab changes field, Space and the
// hyphen go to the next note (with Ctrl they are text), Backspace in
// empty fields goes back, Escape ends, a click on the notes or the
// keyboard going elsewhere ends and keeps what was typed, and all of it
// is one undo step.
ScriptedTest {
    id: test

    name: "lyrics test"
    property Item edit
    property Item roll
    // Something else that can have the keyboard.
    property Item other
    readonly property Item fields: edit?.lyricFields ?? null

    TestEvent {
        id: events
    }

    function press(key: int): void {
        events.keyClick(key, Qt.NoModifier, -1);
    }

    function type(text: string): void {
        for (const character of text) {
            events.keyClickChar(character, Qt.NoModifier, -1);
        }
    }

    // The lyrics of the first `count` stops (notes that start together).
    function lyrics(count: int): string {
        return TestHelper.pianoLyrics().split("|").slice(0, count).join("|");
    }

    // What shows of the typing, for a failure's message.
    function state(): string {
        return "typing " + roll?.typingLyrics + ", fields \"" + fields?.spelling.text + "\" \"" + fields?.sung.text
                + "\", focus " + window.activeFocusItem + ", lyrics " + lyrics(3) + ", undo " + Project.undoText
                + ", muted " + roll?.selectionMuted;
    }

    steps: [
        {
            act: () => {
                check(TestHelper.loadDemoProject(), "load the demo project");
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
                check(!edit.editLyrics.enabled, "with no note selected there is nothing to write lyrics on");
                edit.editActions[18].trigger();
            }
        },
        {
            what: "Select All selects the notes",
            more: state,
            expect: () => roll.hasSelection && edit.editLyrics.enabled
        },
        {
            act: () => press(Qt.Key_Return)
        },
        {
            what: "Enter opens the lyric fields within the notes, with the keyboard in the spelling",
            more: state,
            expect: () => roll.typingLyrics && fields.visible && fields.spelling.activeFocus
                          && fields.width > 0 && fields.x >= roll.keyboardWidth && fields.x + fields.width <= roll.width
                          && fields.y >= roll.rulerHeight && fields.y + fields.height <= roll.height
        },
        {
            // M mutes the selected notes and Q quantizes them, elsewhere.
            act: () => {
                type("mq");
                press(Qt.Key_Tab);
                type("mo");
            }
        },
        {
            what: "letters are text in the fields, and Tab goes to what is sung",
            more: state,
            expect: () => fields.spelling.text === "mq" && fields.sung.text === "mo" && fields.sung.activeFocus
                          && !roll.selectionMuted && lyrics(1) === "/"
        },
        {
            act: () => press(Qt.Key_Space)
        },
        {
            what: "Space keeps the lyric and goes to the next note, with empty fields",
            more: state,
            expect: () => lyrics(1) === "mq/mo" && roll.typingLyrics && fields.spelling.text === ""
                          && fields.sung.text === "" && fields.spelling.activeFocus
        },
        {
            act: () => {
                type("ri");
                press(Qt.Key_Minus);
            }
        },
        {
            what: "a hyphen marks that the word goes on, and goes on",
            more: state,
            expect: () => lyrics(2) === "mq/mo|ri-/" && roll.typingLyrics && fields.spelling.text === ""
        },
        {
            act: () => press(Qt.Key_Backspace)
        },
        {
            what: "Backspace in empty fields goes back to the note before, whose words are not marked",
            more: state,
            expect: () => roll.typingLyrics && fields.spelling.text === "ri-" && fields.spelling.activeFocus
                          && fields.spelling.selectedText === ""
        },
        {
            act: () => {
                press(Qt.Key_Backspace);
                events.keyClick(Qt.Key_Space, Qt.ControlModifier, -1);
                type("a");
                events.keyClick(Qt.Key_Minus, Qt.ControlModifier, -1);
            }
        },
        {
            what: "Backspace in a field with text is the field's own, and with Ctrl a space and a hyphen are text",
            more: state,
            expect: () => roll.typingLyrics && fields.spelling.text === "ri a-" && lyrics(2) === "mq/mo|ri-/"
        },
        {
            act: () => press(Qt.Key_Escape)
        },
        {
            what: "Escape ends typing, keeps the field and gives the keyboard back to the notes",
            more: state,
            expect: () => !roll.typingLyrics && !fields.visible && lyrics(2) === "mq/mo|ri a-/"
                          && window.activeFocusItem !== null && window.activeFocusItem !== fields.spelling
                          && Project.undoText === "Edit Lyrics"
        },
        {
            act: () => events.keyClick(Qt.Key_Z, Qt.ControlModifier, -1)
        },
        {
            what: "all that was typed is one undo step",
            more: state,
            expect: () => lyrics(2) === "/|/" && Project.undoText !== "Edit Lyrics"
        },
        {
            // Typing again, ended by a click on the ruler.
            act: () => {
                edit.editActions[18].trigger();
                edit.editLyrics.trigger();
            }
        },
        {
            what: "Edit Lyrics from the menu opens the fields too",
            more: state,
            expect: () => roll.typingLyrics && fields.spelling.activeFocus
        },
        {
            act: () => {
                type("Glo");
                events.mouseClick(roll, roll.width - 20, roll.rulerHeight / 2, Qt.LeftButton, Qt.NoModifier, -1);
            }
        },
        {
            what: "a click on the roll ends typing and keeps what the fields held",
            more: state,
            expect: () => !roll.typingLyrics && lyrics(1) === "Glo/"
        },
        {
            // Typing once more; the keyboard is then taken by something
            // else (another text field, say).
            act: () => {
                edit.editActions[18].trigger();
                press(Qt.Key_Return);
            }
        },
        {
            what: "Enter on the notes opens the fields again, on the words the note has",
            more: state,
            expect: () => roll.typingLyrics && fields.spelling.activeFocus && fields.spelling.text === "Glo"
                          && fields.spelling.selectedText === "Glo"
        },
        {
            act: () => {
                type("Ky");
                other = Qt.createQmlObject("import QtQuick; Item { width: 1; height: 1 }", window.contentItem);
                other.forceActiveFocus(Qt.MouseFocusReason);
            }
        },
        {
            what: "the keyboard going elsewhere ends typing, keeps the fields and stays where it went",
            more: state,
            expect: () => !roll.typingLyrics && lyrics(1) === "Ky/" && other.activeFocus
        },
        {
            // Only what is sung, and a lyric longer than most.
            act: () => {
                events.mouseClick(roll, roll.width - 20, roll.rulerHeight / 2, Qt.LeftButton, Qt.NoModifier, -1);
                edit.editActions[18].trigger();
                edit.editLyrics.trigger();
            }
        },
        {
            what: "the fields open once more",
            more: state,
            expect: () => roll.typingLyrics && fields.spelling.activeFocus && fields.spelling.text === "Ky"
        },
        {
            act: () => {
                press(Qt.Key_Backspace);
                press(Qt.Key_Tab);
                type("ki");
                press(Qt.Key_Space);
            }
        },
        {
            what: "after a syllable with no spelling the keyboard stays in what is sung",
            more: state,
            expect: () => lyrics(1) === "/ki" && roll.typingLyrics && fields.sung.activeFocus
        },
        {
            act: () => {
                fields.sung.text = "o".repeat(120);
                press(Qt.Key_Space);
                press(Qt.Key_Backspace);
            }
        },
        {
            what: "going back to a long lyric shows all of it, in the field that has it, unmarked",
            more: state,
            expect: () => roll.typingLyrics && fields.sung.activeFocus && fields.sung.text.length === 120
                          && fields.sung.selectedText === "" && fields.spelling.text === ""
        },
        {
            act: () => press(Qt.Key_Enter)
        },
        {
            what: "the keypad's Enter ends typing, and the long lyric is whole",
            more: state,
            expect: () => !roll.typingLyrics && lyrics(2) === "/ki|/" + "o".repeat(120)
        },
        {
            act: () => {
                check(roll.lyricsShown && AppSettings.editLyricsShown, "lyrics show to begin with");
                edit.showLyrics.trigger();
            }
        },
        {
            what: "the Lyrics button puts the words away, and the setting is kept",
            more: state,
            expect: () => !roll.lyricsShown && !AppSettings.editLyricsShown && !edit.showLyrics.checked
        }
    ]
}
