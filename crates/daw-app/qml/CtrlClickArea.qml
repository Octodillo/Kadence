// SPDX-License-Identifier: GPL-3.0-or-later

import QtQuick

// Ctrl+click on the item this fills. Presses without Ctrl pass through to
// what is under it, so placed over a button it leaves the button its own
// clicks and takes only the ones with Ctrl.
MouseArea {
    anchors.fill: parent
    acceptedButtons: Qt.LeftButton
    onPressed: (mouse) => mouse.accepted = (mouse.modifiers & Qt.ControlModifier) !== 0
}
