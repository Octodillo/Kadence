// SPDX-License-Identifier: MIT

import QtQml
import QtQuick
import QtQuick.Controls as QQC2

// Which keys the control with the keyboard focus uses itself. A window
// shortcut gets a key before the focused control does, so a shortcut on
// one of these keys steps aside (`shortcut: keys.homeAndEnd ? "" : "Home"`)
// and lets the control have it. Text fields need no such care for the
// keys that type: they claim those from any shortcut themselves.
QtObject {
    // The window's activeFocusItem.
    required property Item item
    // A list whose entries the arrow keys walk through: the sidebar.
    property Item list: null

    // The user tabbed to a button or a combo box (not clicked it), so
    // Space presses it or opens its list.
    readonly property bool space: (item instanceof QQC2.AbstractButton || item instanceof QQC2.ComboBox) && item.visualFocus
    // A control that moves with the arrow keys: a fader, a number box,
    // an entry of `list`, and those that use Home and End as well.
    readonly property bool arrows: item instanceof QQC2.Slider
                                   || item instanceof QQC2.SpinBox
                                   || inList
                                   || homeAndEnd
    readonly property bool inList: {
        for (let i = item; i && list; i = i.parent) {
            if (i === list) {
                return true;
            }
        }
        return false;
    }
    // A slider and a number box have no use for Home and End.
    readonly property bool homeAndEnd: item instanceof QQC2.Dial
                                       || item instanceof QQC2.ComboBox
                                       || item instanceof TextInput
                                       || item instanceof TextEdit
    // Text being typed: an edit of the song on a key next to Delete and
    // Insert, which a text field does not claim, would come as a surprise.
    readonly property bool text: item instanceof TextInput || item instanceof TextEdit
    // A combo box jumps to the entry that starts with a typed letter.
    readonly property bool letters: item instanceof QQC2.ComboBox
}
