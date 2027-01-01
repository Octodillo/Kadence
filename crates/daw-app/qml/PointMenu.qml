// SPDX-License-Identifier: MIT

import QtQuick
import QtQuick.Controls as QQC2

import io.github.octodillo.daw

// The context menu of an automation lane: the selected points' segment
// shape, and deleting them. Shared by the arrange view and the piano roll,
// which act on the choice for their own lanes. Built while it is open,
// as every menu that shows actions with shortcuts (see LazyMenu).
LazyMenu {
    id: point

    // The selected points' shape (an Automation.PointShape), -1 when the
    // menu is for the lane rather than a point.
    property int shape: -1

    // The page's Cut, Copy and Paste, which take the selected points
    // before anything else.
    required property ClipboardActions clipboard

    signal shapeChosen(int shape)
    signal deleteChosen()

    menu: QQC2.Menu {
        QQC2.MenuItem { action: point.clipboard.cut }
        QQC2.MenuItem { action: point.clipboard.copy }
        QQC2.MenuItem { action: point.clipboard.paste }
        QQC2.MenuSeparator {}
        QQC2.MenuItem {
            text: i18nc("@action:inmenu automation segment shape", "Linear")
            enabled: point.shape >= 0
            checkable: true
            checked: point.shape === Automation.LinearShape
            onTriggered: point.shapeChosen(Automation.LinearShape)
        }
        QQC2.MenuItem {
            text: i18nc("@action:inmenu automation segment shape", "Step")
            enabled: point.shape >= 0
            checkable: true
            checked: point.shape === Automation.StepShape
            onTriggered: point.shapeChosen(Automation.StepShape)
        }
        QQC2.MenuItem {
            text: i18nc("@action:inmenu automation segment shape", "Slow Start")
            enabled: point.shape >= 0
            checkable: true
            checked: point.shape === Automation.SlowStartShape
            onTriggered: point.shapeChosen(Automation.SlowStartShape)
        }
        QQC2.MenuItem {
            text: i18nc("@action:inmenu automation segment shape", "Fast Start")
            enabled: point.shape >= 0
            checkable: true
            checked: point.shape === Automation.FastStartShape
            onTriggered: point.shapeChosen(Automation.FastStartShape)
        }
        QQC2.MenuSeparator {}
        QQC2.MenuItem {
            text: i18nc("@action:inmenu", "Delete Point")
            icon.name: "edit-delete"
            enabled: point.shape >= 0
            onTriggered: point.deleteChosen()
        }
    }
}
