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
// header, in the timeline; clicking there starts one.
//
// Headings and sends also do what the track's channel strip does with
// them, through the Mixer: Effects adds an effect and Sends a send, an
// effect or the instrument shows its settings, and an effect or a send
// can be removed.
Rectangle {
    id: rowHeader

    property int track: -1
    // The track's strip among the Mixer's rows (the `strip` role of
    // Tracks), for the Mixer's actions on it.
    property int strip: -1
    // The row among the track's rows.
    property int index: -1
    // The row as one entry of the track's `rows` role (see Tracks).
    property var info: null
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
    // An Automation.LaneMode.
    readonly property int mode: info ? info.mode : Automation.LaneRead
    // An effect heading's insert, or a send level's send, on the strip;
    // -1 for other rows.
    readonly property int item: info ? info.item : -1
    readonly property bool isSend: kind === Automation.SendLane && item >= 0
    readonly property bool isEffect: kind === Automation.DeviceGroup && item >= 0
    // Whether the strip has a bus left to send to (a Sends heading only).
    property bool canSend: false

    // An effect being dragged would land here (set by the one dragged).
    property bool dropHere: false
    // The effect heading among this row's neighbours that a drop at `y`,
    // in their parent, lands on: the last to start above it.
    function effectAt(y: real): RowHeader {
        let found = null;
        for (const row of parent.children) {
            const header = row as RowHeader;
            if (header && header.visible && header.isEffect && header.track === track
                    && (found === null || header.y <= y)) {
                found = header;
            }
        }
        return found;
    }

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
    // The device an Instrument or effect heading stands for; empty for
    // other rows.
    readonly property string device: info ? info.device : ""
    readonly property bool switchedOn: info ? info.enabled : true
    // Why the device's plugin doesn't play, or may drop out; empty when
    // all is well. Loading has its own spinner.
    readonly property string status: info ? info.status : ""
    readonly property string trouble: {
        switch (status) {
        case "crashed":
            return i18nc("@info", "The plugin stopped working and is bypassed.");
        case "missing":
            return i18nc("@info", "The plugin isn't installed on this computer, so it is bypassed.");
        case "failed":
            return info.error
                ? i18nc("@info %1 is the plugin's own error message", "The plugin couldn't be loaded, so it is bypassed: %1", info.error)
                : i18nc("@info", "The plugin couldn't be loaded, so it is bypassed.");
        case "waiting":
            return i18nc("@info", "Kadence is still looking for the installed plugins. This one is bypassed until it is found.");
        case "unavailable":
            return i18nc("@info", "Plugins can't be loaded right now, so this one is bypassed.");
        case "running":
            return info.notRealtime
                ? i18nc("@info", "This plugin got no real-time priority, so its sound may drop out while the computer is busy. RealtimeKit (rtkit) grants it to a limited number of programs; allowing your user real-time priority, often by joining the realtime or audio group, lifts the limit.")
                : "";
        }
        return "";
    }
    readonly property Kirigami.Action windowAction: Kirigami.Action {
        visible: rowHeader.device !== "" && PluginEditors.revision >= 0 && PluginEditors.hasEditor(rowHeader.device)
        checkable: true
        checked: PluginEditors.revision >= 0 && PluginEditors.isOpen(rowHeader.device)
        icon.name: "window-new"
        text: i18nc("@action", "Show Plugin Window")
        onTriggered: {
            if (PluginEditors.isOpen(rowHeader.device)) {
                PluginEditors.close(rowHeader.device);
            } else {
                PluginEditors.show(rowHeader.device);
            }
            checked = Qt.binding(() => PluginEditors.revision >= 0 && PluginEditors.isOpen(rowHeader.device));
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

    // After an edit through the Mixer: the rows show it at once, not on
    // the next beat, as after an edit in the track header.
    function edited(): void {
        Project.tick();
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
    property bool following: false
    // Moving the control during playback records over its lane.
    property bool writes: false
    // False for a parameter nothing describes (its plugin is not loaded):
    // there is no scale to move it along.
    property bool editable: true
    // How a device parameter's value is worded (see ValueText.param).
    readonly property string paramControl: info ? info.control : ""
    readonly property string paramUnit: info ? info.unit : ""
    readonly property var paramChoices: info ? info.choices : []
    // An option parameter is chosen from a list, not slid along.
    // Whether a lane may automate the control (a plugin may refuse), and
    // what it is set to by default.
    readonly property bool automatable: info ? info.automatable : true
    readonly property real paramDefault: info ? info.default : 0
    // A control with no lane can be put back to its default.
    readonly property bool canReset: isControl && lane < 0
        && (kind === Automation.DeviceParamLane || kind === Automation.VolumeLane || kind === Automation.PanLane)
        && editable && Math.abs(value - paramDefault) > 1e-6
    // A toggle parameter is a switch.
    readonly property bool isToggle: isControl && paramControl === "toggle"
    // A whole-number parameter is a spin box, and a stepped one's slider
    // stops at each of its values.
    readonly property bool isInteger: isControl && paramControl === "integer"
    readonly property bool hasSlider: isControl && !isChoice && !isToggle && !isInteger && sampler === ""
    readonly property int stepCount: info ? info.stepCount : 0
    readonly property real minimum: info ? info.minimum : 0
    readonly property real maximum: info ? info.maximum : 1
    // A heading whose plugin is still loading.
    readonly property bool loading: info ? info.loading === true : false
    readonly property bool isChoice: isControl && paramControl === "choice" && paramChoices.length > 0
        && sampler === ""
    // A sampler's Sample row: its choices are the samples it lists, and
    // more files can be picked.
    readonly property string sampler: info ? info.sampler : ""

    function readValue(): void {
        if (!isControl) {
            return;
        }
        const control = Automation.rowControl(track, index);
        value = control.value;
        following = control.following;
        writes = control.writes;
        editable = control.editable;
        if (!slider.pressed) {
            slider.value = control.position;
        }
    }

    onInfoChanged: readValue()
    onTrackChanged: readValue()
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
    readonly property string valueText: {
        switch (kind) {
        case Automation.VolumeLane:
        case Automation.SendLane:
            return ValueText.level(value);
        case Automation.PanLane:
            return ValueText.pan(value);
        case Automation.DeviceParamLane:
            return ValueText.param(value, paramControl, paramUnit, paramChoices);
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

        // Drag an effect to another one's place in the chain.
        Kirigami.Icon {
            visible: rowHeader.isEffect
            Layout.alignment: Qt.AlignVCenter
            Layout.preferredWidth: Kirigami.Units.iconSizes.small
            Layout.preferredHeight: Kirigami.Units.iconSizes.small
            source: "handle-sort"
            Accessible.role: Accessible.Button
            Accessible.name: i18nc("@info %1 is an effect", "Drag to reorder %1", rowHeader.name)
            HoverHandler {
                cursorShape: effectDrag.active ? Qt.ClosedHandCursor : Qt.OpenHandCursor
            }
            DragHandler {
                id: effectDrag
                target: null
                // The list would otherwise scroll with the finger.
                grabPermissions: PointerHandler.CanTakeOverFromAnything
                property RowHeader over: null
                function mark(header: RowHeader): void {
                    if (over) {
                        over.dropHere = false;
                    }
                    over = header;
                    if (over && over !== rowHeader) {
                        over.dropHere = true;
                    }
                }
                onCentroidChanged: {
                    if (active) {
                        const at = parent.mapToItem(rowHeader.parent, centroid.position);
                        mark(rowHeader.effectAt(at.y));
                    }
                }
                onActiveChanged: {
                    if (active) {
                        return;
                    }
                    const to = over && over !== rowHeader ? over.item : -1;
                    mark(null);
                    if (to >= 0) {
                        Tracks.moveEffect(rowHeader.device, to);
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
            onClicked: Automation.setRowOpen(rowHeader.track, rowHeader.index, !rowHeader.open)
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
            icon.name: rowHeader.status === "crashed" || rowHeader.status === "failed" ? "dialog-error"
                : rowHeader.status === "waiting" ? "dialog-information" : "dialog-warning"
            display: QQC2.AbstractButton.IconOnly
            text: rowHeader.trouble
            onClicked: troubleMenu.popup(troubleButton, 0, troubleButton.height)
            QQC2.ToolTip.text: text
            QQC2.ToolTip.visible: hovered
            QQC2.ToolTip.delay: Kirigami.Units.toolTipDelay
        }

        // Off bypasses the device: audio goes around it.
        QQC2.Switch {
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
            enabled: rowHeader.editable && (!rowHeader.following || rowHeader.writes)
            // A press and its release are one gesture, and one undo step;
            // a key press is a gesture of its own.
            function move(): void {
                Automation.setRowPosition(rowHeader.track, rowHeader.index, value);
                rowHeader.value = Automation.rowControl(rowHeader.track, rowHeader.index).value;
            }
            onMoved: {
                if (pressed) {
                    move();
                    return;
                }
                Automation.beginRowControl(rowHeader.track, rowHeader.index);
                move();
                Automation.endRowControl(rowHeader.track, rowHeader.index);
            }
            onPressedChanged: {
                if (pressed) {
                    Automation.beginRowControl(rowHeader.track, rowHeader.index);
                } else {
                    Automation.endRowControl(rowHeader.track, rowHeader.index);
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
            visible: rowHeader.isInteger
            enabled: rowHeader.editable && (!rowHeader.following || rowHeader.writes)
            Layout.alignment: Qt.AlignVCenter
            Layout.preferredWidth: Kirigami.Units.gridUnit * 7.5
            font: Kirigami.Theme.smallFont
            from: Math.round(rowHeader.minimum)
            to: Math.round(rowHeader.maximum)
            value: Math.round(rowHeader.value)
            editable: true
            onValueModified: {
                const span = rowHeader.maximum - rowHeader.minimum;
                Automation.beginRowControl(rowHeader.track, rowHeader.index);
                Automation.setRowPosition(rowHeader.track, rowHeader.index,
                                          span > 0 ? (value - rowHeader.minimum) / span : 0);
                Automation.endRowControl(rowHeader.track, rowHeader.index);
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
            enabled: rowHeader.editable && (!rowHeader.following || rowHeader.writes)
            Layout.alignment: Qt.AlignVCenter
            Layout.fillWidth: true
            checked: rowHeader.value >= 0.5
            text: rowHeader.valueText
            font: Kirigami.Theme.smallFont
            onToggled: {
                Automation.beginRowControl(rowHeader.track, rowHeader.index);
                Automation.setRowPosition(rowHeader.track, rowHeader.index, checked ? 1 : 0);
                Automation.endRowControl(rowHeader.track, rowHeader.index);
                rowHeader.readValue();
                // Keep following the control, as it may refuse the change.
                checked = Qt.binding(() => rowHeader.value >= 0.5);
            }
            Accessible.name: rowHeader.name
        }

        Kirigami.Icon {
            visible: rowHeader.sampler !== "" && rowHeader.info.sampleMissing
            Layout.alignment: Qt.AlignVCenter
            Layout.preferredWidth: Kirigami.Units.iconSizes.small
            Layout.preferredHeight: Kirigami.Units.iconSizes.small
            source: "dialog-warning"
            HoverHandler { id: missingHover }
            readonly property string why: i18nc("@info", "The sample can't be found, so the sampler is silent. Load it again.")
            QQC2.ToolTip.text: why
            QQC2.ToolTip.visible: missingHover.hovered
            Accessible.role: Accessible.StaticText
            Accessible.name: why
        }

        // The sample a sampler plays. One it lists is a step on the
        // parameter's scale; any other file joins the list first.
        QQC2.ComboBox {
            id: sampleBox
            visible: rowHeader.sampler !== ""
            enabled: rowHeader.editable && (!rowHeader.following || rowHeader.writes)
            Layout.alignment: Qt.AlignVCenter
            Layout.preferredWidth: Kirigami.Units.gridUnit * 7.5
            font: Kirigami.Theme.smallFont
            // The files are read as the list opens; closed, it needs only
            // the sampler's own.
            property var files: []
            readonly property int listed: rowHeader.paramChoices.length
            readonly property int chosen: listed > 0 ? Math.min(Math.round(rowHeader.value), listed - 1) : -1
            model: (files.length > 0 ? files : rowHeader.paramChoices)
                .concat([i18nc("@item:inlistbox pick a sample file", "Load…")])
            currentIndex: chosen
            displayText: chosen >= 0 ? rowHeader.paramChoices[chosen] : i18nc("@item:inlistbox", "No sample")
            onPressedChanged: {
                if (pressed) {
                    files = Tracks.sampleOptions(rowHeader.sampler);
                    currentIndex = Qt.binding(() => chosen);
                }
            }
            onActivated: (i) => {
                if (i === count - 1) {
                    sampleDialog.active = true;
                } else if (i < listed) {
                    Automation.beginRowControl(rowHeader.track, rowHeader.index);
                    Automation.setRowPosition(rowHeader.track, rowHeader.index, i / Math.max(listed - 1, 1));
                    Automation.endRowControl(rowHeader.track, rowHeader.index);
                } else {
                    Tracks.chooseSample(rowHeader.sampler, i);
                }
                files = [];
                rowHeader.readValue();
                currentIndex = Qt.binding(() => chosen);
            }
            Accessible.name: rowHeader.name
            Accessible.description: displayText
        }
        Loader {
            id: sampleDialog
            active: false
            visible: false
            sourceComponent: AudioFileDialog {
                title: i18nc("@title:window", "Load Sample")
                onAccepted: {
                    Tracks.loadSample(rowHeader.sampler, selectedFile);
                    sampleDialog.active = false;
                }
                onRejected: sampleDialog.active = false
                Component.onCompleted: open()
            }
        }

        // An option parameter: its choices, by name. Choosing moves the
        // control to that step on its scale, as one undo step.
        QQC2.ComboBox {
            id: choiceBox
            visible: rowHeader.isChoice
            enabled: rowHeader.editable && (!rowHeader.following || rowHeader.writes)
            Layout.alignment: Qt.AlignVCenter
            Layout.preferredWidth: Kirigami.Units.gridUnit * 7.5
            font: Kirigami.Theme.smallFont
            model: rowHeader.paramChoices.map(c => DeviceNames.name(c))
            currentIndex: Math.round(rowHeader.value)
            onActivated: (i) => {
                const last = rowHeader.paramChoices.length - 1;
                Automation.beginRowControl(rowHeader.track, rowHeader.index);
                Automation.setRowPosition(rowHeader.track, rowHeader.index, last > 0 ? i / last : 0);
                Automation.endRowControl(rowHeader.track, rowHeader.index);
                rowHeader.readValue();
                // Keep following the control, as it may refuse the choice.
                currentIndex = Qt.binding(() => Math.round(rowHeader.value));
            }
            Accessible.name: rowHeader.name
            Accessible.description: rowHeader.valueText
        }

        QQC2.ComboBox {
            visible: rowHeader.isControl
            enabled: rowHeader.automatable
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
                Automation.setRowMode(rowHeader.track, rowHeader.index, modes[i]);
                // Choosing Off without a lane changes nothing: show that.
                currentIndex = Qt.binding(() => modes.indexOf(rowHeader.mode));
            }
            Accessible.name: i18nc("@label:listbox", "Automation mode")
            QQC2.ToolTip.text: i18nc("@info:tooltip", "Off: the control keeps its own setting. Read: its automation plays. Write: it plays, and moving the control while playing records over it.")
            QQC2.ToolTip.visible: hovered
            QQC2.ToolTip.delay: Kirigami.Units.toolTipDelay
        }

        // Whether the lane shows in the timelines; hidden, it still plays.
        // Keeps its place without a lane, so the controls stay in line.
        QQC2.ToolButton {
            readonly property bool shown: rowHeader.info ? rowHeader.info.shown : true
            visible: rowHeader.isControl
            enabled: rowHeader.lane >= 0
            opacity: enabled ? 1 : 0
            Layout.alignment: Qt.AlignVCenter
            icon.name: shown ? "view-visible" : "view-hidden"
            display: QQC2.AbstractButton.IconOnly
            text: shown ? i18nc("@action:button", "Hide Automation Lane")
                        : i18nc("@action:button", "Show Automation Lane")
            onClicked: Automation.setRowShown(rowHeader.track, rowHeader.index, !shown)
            Accessible.ignored: !enabled
            QQC2.ToolTip.text: text
            QQC2.ToolTip.visible: hovered
            QQC2.ToolTip.delay: Kirigami.Units.toolTipDelay
        }

        // With a lane, removes it; without one, puts the control back to
        // its default. Keeps its place when neither applies, so the
        // controls stay in line.
        QQC2.ToolButton {
            readonly property bool removes: rowHeader.lane >= 0
            visible: rowHeader.isControl
            enabled: removes || rowHeader.canReset
            opacity: enabled ? 1 : 0
            Layout.alignment: Qt.AlignVCenter
            icon.name: removes ? "list-remove" : "edit-undo"
            display: QQC2.AbstractButton.IconOnly
            text: removes ? i18nc("@action:button", "Remove Automation")
                          : i18nc("@action:button put a control back to its default value", "Reset to Default")
            onClicked: removes ? Automation.removeLane(rowHeader.track, rowHeader.lane)
                               : Automation.resetRow(rowHeader.track, rowHeader.index)
            Accessible.ignored: !enabled
            QQC2.ToolTip.text: removes ? text : i18nc("@info:tooltip %1 is a value", "Reset to %1",
                rowHeader.kind === Automation.VolumeLane ? ValueText.level(0)
                : rowHeader.kind === Automation.PanLane ? ValueText.pan(0)
                : ValueText.param(rowHeader.paramDefault, rowHeader.paramControl, rowHeader.paramUnit, rowHeader.paramChoices))
            QQC2.ToolTip.visible: hovered
            QQC2.ToolTip.delay: Kirigami.Units.toolTipDelay
        }
    }

    Rectangle {
        anchors.fill: parent
        visible: rowHeader.dropHere
        color: "transparent"
        border.color: Kirigami.Theme.highlightColor
        border.width: 2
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
                onTriggered: Automation.setRowOpen(rowHeader.track, rowHeader.index, !rowHeader.open)
            }
            QQC2.MenuItem {
                visible: rowHeader.isControl
                height: visible ? implicitHeight : 0
                enabled: rowHeader.lane >= 0
                text: i18nc("@action:inmenu", "Remove Automation")
                icon.name: "list-remove"
                onTriggered: Automation.removeLane(rowHeader.track, rowHeader.lane)
            }
            Repeater {
                model: [rowHeader.addAction, rowHeader.windowAction, rowHeader.removeAction]
                delegate: QQC2.MenuItem {
                    required property Kirigami.Action modelData
                    action: modelData
                    visible: modelData.visible
                    height: visible ? implicitHeight : 0
                }
            }
            // The same as dragging, for the keyboard.
            QQC2.MenuItem {
                visible: rowHeader.isEffect
                height: visible ? implicitHeight : 0
                enabled: rowHeader.item > 0
                text: i18nc("@action:inmenu", "Move Effect Up")
                icon.name: "go-up"
                onTriggered: {
                    Tracks.moveEffect(rowHeader.device, rowHeader.item - 1);
                    rowHeader.edited();
                }
            }
            QQC2.MenuItem {
                visible: rowHeader.isEffect
                height: visible ? implicitHeight : 0
                text: i18nc("@action:inmenu", "Move Effect Down")
                icon.name: "go-down"
                onTriggered: {
                    Tracks.moveEffect(rowHeader.device, rowHeader.item + 1);
                    rowHeader.edited();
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
                // The master's rows close from its own header.
                visible: rowHeader.track >= 0
                height: visible ? implicitHeight : 0
                text: i18nc("@action:inmenu", "Hide Controls")
                icon.name: "arrow-right"
                onTriggered: Automation.setExpanded(rowHeader.track, false)
            }
        }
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
