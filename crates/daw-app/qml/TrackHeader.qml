// SPDX-License-Identifier: GPL-3.0-or-later

import QtQml
import QtQuick
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import org.kde.kirigami as Kirigami

import io.github.octodillo.daw

// One row of the track list beside the timeline: colour, drag handle,
// name, instrument (on instrument tracks), MIDI input, record arm, audio
// input, mute, and the button that shows the track's controls: the
// rows under it (volume, pan and the groups the rest fold into), whose
// headers follow under this one. It is a delegate of the Tracks
// model: what it shows are the model's roles, and its edits go to Tracks by
// row. Dragging the handle reorders tracks; the list view shows where the
// track will land (`dragFrom`, `dragTo`).
//
// The note editor lists its instruments with the same header, without a
// timeline: rows have their own heights, nothing is dragged or resized, a
// button says how the instrument's notes show (`noteView`), and the menu's
// actions are the header's own.
Column {
    id: row

    // The roles of Tracks.
    required property int index
    required property string trackId
    required property bool selected
    required property string name
    required property int kind
    required property color color
    required property bool muted
    required property bool soloed
    required property bool armed
    required property bool canRecord
    required property int input
    required property bool inputStereo
    required property bool monitorAuto
    required property string midiDevice
    required property int midiChannel
    required property string instrument
    required property int instrumentChoice
    required property int strip
    required property bool expanded
    // The rows under the track while it is expanded (see Tracks).
    required property var rows

    // The timeline, for row geometry; null beside the note editor.
    property ArrangeView arrange: null
    // The automation lanes' height (see ArrangePage).
    property LayoutSize laneSize: null
    readonly property real trackHeight: arrange ? arrange.trackHeight : Math.round(Kirigami.Units.gridUnit * 2.4)
    readonly property real laneHeight: arrange ? arrange.laneHeight : Math.round(Kirigami.Units.gridUnit * 2)

    // In the note editor, how the instrument's notes show (an
    // InstrumentList.NoteView); -1 elsewhere.
    property int noteView: -1
    // How it is set to show, whatever is in focus; and whether it is in
    // focus, which fades the instruments that are not.
    property int noteSetting: InstrumentList.Shown
    property bool focused: false
    // Whether this is the instrument that takes new notes.
    property bool current: false
    signal viewRequested(int view)
    signal focusRequested()
    signal picked()
    // The page's actions on the selected track, for the header's menu:
    // rename, move up, move down, delete.
    property list<Kirigami.Action> trackActions: [
        Kirigami.Action {
            text: i18nc("@action:inmenu", "Rename Track…")
            icon.name: "edit-rename"
            onTriggered: row.rename()
        },
        Kirigami.Action {
            text: i18nc("@action:inmenu", "Move Track Up")
            icon.name: "go-up"
            enabled: row.index > 0
            onTriggered: Tracks.moveTrack(row.index, row.index - 1)
        },
        Kirigami.Action {
            text: i18nc("@action:inmenu", "Move Track Down")
            icon.name: "go-down"
            enabled: row.index < Tracks.count - 1
            onTriggered: Tracks.moveTrack(row.index, row.index + 1)
        },
        Kirigami.Action {
            text: i18nc("@action:inmenu", "Delete Track")
            icon.name: "edit-delete"
            onTriggered: Tracks.remove(row.index)
        }
    ]
    // And its switches, with their keys: mute, solo, arm. The menu opens
    // on the selected track, which these act on.
    property list<Kirigami.Action> trackSwitchActions: [
        Kirigami.Action {
            text: i18nc("@action:inmenu", "Mute Track")
            icon.name: "audio-volume-muted"
            checkable: true
            checked: row.muted
            onTriggered: {
                Tracks.toggleSelectedMuted();
                checked = Qt.binding(() => row.muted);
            }
        },
        Kirigami.Action {
            text: i18nc("@action:inmenu", "Solo Track")
            icon.name: "audio-headphones"
            checkable: true
            checked: row.soloed
            onTriggered: {
                Tracks.toggleSelectedSoloed();
                checked = Qt.binding(() => row.soloed);
            }
        },
        Kirigami.Action {
            text: i18nc("@action:inmenu", "Arm Track for Recording")
            icon.name: "media-record"
            checkable: true
            checked: row.armed
            onTriggered: {
                Tracks.toggleSelectedArmed();
                checked = Qt.binding(() => row.armed);
            }
        }
    ]

    // How much each of `r` sizes in this row (the track, or the lanes down
    // to a dragged edge) changes so the edge moves `delta` with the pointer.
    // Normally the row's top stays put by scrolling past the `above` sizes
    // above it, which change too. When the view can't scroll that far (the
    // content, `total` such sizes in all, is `content` tall and fits in
    // `visible`, or the view would scroll above the top), the scroll stays
    // at the top, and all `above + r` sizes share the movement.
    function edgeChange(delta: real, scroll: real, above: int, r: int, total: int, content: real, visible: real): real {
        const change = delta / r;
        const to = scroll + above * change;
        const most = Math.max(0, content + total * change - visible);
        if (to < 0 || (to > most && most === 0)) {
            return (delta - scroll) / (above + r);
        }
        return change;
    }

    // The view's height below the ruler, which rows scroll in.
    function visibleHeight(): real {
        return arrange ? arrange.height - arrange.rulerHeight : 0;
    }

    // How many lane rows lie above this row, as laid out now.
    function lanesAbove(): int {
        return arrange && arrange.laneHeight > 0 ? Math.round((y - index * arrange.trackHeight) / arrange.laneHeight) : 0;
    }

    // A header is a row, and its track can change under it: the list reuses
    // headers that scroll out of view, and adding, removing or moving a
    // track shifts the rows. An open name field or menu would then rename,
    // move or delete the track that took the row, so close them.
    ListView.onPooled: dismiss()
    onTrackIdChanged: dismiss()

    readonly property bool renaming: nameField.visible
    // Opens the name for editing; again while it is open changes nothing.
    function rename(): void {
        if (renaming) {
            return;
        }
        nameField.text = row.name;
        nameField.visible = true;
        nameField.forceActiveFocus();
        nameField.selectAll();
    }

    // The header of row `i` under the track, or null.
    function rowHeader(i: int): RowHeader {
        return rowHeaders.itemAt(i) as RowHeader;
    }

    function dismiss(): void {
        nameField.focus = false;
        nameField.visible = false;
        menu.dismiss();
        inputMenu.dismiss();
        midiInputButton.dismiss();
        for (let i = 0; i < rowHeaders.count; ++i) {
            rowHeaders.itemAt(i).dismiss();
        }
    }

    QQC2.ItemDelegate {
        id: header

        readonly property int index: row.index
        width: row.width
        height: row.trackHeight

        // Inputs are counted from 1 for people.
        readonly property string inputText: row.inputStereo
            ? i18nc("@item a pair of audio inputs, %1 and %2 are input numbers", "Inputs %1–%2", row.input + 1, row.input + 2)
            : i18nc("@item one audio input, %1 is its number", "Input %1", row.input + 1)

        highlighted: row.noteView >= 0 ? row.current : row.selected
        opacity: row.ListView.view && row.ListView.view.dragFrom === index ? 0.5 : 1
        padding: 0
        leftPadding: 0
        onClicked: {
            Arrangement.selectTrack(index);
            row.picked();
        }

        Accessible.name: row.name

        contentItem: RowLayout {
            spacing: Kirigami.Units.smallSpacing

            // The track colour, as in the clips.
            Rectangle {
                Layout.fillHeight: true
                Layout.preferredWidth: Kirigami.Units.smallSpacing
                color: row.color
            }

            QQC2.ToolButton {
                Layout.alignment: Qt.AlignVCenter
                icon.name: row.expanded ? "arrow-down" : "arrow-right"
                display: QQC2.AbstractButton.IconOnly
                text: row.expanded ? i18nc("@action:button", "Hide Controls") : i18nc("@action:button", "Show Controls")
                onClicked: Automation.setExpanded(header.index, !row.expanded)
                QQC2.ToolTip.text: text
                QQC2.ToolTip.visible: hovered
                QQC2.ToolTip.delay: Kirigami.Units.toolTipDelay
            }

            // Drag to reorder.
            Kirigami.Icon {
                id: handle
                visible: row.arrange !== null
                Layout.preferredWidth: Kirigami.Units.iconSizes.small
                Layout.preferredHeight: Kirigami.Units.iconSizes.small
                Layout.alignment: Qt.AlignVCenter
                source: "handle-sort"
                isMask: true
                color: Kirigami.Theme.textColor
                opacity: handleHover.hovered || drag.active ? 1 : 0.5
                Accessible.name: i18nc("@info:accessible", "Drag to move the track")

                HoverHandler {
                    id: handleHover
                    cursorShape: drag.active ? Qt.ClosedHandCursor : Qt.OpenHandCursor
                }

                DragHandler {
                    id: drag
                    target: null
                    xAxis.enabled: false
                    // Keep the drag from the list's touch scrolling, which
                    // would otherwise take it over once the finger moves.
                    grabPermissions: PointerHandler.CanTakeOverFromAnything | PointerHandler.ApprovesTakeOverByNone
                    // The row the dragged track's middle is over.
                    readonly property int to: {
                        const mid = row.y + header.height / 2 + activeTranslation.y;
                        return row.arrange.rowAtContent(mid);
                    }
                    onActiveChanged: {
                        const list = row.ListView.view;
                        if (active) {
                            Arrangement.selectTrack(header.index);
                            list.dragFrom = header.index;
                            list.dragTo = header.index;
                        } else {
                            const from = list.dragFrom;
                            const to = list.dragTo;
                            list.dragFrom = -1;
                            list.dragTo = -1;
                            if (from >= 0 && to >= 0 && from !== to) {
                                Tracks.moveTrack(from, to);
                            }
                        }
                    }
                    onToChanged: if (active) row.ListView.view.dragTo = to
                }
            }

            Kirigami.Icon {
                Layout.preferredWidth: Kirigami.Units.iconSizes.small
                Layout.preferredHeight: Kirigami.Units.iconSizes.small
                Layout.alignment: Qt.AlignVCenter
                source: row.kind === Tracks.InstrumentTrack ? "audio-midi" : row.kind === Tracks.BusTrack ? "view-media-equalizer" : "audio-x-generic"
                isMask: true
                color: Kirigami.Theme.textColor
            }

            QQC2.Label {
                id: nameLabel
                Layout.fillWidth: true
                Layout.alignment: Qt.AlignVCenter
                text: row.name
                elide: Text.ElideRight
                visible: !nameField.visible

                TapHandler {
                    onDoubleTapped: row.rename()
                }
            }

            QQC2.TextField {
                id: nameField
                Layout.fillWidth: true
                Layout.alignment: Qt.AlignVCenter
                visible: false
                onAccepted: {
                    Tracks.rename(header.index, text);
                    visible = false;
                }
                onActiveFocusChanged: if (!activeFocus) visible = false
                Keys.onEscapePressed: visible = false
            }

            // How the notes show in the editor. The icon is this
            // instrument's own state, so another's focus never changes it:
            // an open eye when shown, a closed one when faded, a crossed
            // one when hidden, and a target while it is in focus (which
            // fades the instruments that are not, whatever their icons
            // say). The current instrument shows while it is that, so its
            // plain click does nothing. Ctrl+click puts the instrument in
            // focus, or ends it; the button stays enabled for that.
            QQC2.ToolButton {
                Layout.alignment: Qt.AlignVCenter
                visible: row.noteView >= 0
                icon.name: row.focused ? "zoom-select"
                    : row.noteSetting === InstrumentList.Hidden ? "view-visible-off"
                    : row.noteSetting === InstrumentList.Faded ? "view-hidden" : "view-visible"
                display: QQC2.AbstractButton.IconOnly
                text: row.noteSetting === InstrumentList.Shown
                    ? i18nc("@action:button fade an instrument's notes into the background", "Fade Notes")
                    : i18nc("@action:button show an instrument's notes again", "Show Notes")
                onClicked: {
                    if (!row.current)
                        row.viewRequested(row.noteSetting === InstrumentList.Shown ? InstrumentList.Faded : InstrumentList.Shown);
                }
                Accessible.checkable: true
                Accessible.checked: row.focused
                QQC2.ToolTip.text: row.focused
                    ? i18nc("@info:tooltip", "In focus: the other instruments are faded (Ctrl+click: end the focus)")
                    : row.current
                    ? i18nc("@info:tooltip", "The current instrument always shows (Ctrl+click: focus on it)")
                    : i18nc("@info:tooltip %1 is the button's action, Fade Notes or Show Notes", "%1 (Ctrl+click: focus on this instrument)", text)
                QQC2.ToolTip.visible: hovered
                QQC2.ToolTip.delay: Kirigami.Units.toolTipDelay

                // Instead of the button's own click.
                CtrlClickArea {
                    onClicked: row.focusRequested()
                }
            }

            // Record, with the arrow beside it that opens what it records:
            // an instrument track's MIDI input, an audio track's audio
            // input. Arming is the round part's click; the arrow only
            // chooses.
            RowLayout {
                Layout.alignment: Qt.AlignVCenter
                visible: row.canRecord
                spacing: 0

                ArmButton {
                    Layout.alignment: Qt.AlignVCenter
                    track: header.index
                    armed: row.armed
                }

                MidiInputButton {
                    id: midiInputButton
                    Layout.alignment: Qt.AlignVCenter
                    visible: row.kind === Tracks.InstrumentTrack
                    device: row.midiDevice
                    channel: row.midiChannel
                    onChosen: (device, channel) => Tracks.setMidiInput(header.index, device, channel)
                }

                // The audio input: which inputs to record and whether to monitor.
                // The arrow beside the record button, highlighted while the
                // input is not the first one, mono.
                QQC2.ToolButton {
                    id: inputButton
                    Layout.alignment: Qt.AlignVCenter
                    visible: row.kind === Tracks.AudioTrack
                    icon.name: "arrow-down"
                    icon.color: row.input !== 0 || row.inputStereo ? Kirigami.Theme.highlightColor : Kirigami.Theme.textColor
                    implicitWidth: Kirigami.Units.iconSizes.small + Kirigami.Units.smallSpacing
                    leftPadding: 0
                    rightPadding: 0
                    display: QQC2.AbstractButton.IconOnly
                    text: i18nc("@action:button %1 is the chosen input, like Input 1", "Audio input: %1", header.inputText)
                    down: inputMenu.opened
                    onClicked: inputMenu.popup(inputButton, 0, inputButton.height)
                    QQC2.ToolTip.text: text
                    QQC2.ToolTip.visible: hovered
                    QQC2.ToolTip.delay: Kirigami.Units.toolTipDelay

                    LazyMenu {
                        id: inputMenu
                        menu: QQC2.Menu {
                            id: inputPopup

                            // Each input on its own, then the pairs 1–2, 3–4 and so on,
                            // in one model so they stay in order above the separator.
                            Instantiator {
                                model: {
                                    const choices = [];
                                    for (let i = 0; i < Tracks.inputCount; ++i) {
                                        choices.push({ first: i, stereo: false });
                                    }
                                    for (let i = 0; i + 1 < Tracks.inputCount; i += 2) {
                                        choices.push({ first: i, stereo: true });
                                    }
                                    return choices;
                                }
                                delegate: QQC2.MenuItem {
                                    required property var modelData
                                    text: modelData.stereo
                                        ? i18nc("@item:inmenu a pair of audio inputs recorded as stereo, %1 and %2 are input numbers",
                                                "Inputs %1–%2 (Stereo)", modelData.first + 1, modelData.first + 2)
                                        : i18nc("@item:inmenu one audio input, %1 is its number", "Input %1", modelData.first + 1)
                                    checkable: true
                                    checked: row.inputStereo === modelData.stereo && row.input === modelData.first
                                    // Re-picking the current choice keeps it checked.
                                    onTriggered: {
                                        Tracks.setInput(header.index, modelData.first, modelData.stereo);
                                        checked = Qt.binding(() => row.inputStereo === modelData.stereo
                                                                   && row.input === modelData.first);
                                    }
                                }
                                onObjectAdded: (i, item) => inputPopup.insertItem(i, item)
                                onObjectRemoved: (i, item) => inputPopup.removeItem(item)
                            }

                            QQC2.MenuSeparator {}

                            QQC2.MenuItem {
                                text: i18nc("@option:check", "Monitor Input While Armed")
                                checkable: true
                                checked: row.monitorAuto
                                onTriggered: Tracks.setMonitorAuto(header.index, checked)
                            }
                        }
                    }
                }
            }

            MuteButton {
                Layout.alignment: Qt.AlignVCenter
                Layout.rightMargin: Kirigami.Units.smallSpacing
                track: header.index
                muted: row.muted
                soloed: row.soloed
            }
        }

        // A line between rows, matching the timeline lanes.
        Kirigami.Separator {
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.bottom: parent.bottom
        }

        LazyMenu {
            id: menu
            menu: QQC2.Menu {
                // The header's track is the selected one whenever this
                // menu opens, so these are the page's actions on it.
                QQC2.MenuItem { action: row.trackActions[0] }
                QQC2.MenuItem { action: row.trackActions[1] }
                QQC2.MenuItem { action: row.trackActions[2] }
                QQC2.MenuSeparator {}
                QQC2.MenuItem { action: row.trackSwitchActions[0] }
                QQC2.MenuItem { action: row.trackSwitchActions[1] }
                QQC2.MenuItem {
                    action: row.trackSwitchActions[2]
                    visible: row.canRecord
                    height: visible ? implicitHeight : 0
                }
                QQC2.MenuSeparator {}
                QQC2.MenuItem {
                    text: row.expanded ? i18nc("@action:inmenu", "Hide Controls") : i18nc("@action:inmenu", "Show Controls")
                    icon.name: row.expanded ? "arrow-down" : "arrow-right"
                    onTriggered: Automation.setExpanded(header.index, !row.expanded)
                }
                // Where the track's sound goes: the master or a bus, as
                // the strip's output list on the Mix page.
                QQC2.Menu {
                    id: outputMenu
                    title: i18nc("@title:menu where the track's sound goes", "Output")
                    // The strip as the menu opened.
                    readonly property var stripInfo: Mixer.get(row.strip)
                    Repeater {
                        model: outputMenu.stripInfo.outputChoices ?? []
                        delegate: QQC2.MenuItem {
                            required property int index
                            required property string modelData
                            text: modelData || i18nc("@title name of the master bus", "Master")
                            checkable: true
                            checked: index === outputMenu.stripInfo.outputIndex
                            onTriggered: {
                                Mixer.setOutput(row.strip, index);
                                Project.tick();
                            }
                        }
                    }
                }
                QQC2.MenuSeparator {}
                QQC2.MenuItem { action: row.trackActions[3] }
                // How the notes show, in the editor.
                Repeater {
                    model: row.noteView >= 0 ? [
                        { view: InstrumentList.Shown, text: i18nc("@action:inmenu how an instrument's notes show", "Show Notes") },
                        { view: InstrumentList.Faded, text: i18nc("@action:inmenu how an instrument's notes show", "Fade Notes") },
                        { view: InstrumentList.Hidden, text: i18nc("@action:inmenu how an instrument's notes show", "Hide Notes") }
                    ] : []
                    delegate: QQC2.MenuItem {
                        required property var modelData
                        text: modelData.text
                        checkable: true
                        checked: row.noteSetting === modelData.view
                        enabled: modelData.view === InstrumentList.Shown || !row.current
                        onTriggered: row.viewRequested(modelData.view)
                    }
                }
                QQC2.MenuItem {
                    visible: row.noteView >= 0
                    height: visible ? implicitHeight : 0
                    text: i18nc("@action:inmenu fade the notes of every other instrument", "Focus")
                    checkable: true
                    checked: row.focused
                    onTriggered: row.focusRequested()
                }
            }
        }

        TapHandler {
            acceptedButtons: Qt.RightButton
            onTapped: {
                Arrangement.selectTrack(header.index);
                menu.popup();
            }
        }
        // The keyboard's way to the same menu, under the header.
        Keys.forwardTo: [menuKey]
        MenuKey {
            id: menuKey
            onRequested: {
                Arrangement.selectTrack(header.index);
                menu.popup(header, Kirigami.Units.gridUnit, header.height);
            }
        }
        // Touch screens have no right button: hold a finger instead.
        TapHandler {
            acceptedDevices: PointerDevice.TouchScreen
            onLongPressed: {
                Arrangement.selectTrack(header.index);
                // Under the finger: a touch doesn't move the mouse cursor.
                menu.popup(parent, point.position.x, point.position.y);
            }
        }

        // Drag the lower edge to make every track taller or shorter (the
        // timeline has one track height), double-click for the default.
        // This row's top stays put, so the edge follows the pointer.
        SplitHandle {
            visible: row.arrange !== null
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.bottom: parent.bottom
            lineVisible: false
            property real from: 0
            property real scroll: 0
            property real content: 0
            property real anchorY: 0
            onStarted: {
                from = row.arrange.trackHeight;
                scroll = row.arrange.scrollY;
                content = row.arrange.contentHeight;
                anchorY = row.y - scroll + row.arrange.rulerHeight;
            }
            onMoved: (delta, done) => row.arrange.resizeTracks(
                from + row.edgeChange(delta, scroll, row.index, 1, Tracks.count, content, row.visibleHeight()), anchorY)
            onCanceled: row.arrange.resizeTracks(from, anchorY)
            onReset: row.arrange.resizeTracks(row.arrange.defaultTrackHeight(), row.y - row.arrange.scrollY + row.arrange.rulerHeight)
            Accessible.ignored: true
        }
    }

    // The rows' headers, one per row the timeline shows under the track.
    Repeater {
        id: rowHeaders
        model: row.expanded ? row.rows.length : 0
        delegate: RowHeader {
            required index
            width: row.width
            height: row.laneHeight
            track: row.index
            strip: row.strip
            hasInstrument: row.instrument !== ""
            instrument: row.instrument
            instrumentChoice: row.instrumentChoice
            info: row.rows[index] ?? null

            // Drag the lower edge to resize every automation lane,
            // double-click for the default. This track's top stays put and
            // the lanes above the edge share the movement (`ratio`), so the
            // edge follows the pointer.
            SplitHandle {
                visible: row.arrange !== null
                anchors.left: parent.left
                anchors.right: parent.right
                anchors.bottom: parent.bottom
                lineVisible: false
                property real from: 0
                property real scroll: 0
                property real content: 0
                property int above: 0
                // Lane rows in the whole timeline.
                property int total: 0
                function start(): void {
                    from = row.arrange.laneHeight;
                    scroll = row.arrange.scrollY;
                    content = row.arrange.contentHeight;
                    above = row.lanesAbove();
                    total = from > 0 ? Math.round((content - Tracks.count * row.arrange.trackHeight) / from) : 0;
                }
                // The track's top stays where it was, as far as the view
                // scrolls.
                function keepTop(): void {
                    row.arrange.scrollTo(row.arrange.scrollX, Math.max(0, scroll + above * (row.arrange.laneHeight - from)));
                }
                onStarted: {
                    start();
                    row.laneSize.begin(from, Infinity);
                }
                onMoved: (delta, done) => {
                    row.laneSize.drag(row.edgeChange(delta, scroll, above, index + 1, total, content, row.visibleHeight()), done);
                    keepTop();
                }
                onCanceled: {
                    row.laneSize.cancel();
                    keepTop();
                }
                onReset: {
                    start();
                    row.laneSize.reset();
                    keepTop();
                }
                Accessible.ignored: true
            }
        }
    }
}
