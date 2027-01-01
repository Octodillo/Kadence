// SPDX-License-Identifier: MIT

import QtQuick
import QtQuick.Controls as QQC2
import org.kde.kirigami as Kirigami

import io.github.octodillo.daw

// The list of tracks collapsed to a strip (see InstrumentList): for each
// track it lists, its colour and a button with the start of its name that
// makes an instrument the current one, or selects an audio track, over
// the switches its header has: how an instrument's notes show, record,
// mute and solo. The names in full, the track's
// menu and its rows are the list's. The strip keeps the current
// instrument in sight; it has no scroll bar, which would lie over the
// buttons, so the wheel or a finger moves it.
ListView {
    id: strip

    // The editor the tracks are beside, and the count that goes up
    // whenever how they show may have changed (see InstrumentList, which
    // this cannot name as a property's type: the list's file names this
    // one, and the oldest Qt refuses to load two types that do so).
    required property PianoRoll roll
    required property int revision
    // The buttons' wishes: make the instrument in `row` the current one
    // (or select the audio track there), move how its notes show on.
    signal pickRequested(int row)
    signal cycleRequested(int row)

    // The delegate of the track in `row`, scrolled into view.
    function entryAt(row: int): Item {
        positionViewAtIndex(row, ListView.Contain);
        forceLayout();
        return itemAtIndex(row);
    }

    // What fits on a button of a name: its first two characters.
    function shortName(name: string): string {
        return Array.from(name.trim()).slice(0, 2).join("");
    }

    model: Tracks
    // The view follows its current item, here the current instrument.
    currentIndex: roll.trackIndex
    clip: true
    boundsBehavior: Flickable.StopAtBounds
    Accessible.role: Accessible.List
    Accessible.name: i18nc("@info:accessible the list of tracks beside the notes", "Tracks")

    delegate: Item {
        id: entry

        required property int index
        required property string name
        required property color color
        required property bool muted
        required property bool soloed
        required property bool armed
        required property bool canRecord
        required property bool takesNotes
        required property bool besideNotes
        required property bool selected

        readonly property PianoRoll roll: strip.roll
        readonly property int revision: strip.revision
        // The instrument that takes new notes, or the selected audio track.
        readonly property bool current: takesNotes ? index === roll.trackIndex : selected
        // Whether the note under the pointer is this instrument's: the
        // strip's form of the list's line that names it.
        readonly property bool hovered: takesNotes && roll.hoverInstrument !== "" && roll.hoverInstrument === name
        readonly property alias pickButton: pickButton
        readonly property alias eyeButton: eyeButton
        readonly property alias armButton: armButton
        readonly property alias muteButton: muteButton
        readonly property alias soloButton: soloButton

        // A bus has no place here.
        visible: besideNotes
        width: ListView.view.width
        height: visible ? buttons.implicitHeight + Kirigami.Units.smallSpacing * 2 : 0
        Accessible.role: Accessible.ListItem
        Accessible.name: name
        Accessible.ignored: !besideNotes

        Rectangle {
            anchors.fill: parent
            color: Kirigami.Theme.highlightColor
            opacity: 0.25
            visible: entry.current
        }
        Rectangle {
            anchors.fill: parent
            color: "transparent"
            border.width: 2
            border.color: Kirigami.Theme.highlightColor
            visible: entry.hovered
        }
        Rectangle {
            anchors {
                left: parent.left
                top: parent.top
                bottom: parent.bottom
            }
            width: Math.round(Kirigami.Units.smallSpacing)
            color: entry.color
        }

        Column {
            id: buttons

            anchors.centerIn: parent

            QQC2.ToolButton {
                id: pickButton
                // As wide as the icon buttons under it, whatever the letters.
                width: eyeButton.width
                display: QQC2.AbstractButton.TextOnly
                text: strip.shortName(entry.name)
                Accessible.name: entry.name
                Accessible.description: entry.current && entry.takesNotes ? i18nc("@info:accessible", "current instrument") : ""
                onClicked: strip.pickRequested(entry.index)
                QQC2.ToolTip.text: entry.name
                QQC2.ToolTip.visible: hovered
                QQC2.ToolTip.delay: Kirigami.Units.toolTipDelay
            }
            NoteViewButton {
                id: eyeButton
                // An audio track has no notes to show or fade.
                visible: entry.takesNotes
                setting: entry.revision >= 0 ? entry.roll.noteSetting(entry.index) : PianoRoll.NotesShown
                inFocus: entry.revision >= 0 && entry.roll.isFocused(entry.index)
                onClicked: strip.cycleRequested(entry.index)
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
