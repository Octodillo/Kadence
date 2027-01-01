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
// text stays for the next time, to be mended and written again; Ctrl+Enter
// writes from the field.
Kirigami.Dialog {
    id: dialog

    required property PianoRoll roll
    readonly property alias verse: verse
    readonly property alias write: write
    // How many notes that start at different times are selected.
    property int stops: 0
    readonly property int syllables: roll.verseSyllables(verse.text)

    title: i18nc("@title:window", "Lyrics from Text")
    preferredWidth: Kirigami.Units.gridUnit * 24
    padding: Kirigami.Units.largeSpacing
    standardButtons: Kirigami.Dialog.Cancel

    onAboutToShow: stops = roll.verseStops()
    onOpened: {
        verse.forceActiveFocus();
        verse.selectAll();
    }

    // What becomes of the difference between the two counts, in words.
    readonly property string verdict: {
        const over = syllables - stops;
        if (syllables === 0) {
            return i18nc("@info", "Type or paste the lyrics.");
        }
        if (over > 0) {
            return i18ncp("@info %1 counts syllables", "The last syllable is left out.", "The last %1 syllables are left out.", over);
        }
        if (over < 0) {
            return i18ncp("@info %1 counts notes, those that start together as one", "The last note stays as it is.", "The last %1 notes stay as they are.", -over);
        }
        return i18nc("@info", "Every note gets a syllable.");
    }

    ColumnLayout {
        spacing: Kirigami.Units.smallSpacing

        QQC2.Label {
            text: i18nc("@info", "Each syllable goes on one selected note; notes that start together share one. Part the syllables of a word with hyphens (Glo-ri-a). An underscore (_) is a note that holds the syllable before it.")
            wrapMode: Text.Wrap
            Layout.fillWidth: true
        }
        QQC2.ScrollView {
            Layout.fillWidth: true
            Layout.preferredHeight: Kirigami.Units.gridUnit * 8

            QQC2.TextArea {
                id: verse
                wrapMode: TextEdit.Wrap
                // Syllables and sung Latin are no words of a dictionary.
                Kirigami.SpellCheck.enabled: false
                Accessible.name: i18nc("@label:textbox", "Lyrics")
                // Tab leaves the field, as in a form: a verse has no tabs.
                Keys.onTabPressed: nextItemInFocusChain(true).forceActiveFocus(Qt.TabFocusReason)
                Keys.onBacktabPressed: nextItemInFocusChain(false).forceActiveFocus(Qt.BacktabFocusReason)
                // Enter is a line break here; with Ctrl it writes.
                Keys.onPressed: (event) => {
                    const enter = event.key === Qt.Key_Return || event.key === Qt.Key_Enter;
                    if (enter && (event.modifiers & Qt.ControlModifier) && write.enabled) {
                        write.trigger();
                        event.accepted = true;
                    }
                }
            }
        }
        QQC2.Label {
            text: i18nc("@info how many syllables the typed text has", "Syllables: %1", dialog.syllables)
            Layout.fillWidth: true
        }
        QQC2.Label {
            text: i18nc("@info how many notes there are for the syllables; notes that start together count as one", "Notes for them: %1", dialog.stops)
            Layout.fillWidth: true
        }
        QQC2.Label {
            text: dialog.verdict
            color: dialog.syllables > 0 && dialog.syllables !== dialog.stops ? Kirigami.Theme.neutralTextColor
                                                                              : Kirigami.Theme.textColor
            wrapMode: Text.Wrap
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
            }
        }
    ]
}
