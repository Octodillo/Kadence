// SPDX-License-Identifier: GPL-3.0-or-later

import QtQuick
import org.kde.kirigami as Kirigami

// Cut, Copy and Paste for a page, with the standard keys: the three
// actions, for its toolbar menu and its context menus.
QtObject {
    id: clipboard

    // What they act on: Arrangement or a PianoRoll, which have cut(),
    // copy(), paste() and hasClipboard.
    required property QtObject target
    // The page is the one in front, so its keys count.
    required property bool active
    // Something is selected that Cut and Copy would take.
    required property bool hasSelection
    property string pasteTooltip: i18nc("@info:tooltip", "Paste at the playhead")

    readonly property Kirigami.Action cut: Kirigami.Action {
        text: i18nc("@action:inmenu", "Cut")
        icon.name: "edit-cut"
        shortcut: StandardKey.Cut
        enabled: clipboard.active && clipboard.hasSelection
        displayHint: Kirigami.DisplayHint.AlwaysHide
        onTriggered: clipboard.target.cut()
    }
    readonly property Kirigami.Action copy: Kirigami.Action {
        text: i18nc("@action:inmenu", "Copy")
        icon.name: "edit-copy"
        shortcut: StandardKey.Copy
        enabled: clipboard.active && clipboard.hasSelection
        displayHint: Kirigami.DisplayHint.AlwaysHide
        onTriggered: clipboard.target.copy()
    }
    readonly property Kirigami.Action paste: Kirigami.Action {
        text: i18nc("@action:inmenu", "Paste")
        icon.name: "edit-paste"
        shortcut: StandardKey.Paste
        // Whatever was copied: where it has no place, Paste says why.
        enabled: clipboard.active && clipboard.target.hasClipboard
        displayHint: Kirigami.DisplayHint.AlwaysHide
        tooltip: clipboard.pasteTooltip
        onTriggered: clipboard.target.paste()
    }
}
