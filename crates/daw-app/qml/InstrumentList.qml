// SPDX-License-Identifier: MIT

import QtQuick
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import org.kde.kirigami as Kirigami

import io.github.octodillo.daw

// The tracks beside the note editor: the Arrange page's track header
// (see TrackHeader) for each track of Tracks whose content shows there, an
// instrument's notes or an audio track's clips. An instrument has a button
// for how its notes show in the editor, and clicking its row makes it the
// current one, the one that takes new notes (it is the selected track).
// The view button fades an instrument's notes into the background and
// brings them back; the row's menu also hides them, or fades every other
// instrument. Clicking an audio track selects it; the current instrument
// stays. Collapsed, the list is a narrow strip of each track's switches
// (see InstrumentStrip), which leaves the notes the room.
QQC2.Pane {
    id: list

    // The editor the rows are about.
    required property PianoRoll roll
    // Counts up whenever how the instruments show may have changed.
    property int revision: 0

    // The page's actions on the selected track (see TrackActions).
    required property list<Kirigami.Action> trackActions
    required property list<Kirigami.Action> trackSwitchActions

    // A row was used: the editor wants the keyboard back.
    signal used()

    // Whether the list is its narrow strip, and the wish to change that.
    // The page keeps it, with the width the list has when it is not.
    property bool collapsed: false
    signal collapseRequested(bool on)
    // The width of the strip: a button's, and room for the track's colour
    // on both sides.
    readonly property real collapsedWidth: collapseButton.implicitWidth + Kirigami.Units.smallSpacing * 2
    readonly property alias collapseButton: collapseButton
    // The strip (an InstrumentStrip), while there is one.
    readonly property Item strip: stripLoader.item

    // A track was clicked, which may have made an instrument the current
    // one. The roll learns which before
    // the rows ask it how each one shows.
    function picked(): void {
        list.roll.refresh();
        list.revision++;
        list.used();
    }
    // Makes the instrument in `row` the current one; an audio track is
    // selected, and the current instrument stays.
    function pick(row: int): void {
        Arrangement.selectTrack(row);
        list.picked();
    }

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
    // Scrolls row `heading` of those under the track in `row` (-1: the
    // master) into view, with the row after it, if they are not: to the
    // top, so that what is under the heading shows as far as there is
    // room.
    function revealRow(row: int, heading: int): void {
        if (row < 0) {
            masterHeader.revealRow(heading);
            return;
        }
        const item = list.header(row)?.rowHeader(heading) ?? null;
        if (item === null) {
            return;
        }
        const top = item.mapToItem(rows.contentItem, 0, 0).y;
        if (top < rows.contentY || top + 2 * item.height > rows.contentY + rows.height) {
            rows.contentY = top;
            rows.returnToBounds();
        }
    }
    // The heights of a header and of a row under it: there is no timeline
    // here to set them.
    readonly property real trackHeight: Math.round(Kirigami.Units.gridUnit * 2.4)
    readonly property real laneHeight: Math.round(Kirigami.Units.gridUnit * 2)

    // The master's header below the tracks.
    readonly property MasterHeader master: masterHeader

    // What a screen reader says of how the instrument in a row shows.
    function viewText(view: int, focused: bool): string {
        return focused
            ? i18nc("@info how an instrument's notes show in the editor", "in focus")
            : viewName(view);
    }
    function viewName(view: int): string {
        switch (view) {
        case PianoRoll.NotesFaded:
            return i18nc("@info how an instrument's notes show in the editor", "faded");
        case PianoRoll.NotesHidden:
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
                Layout.fillWidth: true
                Layout.margins: Kirigami.Units.smallSpacing
                Layout.leftMargin: Kirigami.Units.largeSpacing
                visible: !list.collapsed
                text: i18nc("@title:group the list of tracks beside the notes", "Tracks")
                color: Kirigami.Theme.disabledTextColor
                elide: Text.ElideRight
            }
            QQC2.ToolButton {
                id: collapseButton
                Layout.alignment: Qt.AlignHCenter
                Layout.fillWidth: list.collapsed
                icon.name: list.collapsed ? "sidebar-expand-left" : "sidebar-collapse-left"
                display: QQC2.AbstractButton.IconOnly
                text: list.collapsed ? i18nc("@action:button show the list of tracks in full", "Expand Track List")
                                     : i18nc("@action:button narrow the list of tracks to a strip", "Collapse Track List")
                onClicked: {
                    list.collapseRequested(!list.collapsed);
                    list.used();
                }
                QQC2.ToolTip.text: text
                QQC2.ToolTip.visible: hovered
                QQC2.ToolTip.delay: Kirigami.Units.toolTipDelay
            }
        }

        // The list or its strip. Each fills this whether or not it is in
        // sight: a list view left without any room loses its place among
        // its rows.
        Item {
            Layout.fillWidth: true
            Layout.fillHeight: true

            ListView {
                id: rows
                anchors.fill: parent
                visible: !list.collapsed
                clip: true
                model: Tracks
                boundsBehavior: Flickable.StopAtBounds
                Accessible.role: Accessible.List
                Accessible.name: i18nc("@info:accessible the list of tracks beside the notes", "Tracks")
                QQC2.ScrollBar.vertical: QQC2.ScrollBar {}

                delegate: TrackHeader {
                    id: entry

                    readonly property int showing: list.revision >= 0 ? list.roll.noteView(index) : PianoRoll.NotesShown

                    required property bool besideNotes

                    // A bus has no row here. An audio track has no
                    // notes, so no switch for how they show.
                    visible: besideNotes
                    width: ListView.view.width
                    height: visible ? implicitHeight : 0
                    listTrackHeight: list.trackHeight
                    listLaneHeight: list.laneHeight
                    current: index === list.roll.trackIndex
                    noteView: takesNotes ? showing : -1
                    eyePlaceKept: !takesNotes && list.roll.hasInstrument
                    noteSetting: takesNotes && list.revision >= 0 ? list.roll.noteSetting(index) : PianoRoll.NotesShown
                    focused: takesNotes && list.revision >= 0 && list.roll.isFocused(index)
                    trackActions: list.trackActions
                    trackSwitchActions: list.trackSwitchActions
                    onViewRequested: (view) => list.setView(index, view)
                    onFocusRequested: list.toggleFocus(index)
                    onCycleRequested: list.cycleView(index)
                    onPicked: list.picked()
                    Accessible.ignored: !besideNotes
                    Accessible.name: !takesNotes ? name : current
                        ? i18nc("@info:accessible %1 is a track name, %2 is shown, faded or hidden", "%1, %2, current instrument", name, list.viewText(showing, focused))
                        : i18nc("@info:accessible %1 is a track name, %2 is shown, faded or hidden", "%1, %2", name, list.viewText(showing, focused))
                }
            }

            // Made while the list is collapsed: a strip kept out of sight
            // would hold five buttons for every track for nothing.
            Loader {
                id: stripLoader
                anchors.fill: parent
                active: list.collapsed
                sourceComponent: InstrumentStrip {
                    roll: list.roll
                    revision: list.revision
                    onPickRequested: (row) => list.pick(row)
                    onCycleRequested: (row) => list.cycleView(row)
                }
            }
        }

        // The master is with the list, not with the strip: its rows need
        // the width, as the tracks' do.
        Kirigami.Separator {
            Layout.fillWidth: true
            visible: masterHeader.visible
        }
        MasterHeader {
            id: masterHeader
            Layout.fillWidth: true
            visible: !list.collapsed
            headerHeight: list.trackHeight
            rowHeight: list.laneHeight
            // Its rows take no more than half of the pane; past that they
            // scroll.
            maximumRowsHeight: list.height / 2
            onUsed: list.used()
        }
        Kirigami.Separator {
            Layout.fillWidth: true
            visible: !list.collapsed
        }
        // Whose note the pointer is on: the instruments are not told apart
        // by colour alone. The strip marks its instrument instead.
        QQC2.Label {
            Layout.fillWidth: true
            visible: !list.collapsed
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
