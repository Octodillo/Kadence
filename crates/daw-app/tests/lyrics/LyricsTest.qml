// SPDX-License-Identifier: MIT

import QtQuick
import QtQuick.Templates as T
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
// is one undo step. While the keyboard is in what is sung, the palette
// of sounds shows at the page's bottom with the fields over it, and a
// click or a tap on a sound puts it in. Then writes a verse with Lyrics
// from Text.
ScriptedTest {
    id: test

    name: "lyrics test"
    property Item edit
    property Item roll
    // Something else that can have the keyboard.
    property Item other
    readonly property Item fields: edit?.lyricFields ?? null
    readonly property Item sounds: edit?.ipaPalette ?? null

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

    readonly property var verse: edit?.verseDialog ?? null

    function stopCount(): int {
        return TestHelper.pianoLyrics().split("|").length;
    }

    // Where the lyric fields were before the keyboard went to the IPA.
    property rect fieldsPlace
    // What the IPA field held after each way of picking a sound.
    property string picked: ""
    // The window's size before it was made small.
    property size usualSize

    // The palette's button for `sound`, or null.
    function soundButton(sound: string): Item {
        const wanted = (item) => item instanceof T.AbstractButton && item.text === sound;
        return (sounds ? find(sounds, wanted)[0] : null) ?? null;
    }

    // Whether all of `item` is in the window.
    function inWindow(item: Item): bool {
        const at = item.mapToItem(null, 0, 0);
        return at.x >= 0 && at.y >= 0 && at.x + item.width <= window.width && at.y + item.height <= window.height;
    }

    // How far the fields' bottom is over the palette's top.
    function clear(): real {
        return sounds.mapToItem(null, 0, 0).y - fields.mapToItem(null, 0, fields.height).y;
    }

    function sungNow(): string {
        return fields.sung.text + " " + fields.sung.cursorPosition + " " + fields.sung.activeFocus;
    }

    function paletteState(): string {
        return "palette visible " + sounds?.visible + " at " + sounds?.x + ", " + sounds?.y + ", " + sounds?.width + " by "
                + sounds?.height + " (button " + soundButton("f")?.width + "), cover " + roll?.lyricCover + ", clear "
                + clear() + ", window " + window.width + " by " + window.height + ", fields at " + fields?.x + ", "
                + fields?.y + ", " + fields?.width + " by " + fields?.height + ", notes " + roll?.width + " by "
                + roll?.height + ", typing " + roll?.typingLyrics + ", sung " + sungNow() + ", focus "
                + window.activeFocusItem + ", picked " + picked + ", lyrics " + lyrics(2);
    }

    // What the verse dialog said of each text it was given.
    property string verdicts: ""

    // What shows of Lyrics from Text, for a failure's message.
    function verseState(): string {
        return "dialog " + verse?.visible + ", text \"" + verse?.verse.text + "\", " + verse?.syllables + " for "
                + verse?.stops + ", focus " + window.activeFocusItem + ", lyrics " + lyrics(4) + ", undo "
                + Project.undoText;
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
            more: () => state() + ", " + paletteState(),
            expect: () => roll.typingLyrics && fields.visible && fields.spelling.activeFocus
                          && fields.width > 0 && fields.x >= roll.keyboardWidth && fields.x + fields.width <= roll.width
                          && fields.y >= roll.rulerHeight && fields.y + fields.height <= roll.height
        },
        {
            what: "with the keyboard in the spelling, the palette of sounds does not show, and its room is kept all the same",
            more: paletteState,
            expect: () => {
                fieldsPlace = Qt.rect(fields.x, fields.y, fields.width, fields.height);
                return !sounds.visible && roll.lyricCover > 0 && fields.height === fields.spelling.height
                        && ["i", "a", "ə", "ː", "j", "ŋ", "f", "p", "dʒ"].every((sound) => soundButton(sound) !== null);
            }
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
            what: "with the keyboard in what is sung the palette shows at the page's bottom, under the fields, which stay where they were",
            more: paletteState,
            expect: () => {
                const button = soundButton("dʒ");
                const top = sounds.mapToItem(roll, 0, 0).y;
                return sounds.visible && Qt.rect(fields.x, fields.y, fields.width, fields.height) === fieldsPlace
                        && clear() >= 0 && inWindow(sounds) && sounds.mapToItem(null, 0, sounds.height).y === edit.mapToItem(null, 0, edit.height).y
                        && roll.lyricCover === roll.height - top && roll.lyricCover > 0
                        && button.width === button.height && button.width === sounds.side
                        && button.width >= button.implicitWidth && button.height >= button.implicitHeight;
            }
        },
        {
            // A click on a sound; a finger on another with the first
            // letter marked, which has done nothing while it is down; a
            // click beside the buttons.
            act: () => {
                const open = soundButton("ɔ");
                events.mousePress(open, open.width / 2, open.height / 2, Qt.LeftButton, Qt.NoModifier, -1);
                picked = sungNow();
                events.mouseRelease(open, open.width / 2, open.height / 2, Qt.LeftButton, Qt.NoModifier, -1);
                picked += " | " + sungNow();
                fields.sung.select(0, 1);
                const ng = soundButton("ŋ");
                events.touchEvent(ng).press(0, ng, ng.width / 2, ng.height / 2).commit();
                picked += " | " + sungNow();
                events.touchEvent(ng).release(0, ng, ng.width / 2, ng.height / 2).commit();
                picked += " | " + sungNow();
                events.mouseClick(sounds, 1, 1, Qt.LeftButton, Qt.NoModifier, -1);
            }
        },
        {
            what: "a sound let go of goes where the cursor is, in place of what is marked, and the keyboard stays",
            more: paletteState,
            expect: () => picked === "mo 2 true | moɔ 3 true | moɔ 1 true | ŋoɔ 1 true" && sungNow() === "ŋoɔ 1 true"
                          && sounds.visible && roll.typingLyrics && lyrics(1) === "/"
        },
        {
            // One letter short of all a lyric can hold: a sound of two
            // letters is not put in by half, but fits in place of a
            // marked letter.
            act: () => {
                fields.sung.text = "o".repeat(roll.lyricRoom() - 1);
                const both = soundButton("tʃ");
                events.mouseClick(both, both.width / 2, both.height / 2, Qt.LeftButton, Qt.NoModifier, -1);
                picked = fields.sung.length + " " + fields.sung.text.includes("t");
                fields.sung.select(0, 1);
                events.mouseClick(both, both.width / 2, both.height / 2, Qt.LeftButton, Qt.NoModifier, -1);
            }
        },
        {
            what: "a sound that does not fit whole is left out; one that fits in place of what is marked goes in",
            more: paletteState,
            expect: () => picked === (roll.lyricRoom() - 1) + " false" && fields.sung.length === roll.lyricRoom()
                          && fields.sung.text.startsWith("tʃo") && fields.sung.cursorPosition === 2
        },
        {
            act: () => {
                // Back to what the steps after this expect.
                fields.sung.text = "mo";
                fields.sung.cursorPosition = 2;
            }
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
            // The smallest window: the palette takes most of the page
            // and lies over the instruments too.
            act: () => {
                usualSize = Qt.size(window.width, window.height);
                window.width = window.minimumWidth;
                window.height = window.minimumHeight;
            }
        },
        {
            act: () => press(Qt.Key_Return)
        },
        {
            act: () => press(Qt.Key_Tab)
        },
        {
            what: "in the smallest window the fields are over the palette, and all of the palette is in the window",
            more: paletteState,
            expect: () => window.width === window.minimumWidth && window.height === window.minimumHeight
                          && roll.typingLyrics && fields.sung.activeFocus && sounds.visible && clear() >= 0
                          && fields.y >= roll.rulerHeight && inWindow(sounds) && sounds.x < edit.mapFromItem(roll, 0, 0).x
                          && fields.sung.text === ""
        },
        {
            // The first sound is over the instruments, the last of its
            // row at the window's end.
            act: () => {
                for (const sound of ["i", "h"]) {
                    const button = soundButton(sound);
                    events.mouseClick(button, button.width / 2, button.height / 2, Qt.LeftButton, Qt.NoModifier, -1);
                }
                const last = soundButton("p");
                events.touchEvent(last).press(0, last, last.width / 2, last.height / 2).commit();
                events.touchEvent(last).release(0, last, last.width / 2, last.height / 2).commit();
            }
        },
        {
            what: "there too a click or a tap on a sound puts it in, wherever on the page the sound is",
            more: paletteState,
            expect: () => sungNow() === "ihp 3 true" && roll.typingLyrics
        },
        {
            // A page narrower than the palette's ten buttons.
            act: () => sounds.maximumWidth = 200
        },
        {
            what: "with less room than its buttons want, the palette's buttons are smaller and it fits",
            more: paletteState,
            expect: () => sounds.width <= 200 && sounds.width > 190 && soundButton("h").width === sounds.side
                          && sounds.side < soundButton("h").implicitWidth && roll.lyricCover === roll.height - sounds.mapToItem(roll, 0, 0).y
        },
        {
            act: () => sounds.maximumWidth = Qt.binding(() => sounds.parent.width)
        },
        {
            act: () => press(Qt.Key_Escape)
        },
        {
            act: () => events.keyClick(Qt.Key_Z, Qt.ControlModifier, -1)
        },
        {
            act: () => {
                window.width = usualSize.width;
                window.height = usualSize.height;
            }
        },
        {
            what: "the window is as it was, and what was typed in the small one is undone",
            more: paletteState,
            expect: () => window.width === usualSize.width && window.height === usualSize.height && !roll.typingLyrics
                          && lyrics(2) === "/|/"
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
        },
        {
            act: () => {
                edit.editActions[18].trigger();
                edit.lyricsFromText.trigger();
            }
        },
        {
            what: "Lyrics from Text opens with the keyboard in its field and counts the selected notes",
            more: verseState,
            expect: () => verse.opened && verse.verse.activeFocus && verse.stops === stopCount() && verse.stops > 2
                          && verse.syllables === 0 && !verse.write.enabled
        },
        {
            // M and Q are keys of the page, Enter is Edit Lyrics there.
            act: () => {
                type("Glo-ri-");
                press(Qt.Key_Return);
                type("mq _");
            }
        },
        {
            what: "the text is the field's, a line break too, and its syllables are counted",
            more: verseState,
            expect: () => verse.verse.text === "Glo-ri-\nmq _" && verse.syllables === 4 && verse.write.enabled
                          && !roll.selectionMuted && !roll.typingLyrics
        },
        {
            act: () => {
                press(Qt.Key_Tab);
            }
        },
        {
            what: "Tab leaves the field for one of the dialog's buttons",
            more: verseState,
            expect: () => window.activeFocusItem instanceof T.AbstractButton && verse.verse.text === "Glo-ri-\nmq _"
        },
        {
            // Keys of the page, twice in a row: under the dialog they
            // are nobody's.
            act: () => {
                press(Qt.Key_M);
                press(Qt.Key_M);
                press(Qt.Key_Delete);
                press(Qt.Key_Delete);
            }
        },
        {
            what: "the page's keys leave the notes under the dialog alone",
            more: verseState,
            expect: () => verse.opened && TestHelper.pianoLyrics().split("|").length === verse.stops
                          && !roll.selectionMuted && roll.hasSelection && Project.undoText !== "Delete Notes"
        },
        {
            act: () => verse.write.trigger()
        },
        {
            what: "the text is written on the notes as their spelling and what is sung stays",
            more: verseState,
            expect: () => !verse.visible && lyrics(4) === "Glo-/ki|ri-/" + "o".repeat(120) + "|mq/|/"
                          && Project.undoText === "Lyrics from Text" && !roll.lyricsShown && !AppSettings.editLyricsShown
        },
        {
            act: () => Project.undo()
        },
        {
            what: "the verse is one undo step",
            more: verseState,
            expect: () => lyrics(2) === "/ki|/" + "o".repeat(120) && Project.undoText !== "Lyrics from Text"
        },
        {
            act: () => edit.lyricsFromText.trigger()
        },
        {
            what: "the dialog opens again with the text it had, marked",
            more: verseState,
            expect: () => verse.opened && verse.verse.activeFocus && verse.verse.selectedText === "Glo-ri-\nmq _"
        },
        {
            act: () => {
                type("la");
                events.keyClick(Qt.Key_Return, Qt.ControlModifier, -1);
            }
        },
        {
            what: "Ctrl+Enter writes from the field",
            more: verseState,
            expect: () => !verse.visible && lyrics(2) === "la/ki|/" + "o".repeat(120)
                          && Project.undoText === "Lyrics from Text"
        },
        {
            act: () => {
                Project.undo();
                edit.lyricsFromText.trigger();
            }
        },
        {
            what: "the dialog is open for what it says of the counts",
            more: verseState,
            expect: () => verse.opened && verse.verse.activeFocus
        },
        {
            act: () => {
                // In turn: nothing typed, a syllable for every note, two
                // too many, one too few.
                const said = [];
                for (const count of [0, verse.stops, verse.stops + 2, verse.stops - 1]) {
                    verse.verse.text = "la ".repeat(count);
                    said.push(verse.syllables + ": " + verse.verdict);
                }
                verdicts = said.join(" | ");
                verse.verse.text = " - ";
                events.keyClick(Qt.Key_Return, Qt.ControlModifier, -1);
            }
        },
        {
            what: "the dialog says in words what becomes of too many or too few syllables",
            more: () => verdicts,
            expect: () => verdicts === "0: Type or paste the lyrics. | " + verse.stops + ": Every note gets a syllable. | "
                          + (verse.stops + 2) + ": The last 2 syllables are left out. | " + (verse.stops - 1)
                          + ": The last note stays as it is."
        },
        {
            what: "with no syllable to write, Ctrl+Enter writes nothing and breaks no line",
            more: verseState,
            expect: () => verse.opened && !verse.write.enabled && verse.verse.text === " - "
                          && Project.undoText !== "Lyrics from Text"
        },
        {
            act: () => verse.close()
        },
        {
            what: "the dialog closes",
            expect: () => !verse.visible
        }
    ]
}
