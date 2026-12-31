// SPDX-License-Identifier: MIT

import QtQuick
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import org.kde.kirigami as Kirigami

import io.github.octodillo.daw

// The header of one row under a track (the `rows` role of Tracks). A row
// is either the heading of a group (Instrument, Effects, one effect,
// Sends), which opens and closes it, or one control: its name, the control
// itself, the mode of its automation lane (off, read, write) and, once it
// has a lane, a button to remove that. The lane itself is drawn beside the
// header, in the timeline; clicking there starts one. A control without
// a lane has a button to put it back to its default instead.
//
// Headings and sends also do what the track's channel strip does with
// them, through the Mixer: Effects adds an effect and Sends a send, and
// an effect or a send can be removed. The heading of a device (an effect
// or the instrument) switches it on and off, opens its plugin's window,
// says what is wrong with its plugin, and in its menu shows its settings.
Rectangle {
    id: rowHeader

    // The track's row in Tracks, for the edits of the list's tracks.
    property int track: -1
    // The track's ID (the `trackId` role of Tracks), which names it for
    // its rows and controls.
    property string trackId
    // The track's strip among the Mixer's rows (the `strip` role of
    // Tracks), for the Mixer's actions on it.
    property int strip: -1
    // The row among the track's rows.
    property int index: -1
    // The row as one entry of the track's `rows` role (see Tracks).
    property var info: null
    // Whether the track has an instrument, whose settings its Instrument
    // heading shows.
    property bool hasInstrument: false
    // The instrument's name and its row among the Instruments, which its
    // heading offers to change: changing it is rare, so the track's own
    // header leaves it out.
    property string instrument: ""
    property int instrumentChoice: -1

    readonly property string summary: {
        if (!info || info.count <= 0) {
            return "";
        }
        return info.on >= 0
            ? i18nc("@info %1 of %2 effects are switched on", "%1 of %2 on", info.on, info.count)
            : i18ncp("@info", "%1 send", "%1 sends", info.count);
    }
    // An Automation.LaneKind; -1 for no row.
    readonly property int kind: info ? info.kind : -1
    readonly property bool isControl: kind >= 0 && kind <= Automation.DeviceParamLane
    readonly property bool isGroup: kind > Automation.DeviceParamLane
    readonly property int depth: info ? info.depth : 0
    readonly property bool open: info ? info.open : false
    readonly property string name: info ? rowName.text(kind, info.detail, info.param) : ""
    // The control's lane among the track's lanes, -1 without one.
    readonly property int lane: info ? info.lane : -1
    // A control of a track that holds notes: the note editor gives its
    // lane a row under them, unless the row's eye keeps it out.
    readonly property bool underNotes: info ? info.underNotes : false
    readonly property bool laneShown: info ? info.shown : true
    // An Automation.LaneMode.
    readonly property int mode: info ? info.mode : Automation.LaneRead
    // An effect heading's insert, or a send level's send, on the strip;
    // -1 for other rows.
    readonly property int item: info ? info.item : -1
    readonly property bool isSend: kind === Automation.SendLane && item >= 0
    readonly property bool isEffect: kind === Automation.DeviceGroup && item >= 0
    // Whether the strip has a bus left to send to (a Sends heading only).
    property bool canSend: false

    // What a heading or a send does to the track's strip, through the
    // Mixer; the row's buttons and its menu share these.
    readonly property Kirigami.Action addAction: Kirigami.Action {
        readonly property bool effects: rowHeader.kind === Automation.EffectsGroup
        visible: effects || rowHeader.kind === Automation.SendsGroup
        enabled: effects || rowHeader.canSend
        icon.name: "list-add"
        text: effects ? i18nc("@action", "Add Effect") : i18nc("@action", "Add Send")
        onTriggered: (effects ? effectMenu : sendMenu).popup(addButton, 0, addButton.height)
    }
    readonly property Kirigami.Action settingsAction: Kirigami.Action {
        visible: rowHeader.isEffect || (rowHeader.kind === Automation.InstrumentGroup && rowHeader.hasInstrument)
        icon.name: "configure"
        text: rowHeader.isEffect
            ? i18nc("@action %1 is an effect's name", "Show the Settings of %1", rowHeader.name)
            : i18nc("@action", "Show Instrument Settings")
        onTriggered: DevicePanel.open(rowHeader.isEffect
            ? Mixer.insertDevice(rowHeader.strip, rowHeader.item)
            : Mixer.instrumentDevice(rowHeader.strip))
    }
    // The device an Instrument or effect heading stands for; empty for
    // other rows.
    readonly property string device: info ? info.device : ""
    readonly property bool switchedOn: info ? info.enabled : true
    // Why the device's plugin doesn't play, or may drop out; empty when
    // all is well. Loading has its own spinner.
    readonly property string status: info ? info.status : ""
    readonly property string trouble: status === "running"
        ? (info.notRealtime ? PluginStatusText.notRealtime() : "")
        : status === "loading" ? "" : PluginStatusText.text(status, info ? info.error : "")
    readonly property Kirigami.Action windowAction: PluginWindowAction {
        device: rowHeader.device
    }
    // What a sampler's Sample row does with files. Replace and Remove
    // are about the sample the row shows (`choice`), which while its
    // automation plays is the one the automation chose.
    readonly property bool hasSample: sampler !== "" && choice >= 0 && choice < paramChoices.length
    readonly property Kirigami.Action addSampleAction: Kirigami.Action {
        visible: rowHeader.sampler !== ""
        icon.name: "list-add"
        text: i18nc("@action:inmenu pick a file as another sample of the sampler", "Add Sample…")
        onTriggered: applicationWindow().pickSample(rowHeader.sampler, -1)
    }
    readonly property Kirigami.Action replaceSampleAction: Kirigami.Action {
        visible: rowHeader.sampler !== ""
        enabled: rowHeader.hasSample
        icon.name: "document-open"
        text: i18nc("@action:inmenu pick a file to play in place of the sample the row shows", "Replace Sample…")
        onTriggered: applicationWindow().pickSample(rowHeader.sampler, rowHeader.choice)
    }
    readonly property Kirigami.Action removeSampleAction: Kirigami.Action {
        visible: rowHeader.sampler !== ""
        enabled: rowHeader.hasSample
        icon.name: "edit-delete-remove"
        text: i18nc("@action:inmenu take the sample the row shows off the sampler's list", "Remove Sample")
        onTriggered: {
            Tracks.removeSample(rowHeader.sampler, rowHeader.choice);
            rowHeader.readValue();
        }
    }
    readonly property Kirigami.Action removeAction: Kirigami.Action {
        visible: rowHeader.isEffect || rowHeader.isSend
        icon.name: "edit-delete-remove"
        text: rowHeader.isEffect
            ? i18nc("@action %1 is an effect's name", "Remove %1", rowHeader.name)
            : i18nc("@action %1 is a bus", "Remove Send to %1", rowHeader.info?.detail ?? "")
        onTriggered: {
            if (rowHeader.isEffect) {
                Mixer.removeInsert(rowHeader.strip, rowHeader.item);
            } else {
                Mixer.removeSend(rowHeader.strip, rowHeader.item);
            }
            rowHeader.edited();
        }
    }

    // An effect moves among its track's effects: by these in its menu, or
    // dragged by its handle onto another effect, whose place it takes.
    // Where it can go is the row's to say (`earlier`, `later`), and the
    // move is `Tracks`'.
    readonly property Kirigami.Action moveUpAction: Kirigami.Action {
        visible: rowHeader.isEffect
        enabled: rowHeader.info ? rowHeader.info.earlier : false
        icon.name: "go-up"
        text: i18nc("@action:inmenu move an effect one place earlier in its chain", "Move Effect Up")
        onTriggered: {
            Tracks.moveEffect(rowHeader.device, -1);
            rowHeader.edited();
        }
    }
    readonly property Kirigami.Action moveDownAction: Kirigami.Action {
        visible: rowHeader.isEffect
        enabled: rowHeader.info ? rowHeader.info.later : false
        icon.name: "go-down"
        text: i18nc("@action:inmenu move an effect one place later in its chain", "Move Effect Down")
        onTriggered: {
            Tracks.moveEffect(rowHeader.device, 1);
            rowHeader.edited();
        }
    }
    // An effect being dragged would land here (set by the one dragged).
    property bool dropHere: false
    // The effect heading among this row's neighbours that the point (x, y)
    // of their parent is on; null anywhere else, which is where a drag is
    // dropped to move nothing.
    function effectAt(x: real, y: real): Item {
        if (x < 0 || x >= parent.width) {
            return null;
        }
        for (const row of parent.children) {
            if (row.isEffect === true && row.visible && y >= row.y && y < row.y + row.height) {
                return row;
            }
        }
        return null;
    }
    readonly property alias dragHandle: dragHandle
    readonly property alias effectDrag: effectDrag

    // After an edit through the Mixer: the rows show it at once, not on
    // the next beat, as after an edit in the track header.
    function edited(): void {
        Project.sync();
    }

    function readStrip(): void {
        canSend = kind === Automation.SendsGroup && (Mixer.get(strip).sendChoices ?? []).length > 0;
    }
    onKindChanged: readStrip()
    onStripChanged: readStrip()
    // The Mixer follows the project while the arrange view shows (see
    // ArrangePage), so a bus that comes or goes shows here.
    Connections {
        target: Mixer
        enabled: rowHeader.kind === Automation.SendsGroup
        function onModelReset() { rowHeader.readStrip(); }
        function onDataChanged() { rowHeader.readStrip(); }
    }

    // The control as it is now: its value in its unit, and whether its
    // lane's points set it as it plays.
    property real value: 0
    // The instrument button and the options' box, for the self test.
    readonly property alias instrumentButton: instrumentButton
    readonly property alias choiceBox: choiceBox
    readonly property alias addSampleButton: addSampleButton
    readonly property alias toggleSwitch: toggleSwitch
    readonly property alias numberBox: numberBox
    readonly property alias clearButton: clearButton
    readonly property alias laneEye: laneEye
    readonly property alias deviceSwitch: deviceSwitch
    readonly property alias troubleButton: troubleButton
    readonly property alias summaryLabel: summaryLabel
    // Which of its choices an option parameter is at; -1 for other controls.
    property int choice: -1
    property bool following: false
    // False for a parameter nothing describes (its plugin is not loaded):
    // there is no scale to move it along.
    property bool editable: true
    // The header may move the control now: no lane that plays decides it.
    property bool movable: true
    // How a device parameter's value is worded (see ValueText.param).
    readonly property string paramControl: info ? info.control : ""
    readonly property string paramUnit: info ? info.unit : ""
    readonly property var paramChoices: info ? info.choices : []
    // Whether a lane may automate the control (a plugin may refuse).
    readonly property bool automatable: info ? info.automatable : true
    // The control can be put back to its default, and what that is (see
    // `Automation.rowControl`).
    property bool canReset: false
    property real paramDefault: 0
    // A toggle parameter is a switch.
    readonly property bool isToggle: isControl && paramControl === "toggle"
    // A whole-number parameter is a spin box, and a stepped one's slider
    // stops at each of its values.
    readonly property bool isInteger: isControl && paramControl === "integer"
    readonly property bool hasSlider: isControl && !isChoice && !isToggle && !isInteger
    readonly property int stepCount: info ? info.stepCount : 0
    readonly property real minimum: info ? info.minimum : 0
    readonly property real maximum: info ? info.maximum : 1
    // A heading whose plugin is still loading.
    readonly property bool loading: status === "loading"
    // A sampler's Sample row: the sampler's ID, empty for other rows. Its
    // options are the samples the sampler lists, by their files' names.
    readonly property string sampler: info ? info.sampler : ""
    // The sample the row shows is not where the project says it is.
    readonly property bool sampleMissing: sampler !== "" && (info?.sampleMissing ?? []).includes(choice)
    // An option parameter is chosen from a list, not slid along.
    readonly property bool isChoice: isControl && (paramControl === "choice" && paramChoices.length > 0
                                                   || paramControl === "named")

    function readValue(): void {
        if (!isControl) {
            return;
        }
        const control = Automation.rowControl(trackId, index);
        value = control.value;
        choice = control.choice;
        following = control.following;
        editable = control.editable;
        movable = control.movable;
        canReset = control.resets;
        paramDefault = control.default;
        if (!slider.pressed) {
            slider.value = control.position;
        }
    }

    onInfoChanged: readValue()
    onTrackIdChanged: readValue()
    onIndexChanged: readValue()
    Component.onCompleted: readValue()

    // An edit or an undo can move the control without changing `info`.
    Connections {
        target: UiClock
        function onRevised() { rowHeader.readValue(); }
    }

    // A playing lane moves its control.
    Connections {
        target: UiClock
        enabled: rowHeader.following && Transport.playing && rowHeader.visible
        function onTicked() { rowHeader.readValue(); }
    }
    // So does moving the playhead while stopped.
    Connections {
        target: Transport
        enabled: rowHeader.following && !Transport.playing
        function onPositionTextChanged() {
            rowHeader.readValue();
        }
        function onTimeTextChanged() {
            rowHeader.readValue();
        }
    }

    // The value with its unit, for the tooltip and screen readers.
    readonly property string valueText: wording(value)
    // A value of the row's control in words.
    function wording(v: real): string {
        switch (kind) {
        case Automation.VolumeLane:
        case Automation.SendLane:
            return ValueText.level(v);
        case Automation.PanLane:
            return ValueText.pan(v);
        case Automation.DeviceParamLane:
            return ValueText.param(v, paramControl, paramUnit, paramChoices);
        }
        return "";
    }

    // Closes the row's menus, if open.
    function dismiss(): void {
        instrumentButton.dismiss();
        rowMenu.dismiss();
        troubleMenu.dismiss();
        effectMenu.dismiss();
        sendMenu.dismiss();
    }

    // Like the timeline's rows under a track: a shade off the background.
    color: Kirigami.ColorUtils.tintWithAlpha(Kirigami.Theme.backgroundColor, Kirigami.Theme.textColor, 0.04)

    RowName {
        id: rowName
    }

    RowLayout {
        anchors.fill: parent
        // Past the track's colour and expand button, and a step further
        // in for each group the row is inside.
        anchors.leftMargin: Kirigami.Units.gridUnit * (1 + rowHeader.depth)
        anchors.rightMargin: Kirigami.Units.smallSpacing
        spacing: Kirigami.Units.smallSpacing

        // An effect's handle, like a track's: dragged onto another effect
        // of the track, the effect takes that one's place. Nothing moves
        // until the finger or button lets go there; let go anywhere else,
        // or taken away by something else, the drag moves nothing.
        Kirigami.Icon {
            id: dragHandle
            visible: rowHeader.isEffect
            Layout.preferredWidth: Kirigami.Units.iconSizes.small
            Layout.preferredHeight: Kirigami.Units.iconSizes.small
            Layout.alignment: Qt.AlignVCenter
            source: "handle-sort"
            isMask: true
            color: Kirigami.Theme.textColor
            opacity: handleHover.hovered || effectDrag.active ? 1 : 0.5
            Accessible.name: i18nc("@info:accessible", "Drag to move the effect")

            HoverHandler {
                id: handleHover
                cursorShape: effectDrag.active ? Qt.ClosedHandCursor : Qt.OpenHandCursor
            }
            DragHandler {
                id: effectDrag

                // The other effect's heading the drag is over.
                property Item over: null
                function mark(header: Item): void {
                    if (over) {
                        over.dropHere = false;
                    }
                    over = header === rowHeader ? null : header;
                    if (over) {
                        over.dropHere = true;
                    }
                }

                target: null
                xAxis.enabled: false
                // Keep the drag from the list's touch scrolling, which
                // would otherwise take it over once the finger moves.
                grabPermissions: PointerHandler.CanTakeOverFromAnything | PointerHandler.ApprovesTakeOverByNone
                onCentroidChanged: {
                    if (active) {
                        const at = dragHandle.mapToItem(rowHeader.parent, centroid.position);
                        mark(rowHeader.effectAt(at.x, at.y));
                    }
                }
                // The drop is the grab given back by the finger or button
                // that held it. A grab that is taken away says so here
                // too, and only here in time: `active` is already false
                // when `canceled` comes.
                onGrabChanged: (transition, point) => {
                    const onto = over;
                    if (transition === PointerDevice.UngrabExclusive || transition === PointerDevice.CancelGrabExclusive) {
                        mark(null);
                    }
                    // The rows may have been remade under the drag: the
                    // devices are named by what the two rows are now, and
                    // `Tracks` moves nothing unless both are effects of
                    // one track.
                    if (transition === PointerDevice.UngrabExclusive && onto && onto.isEffect === true) {
                        Tracks.moveEffectOnto(rowHeader.device, onto.device);
                        rowHeader.edited();
                    }
                }
            }
        }

        // A group's heading: opens and closes it. A plain button, drawn
        // here like a list item (arrow and name from the left); a
        // ToolButton would centre them.
        QQC2.AbstractButton {
            id: heading
            visible: rowHeader.isGroup
            Layout.fillWidth: true
            Layout.fillHeight: true
            text: rowHeader.name
            onClicked: Automation.setRowOpen(rowHeader.trackId, rowHeader.index, !rowHeader.open)
            Accessible.name: rowHeader.name
            Accessible.description: rowHeader.open
                ? i18nc("@info:whatsthis a group of controls", "Open. Closing it leaves only the automated controls in view.")
                : i18nc("@info:whatsthis a group of controls", "Closed. Only the automated controls show.")
            QQC2.ToolTip.text: rowHeader.open
                ? i18nc("@info:tooltip", "Close: keep only the automated controls in view")
                : i18nc("@info:tooltip", "Open: show every control")
            QQC2.ToolTip.visible: hovered
            QQC2.ToolTip.delay: Kirigami.Units.toolTipDelay
            background: Rectangle {
                color: Kirigami.Theme.hoverColor
                opacity: heading.down ? 0.3 : heading.hovered || heading.visualFocus ? 0.15 : 0
                radius: Kirigami.Units.cornerRadius
            }
            contentItem: RowLayout {
                spacing: Kirigami.Units.smallSpacing
                Kirigami.Icon {
                    Layout.preferredWidth: Kirigami.Units.iconSizes.small
                    Layout.preferredHeight: Kirigami.Units.iconSizes.small
                    Layout.alignment: Qt.AlignVCenter
                    source: rowHeader.open ? "arrow-down" : "arrow-right"
                }
                QQC2.Label {
                    Layout.fillWidth: true
                    Layout.alignment: Qt.AlignVCenter
                    text: rowHeader.name
                    elide: Text.ElideRight
                    font: Kirigami.Theme.smallFont
                }
                // How many effects there are and are on, or how many sends.
                QQC2.Label {
                    id: summaryLabel
                    visible: text !== ""
                    Layout.alignment: Qt.AlignVCenter
                    text: rowHeader.summary
                    font: Kirigami.Theme.smallFont
                    opacity: 0.6
                }
            }
        }

        // The instrument under the Instrument heading, and a menu of the
        // ones to change it to.
        InstrumentButton {
            id: instrumentButton
            visible: rowHeader.kind === Automation.InstrumentGroup
            Layout.alignment: Qt.AlignVCenter
            Layout.maximumWidth: Kirigami.Units.gridUnit * 9
            instrument: rowHeader.instrument
            currentChoice: rowHeader.instrumentChoice
            onChosen: (choice, revision) => Tracks.setInstrument(rowHeader.track, choice, revision)
            onBrowseRequested: applicationWindow().browseInstrumentPlugins(Mixer.get(rowHeader.strip).stripId)
            onSettingsRequested: DevicePanel.open(Tracks.instrumentDevice(rowHeader.track))
        }

        // The plugin loads on another thread, a moment after its device
        // is added or its project opens; its parameters come with it.
        QQC2.BusyIndicator {
            visible: rowHeader.loading
            running: visible
            Layout.alignment: Qt.AlignVCenter
            Layout.preferredWidth: Kirigami.Units.iconSizes.small
            Layout.preferredHeight: Kirigami.Units.iconSizes.small
            QQC2.ToolTip.text: i18nc("@info:tooltip", "The plugin is loading")
            QQC2.ToolTip.visible: hovered
            QQC2.ToolTip.delay: Kirigami.Units.toolTipDelay
        }

        // What is wrong with the device's plugin: the icon says it on
        // hover, and opens a menu with what can be done.
        QQC2.ToolButton {
            id: troubleButton
            visible: rowHeader.isGroup && rowHeader.trouble !== ""
            Layout.alignment: Qt.AlignVCenter
            icon.name: "dialog-" + PluginStatusText.severity(rowHeader.status)
            display: QQC2.AbstractButton.IconOnly
            text: rowHeader.trouble
            onClicked: troubleMenu.popup(troubleButton, 0, troubleButton.height)
            QQC2.ToolTip.text: text
            QQC2.ToolTip.visible: hovered
            QQC2.ToolTip.delay: Kirigami.Units.toolTipDelay
        }

        // Off bypasses the device: audio goes around it.
        QQC2.Switch {
            id: deviceSwitch
            visible: rowHeader.isGroup && rowHeader.device !== ""
            Layout.alignment: Qt.AlignVCenter
            checked: rowHeader.switchedOn
            onToggled: {
                Tracks.setDeviceEnabled(rowHeader.device, checked);
                checked = Qt.binding(() => rowHeader.switchedOn);
            }
            Accessible.name: i18nc("@option:check %1 is a device", "%1 on", rowHeader.name)
            QQC2.ToolTip.text: rowHeader.switchedOn
                ? i18nc("@info:tooltip", "On. Switch off to bypass it.")
                : i18nc("@info:tooltip", "Bypassed: audio goes around it")
            QQC2.ToolTip.visible: hovered
            QQC2.ToolTip.delay: Kirigami.Units.toolTipDelay
        }

        // A heading's actions, as buttons. (A send's are in its menu: the
        // control's row has no room for them.)
        QQC2.ToolButton {
            id: addButton
            action: rowHeader.addAction
            visible: action.visible
            Layout.alignment: Qt.AlignVCenter
            display: QQC2.AbstractButton.IconOnly
            QQC2.ToolTip.text: text
            QQC2.ToolTip.visible: hovered
            QQC2.ToolTip.delay: Kirigami.Units.toolTipDelay
        }
        Repeater {
            model: [rowHeader.windowAction, rowHeader.removeAction]
            delegate: QQC2.ToolButton {
                required property Kirigami.Action modelData
                action: modelData
                visible: modelData.visible && rowHeader.isGroup
                Layout.alignment: Qt.AlignVCenter
                display: QQC2.AbstractButton.IconOnly
                QQC2.ToolTip.text: text
                QQC2.ToolTip.visible: hovered
                QQC2.ToolTip.delay: Kirigami.Units.toolTipDelay
            }
        }

        QQC2.Label {
            visible: rowHeader.isControl
            Layout.fillWidth: true
            Layout.alignment: Qt.AlignVCenter
            text: rowHeader.name
            elide: Text.ElideRight
            font: Kirigami.Theme.smallFont
            opacity: rowHeader.mode === Automation.LaneOff ? 0.6 : 1
        }

        // Why the control and its lane can't be edited, in the words the
        // timeline uses when an edit there is refused. Made only for a
        // locked row. A tap or press shows it too, for touch.
        Loader {
            active: rowHeader.isControl && !rowHeader.editable
            visible: active
            Layout.alignment: Qt.AlignVCenter
            sourceComponent: Kirigami.Icon {
                implicitWidth: Kirigami.Units.iconSizes.small
                implicitHeight: Kirigami.Units.iconSizes.small
                source: "emblem-locked"
                readonly property string why: messageText.reason({ reason: Project.LaneNotDescribed })
                ProjectMessageText {
                    id: messageText
                }
                HoverHandler { id: lockedHover }
                TapHandler { id: lockedTap }
                QQC2.ToolTip.text: why
                QQC2.ToolTip.visible: lockedHover.hovered || lockedTap.pressed
                QQC2.ToolTip.delay: lockedTap.pressed ? 0 : Kirigami.Units.toolTipDelay
                Accessible.role: Accessible.StaticText
                Accessible.name: why
            }
        }

        // The control itself, like the fader, pan knob or parameter
        // slider elsewhere. It follows its lane while the lane plays.
        QQC2.Slider {
            id: slider
            visible: rowHeader.hasSlider
            stepSize: rowHeader.stepCount > 0 ? 1 / rowHeader.stepCount : 0
            snapMode: rowHeader.stepCount > 0 ? QQC2.Slider.SnapAlways : QQC2.Slider.NoSnap
            Layout.preferredWidth: Kirigami.Units.gridUnit * 4.5
            Layout.alignment: Qt.AlignVCenter
            from: 0
            to: 1
            enabled: rowHeader.movable
            // A press and its release are one gesture, and one undo step;
            // a key press is a gesture of its own.
            function move(): void {
                Automation.setRowPosition(rowHeader.trackId, rowHeader.index, value);
                rowHeader.value = Automation.rowControl(rowHeader.trackId, rowHeader.index).value;
            }
            onMoved: {
                if (pressed) {
                    move();
                    return;
                }
                Automation.beginRowControl(rowHeader.trackId, rowHeader.index);
                move();
                Automation.endRowControl(rowHeader.trackId, rowHeader.index);
            }
            onPressedChanged: {
                if (pressed) {
                    Automation.beginRowControl(rowHeader.trackId, rowHeader.index);
                } else {
                    Automation.endRowControl(rowHeader.trackId, rowHeader.index);
                }
            }
            Accessible.name: rowHeader.name
            Accessible.description: rowHeader.valueText
            // Disabled controls get no hover, so only while it can move.
            QQC2.ToolTip.text: rowHeader.valueText
            QQC2.ToolTip.visible: hovered || pressed
            QQC2.ToolTip.delay: pressed ? 0 : Kirigami.Units.toolTipDelay
        }

        // The value in words and its unit, as the device panel words it,
        // beside the slider.
        QQC2.Label {
            visible: rowHeader.hasSlider
            Layout.alignment: Qt.AlignVCenter
            Layout.preferredWidth: Kirigami.Units.gridUnit * 3
            horizontalAlignment: Text.AlignRight
            text: rowHeader.valueText
            elide: Text.ElideRight
            font: Kirigami.Theme.smallFont
            opacity: rowHeader.mode === Automation.LaneOff ? 0.6 : 1
        }

        // A whole-number parameter, each change one undo step.
        QQC2.SpinBox {
            id: numberBox
            visible: rowHeader.isInteger
            enabled: rowHeader.movable
            Layout.alignment: Qt.AlignVCenter
            Layout.preferredWidth: Kirigami.Units.gridUnit * 7.5
            font: Kirigami.Theme.smallFont
            from: Math.round(rowHeader.minimum)
            to: Math.round(rowHeader.maximum)
            value: Math.round(rowHeader.value)
            editable: true
            onValueModified: {
                Automation.setRowValue(rowHeader.trackId, rowHeader.index, value);
                rowHeader.readValue();
                // Keep following the control, as it may refuse the change.
                value = Qt.binding(() => Math.round(rowHeader.value));
            }
            Accessible.name: rowHeader.name
        }

        // A toggle parameter: a switch, on or off, as one undo step.
        QQC2.Switch {
            id: toggleSwitch
            visible: rowHeader.isToggle
            enabled: rowHeader.movable
            Layout.alignment: Qt.AlignVCenter
            Layout.fillWidth: true
            checked: rowHeader.value >= 0.5
            text: rowHeader.valueText
            font: Kirigami.Theme.smallFont
            onToggled: {
                Automation.setRowValue(rowHeader.trackId, rowHeader.index, checked ? 1 : 0);
                rowHeader.readValue();
                // Keep following the control, as it may refuse the change.
                checked = Qt.binding(() => rowHeader.value >= 0.5);
            }
            Accessible.name: rowHeader.name
        }

        // Notes that play this sample are silent: it is not where the
        // project says. A tap or press shows it too, for touch.
        Loader {
            active: rowHeader.sampleMissing
            visible: active
            Layout.alignment: Qt.AlignVCenter
            sourceComponent: Kirigami.Icon {
                implicitWidth: Kirigami.Units.iconSizes.small
                implicitHeight: Kirigami.Units.iconSizes.small
                source: "dialog-warning"
                readonly property string why: i18nc("@info:tooltip", "This sample cannot be found, so notes that play it are silent. Replace it, or choose Find Missing Audio Files from the menu.")
                HoverHandler { id: missingHover }
                TapHandler { id: missingTap }
                QQC2.ToolTip.text: why
                QQC2.ToolTip.visible: missingHover.hovered || missingTap.pressed
                QQC2.ToolTip.delay: missingTap.pressed ? 0 : Kirigami.Units.toolTipDelay
                Accessible.role: Accessible.StaticText
                Accessible.name: why
            }
        }

        // An option parameter: its choices, by name. Choosing one is one
        // undo step. A sampler's samples are its options, by file name.
        QQC2.ComboBox {
            id: choiceBox
            visible: rowHeader.isChoice
            enabled: rowHeader.movable && count > 0
            Layout.alignment: Qt.AlignVCenter
            Layout.preferredWidth: Kirigami.Units.gridUnit * 7.5
            font: Kirigami.Theme.smallFont
            model: ValueText.labels(rowHeader.paramControl, rowHeader.paramChoices)
            currentIndex: rowHeader.choice
            // A new model puts the box back on its first entry: a
            // sampler's list changes while its choice may stay.
            onModelChanged: currentIndex = Qt.binding(() => rowHeader.choice)
            displayText: rowHeader.sampler !== "" && count === 0
                ? i18nc("@item:inlistbox a sampler without a sample", "No Sample") : currentText
            onActivated: (i) => {
                Automation.chooseRowOption(rowHeader.trackId, rowHeader.index, i);
                rowHeader.readValue();
                // Keep following the control, as it may refuse the choice.
                currentIndex = Qt.binding(() => rowHeader.choice);
            }
            Accessible.name: rowHeader.name
            Accessible.description: rowHeader.valueText
        }
        // A sampler takes files: this adds one to its list; the row's
        // menu also replaces and removes the sample the row shows.
        QQC2.ToolButton {
            id: addSampleButton
            visible: rowHeader.sampler !== ""
            Layout.alignment: Qt.AlignVCenter
            action: rowHeader.addSampleAction
            display: QQC2.AbstractButton.IconOnly
            QQC2.ToolTip.text: text
            QQC2.ToolTip.visible: hovered
            QQC2.ToolTip.delay: Kirigami.Units.toolTipDelay
        }

        // Whether the row's lane shows under the notes of the note editor,
        // where each lane takes a row of its own; kept out, it plays all
        // the same. On the controls of a track that holds notes; without a
        // lane it keeps its place, so the controls stay in line.
        QQC2.ToolButton {
            id: laneEye
            readonly property bool shown: rowHeader.laneShown
            visible: rowHeader.underNotes
            enabled: rowHeader.lane >= 0
            opacity: enabled ? 1 : 0
            Layout.alignment: Qt.AlignVCenter
            icon.name: shown ? "view-visible" : "view-hidden"
            display: QQC2.AbstractButton.IconOnly
            text: shown ? i18nc("@action:button keep an automation lane out of the rows under the notes", "Hide Under Notes")
                        : i18nc("@action:button give an automation lane its row under the notes again", "Show Under Notes")
            onClicked: Automation.setRowShown(rowHeader.trackId, rowHeader.index, !shown)
            QQC2.ToolTip.text: text
            QQC2.ToolTip.visible: hovered
            QQC2.ToolTip.delay: Kirigami.Units.toolTipDelay
        }

        // A parameter its plugin lets no host automate has no mode to
        // choose, unless a lane from an older project automates it: that
        // one can still be switched off. The box keeps its place, so the
        // controls stay in line.
        QQC2.ComboBox {
            visible: rowHeader.isControl
            enabled: rowHeader.automatable || rowHeader.lane >= 0
            opacity: enabled ? 1 : 0
            Accessible.ignored: !enabled
            Layout.alignment: Qt.AlignVCenter
            Layout.maximumWidth: Kirigami.Units.gridUnit * 4.5
            flat: true
            font: Kirigami.Theme.smallFont
            // The modes in the order the list shows them.
            readonly property list<int> modes: [Automation.LaneOff, Automation.LaneRead, Automation.LaneWrite]
            model: [
                i18nc("@item:inlistbox automation lane mode", "Off"),
                i18nc("@item:inlistbox automation lane mode", "Read"),
                i18nc("@item:inlistbox automation lane mode", "Write")
            ]
            currentIndex: modes.indexOf(rowHeader.mode)
            onActivated: (i) => {
                Automation.setRowMode(rowHeader.trackId, rowHeader.index, modes[i]);
                // Choosing Off without a lane changes nothing: show that.
                currentIndex = Qt.binding(() => modes.indexOf(rowHeader.mode));
            }
            Accessible.name: i18nc("@label:listbox", "Automation mode")
            QQC2.ToolTip.text: i18nc("@info:tooltip", "Off: the control keeps its own setting. Read: its automation plays. Write: it plays, and moving the control while playing records over it.")
            QQC2.ToolTip.visible: hovered
            QQC2.ToolTip.delay: Kirigami.Units.toolTipDelay
        }

        // With a lane, removes it; without one, puts the control back to
        // its default. Keeps its place when neither applies, so the
        // controls stay in line.
        QQC2.ToolButton {
            id: clearButton
            readonly property bool removes: rowHeader.lane >= 0
            // When this button last removed a lane: it then turns into
            // Reset under the pointer, which the second click of a
            // double-click must not press.
            property real removedAt: 0
            visible: rowHeader.isControl
            enabled: removes || rowHeader.canReset
            opacity: enabled ? 1 : 0
            Layout.alignment: Qt.AlignVCenter
            icon.name: removes ? "list-remove" : "edit-reset"
            display: QQC2.AbstractButton.IconOnly
            text: removes ? i18nc("@action:button", "Remove Automation")
                          : i18nc("@action:button put a control back to its default value", "Reset to Default")
            onClicked: {
                if (removes) {
                    removedAt = Date.now();
                    Automation.removeLane(rowHeader.trackId, rowHeader.lane);
                } else if (Date.now() - removedAt > Qt.styleHints.mouseDoubleClickInterval) {
                    Automation.resetRow(rowHeader.trackId, rowHeader.index);
                    rowHeader.readValue();
                }
            }
            Accessible.ignored: !enabled
            QQC2.ToolTip.text: removes ? text
                : i18nc("@info:tooltip %1 is a value", "Reset to %1", rowHeader.wording(rowHeader.paramDefault))
            QQC2.ToolTip.visible: hovered
            QQC2.ToolTip.delay: Kirigami.Units.toolTipDelay
        }
    }

    Kirigami.Separator {
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.bottom: parent.bottom
        opacity: 0.5
    }

    LazyMenu {
        id: troubleMenu
        menu: QQC2.Menu {
            width: Kirigami.Units.gridUnit * 18
            QQC2.Label {
                width: parent ? parent.width : implicitWidth
                padding: Kirigami.Units.smallSpacing
                wrapMode: Text.Wrap
                text: rowHeader.trouble
            }
            QQC2.MenuItem {
                visible: rowHeader.status === "crashed"
                height: visible ? implicitHeight : 0
                icon.name: "view-refresh"
                text: i18nc("@action:button restart a crashed plugin", "Reload Plugin")
                onTriggered: Tracks.reloadPlugin(rowHeader.device)
            }
        }
    }
    LazyMenu {
        id: effectMenu
        menu: AddEffectMenu {
            row: rowHeader.strip
            onClosed: rowHeader.edited()
        }
    }
    LazyMenu {
        id: sendMenu
        menu: AddSendMenu {
            row: rowHeader.strip
            choices: Mixer.get(rowHeader.strip).sendChoices ?? []
            onClosed: rowHeader.edited()
        }
    }

    LazyMenu {
        id: rowMenu
        menu: QQC2.Menu {
            id: contextMenu
            // The strip as the menu opened.
            readonly property var stripInfo: Mixer.get(rowHeader.strip)
            QQC2.MenuItem {
                visible: rowHeader.isGroup
                height: visible ? implicitHeight : 0
                text: rowHeader.open ? i18nc("@action:inmenu a group of controls", "Close") : i18nc("@action:inmenu a group of controls", "Open")
                icon.name: rowHeader.open ? "arrow-right" : "arrow-down"
                onTriggered: Automation.setRowOpen(rowHeader.trackId, rowHeader.index, !rowHeader.open)
            }
            QQC2.MenuItem {
                visible: rowHeader.isControl
                height: visible ? implicitHeight : 0
                enabled: rowHeader.lane >= 0
                text: i18nc("@action:inmenu", "Remove Automation")
                icon.name: "list-remove"
                onTriggered: Automation.removeLane(rowHeader.trackId, rowHeader.lane)
            }
            Repeater {
                model: [rowHeader.addSampleAction, rowHeader.replaceSampleAction, rowHeader.removeSampleAction,
                        rowHeader.addAction, rowHeader.windowAction, rowHeader.settingsAction,
                        rowHeader.moveUpAction, rowHeader.moveDownAction, rowHeader.removeAction]
                delegate: QQC2.MenuItem {
                    required property Kirigami.Action modelData
                    action: modelData
                    visible: modelData.visible
                    height: visible ? implicitHeight : 0
                }
            }
            // A send taps the track before or after its fader.
            QQC2.MenuItem {
                visible: rowHeader.isSend
                height: visible ? implicitHeight : 0
                checkable: true
                checked: (contextMenu.stripInfo.sendPreFader ?? [])[rowHeader.item] === true
                text: i18nc("@action:inmenu a send taken before the fader", "Pre-Fader")
                onTriggered: {
                    Mixer.setSendPreFader(rowHeader.strip, rowHeader.item, checked);
                    rowHeader.edited();
                }
            }
            QQC2.MenuItem {
                text: i18nc("@action:inmenu", "Hide Controls")
                icon.name: "arrow-right"
                onTriggered: Automation.setExpanded(rowHeader.trackId, false)
            }
        }
    }

    // Where a dragged effect would land: over the row's controls.
    Rectangle {
        anchors.fill: parent
        z: 1
        visible: rowHeader.dropHere
        color: "transparent"
        border.color: Kirigami.Theme.highlightColor
        border.width: 2
    }

    TapHandler {
        acceptedButtons: Qt.RightButton
        onTapped: rowMenu.popup()
    }
    // Touch screens have no right button: hold a finger instead.
    TapHandler {
        acceptedDevices: PointerDevice.TouchScreen
        // Under the finger: a touch doesn't move the mouse cursor.
        onLongPressed: rowMenu.popup(parent, point.position.x, point.position.y)
    }
}
