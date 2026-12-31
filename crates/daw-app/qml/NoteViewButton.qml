// SPDX-License-Identifier: MIT

import QtQuick
import QtQuick.Controls as QQC2
import org.kde.kirigami as Kirigami

import io.github.octodillo.daw

// How an instrument's notes show in the editor, and each click the next
// of: shown, faded, in focus (which fades the instruments that are not).
// The icon is this instrument's own state, so another's focus never
// changes it: an open eye, a closed one, a target, or a crossed eye when
// hidden from the row's menu. The current instrument is drawn in full
// while it is that.
QQC2.ToolButton {
    id: button

    // The instrument's own setting, an InstrumentList.NoteView.
    required property int setting
    // Whether the instrument is in focus.
    required property bool inFocus

    icon.name: inFocus ? "zoom-select"
        : setting === InstrumentList.Hidden ? "view-visible-off"
        : setting === InstrumentList.Faded ? "view-hidden" : "view-visible"
    display: QQC2.AbstractButton.IconOnly
    text: inFocus ? i18nc("@action:button", "End Focus")
        : setting === InstrumentList.Shown
        ? i18nc("@action:button fade an instrument's notes into the background", "Fade Notes")
        : setting === InstrumentList.Faded
        ? i18nc("@action:button fade the notes of every other instrument", "Focus")
        : i18nc("@action:button show an instrument's notes again", "Show Notes")
    QQC2.ToolTip.text: text
    QQC2.ToolTip.visible: hovered
    QQC2.ToolTip.delay: Kirigami.Units.toolTipDelay
}
