// SPDX-License-Identifier: MIT

import QtQuick
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import org.kde.kirigami as Kirigami

import io.github.octodillo.daw

// The metronome in the mixer: on or off, its level and count-in, the same
// settings as the transport bar's. A strip like the channels, so its fader
// lines up with theirs; the click always plays through the master.
StripFrame {
    id: strip

    // The button that switches the metronome; for the self test.
    readonly property alias switchButton: switchButton

    title: i18nc("@title metronome channel strip", "Metronome")
    subtitle: i18nc("@label strip type", "Click")
    dimmed: !switchButton.checked
    slack: fader.height - fader.Layout.minimumHeight

    // Where the channels have their effects.
    box: ColumnLayout {
        anchors.fill: parent
        spacing: Kirigami.Units.smallSpacing
        Kirigami.ListSectionHeader {
            Layout.fillWidth: true
            text: i18nc("@title:group", "Count-in")
        }
        CountInBox {
            Layout.fillWidth: true
            QQC2.ToolTip.text: i18nc("@info:tooltip", "Bars the metronome counts in before recording")
            QQC2.ToolTip.visible: hovered
            QQC2.ToolTip.delay: Kirigami.Units.toolTipDelay
        }
        Item {
            Layout.fillHeight: true
        }
    }

    // The channels' pan, kept empty so the faders line up.
    QQC2.Label {
        text: " "
        font: Kirigami.Theme.smallFont
    }
    QQC2.Slider {
        Layout.fillWidth: true
        opacity: 0
        enabled: false
        Accessible.ignored: true
    }

    MetronomeLevel {
        id: fader
        Layout.fillWidth: true
        Layout.fillHeight: true
        Layout.minimumHeight: Kirigami.Units.gridUnit * 6
        orientation: Qt.Vertical
        QQC2.ToolTip.text: i18nc("@info:tooltip %1 is a level in decibels", "Metronome level (double-click for %1 dB)",
                                 ValueText.number(defaultLevel, 1))
        QQC2.ToolTip.visible: hovered && !pressed
        QQC2.ToolTip.delay: Kirigami.Units.toolTipDelay
        TapHandler {
            // After the slider's own release (see ChannelStrip.reset).
            onDoubleTapped: Qt.callLater(() => fader.setLevel(fader.defaultLevel, true))
        }
    }
    QQC2.Label {
        Layout.fillWidth: true
        horizontalAlignment: Text.AlignHCenter
        font.features: { "tnum": 1 }
        text: i18nc("@label decibels", "%1 dB", ValueText.number(fader.level, 1))
    }

    // Where the other strips have mute and solo.
    QQC2.Button {
        id: switchButton
        Layout.fillWidth: true
        // Shows the window's one metronome action and triggers it, as the
        // transport bar's button does (see TransportActions).
        readonly property TransportActions transport: applicationWindow().transport
        checkable: true
        // A click on a button that cannot trigger would switch the button alone.
        enabled: transport.metronome.enabled
        checked: transport.metronome.checked
        icon.name: transport.metronome.icon.name
        text: checked ? i18nc("@action:button metronome is on", "On")
                                  : i18nc("@action:button metronome is off", "Off")
        Accessible.name: transport.metronome.text
        QQC2.ToolTip.text: transport.metronomeToolTip
        QQC2.ToolTip.visible: hovered
        QQC2.ToolTip.delay: Kirigami.Units.toolTipDelay
        onClicked: transport.metronome.trigger()
    }

    // Where the other strips choose their output.
    QQC2.Label {
        Layout.fillWidth: true
        Layout.minimumHeight: Kirigami.Units.gridUnit * 2
        horizontalAlignment: Text.AlignHCenter
        verticalAlignment: Text.AlignVCenter
        elide: Text.ElideRight
        font: Kirigami.Theme.smallFont
        color: Kirigami.Theme.disabledTextColor
        text: i18nc("@label the metronome plays through the master bus", "Through Master")
    }
}
