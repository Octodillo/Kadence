// SPDX-License-Identifier: MIT

import QtQuick
import QtQuick.Controls as QQC2
import org.kde.kirigami as Kirigami

import io.github.octodillo.daw

// The instruments collapsed to a strip (see InstrumentList): for each
// instrument track its colour and a button that makes it the current one,
// over the switches its header has: how its notes show, record, mute and
// solo. It has no scroll bar, which would lie over the buttons: the wheel,
// a finger and the Tab key move through it.
ListView {
    id: strip

    // The list this is the collapsed form of.
    required property InstrumentList instruments

    // The delegate of the track in `row`, scrolled into view.
    function entry(row: int): Item {
        positionViewAtIndex(row, ListView.Contain);
        forceLayout();
        return itemAtIndex(row);
    }

    model: Tracks
    clip: true
    boundsBehavior: Flickable.StopAtBounds
    Accessible.role: Accessible.List
    Accessible.name: i18nc("@info:accessible", "Instruments")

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

        readonly property PianoRoll roll: strip.instruments.roll
        readonly property int revision: strip.instruments.revision
        readonly property bool current: index === roll.trackIndex
        readonly property alias pickButton: pickButton
        readonly property alias eyeButton: eyeButton
        readonly property alias armButton: armButton
        readonly property alias muteButton: muteButton
        readonly property alias soloButton: soloButton

        // Tracks without notes have no place here.
        visible: kind === Tracks.InstrumentTrack
        width: ListView.view.width
        height: visible ? buttons.implicitHeight + Kirigami.Units.smallSpacing * 2 : 0
        Accessible.role: Accessible.ListItem
        Accessible.name: name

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
                id: pickButton
                icon.name: "audio-midi"
                display: QQC2.AbstractButton.IconOnly
                text: entry.name
                checked: entry.current
                Accessible.description: entry.current ? i18nc("@info:accessible", "current instrument") : ""
                onClicked: {
                    Arrangement.selectTrack(entry.index);
                    strip.instruments.picked();
                }
                QQC2.ToolTip.text: text
                QQC2.ToolTip.visible: hovered
                QQC2.ToolTip.delay: Kirigami.Units.toolTipDelay
            }
            NoteViewButton {
                id: eyeButton
                setting: entry.revision >= 0 ? entry.roll.noteSetting(entry.index) : InstrumentList.Shown
                inFocus: entry.revision >= 0 && entry.roll.isFocused(entry.index)
                onClicked: strip.instruments.cycleView(entry.index)
            }
            ArmButton {
                id: armButton
                visible: entry.canRecord
                track: entry.index
                armed: entry.armed
            }
            MuteButton {
                id: muteButton
                track: entry.index
                muted: entry.muted
            }
            SoloButton {
                id: soloButton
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
