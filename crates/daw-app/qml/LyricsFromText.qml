// SPDX-License-Identifier: MIT

import QtQuick
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import org.kde.kirigami as Kirigami

import io.github.octodillo.daw

// A whole verse at once: the text typed or pasted here is spread over
// the selected notes as their spelling, a syllable for each. How the
// text is parted and which notes take it is the roll's to say
// (`PianoRoll.lyricsFromText`); the line under the field says how many
// syllables the text has and how many notes there are for them. The
// text stays for the next time, to be mended and written again.
Kirigami.Dialog {
    id: dialog

    required property PianoRoll roll
    readonly property alias verse: verse
    readonly property alias write: write
    // How many notes that start at different times are selected.
    property int stops: 0
    readonly property int syllables: roll.verseSyllables(verse.text)

    // The lyrics were written.
    signal written()

    title: i18nc("@title:window", "Lyrics from Text")
    preferredWidth: Kirigami.Units.gridUnit * 24
    padding: Kirigami.Units.largeSpacing
    standardButtons: Kirigami.Dialog.Cancel

    onAboutToShow: stops = roll.verseStops()
    onOpened: {
        verse.forceActiveFocus();
        verse.selectAll();
    }

    ColumnLayout {
        spacing: Kirigami.Units.smallSpacing

        QQC2.Label {
            text: i18nc("@info", "A syllable for each selected note. Part the syllables of a word with hyphens (Glo-ri-a); an underscore (_) is a note that holds the syllable before it.")
            wrapMode: Text.Wrap
            Layout.fillWidth: true
        }
        QQC2.ScrollView {
            Layout.fillWidth: true
            Layout.preferredHeight: Kirigami.Units.gridUnit * 8

            QQC2.TextArea {
                id: verse
                wrapMode: TextEdit.Wrap
                // Tab leaves the field, as in a form: a verse has no tabs.
                Keys.onTabPressed: nextItemInFocusChain(true).forceActiveFocus(Qt.TabFocusReason)
                Keys.onBacktabPressed: nextItemInFocusChain(false).forceActiveFocus(Qt.BacktabFocusReason)
                Accessible.name: i18nc("@label:textbox", "Lyrics")
            }
        }
        QQC2.Label {
            // The two counts have plurals of their own.
            text: i18nc("@info %1 is how many syllables, as in '14 syllables'; %2 is how many notes, as in '12 notes'",
                        "%1 for %2",
                        i18ncp("@info part of 'x syllables for y notes'", "%1 syllable", "%1 syllables", dialog.syllables),
                        i18ncp("@info part of 'x syllables for y notes'", "%1 note", "%1 notes", dialog.stops))
            color: dialog.syllables === dialog.stops ? Kirigami.Theme.textColor : Kirigami.Theme.neutralTextColor
            Layout.fillWidth: true
        }
    }

    customFooterActions: [
        Kirigami.Action {
            id: write
            text: i18nc("@action:button write the text on the selected notes as their lyrics", "Write on Notes")
            icon.name: "dialog-ok-apply"
            enabled: dialog.syllables > 0 && dialog.stops > 0
            onTriggered: {
                dialog.roll.lyricsFromText(verse.text);
                dialog.close();
                dialog.written();
            }
        }
    ]
}
