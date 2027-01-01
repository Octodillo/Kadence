// SPDX-License-Identifier: MIT

import QtQuick
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import org.kde.kirigami as Kirigami

import io.github.octodillo.daw

// The two fields lyrics are typed in, at the note they are for: its
// spelling, and what is sung of it in IPA. Tab goes from one to the other.
// Where the fields go, what they start from at each note and what the
// keys mean (Space and the hyphen go to the next note, Backspace in
// empty fields goes back, Enter and Escape end) is the roll's to say:
// each such key is handed to `PianoRoll.lyricKey`. With Ctrl, Space and
// the hyphen are characters of the text, as in notation programs.
//
// While the IPA field has the keyboard, a palette by the fields offers
// the sounds the Choir can sing. Where it goes is the roll's to say too
// (`lyricPaletteX`, `lyricPaletteY`): the fields stay where they are.
//
// A focus scope: it has the keyboard while either field does, also in
// the moment one hands it to the other.
FocusScope {
    id: fields

    required property PianoRoll roll
    readonly property alias spelling: spelling
    readonly property alias sung: sung
    readonly property alias sounds: sounds

    // Typing was ended from the fields, which had the keyboard: it is
    // the notes' again. Not emitted when the keyboard had gone elsewhere
    // already, where it stays.
    signal done()

    // The keyboard is leaving the fields: set while that ends typing.
    property bool leaving: false

    visible: roll.typingLyrics
    implicitWidth: row.implicitWidth
    implicitHeight: row.implicitHeight
    width: implicitWidth
    height: implicitHeight
    x: roll.lyricX
    y: roll.lyricY
    z: 1

    // Whether the key is Ctrl with Space or the hyphen: a character of
    // the text here, whatever it is a shortcut for elsewhere (Zoom Out).
    function isCharacter(event: var): bool {
        const modifiers = event.modifiers & ~Qt.KeypadModifier;
        return modifiers === Qt.ControlModifier && (event.key === Qt.Key_Space || event.key === Qt.Key_Minus);
    }

    function key(event: var, field: Item): void {
        if (isCharacter(event)) {
            put(field, event.key === Qt.Key_Space ? " " : "-");
            event.accepted = true;
            return;
        }
        if ((event.modifiers & ~Qt.KeypadModifier) !== Qt.NoModifier) {
            return;
        }
        let key;
        switch (event.key) {
        case Qt.Key_Space:
            key = PianoRoll.LyricSpace;
            break;
        case Qt.Key_Minus:
            key = PianoRoll.LyricHyphen;
            break;
        case Qt.Key_Backspace:
            key = PianoRoll.LyricBackspace;
            break;
        case Qt.Key_Return:
        case Qt.Key_Enter:
            key = PianoRoll.LyricEnter;
            break;
        case Qt.Key_Escape:
            key = PianoRoll.LyricEscape;
            break;
        default:
            return;
        }
        event.accepted = roll.lyricKey(spelling.text, sung.text, key, event.isAutoRepeat);
    }

    // A click elsewhere ends typing and keeps what the fields hold: at
    // once, before the click does anything else. Another window coming
    // to the front (a character map, say) ends nothing.
    onActiveFocusChanged: {
        if (!activeFocus && roll.typingLyrics && Window.active) {
            leaving = true;
            roll.lyricKey(spelling.text, sung.text, PianoRoll.LyricEnter, false);
            leaving = false;
        }
    }

    Connections {
        target: fields.roll
        function onLyricStopChanged() {
            const field = fields.roll.lyricInIpa ? sung : spelling;
            spelling.text = fields.roll.lyricText;
            sung.text = fields.roll.lyricIpa;
            field.forceActiveFocus();
            if (fields.roll.lyricSelected) {
                field.selectAll();
            }
        }
        function onTypingLyricsChanged() {
            if (!fields.roll.typingLyrics && !fields.leaving) {
                fields.done();
            }
        }
    }

    // Puts `text` in `field` where its cursor is, in place of what is
    // marked there, if the field has the room for all of it.
    function put(field: Item, text: string): void {
        const marked = field.selectionEnd - field.selectionStart;
        if (field.length - marked + text.length <= field.maximumLength) {
            field.remove(field.selectionStart, field.selectionEnd);
            field.insert(field.cursorPosition, text);
        }
    }

    RowLayout {
        id: row
        spacing: Kirigami.Units.smallSpacing

        QQC2.TextField {
            id: spelling
            Layout.preferredWidth: Kirigami.Units.gridUnit * 6
            maximumLength: fields.roll.lyricRoom()
            placeholderText: i18nc("@info:placeholder how a sung syllable is spelled", "Spelling")
            Accessible.name: i18nc("@label:textbox", "Spelling of the lyric")
            KeyNavigation.tab: sung
            KeyNavigation.backtab: sung
            Keys.onShortcutOverride: (event) => event.accepted = fields.isCharacter(event)
            Keys.onPressed: (event) => fields.key(event, spelling)
        }
        QQC2.TextField {
            id: sung
            Layout.preferredWidth: Kirigami.Units.gridUnit * 6
            maximumLength: fields.roll.lyricRoom()
            placeholderText: i18nc("@info:placeholder the sounds of a sung syllable in the International Phonetic Alphabet", "IPA")
            Accessible.name: i18nc("@label:textbox", "The lyric's sounds in the International Phonetic Alphabet")
            inputMethodHints: Qt.ImhNoAutoUppercase | Qt.ImhNoPredictiveText
            KeyNavigation.tab: spelling
            KeyNavigation.backtab: spelling
            Keys.onShortcutOverride: (event) => event.accepted = fields.isCharacter(event)
            Keys.onPressed: (event) => fields.key(event, sung)
        }
    }

    IpaPalette {
        id: sounds
        // The roll's place for it, from the fields' own.
        x: fields.roll.lyricPaletteX - fields.x
        y: fields.roll.lyricPaletteY - fields.y
        visible: sung.activeFocus
        rows: fields.roll.ipaPalette()
        // What a finger hits well where the notes have the room for its
        // longest row, and smaller in a narrow window.
        readonly property real room: fields.roll.width - fields.roll.keyboardWidth - leftPadding - rightPadding
        side: Kirigami.Units.gridUnit * (room >= Kirigami.Units.gridUnit * 2 * longest ? 2 : 1.5)
        onPicked: (sound) => fields.put(sung, sound)
    }
}
