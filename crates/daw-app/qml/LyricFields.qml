// SPDX-License-Identifier: MIT

import QtQuick
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import org.kde.kirigami as Kirigami

import io.github.octodillo.daw

// The two fields lyrics are typed in, under the note they are for: its
// spelling, and what is sung of it in IPA. Tab goes from one to the other.
// What the other keys mean (Space and the hyphen go to the next note,
// Backspace in an empty field goes back, Enter and Escape end) is the
// roll's to say: each is handed to `PianoRoll.lyricKey`.
//
// A focus scope: it has the keyboard while either field does, also in
// the moment one hands it to the other.
FocusScope {
    id: fields

    required property PianoRoll roll
    readonly property alias spelling: spelling
    readonly property alias sung: sung

    // Typing is over: the keyboard is the notes' again.
    signal done()

    visible: roll.typingLyrics
    implicitWidth: row.implicitWidth
    implicitHeight: row.implicitHeight
    width: implicitWidth
    height: implicitHeight
    // Under the bar, or over it where there is no room under; kept
    // within the roll.
    readonly property real under: roll.lyricY + roll.lyricHeight + Kirigami.Units.smallSpacing
    x: Math.max(roll.keyboardWidth, Math.min(roll.lyricX, roll.width - width))
    y: under + height <= roll.height ? under : roll.lyricY - height - Kirigami.Units.smallSpacing
    z: 1

    function key(event: var, field: Item): void {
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
        event.accepted = roll.lyricKey(spelling.text, sung.text, key, field.text.length === 0);
    }

    // A click elsewhere ends typing and keeps what the fields hold: at
    // once, before the click does anything else.
    onActiveFocusChanged: {
        if (!activeFocus && roll.typingLyrics) {
            roll.lyricKey(spelling.text, sung.text, PianoRoll.LyricEnter, false);
        }
    }

    Connections {
        target: fields.roll
        function onLyricStopChanged() {
            // Whoever types only what is sung stays in that field.
            const field = sung.activeFocus && spelling.text.length === 0 ? sung : spelling;
            spelling.text = fields.roll.lyricText;
            sung.text = fields.roll.lyricIpa;
            field.forceActiveFocus();
            field.selectAll();
        }
        function onTypingLyricsChanged() {
            if (!fields.roll.typingLyrics) {
                fields.done();
            }
        }
    }

    RowLayout {
        id: row
        spacing: Kirigami.Units.smallSpacing

        QQC2.TextField {
            id: spelling
            Layout.preferredWidth: Kirigami.Units.gridUnit * 6
            placeholderText: i18nc("@info:placeholder how a sung syllable is spelled", "Spelling")
            Accessible.name: i18nc("@label:textbox", "Spelling of the lyric")
            KeyNavigation.tab: sung
            KeyNavigation.backtab: sung
            Keys.onPressed: (event) => fields.key(event, spelling)
        }
        QQC2.TextField {
            id: sung
            Layout.preferredWidth: Kirigami.Units.gridUnit * 6
            placeholderText: i18nc("@info:placeholder the sounds of a sung syllable in the International Phonetic Alphabet", "IPA")
            Accessible.name: i18nc("@label:textbox", "The lyric's sounds in the International Phonetic Alphabet")
            inputMethodHints: Qt.ImhNoAutoUppercase | Qt.ImhNoPredictiveText
            KeyNavigation.tab: spelling
            KeyNavigation.backtab: spelling
            Keys.onPressed: (event) => fields.key(event, sung)
        }
    }
}
