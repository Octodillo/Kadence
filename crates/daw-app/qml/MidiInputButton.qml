// SPDX-License-Identifier: GPL-3.0-or-later

import QtQuick
import QtQuick.Controls as QQC2
import org.kde.kirigami as Kirigami

import io.github.octodillo.daw

// Picks the live MIDI an instrument track listens to: every input or one
// device, and every channel or one. A narrow arrow that sits beside the
// record button; it is highlighted while the input is not the default
// (every input, every channel), and red while its device is missing.
QQC2.ToolButton {
    id: button

    // The device the track listens to ("" for every input) and the channel
    // (-1 for every channel).
    required property string device
    required property int channel

    // The user picked a device and a channel, named as above.
    signal chosen(string device, int channel)

    // A device the track names that is not in use (unplugged and turned off,
    // or from another computer).
    readonly property bool deviceMissing: device !== "" && !AppSettings.midiInputNames.includes(device)

    readonly property string deviceText: device === "" ? i18nc("@item:inmenu MIDI input", "All Inputs")
                                                       : AppSettings.midiLabel(device)
    readonly property string channelText: channel < 0 ? i18nc("@item:inmenu MIDI channel", "All Channels")
                                                      : i18nc("@item:inmenu %1 is a MIDI channel number", "Channel %1", channel + 1)

    icon.name: "arrow-down"
    icon.color: deviceMissing ? Kirigami.Theme.negativeTextColor
        : device !== "" || channel >= 0 ? Kirigami.Theme.highlightColor : Kirigami.Theme.textColor
    implicitWidth: Kirigami.Units.iconSizes.small + Kirigami.Units.smallSpacing
    leftPadding: 0
    rightPadding: 0
    display: QQC2.AbstractButton.IconOnly
    text: i18nc("@action:button", "MIDI Input")
    down: menu.opened
    onClicked: menu.popup(button, 0, button.height)

    QQC2.ToolTip.text: i18nc("@info:tooltip %1 is the MIDI input, %2 the channel", "MIDI input: %1, %2", deviceText, channelText)
    QQC2.ToolTip.visible: hovered && !menu.opened
    QQC2.ToolTip.delay: Kirigami.Units.toolTipDelay

    // Closes the menu, if open.
    function dismiss(): void {
        menu.dismiss();
    }

    LazyMenu {
        id: menu
        menu: QQC2.Menu {
            id: menuPopup

            QQC2.MenuItem {
                text: i18nc("@item:inmenu MIDI input", "All Inputs")
                checkable: true
                checked: button.device === ""
                onTriggered: button.chosen("", button.channel)
            }

            // A Repeater can't add items to a Menu; insert them after "All
            // Inputs".
            Instantiator {
                model: AppSettings.midiInputNames
                delegate: QQC2.MenuItem {
                    required property int index
                    required property string modelData
                    text: AppSettings.midiInputLabels[index] ?? modelData
                    checkable: true
                    checked: button.device === modelData
                    onTriggered: button.chosen(modelData, button.channel)
                }
                onObjectAdded: (index, object) => menuPopup.insertItem(index + 1, object)
                onObjectRemoved: (index, object) => menuPopup.removeItem(object)
            }

            QQC2.MenuItem {
                visible: button.deviceMissing
                height: visible ? implicitHeight : 0
                text: i18nc("@item:inmenu %1 is a MIDI device that is not in use", "%1 (not in use)", AppSettings.midiLabel(button.device))
                checkable: true
                checked: true
            }

            QQC2.MenuSeparator {}

            QQC2.Menu {
                id: channelMenu
                title: button.channelText

                QQC2.MenuItem {
                    text: i18nc("@item:inmenu MIDI channel", "All Channels")
                    checkable: true
                    checked: button.channel < 0
                    onTriggered: button.chosen(button.device, -1)
                }

                QQC2.MenuSeparator {}

                Instantiator {
                    model: 16
                    delegate: QQC2.MenuItem {
                        required property int index
                        text: i18nc("@item:inmenu %1 is a MIDI channel number", "Channel %1", index + 1)
                        checkable: true
                        checked: button.channel === index
                        onTriggered: button.chosen(button.device, index)
                    }
                    // After "All Channels" and the separator.
                    onObjectAdded: (index, object) => channelMenu.insertItem(index + 2, object)
                    onObjectRemoved: (index, object) => channelMenu.removeItem(object)
                }
            }
        }
    }
}
