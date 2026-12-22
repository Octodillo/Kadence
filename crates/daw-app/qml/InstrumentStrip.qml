// SPDX-License-Identifier: MIT

import QtQuick
import QtQuick.Controls as QQC2
import org.kde.kirigami as Kirigami

import io.github.octodillo.daw

// The instruments collapsed (see InstrumentList): for each instrument
// track its colour and icon, which makes it the current one, over the
// switches its full row has: how its notes show, record, mute and solo.
ListView {
    id: strip

    // The panel this is collapsed from.
    required property InstrumentList instruments

    model: Tracks
    clip: true
    boundsBehavior: Flickable.StopAtBounds
    Accessible.role: Accessible.List
    Accessible.name: i18nc("@info:accessible", "Tracks")

    delegate: Item {
        id: entry

        required property int index
        required property string name
        required property int kind
        required property color color
        required property bool muted
        required property bool soloed
        required property bool armed
        required property bool canRecord
        required property bool selected

        readonly property PianoRoll roll: strip.instruments.roll
        readonly property int revision: strip.instruments.revision
        readonly property bool hasNotes: kind === Tracks.InstrumentTrack
        readonly property bool current: hasNotes ? index === roll.trackIndex : selected
        readonly property int setting: revision >= 0 ? roll.noteSetting(index) : InstrumentList.Shown
        readonly property bool focused: revision >= 0 && roll.isFocused(index)

        // Buses have no place here.
        visible: kind !== Tracks.BusTrack
        width: ListView.view.width
        height: visible ? buttons.implicitHeight + Kirigami.Units.smallSpacing * 2 : 0

        Rectangle {
            anchors.fill: parent
            color: Kirigami.Theme.highlightColor
            opacity: 0.25
            visible: entry.current
        }
        Rectangle {
            width: Math.round(Kirigami.Units.smallSpacing)
            height: parent.height
            color: entry.color
        }

        Column {
            id: buttons
            anchors.centerIn: parent

            QQC2.ToolButton {
                icon.name: entry.hasNotes ? "audio-midi" : "audio-x-generic"
                display: QQC2.AbstractButton.IconOnly
                text: entry.name
                onClicked: {
                    Arrangement.selectTrack(entry.index);
                    entry.roll.refresh();
                    strip.instruments.revision++;
                    strip.instruments.used();
                }
                QQC2.ToolTip.text: text
                QQC2.ToolTip.visible: hovered
                QQC2.ToolTip.delay: Kirigami.Units.toolTipDelay
            }
            // As on the full row: shown, faded, in focus.
            QQC2.ToolButton {
                visible: entry.hasNotes
                icon.name: entry.focused ? "zoom-select"
                    : entry.setting === InstrumentList.Hidden ? "view-visible-off"
                    : entry.setting === InstrumentList.Faded ? "view-hidden" : "view-visible"
                display: QQC2.AbstractButton.IconOnly
                text: entry.focused ? i18nc("@action:button", "End Focus")
                    : entry.setting === InstrumentList.Shown
                    ? i18nc("@action:button fade an instrument's notes into the background", "Fade Notes")
                    : entry.setting === InstrumentList.Faded
                    ? i18nc("@action:button fade the notes of every other instrument", "Focus")
                    : i18nc("@action:button show an instrument's notes again", "Show Notes")
                onClicked: strip.instruments.cycleView(entry.index)
                QQC2.ToolTip.text: text
                QQC2.ToolTip.visible: hovered
                QQC2.ToolTip.delay: Kirigami.Units.toolTipDelay
            }
            ArmButton {
                visible: entry.canRecord
                track: entry.index
                armed: entry.armed
            }
            MuteButton {
                track: entry.index
                muted: entry.muted
            }
            SoloButton {
                track: entry.index
                soloed: entry.soloed
            }
        }

        Kirigami.Separator {
            anchors {
                left: parent.left
                right: parent.right
                bottom: parent.bottom
            }
        }
    }
}
