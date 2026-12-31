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
// other instrument. Collapsed, the list is a narrow strip of each
// instrument's switches (see InstrumentStrip), which leaves the notes the
// room.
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

    // Whether the list is its narrow strip, and the wish to change that.
    // The page keeps it, with the width the list has when it is not.
    property bool collapsed: false
    signal collapseRequested(bool on)
    // The width of the strip: a button's, and room for the track's colour
    // on both sides.
    readonly property real collapsedWidth: collapseButton.implicitWidth + Kirigami.Units.smallSpacing * 2
    readonly property alias collapseButton: collapseButton
    // The strip, while there is one.
    readonly property InstrumentStrip strip: stripLoader.item as InstrumentStrip

    // An instrument was made the current one. The roll learns which before
    // the rows ask it how each one shows.
    function picked(): void {
        list.roll.refresh();
        list.revision++;
        list.used();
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
    // The header of the track in `row` takes a new name. The strip has no
    // names, so the list opens for it.
    function rename(row: int): void {
        if (list.collapsed) {
            list.collapseRequested(false);
            // The rows get their room before the next frame, for the
            // header to be there.
            list.contentItem.ensurePolished();
        }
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

    // Past any list's height, for the list to keep every row made.
    readonly property int everyRow: 100000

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

        RowLayout {
            spacing: 0

            QQC2.Label {
                Layout.fillWidth: true
                Layout.margins: Kirigami.Units.smallSpacing
                Layout.leftMargin: Kirigami.Units.largeSpacing
                visible: !list.collapsed
                text: i18nc("@title:group the list of instrument tracks", "Instruments")
                color: Kirigami.Theme.disabledTextColor
                elide: Text.ElideRight
            }
            QQC2.ToolButton {
                id: collapseButton
                Layout.alignment: Qt.AlignHCenter
                Layout.fillWidth: list.collapsed
                icon.name: list.collapsed ? "sidebar-expand-left" : "sidebar-collapse-left"
                display: QQC2.AbstractButton.IconOnly
                text: list.collapsed ? i18nc("@action:button", "Expand Instruments")
                                     : i18nc("@action:button", "Collapse Instruments")
                onClicked: {
                    list.collapseRequested(!list.collapsed);
                    list.used();
                }
                QQC2.ToolTip.text: text
                QQC2.ToolTip.visible: hovered
                QQC2.ToolTip.delay: Kirigami.Units.toolTipDelay
            }
        }

        // The list or its strip. Both keep the room while out of sight: a
        // list view left without any loses its place among its rows.
        StackLayout {
            Layout.fillWidth: true
            Layout.fillHeight: true
            currentIndex: list.collapsed ? 1 : 0

            Item {
                // The rows end before the scroll bar where the style gives it
                // room of its own.
                QQC2.ScrollView {
                    anchors.fill: parent
                    contentWidth: availableWidth
                    QQC2.ScrollBar.horizontal.policy: QQC2.ScrollBar.AlwaysOff

                    ListView {
                        id: rows
                        clip: true
                        model: Tracks
                        boundsBehavior: Flickable.StopAtBounds
                        // Every track's header stays made, so the list knows
                        // its height and need not guess it from those in
                        // sight: an open header is many times a closed one,
                        // and the scroll bar would jump.
                        cacheBuffer: list.everyRow
                        Accessible.role: Accessible.List
                        Accessible.name: i18nc("@info:accessible", "Instruments")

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
                            onPicked: list.picked()
                            Accessible.name: current
                                ? i18nc("@info:accessible %1 is a track name, %2 is shown, faded or hidden", "%1, %2, current instrument", name, list.viewText(showing, focused))
                                : i18nc("@info:accessible %1 is a track name, %2 is shown, faded or hidden", "%1, %2", name, list.viewText(showing, focused))
                        }
                    }
                }

                // Whose note the pointer is on: the instruments are not told
                // apart by colour alone. It lies over the end of the list, so
                // it takes no room while there is nothing to say.
                QQC2.Label {
                    anchors {
                        left: parent.left
                        right: parent.right
                        bottom: parent.bottom
                    }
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
            }

            // Made while the list is collapsed: a strip kept out of sight
            // would hold five buttons for every track for nothing.
            Loader {
                id: stripLoader
                active: list.collapsed
                sourceComponent: InstrumentStrip {
                    instruments: list
                }
            }
        }

        // The master's rows need the width, as the instruments' do.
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
    }
}
