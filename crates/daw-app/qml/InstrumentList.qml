// SPDX-License-Identifier: GPL-3.0-or-later

import QtQuick
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import org.kde.kirigami as Kirigami

import io.github.octodillo.daw

// The instruments beside the note editor: one row per instrument track of
// Tracks, with its colour, name, instrument, how its notes show in the
// editor, mute, solo and record arm. Clicking a row makes its instrument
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
    function showOnly(row: int): void {
        list.roll.showOnly(row);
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

            delegate: QQC2.ItemDelegate {
                id: entry

                // The roles of Tracks.
                required property int index
                required property string name
                required property int kind
                required property color color
                required property bool muted
                required property bool soloed
                required property bool armed
                required property bool canRecord
                required property string instrument
                required property int instrumentChoice
                required property int strip

                readonly property bool current: index === list.roll.trackIndex
                readonly property int view: list.revision >= 0 ? list.roll.noteView(index) : InstrumentList.Shown

                // Tracks without notes have no row here.
                visible: kind === Tracks.InstrumentTrack
                width: ListView.view.width
                height: visible ? implicitHeight : 0
                highlighted: current
                padding: 0
                topPadding: Kirigami.Units.smallSpacing
                bottomPadding: Kirigami.Units.smallSpacing
                rightPadding: Kirigami.Units.smallSpacing
                onClicked: {
                    Arrangement.selectTrack(index);
                    // The roll learns which instrument is current before
                    // the rows ask it how each one shows.
                    list.roll.refresh();
                    list.revision++;
                    list.used();
                }
                Keys.onMenuPressed: rowMenu.open(entry, index, view, width / 2, height)

                Accessible.name: current
                    ? i18nc("@info:accessible %1 is a track name, %2 is shown, faded or hidden", "%1, %2, current instrument", name, list.viewName(view))
                    : i18nc("@info:accessible %1 is a track name, %2 is shown, faded or hidden", "%1, %2", name, list.viewName(view))

                contentItem: Item {
                    implicitWidth: content.implicitWidth
                    implicitHeight: content.implicitHeight

                    // Alt+click on the row or its view button shows only
                    // this instrument. Under the row's content, so the
                    // other buttons take their clicks whatever key is held.
                    AltClickArea {
                        onClicked: list.showOnly(entry.index)
                    }
                    RowLayout {
                        id: content
                        anchors.fill: parent
                        spacing: Kirigami.Units.smallSpacing

                        // The track colour, as the notes have it.
                        Rectangle {
                            Layout.fillHeight: true
                            Layout.preferredWidth: Kirigami.Units.smallSpacing
                            Layout.leftMargin: Kirigami.Units.smallSpacing
                            radius: width / 2
                            color: entry.color
                            opacity: entry.view === InstrumentList.Shown ? 1 : 0.4
                        }

                        ColumnLayout {
                            Layout.fillWidth: true
                            spacing: 0

                            QQC2.Label {
                                Layout.fillWidth: true
                                Layout.leftMargin: Kirigami.Units.smallSpacing
                                text: entry.name
                                textFormat: Text.PlainText
                                font.bold: entry.current
                                elide: Text.ElideRight
                                opacity: entry.view === InstrumentList.Shown ? 1 : 0.6
                            }
                            InstrumentButton {
                                Layout.maximumWidth: parent.width
                                instrument: entry.instrument
                                currentChoice: entry.instrumentChoice
                                onChosen: (choice, revision) => Tracks.setInstrument(entry.index, choice, revision)
                                onBrowseRequested: applicationWindow().browseInstrumentPlugins(Mixer.get(entry.strip).stripId)
                                onSettingsRequested: DevicePanel.open(Tracks.instrumentDevice(entry.index))
                            }
                        }

                        // How the notes show. The current instrument shows
                        // while it is that, so its button only says so.
                        QQC2.ToolButton {
                            id: viewButton
                            Layout.alignment: Qt.AlignVCenter
                            icon.name: entry.view === InstrumentList.Hidden ? "view-hidden" : "view-visible"
                            opacity: entry.view === InstrumentList.Faded ? 0.45 : 1
                            display: QQC2.AbstractButton.IconOnly
                            enabled: !entry.current
                            text: entry.view === InstrumentList.Shown
                                ? i18nc("@action:button fade an instrument's notes into the background", "Fade Notes")
                                : i18nc("@action:button show an instrument's notes again", "Show Notes")
                            onClicked: list.setView(entry.index, entry.view === InstrumentList.Shown ? InstrumentList.Faded : InstrumentList.Shown)
                            Accessible.description: list.viewName(entry.view)
                            QQC2.ToolTip.text: entry.current
                                ? i18nc("@info:tooltip", "The current instrument always shows")
                                : i18nc("@info:tooltip %1 is the button's action, Fade Notes or Show Notes", "%1 (Alt+click: show only this instrument)", text)
                            QQC2.ToolTip.visible: viewHover.hovered
                            QQC2.ToolTip.delay: Kirigami.Units.toolTipDelay

                            // Hovering works on the disabled button too.
                            HoverHandler {
                                id: viewHover
                            }
                            // Instead of the button's own click.
                            AltClickArea {
                                onClicked: list.showOnly(entry.index)
                            }
                        }
                        MuteButton {
                            Layout.alignment: Qt.AlignVCenter
                            track: entry.index
                            muted: entry.muted
                        }
                        SoloButton {
                            Layout.alignment: Qt.AlignVCenter
                            track: entry.index
                            soloed: entry.soloed
                        }
                        ArmButton {
                            Layout.alignment: Qt.AlignVCenter
                            visible: entry.canRecord
                            track: entry.index
                            armed: entry.armed
                        }
                    }
                }

                TapHandler {
                    acceptedButtons: Qt.RightButton
                    onTapped: (point) => rowMenu.open(entry, entry.index, entry.view, point.position.x, point.position.y)
                }
                TapHandler {
                    acceptedDevices: PointerDevice.TouchScreen
                    onLongPressed: rowMenu.open(entry, entry.index, entry.view, point.position.x, point.position.y)
                }

                Kirigami.Separator {
                    anchors.left: parent.left
                    anchors.right: parent.right
                    anchors.bottom: parent.bottom
                    visible: entry.visible
                }
            }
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

    // One menu for all rows: how the notes of row `row` show.
    QQC2.Menu {
        id: rowMenu

        property int row: -1
        property int view: InstrumentList.Shown
        readonly property bool current: row === list.roll.trackIndex

        // A click checks an item itself, which would outlive a binding:
        // the one that says how the row shows is set as the menu opens.
        function open(item: Item, row: int, view: int, x: real, y: real): void {
            rowMenu.row = row;
            rowMenu.view = view;
            shownItem.checked = view === InstrumentList.Shown;
            fadedItem.checked = view === InstrumentList.Faded;
            hiddenItem.checked = view === InstrumentList.Hidden;
            rowMenu.popup(item, x, y);
        }

        // One of three: radio items.
        QQC2.MenuItem {
            id: shownItem
            text: i18nc("@action:inmenu how an instrument's notes show", "Show Notes")
            checkable: true
            autoExclusive: true
            onTriggered: list.setView(rowMenu.row, InstrumentList.Shown)
        }
        QQC2.MenuItem {
            id: fadedItem
            text: i18nc("@action:inmenu how an instrument's notes show", "Fade Notes")
            checkable: true
            autoExclusive: true
            enabled: !rowMenu.current
            onTriggered: list.setView(rowMenu.row, InstrumentList.Faded)
        }
        QQC2.MenuItem {
            id: hiddenItem
            text: i18nc("@action:inmenu how an instrument's notes show", "Hide Notes")
            checkable: true
            autoExclusive: true
            enabled: !rowMenu.current
            onTriggered: list.setView(rowMenu.row, InstrumentList.Hidden)
        }
        QQC2.MenuSeparator {}
        QQC2.MenuItem {
            text: i18nc("@action:inmenu fade the notes of every other instrument", "Show Only This")
            onTriggered: list.showOnly(rowMenu.row)
        }
    }
}
