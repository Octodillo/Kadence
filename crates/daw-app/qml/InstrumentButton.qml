// SPDX-License-Identifier: MIT

import QtQuick
import QtQuick.Controls as QQC2
import org.kde.kirigami as Kirigami

import io.github.octodillo.daw

// Shows an instrument track's instrument and opens a menu of the
// instruments it can play instead (the rows of Instruments).
QQC2.ToolButton {
    id: button

    // The instrument's name; empty when the track has none.
    property string instrument
    // Its row in Instruments, or -1; that row shows checked.
    property int currentChoice: -1

    // The user picked row `choice` of Instruments at `revision`.
    signal chosen(int choice, int revision)
    // Whether the menu offers to go to the instrument's settings, the
    // rows under its track: not where the button is on those rows.
    property bool settingsOffered: false
    // The user asked to see the instrument's settings.
    signal settingsRequested()
    // The user asked for the plugin browser. Whoever answers must not rely
    // on this button when the user picks: its strip or header may have
    // been rebuilt by then (see Main.qml's browseInstrumentPlugins).
    signal browseRequested()

    // The name as shown: a built-in instrument's is translated.
    readonly property string label: DeviceNames.name(instrument)

    icon.name: "audio-midi"
    text: label || i18nc("@action:button the track has no instrument", "Choose Instrument")
    font: Kirigami.Theme.smallFont
    display: QQC2.AbstractButton.TextBesideIcon
    Accessible.name: instrument
        ? i18nc("@action:button %1 is an instrument name", "Instrument: %1", label)
        : text
    QQC2.ToolTip.text: Accessible.name
    QQC2.ToolTip.visible: hovered
    QQC2.ToolTip.delay: Kirigami.Units.toolTipDelay

    // Closes the menu, if open.
    function dismiss(): void {
        menu.dismiss();
    }

    onClicked: {
        Instruments.refresh();
        menu.popup(button, 0, button.height);
    }

    LazyMenu {
        id: menu
        menu: QQC2.Menu {
            QQC2.MenuItem {
                visible: button.settingsOffered && button.instrument !== ""
                height: visible ? implicitHeight : 0
                icon.name: "configure"
                text: i18nc("@action:inmenu", "Show Instrument Settings")
                onTriggered: button.settingsRequested()
            }
            QQC2.MenuSeparator {
                visible: button.settingsOffered && button.instrument !== ""
                height: visible ? implicitHeight : 0
            }
            Repeater {
                model: Instruments
                delegate: QQC2.MenuItem {
                    required property int index
                    required property string name
                    text: DeviceNames.name(name)
                    checkable: true
                    checked: index === button.currentChoice
                    onTriggered: {
                        // Picking the checked one unchecks it; read the choice again.
                        checked = Qt.binding(() => index === button.currentChoice);
                        button.chosen(index, Instruments.revision);
                    }
                }
            }
            QQC2.MenuSeparator {}
            QQC2.MenuItem {
                icon.name: "preferences-plugin"
                text: i18nc("@action:inmenu", "Browse Plugins…")
                onTriggered: button.browseRequested()
            }
        }
    }
}
