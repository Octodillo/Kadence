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

    // The page's actions on the selected track (see TrackActions).
    required property list<Kirigami.Action> trackActions
    required property list<Kirigami.Action> trackSwitchActions

    // A row was used: the editor wants the keyboard back.
    signal used()

    function setView(row: int, view: int): void {
        list.roll.setNoteView(row, view);
        list.revision++;
    }
    function cycleView(row: int): void {
        list.roll.cycleNoteView(row);
        list.revision++;
    }
    function toggleFocus(row: int): void {
        list.roll.toggleFocus(row);
        list.revision++;
    }
    // Brings the notes of the instrument in `row` back in full.
    function showNotes(row: int): void {
        list.roll.showNotesOf(row);
        list.revision++;
    }
    // The header of the track in `row` takes a new name.
    function rename(row: int): void {
        header(row)?.rename();
    }
    // The header of the track in `row`, scrolled into view.
    function header(row: int): TrackHeader {
        rows.positionViewAtIndex(row, ListView.Contain);
        rows.forceLayout();
        return rows.itemAtIndex(row) as TrackHeader;
    }
    // The heights of a header and of a row under it: there is no timeline
    // here to set them.
    readonly property real trackHeight: Math.round(Kirigami.Units.gridUnit * 2.4)
    readonly property real laneHeight: Math.round(Kirigami.Units.gridUnit * 2)

    // The master's header below the instruments.
    readonly property MasterHeader master: masterHeader

    // What a screen reader says of how the instrument in a row shows.
    function viewText(view: int, focused: bool): string {
        return focused
            ? i18nc("@info how an instrument's notes show in the editor", "in focus")
            : viewName(view);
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

            delegate: TrackHeader {
                id: entry

                readonly property int showing: list.revision >= 0 ? list.roll.noteView(index) : InstrumentList.Shown

                // Tracks without notes have no row here.
                visible: kind === Tracks.InstrumentTrack
                width: ListView.view.width
                height: visible ? implicitHeight : 0
                listTrackHeight: list.trackHeight
                listLaneHeight: list.laneHeight
                current: index === list.roll.trackIndex
                noteView: visible ? showing : -1
                noteSetting: visible && list.revision >= 0 ? list.roll.noteSetting(index) : InstrumentList.Shown
                focused: visible && list.revision >= 0 && list.roll.isFocused(index)
                trackActions: list.trackActions
                trackSwitchActions: list.trackSwitchActions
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
                Accessible.name: current
                    ? i18nc("@info:accessible %1 is a track name, %2 is shown, faded or hidden", "%1, %2, current instrument", name, list.viewText(showing, focused))
                    : i18nc("@info:accessible %1 is a track name, %2 is shown, faded or hidden", "%1, %2", name, list.viewText(showing, focused))
            }
        }

        Kirigami.Separator {
            Layout.fillWidth: true
        }
        MasterHeader {
            id: masterHeader
            Layout.fillWidth: true
            headerHeight: list.trackHeight
            rowHeight: list.laneHeight
            // Its rows take no more than half of the pane; past that they
            // scroll.
            maximumRowsHeight: list.height / 2
            onUsed: list.used()
        }
        Kirigami.Separator {
            Layout.fillWidth: true
        }
        // Whose note the pointer is on: the instruments are not told apart
        // by colour alone.
        QQC2.Label {
            Layout.fillWidth: true
            Layout.margins: Kirigami.Units.smallSpacing
            Layout.leftMargin: Kirigami.Units.largeSpacing
            text: list.roll.hoverInstrument !== ""
                ? i18nc("@info:status %1 is the name of the instrument track whose note is under the pointer", "Note of %1", list.roll.hoverInstrument)
                : " "
            textFormat: Text.PlainText
            font: Kirigami.Theme.smallFont
            elide: Text.ElideRight
            Accessible.ignored: list.roll.hoverInstrument === ""
        }
    }
}
