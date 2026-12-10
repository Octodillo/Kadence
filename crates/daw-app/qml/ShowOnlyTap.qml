// SPDX-License-Identifier: GPL-3.0-or-later

import QtQuick

// Alt+click on the item this is in, for "show only this instrument". It
// takes the click for itself, so the item's own click does not happen as
// well; a press that a child of the item took never gets here.
TapHandler {
    acceptedButtons: Qt.LeftButton
    acceptedModifiers: Qt.AltModifier
    gesturePolicy: TapHandler.ReleaseWithinBounds
}
