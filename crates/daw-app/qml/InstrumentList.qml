// SPDX-License-Identifier: GPL-3.0-or-later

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

    // A row was used: the editor wants the keyboard back.
    signal used()

    function setView(row: int, view: int): void {
        list.roll.setNoteView(row, view);
        list.revision++;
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

        QQC2.Label {
            Layout.fillWidth: true
            Layout.margins: Kirigami.Units.smallSpacing
            Layout.leftMargin: Kirigami.Units.largeSpacing
            text: i18nc("@title:group the list of instrument tracks", "Instruments")
            color: Kirigami.Theme.disabledTextColor
            elide: Text.ElideRight
        }

        ListView {
            id: rows
            Layout.fillWidth: true
            Layout.fillHeight: true
            clip: true
            model: Tracks
            boundsBehavior: Flickable.StopAtBounds
            Accessible.role: Accessible.List
            Accessible.name: i18nc("@info:accessible", "Instruments")
            QQC2.ScrollBar.vertical: QQC2.ScrollBar {}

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

                // Tracks without notes have no row here.
                visible: kind === Tracks.InstrumentTrack
                width: ListView.view.width
                height: visible ? implicitHeight : 0
                current: index === list.roll.trackIndex
                noteView: visible ? showing : -1
                noteSetting: visible && list.revision >= 0 ? list.roll.noteSetting(index) : InstrumentList.Shown
                focused: visible && list.revision >= 0 && list.roll.isFocused(index)
                onViewRequested: (view) => list.setView(index, view)
                onFocusRequested: list.toggleFocus(index)
                // The roll learns which instrument is current before the
                // rows ask it how each one shows.
                onPicked: {
                    list.roll.refresh();
                    list.revision++;
                    list.used();
                }
                Accessible.name: current
                    ? i18nc("@info:accessible %1 is a track name, %2 is shown, faded or hidden", "%1, %2, current instrument", name, list.viewName(showing))
                    : i18nc("@info:accessible %1 is a track name, %2 is shown, faded or hidden", "%1, %2", name, list.viewName(showing))
            }
        }

        Kirigami.Separator {
            Layout.fillWidth: true
        }
        MasterRows {
            Layout.fillWidth: true
            maximumRowsHeight: list.height / 2
        }
    }
}
