// SPDX-License-Identifier: MIT

import QtQuick
import org.kde.kirigami as Kirigami

import io.github.octodillo.daw

// Shows and hides the own window of a device's plugin, for a button or a
// menu wherever the device shows: there only for a plugin that has one,
// and checked while it is open. The user also closes that window
// themselves, which `PluginEditors` finds out by being asked (the main
// window asks on the slow clock).
Kirigami.Action {
    id: action

    // The device's ID; empty for none.
    property string device: ""
    // `revision` in the expressions: a bare statement is compiled away,
    // and the binding would not re-read.
    readonly property bool open: PluginEditors.revision >= 0 && device !== "" && PluginEditors.isOpen(device)

    visible: PluginEditors.revision >= 0 && device !== "" && PluginEditors.hasEditor(device)
    checkable: true
    checked: open
    icon.name: "preferences-plugin"
    text: open
        ? i18nc("@action:button close the plugin's own window", "Hide Plugin Interface")
        : i18nc("@action:button open the plugin's own window", "Show Plugin Interface")
    onTriggered: {
        if (open) {
            PluginEditors.close(device);
        } else {
            PluginEditors.show(device);
        }
        // Back to what the plugin says, whatever happened.
        checked = Qt.binding(() => action.open);
    }
}
