// SPDX-License-Identifier: MIT

import QtQuick
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import org.kde.kirigami as Kirigami

import io.github.octodillo.daw

// The instruments beside the note editor: the Arrange page's track header
// (see TrackHeader) for each instrument track of Tracks, with a button for
// how its notes show in the editor. Clicking a row makes its instrument
// the current one, the one that takes new notes (it is the selected
// track). The view button fades an instrument's notes into the background
// and brings them back; the row's menu also hides them, or fades every
// other instrument.
QQC2.Pane {
    id: list

    // The editor the rows are about.
    required property PianoRoll roll
    // Counts up whenever how the instruments show may have changed.
    property int revision: 0

    // How the notes of an instrument show, as PianoRoll.noteView gives it.
    enum NoteView {
        Shown,
        Faded,
        Hidden
    }

    // What the track list's scroll bar takes, for its rows to end before.
    // (Not read through the list's id: a row has a `rows` of its own.)
    readonly property real barRoom: rows.overflows ? rowsBar.width : 0

    // Collapsed to a strip of each instrument's switches.
    property bool collapsed: false
    signal collapseRequested(bool on)

    function openMaster(): void {
        masterRows.open = true;
    }

    // A row was used: the editor wants the keyboard back.
    signal used()

    function setView(row: int, view: int): void {
        list.roll.setNoteView(row, view);
        list.revision++;
    }
    function cycleView(row: int): void {
        list.roll.cycleNoteView(row);
        list.roll.refresh();
        list.revision++;
        list.used();
    }
    function toggleFocus(row: int): void {
        list.roll.toggleFocus(row);
        list.roll.refresh();
        list.revision++;
        list.used();
    }
    function viewName(view: int): string {
        switch (view) {
        case InstrumentList.Faded:
            return i18nc("@info how an instrument's notes show in the editor", "faded");
        case InstrumentList.Hidden:
            return i18nc("@info how an instrument's notes show in the editor", "hidden");
        default:
            return i18nc("@info how an instrument's notes show in the editor", "shown");
        }
    }

    padding: 0
    Kirigami.Theme.colorSet: Kirigami.Theme.Window
    Kirigami.Theme.inherit: false

    contentItem: ColumnLayout {
        spacing: 0

        RowLayout {
            spacing: 0
            QQC2.Label {
                visible: !list.collapsed
                Layout.fillWidth: true
                Layout.margins: Kirigami.Units.smallSpacing
                Layout.leftMargin: Kirigami.Units.largeSpacing
                text: i18nc("@title:group the list of tracks beside the notes", "Tracks")
                color: Kirigami.Theme.disabledTextColor
                elide: Text.ElideRight
            }
            QQC2.ToolButton {
                Layout.alignment: Qt.AlignHCenter
                Layout.fillWidth: list.collapsed
                icon.name: list.collapsed ? "sidebar-expand-left" : "sidebar-collapse-left"
                display: QQC2.AbstractButton.IconOnly
                text: list.collapsed ? i18nc("@action:button", "Expand Tracks")
                                     : i18nc("@action:button", "Collapse Tracks")
                onClicked: list.collapseRequested(!list.collapsed)
                QQC2.ToolTip.text: text
                QQC2.ToolTip.visible: hovered
                QQC2.ToolTip.delay: Kirigami.Units.toolTipDelay
            }
        }

        InstrumentStrip {
            visible: list.collapsed
            Layout.fillWidth: true
            Layout.fillHeight: true
            instruments: list
        }

        ListView {
            id: rows
            visible: !list.collapsed
            Layout.fillWidth: true
            Layout.fillHeight: true
            clip: true
            model: Tracks
            boundsBehavior: Flickable.StopAtBounds
            // Every track's header stays made, so the list knows its height
            // rather than guessing it from those on screen: an open one is
            // many times a closed one, and the scroll bar would jump.
            cacheBuffer: 100000
            Accessible.role: Accessible.List
            Accessible.name: i18nc("@info:accessible", "Tracks")
            // The rows end short of the scroll bar, which would lie over
            // their buttons. Whether there is one is the list's to say: the
            // style may keep a bar out of sight while nothing moves.
            readonly property bool overflows: contentHeight > height
            QQC2.ScrollBar.vertical: QQC2.ScrollBar {
                id: rowsBar
                policy: rows.overflows ? QQC2.ScrollBar.AlwaysOn : QQC2.ScrollBar.AlwaysOff
            }

            // Whose note the pointer is on: the instruments are not told
            // apart by colour alone. It floats over the list's end, so it
            // takes no room while there is nothing to say.
            QQC2.Label {
                anchors {
                    left: parent.left
                    right: parent.right
                    bottom: parent.bottom
                }
                z: 2
                visible: list.roll.hoverInstrument !== ""
                padding: Kirigami.Units.smallSpacing
                leftPadding: Kirigami.Units.largeSpacing
                text: i18nc("@info:status %1 is the name of the instrument track whose note is under the pointer", "Note of %1", list.roll.hoverInstrument)
                textFormat: Text.PlainText
                font: Kirigami.Theme.smallFont
                elide: Text.ElideRight
                background: Rectangle {
                    color: Kirigami.Theme.backgroundColor
                }
            }

            delegate: TrackHeader {
                id: entry

                readonly property int showing: list.revision >= 0 ? list.roll.noteView(index) : InstrumentList.Shown

                // Buses have no row here. An audio track has no notes, so
                // none of the switches for how they show.
                readonly property bool hasNotes: kind === Tracks.InstrumentTrack
                visible: kind !== Tracks.BusTrack
                width: ListView.view.width - list.barRoom
                height: visible ? implicitHeight : 0
                current: index === list.roll.trackIndex
                noteView: hasNotes ? showing : -1
                noteSetting: hasNotes && list.revision >= 0 ? list.roll.noteSetting(index) : InstrumentList.Shown
                focused: hasNotes && list.revision >= 0 && list.roll.isFocused(index)
                onViewRequested: (view) => list.setView(index, view)
                onFocusRequested: list.toggleFocus(index)
                onCycleRequested: list.cycleView(index)
                // The roll learns which instrument is current before the
                // rows ask it how each one shows.
                onPicked: {
                    list.roll.refresh();
                    list.revision++;
                    list.used();
                }
                Accessible.name: !hasNotes ? name : current
                    ? i18nc("@info:accessible %1 is a track name, %2 is shown, faded or hidden", "%1, %2, current instrument", name, list.viewName(showing))
                    : i18nc("@info:accessible %1 is a track name, %2 is shown, faded or hidden", "%1, %2", name, list.viewName(showing))
            }
        }

        Kirigami.Separator {
            visible: !list.collapsed
            Layout.fillWidth: true
        }
        MasterRows {
            id: masterRows
            visible: !list.collapsed
            Layout.fillWidth: true
            maximumRowsHeight: list.height / 2
        }
    }
}
