// SPDX-License-Identifier: MIT

import QtQuick
import QtQuick.Controls as QQC2
import org.kde.kirigami as Kirigami

import io.github.octodillo.daw

// Drives the app for `--smoke-test` and `--screenshot-dir`, then quits with
// 0 on success. Each step runs after the previous one has had time to render.
Item {
    id: test

    required property Kirigami.ApplicationWindow window

    property int step: 0
    property Item settingsPage
    property int failures: 0
    // Made by TestHelper.makeFilesTest().
    property string filesDir
    property var browser
    // Whether a plugin was picked in the browser, and the `stripId` of the
    // strip whose Add Effect menu opened it.
    property bool picked: false
    property string effectStrip
    // The sidebar's Go to Start and Go to End, between steps.
    property var transportKeys: ({})
    // Times steps have asked to be run again.
    property int waits: 0
    // The plugin the browser added, and the revision of the plugin
    // windows then.
    property string pickedDevice: ""
    property int editorsSeen: 0
    // The Edit strip's row before a track is put in front of it.
    property int stripRow: -1
    // A strip as the demo has it (see Mixer.get), to compare with later.
    property var demoStrip: ({})
    // What the export dialog reported last, and where it exported to.
    property var exportMessage: ({})
    // The clock's turns for showing a change, in the order they came
    // (what `Clock` emits; which object UiClock passes each on to is not
    // seen from here).
    property var turns: []
    Connections {
        target: Clock
        function onTracksTurn() { test.turns.push("tracks"); }
        function onTransportTurn() { test.turns.push("transport"); }
        function onArrangementTurn() { test.turns.push("arrangement"); }
        function onViewsTurn() { test.turns.push("views"); }
    }
    property url exportUrl

    EngineErrorText {
        id: engineError
    }

    Component {
        id: addEffectMenu
        AddEffectMenu {}
    }

    EditNames {
        id: editNames
    }

    ProjectMessageText {
        id: projectMessage
    }

    Connections {
        target: Exporter
        function onFinished(message: var): void {
            test.exportMessage = message;
        }
    }

    function check(ok: bool, what: string): void {
        if (!ok) {
            console.error("smoke test: FAILED:", what);
            failures += 1;
        }
    }

    // Saves the window titled `title` as <screenshotDir>/<name>.png, if
    // screenshots were asked for.
    // Adds an instrument track called `name` as the first track, in two
    // undo steps; every strip moves a row on.
    // The ID of the track in row `row` of Tracks, which names it to
    // Automation.
    function trackId(row: int): string {
        return Tracks.get(row).trackId;
    }

    // Whether `item` is there and inside `within` from top to bottom.
    function inSight(item: Item, within: Item): bool {
        if (item === null || !item.visible) {
            return false;
        }
        const top = item.mapToItem(within, 0, 0).y;
        return top >= 0 && top + item.height <= within.height;
    }

    // Closes the rows of a track (`row` -1: the master), headings first.
    function fold(row: int, track: var): void {
        const rows = track.rows;
        for (let i = rows.length - 1; i >= 0; i--) {
            if (rows[i].open === true) {
                Automation.setRowOpen(track.trackId, i, false);
            }
        }
        Automation.setExpanded(track.trackId, false);
        Tracks.sync();
        const now = row < 0 ? Tracks.master : Tracks.get(row);
        check(!now.expanded, "rows closed again");
    }

    // The rows in Tracks of the tracks that hold notes.
    function noteRows(): list<int> {
        const found = [];
        for (let row = 0; row < Tracks.count; row++) {
            if (Tracks.get(row).takesNotes) {
                found.push(row);
            }
        }
        return found;
    }

    // The first row in Tracks of a track that `fits`, or -1.
    function rowWhere(fits: var): int {
        for (let row = 0; row < Tracks.count; row++) {
            if (fits(Tracks.get(row))) {
                return row;
            }
        }
        return -1;
    }

    function addTrackInFront(name: string): void {
        Tracks.add(Tracks.InstrumentTrack, name);
        for (let i = 0; i < Tracks.count; i++) {
            if (Tracks.get(i).name === name) {
                Tracks.moveTrack(i, 0);
                break;
            }
        }
    }

    function shoot(title: string, name: string): void {
        if (window.screenshotDir !== "") {
            const path = window.screenshotDir + "/" + name + ".png";
            check(TestHelper.saveScreenshot(title, path), "save " + path);
        }
    }

    readonly property var steps: [
        () => {
            // What the engine started with, i.e. what was loaded from
            // kadencerc; the integration test checks this line.
            console.info("startup audio:", Engine.deviceIndex, Engine.sampleRate, Engine.bufferSize);
            console.info("startup message:", engineError.active ? engineError.text : "none");
        },
        () => {
            check(window.visible, "window visible");
            check(window.pageStack.currentItem.title === i18nc("@title", "Arrange"), "starts on Arrange");
            check(Array.from(window.pageStack.currentItem.actions).includes(window.recordAction),
                  "Record button on the Arrange toolbar");
            shoot(window.title, "arrange");
        },
        () => {
            const arrange = window.pageStack.currentItem;
            check(Tracks.count === 0, "new project is empty");
            arrange.addTrack(Tracks.InstrumentTrack);
            check(Tracks.count === 1, "add instrument track");
            check(Tracks.get(0).name === i18nc("@item default track name, %1 is a number", "Instrument %1", 1),
                  "default track name worded in QML");
            // Dragging a header's lower edge resizes every track.
            const v = arrange.view;
            const close = (a, b) => Math.abs(a - b) < 0.5;
            const before = v.trackHeight;
            const target = before > 40 ? before - 10 : before + 10;
            v.resizeTracks(target, v.rulerHeight);
            check(close(v.trackHeight, target) && close(v.rowHeight(0), target), "resize tracks");
            v.resizeTracks(1, v.rulerHeight);
            check(v.trackHeight >= 24, "tracks keep a minimum height");
            v.resizeTracks(before, v.rulerHeight);
            check(close(v.trackHeight, before), "resize tracks back");
            // The edge follows the pointer: scrolled, the sizes above the
            // row scroll away; at the top, they share the movement.
            // A list view makes its delegates when it next lays out.
            arrange.trackHeaders.forceLayout();
            const header = arrange.trackHeaders.itemAtIndex(0);
            check(header.edgeChange(12, 100, 2, 1, 10, 2000, 500) === 12, "a dragged edge follows the pointer");
            check(header.edgeChange(12, 0, 2, 1, 3, 192, 500) === 4 && header.edgeChange(12, 0, 1, 2, 3, 192, 500) === 4,
                  "in a short timeline, the sizes above a dragged edge share the movement");
            check(header.edgeChange(-30, 10, 1, 1, 10, 2000, 500) === -20, "an edge scrolls to the top, then shares the rest");
            // What the header's menu does is also a page action on the
            // selected track, for the keyboard.
            check(Arrangement.selectedTrack === 0 && arrange.trackActions[0].enabled, "a new track is selected");
            arrange.trackActions[0].trigger();
            check(header.renaming, "Rename Track opens the selected track's name");
            header.dismiss();
            check(!header.renaming && !arrange.trackActions[1].enabled && !arrange.trackActions[2].enabled,
                  "an only track has nowhere to move");
            check(Project.canUndo && Project.undoText in editNames.names, "undo name has a translation");
            // Arm it and pick a MIDI input: both undoable, both translated.
            Tracks.setArmed(0, true);
            check(Tracks.get(0).armed && Project.undoText === "Arm Track", "arm a track");
            Tracks.setMidiInput(0, "Midi-Bridge:USB Keyboard (capture)", 9);
            check(Tracks.get(0).midiDevice === "Midi-Bridge:USB Keyboard (capture)"
                  && Tracks.get(0).midiChannel === 9
                  && Project.undoText === "Change MIDI Input"
                  && Project.undoText in editNames.names, "choose a MIDI input");
            Project.undo();
            check(Tracks.get(0).midiDevice === "" && Tracks.get(0).midiChannel === -1, "undo the MIDI input");
            Project.undo();
            check(!Tracks.get(0).armed, "undo arming");
            Project.undo();
            check(Tracks.count === 0, "undo back to empty");
            // A failed import says why, worded in QML (checked next step).
            check(!v.dropFile("file:///nonexistent/take.wav", 10, 10), "missing file refused");
            const open = Project.openProject("file:///nonexistent/song.kadence");
            check(open.context === Project.OpenContext && open.reason === Project.FileAccess,
                  "open failure reported as data");
            console.info("open message:", projectMessage.text(open));
            check(Project.save().reason === Project.NoLocation, "save without a location refused");
        },
        () => {
            // Pick up the state now: on a slow first start the step timer can
            // fire before the application's clock has ticked.
            Project.tick();
            check(Project.status.context === Project.ImportContext
                  && Project.status.reason === Project.CannotDecode
                  && Project.status.fileName === "take.wav", "import failure reported as data");
            console.info("import message:", projectMessage.text(Project.status));
            Project.clearStatus();
            check(projectMessage.text(Project.status) === "", "status cleared");
        },
        () => {
            check(TestHelper.loadDemoProject(), "load demo project");
            // Building the demo can outlast the clock's beat, and then this
            // timer may fire before it: refresh Project's properties now.
            Project.tick();
        },
        () => {
            // A slow load can block the event loop past this step's timer,
            // so this timer and the clock are overdue at once; refresh before reading.
            Project.tick();
            check(Tracks.count === 4, "demo has three tracks and a bus");
            // Show an armed instrument track listening to one channel.
            for (let i = 0; i < Tracks.count; i++) {
                if (Tracks.get(i).takesNotes) {
                    Tracks.setArmed(i, true);
                    Tracks.setMidiInput(i, "", 0);
                    break;
                }
            }
            Project.tick();
            // Peaks load in the background; give them a step, then shoot.
            window.pageStack.currentItem.view.refresh();
            shoot(window.title, "arrange-demo");
        },
        () => {
            // Show the Bass and Keys lanes, then add a point to Bass's
            // volume lane with a click.
            const v = window.pageStack.currentItem.view;
            Automation.setExpanded(test.trackId(0), true);
            Automation.setExpanded(test.trackId(2), true);
            // Under the track: its controls, and the headings of the groups
            // the rest fold into. A lane is drawn in its control's row.
            const rows = track => Tracks.get(track).rows;
            const volume0 = () => rows(0)[0];
            const count = rows(0).length;
            check(Tracks.get(0).expanded && count >= 4 && v.rowHeight(0) === v.trackHeight + count * v.laneHeight, "Bass shows its controls");
            check(volume0().kind === Automation.VolumeLane && volume0().lane === 0, "volume comes first, with the demo's lane");
            check(volume0().mode === Automation.LaneRead, "lanes read by default");
            check(rows(0)[1].kind === Automation.PanLane && rows(0)[1].lane === -1, "pan has no lane yet");
            const effects = rows(0).findIndex(r => r.kind === Automation.EffectsGroup);
            check(effects > 1 && !rows(0)[effects].open && rows(0)[effects].depth === 0, "Effects starts closed");
            Automation.setRowOpen(test.trackId(0), effects, true);
            check(rows(0)[effects].open && v.rowHeight(0) === v.trackHeight + rows(0).length * v.laneHeight, "Effects opens");
            Automation.setRowOpen(test.trackId(0), effects, false);
            check(rows(0).length === count, "Effects closes");
            // A lane header's lower edge resizes the lanes, within limits;
            // a double-click puts the default back.
            // The test leaves the user's saved sizes as they were.
            const lanes = window.pageStack.currentItem.laneSize;
            const savedLanes = lanes.units;
            lanes.begin(v.laneHeight, Infinity);
            lanes.drag(Kirigami.Units.gridUnit, false);
            check(Math.abs(v.laneHeight - Math.round(lanes.pixels)) < 1 && lanes.units > lanes.defaultUnits, "resize lanes");
            lanes.drag(-1000, false);
            check(lanes.units === lanes.minimumUnits, "lanes keep a minimum height");
            lanes.reset();
            check(lanes.units === lanes.defaultUnits && v.rowHeight(0) === v.trackHeight + count * v.laneHeight, "lane height reset");
            lanes.units = savedLanes;
            AppSettings.setLayoutValue(lanes.key, savedLanes);
            const y = v.rulerHeight + v.trackHeight + v.laneHeight / 2;
            v.press(v.width * 0.45, y, 1, 0);
            v.release(v.width * 0.45, y, 0);
            Project.tick();
            check(Project.undoText === "Edit Automation", "click adds an automation point");
            check(Project.undoText in editNames.names, "automation edit has a translation");
            // The Menu key opens the menu of what is selected, here the
            // new point; a right click beside the clips opens the
            // timeline's, and nothing stays selected for its Delete.
            const page = window.pageStack.currentItem;
            v.menuKey(Kirigami.Units.gridUnit, y);
            check(page.pointMenu.visible && page.pointMenu.shape === Automation.LinearShape, "the Menu key opens the selected point's menu");
            page.pointMenu.close();
            v.press(v.width * 0.45, v.rulerHeight / 2, Qt.RightButton, 0);
            v.release(v.width * 0.45, v.rulerHeight / 2, 0);
            check(page.timelineMenu.visible && !page.clipMenu.visible, "a right click beside the clips opens the timeline's menu");
            Project.tick();
            check(!Arrangement.hasSelection && !page.editActions[2].enabled, "and nothing stays selected for its Delete");
            page.timelineMenu.close();
            v.menuKey(Kirigami.Units.gridUnit, y);
            check(page.timelineMenu.visible, "the Menu key opens the timeline's menu with nothing selected");
            page.timelineMenu.close();
            // A click beside a control without a lane starts automating it.
            v.press(v.width * 0.45, y + v.laneHeight, 1, 0);
            v.release(v.width * 0.45, y + v.laneHeight, 0);
            Project.tick();
            check(rows(0)[1].lane === 1, "a click beside Pan starts its lane");
            Project.undo();
            Project.undo();
            check(rows(0)[1].lane === -1 && Project.undoText === "Edit Automation", "undo takes the new lane away");
            Automation.setRowMode(test.trackId(0), 0, Automation.LaneOff);
            Project.tick();
            check(volume0().mode === Automation.LaneOff && Project.undoText === "Toggle Automation", "lane off");
            // An off lane's control sets the fader; a playing one follows
            // its points and can't be moved.
            const off = Automation.rowControl(test.trackId(0), 0);
            check(!off.following, "an off lane doesn't follow its points");
            check(!off.writes, "a lane in read mode doesn't write");
            const volume = off.value;
            Automation.beginRowControl(test.trackId(0), 0);
            Automation.setRowPosition(test.trackId(0), 0, 0.25);
            Automation.setRowPosition(test.trackId(0), 0, 1);
            Automation.endRowControl(test.trackId(0), 0);
            Project.tick();
            const moved = Automation.rowControl(test.trackId(0), 0);
            check(moved.value > volume && moved.position === 1, "a row's control sets the volume");
            // The next gesture (a key press) is its own undo step.
            Automation.beginRowControl(test.trackId(0), 0);
            Automation.setRowPosition(test.trackId(0), 0, 0.5);
            Automation.endRowControl(test.trackId(0), 0);
            Project.undo();
            check(Automation.rowControl(test.trackId(0), 0).position === 1, "each control gesture is its own undo step");
            Project.undo();
            check(Automation.rowControl(test.trackId(0), 0).value === volume, "a control drag is one undo step");
            Automation.setRowMode(test.trackId(0), 0, Automation.LaneWrite);
            check(volume0().mode === Automation.LaneWrite && Automation.rowControl(test.trackId(0), 0).writes, "lane in write mode writes");
            Automation.setRowMode(test.trackId(0), 0, Automation.LaneRead);
            Project.undo();
            Project.undo();
            Project.undo();
            // For the picture: the Keys' instrument, opened to its
            // parameters.
            const instrument = rows(2).findIndex(r => r.kind === Automation.InstrumentGroup);
            const closed = rows(2).length;
            Automation.setRowOpen(test.trackId(2), instrument, true);
            const param = rows(2)[instrument + 1];
            check(instrument >= 0 && rows(2).length > closed && param.depth === 1
                  && param.kind === Automation.DeviceParamLane && param.detail === "",
                  "the instrument opens to its parameters");
            // On the heading: the button that picks another instrument.
            const arrange = window.pageStack.currentItem;
            arrange.trackHeaders.forceLayout();
            const keys = arrange.trackHeaders.itemAtIndex(2);
            check(keys?.rowHeader(instrument)?.instrumentButton.visible === true
                  && keys.rowHeader(0).instrumentButton.visible === false,
                  "the instrument is picked on its heading row");
            check(keys.armButton.visible && keys.midiInputButton.visible && !keys.audioInputButton.visible
                  && keys.muteButton.visible && keys.soloButton.visible && !keys.eyeButton.visible,
                  "an instrument track's header: record with its MIDI input, mute and solo");
            // A parameter that is one of a list has a box of its options;
            // choosing one is one undo step.
            const option = rows(2).findIndex((r, i) => r.kind === Automation.DeviceParamLane && Automation.rowControl(test.trackId(2), i).choice >= 0);
            const was = option >= 0 ? Automation.rowControl(test.trackId(2), option).choice : -1;
            const box = keys.rowHeader(option)?.choiceBox ?? null;
            check(option > instrument && box !== null && box.visible && box.count > 1 && box.currentIndex === was,
                  "an option parameter shows its options (row " + option + ")");
            const other = (was + 1) % (box?.count ?? 1);
            Automation.chooseRowOption(test.trackId(2), option, other);
            keys.rowHeader(option).readValue();
            check(Automation.rowControl(test.trackId(2), option).choice === other && box.currentIndex === other, "choose an option");
            Project.undo();
            keys.rowHeader(option).readValue();
            check(Automation.rowControl(test.trackId(2), option).choice === was && box.currentIndex === was, "choosing an option is one undo step");
            // A whole-number parameter is set by its value, one undo step
            // a change, and a row whose control left its default offers to
            // put it back.
            const whole = rows(2).findIndex(r => r.kind === Automation.DeviceParamLane && r.control === "integer");
            const start = Automation.rowControl(test.trackId(2), whole);
            const up = start.value < rows(2)[whole].maximum ? start.value + 1 : start.value - 1;
            const wholeRow = keys.rowHeader(whole);
            const number = wholeRow?.numberBox ?? null;
            const clear = wholeRow?.clearButton ?? null;
            check(whole > instrument && start.movable && number !== null && number.visible && number.enabled
                  && number.value === start.value && !wholeRow.choiceBox.visible && !wholeRow.toggleSwitch.visible,
                  "a whole-number parameter has a spin box (row " + whole + ")");
            // As the user's change of the box.
            number.value = up;
            number.valueModified();
            const set = Automation.rowControl(test.trackId(2), whole);
            check(set.value === up && number.value === up && (set.resets || up === set.default),
                  "a whole-number parameter is set by its box");
            check(clear.enabled === set.resets && clear.icon.name === "edit-reset", "a control off its default offers a reset");
            clear.click();
            const reset = Automation.rowControl(test.trackId(2), whole);
            check(reset.value === reset.default && !reset.resets && !clear.enabled && number.value === reset.default,
                  "a row's reset puts its control back to the default");
            Project.undo();
            check(Automation.rowControl(test.trackId(2), whole).value === up, "the reset is one undo step");
            Project.undo();
            check(Automation.rowControl(test.trackId(2), whole).value === start.value, "and so is the change");
            // Volume resets the same way, to 0 dB.
            const volumeRow = keys.rowHeader(0);
            check(!volumeRow.clearButton.enabled, "a fader at 0 dB has nothing to reset");
            Automation.setRowValue(test.trackId(2), 0, -6);
            volumeRow.readValue();
            check(Automation.rowControl(test.trackId(2), 0).value === -6 && volumeRow.clearButton.enabled, "a fader off 0 dB offers a reset");
            volumeRow.clearButton.click();
            check(Automation.rowControl(test.trackId(2), 0).value === 0 && !volumeRow.clearButton.enabled, "which puts it back to 0 dB");
            Project.undo();
            Project.undo();
            // Mute and Solo are separate buttons; neither changes the other.
            keys.soloButton.click();
            check(Tracks.get(2).soloed && !Tracks.get(2).muted && keys.soloButton.checked && !keys.muteButton.checked, "the Solo button solos");
            keys.muteButton.click();
            check(Tracks.get(2).soloed && Tracks.get(2).muted, "the Mute button mutes a soloed track");
            keys.soloButton.click();
            keys.muteButton.click();
            check(!Tracks.get(2).soloed && !Tracks.get(2).muted, "and both end");
            v.refresh();
        },
        () => {
            shoot(window.title, "arrange-automation");
        },
        () => {
            // The rows do what Bass's channel strip does: Effects adds an
            // effect, which is its own heading there, and Sends a send.
            const rows = () => Tracks.get(0).rows;
            const strip = Tracks.get(0).strip;
            check(strip >= 0 && Mixer.get(strip).name === Tracks.get(0).name, "a track knows its strip");
            const effects = rows().findIndex(r => r.kind === Automation.EffectsGroup);
            Automation.setRowOpen(test.trackId(0), effects, true);
            const sends = rows().findIndex(r => r.kind === Automation.SendsGroup);
            Automation.setRowOpen(test.trackId(0), sends, true);
            demoStrip = Mixer.get(strip);
            check(Mixer.addInsert(strip, 0), "add an effect from the Effects row");
            check(Mixer.get(strip).sendChoices.length > 0 && Mixer.addSend(strip, 0), "add a send from the Sends row");
        },
        () => {
            const rows = () => Tracks.get(0).rows;
            const strip = Tracks.get(0).strip;
            const inserts = Mixer.get(strip).inserts.length;
            const effect = rows().findIndex(r => r.kind === Automation.DeviceGroup && r.item === inserts - 1);
            check(effect >= 0 && rows()[effect].depth === 1, "the new effect is a heading under Effects");
            // The Effects heading counts its effects and those switched
            // on; an effect's heading switches it.
            const heading = rows().findIndex(r => r.kind === Automation.EffectsGroup);
            const device = rows()[effect].device;
            check(rows()[heading].count === inserts && rows()[heading].on === inserts && device !== "" && rows()[effect].enabled,
                  "the Effects heading counts its effects");
            const bass = window.pageStack.currentItem.trackHeaders.itemAtIndex(0);
            const effectRow = bass?.rowHeader(effect) ?? null;
            const bypass = effectRow?.deviceSwitch ?? null;
            check(bypass !== null && bypass.visible && bypass.checked, "an effect's heading has its switch, on");
            // A built-in device has no plugin: nothing to report, no window.
            check(!effectRow.troubleButton.visible && !effectRow.windowAction.visible && !effectRow.loading,
                  "a built-in effect's heading shows no plugin trouble and no window button");
            check(bass.rowHeader(heading).summaryLabel.visible && bass.rowHeader(heading).summaryLabel.text.includes(String(inserts)),
                  "the Effects heading says how many are on");
            bypass.click();
            check(!rows()[effect].enabled && rows()[heading].on === inserts - 1 && !bypass.checked,
                  "switching an effect off shows on its heading and in the count");
            Project.undo();
            check(rows()[effect].enabled && rows()[heading].on === inserts && bypass.checked, "and undo switches it on again");
            const sendsHeading = rows().findIndex(r => r.kind === Automation.SendsGroup);
            check(bass.rowHeader(sendsHeading).summaryLabel.text.includes(String(rows()[sendsHeading].count)) && rows()[sendsHeading].count > 0,
                  "the Sends heading says how many sends there are");
            const send = rows().findIndex(r => r.kind === Automation.SendLane && r.item >= 0);
            check(send >= 0 && rows()[send].depth === 1 && rows()[send].lane === -1, "the new send's level is a row under Sends");
            // What the rows' Remove actions do.
            const arrange = window.pageStack.currentItem;
            arrange.trackHeaders.forceLayout();
            const header = arrange.trackHeaders.itemAtIndex(0)?.rowHeader(effect) ?? null;
            check(header !== null && header.removeAction.visible, "an effect's heading can remove it");
            const sendItem = rows()[send].item;
            // The removal shows in the rows at once.
            header?.removeAction.trigger();
            check(Mixer.get(strip).inserts.length === inserts - 1
                  && rows().filter(r => r.kind === Automation.DeviceGroup).length === inserts - 1, "the effect's row goes with it");
            Mixer.removeSend(strip, sendItem);
        },
        () => {
            const strip = Tracks.get(0).strip;
            const rows = Tracks.get(0).rows;
            const now = Mixer.get(strip);
            check(now.sends.length === demoStrip.sends.length
                  && rows.filter(r => r.kind === Automation.SendLane).length === demoStrip.sends.length, "remove the send");
            check(now.inserts.length === demoStrip.inserts.length
                  && rows.filter(r => r.kind === Automation.DeviceGroup).length === demoStrip.inserts.length, "remove the effect");
            // Back as the demo was.
            for (let i = 0; i < 4; ++i) {
                Project.undo();
            }
            check(JSON.stringify(Mixer.get(strip).inserts) === JSON.stringify(demoStrip.inserts)
                  && Mixer.get(strip).sends.length === demoStrip.sends.length, "undo takes the effect and send back off");
            Automation.setRowOpen(test.trackId(0), rows.findIndex(r => r.kind === Automation.SendsGroup), false);
            const effects = Tracks.get(0).rows.findIndex(r => r.kind === Automation.EffectsGroup);
            Automation.setRowOpen(test.trackId(0), effects, false);
        },
        () => {
            Automation.setExpanded(test.trackId(0), false);
            Automation.setExpanded(test.trackId(2), false);
            check(!Tracks.get(0).expanded, "lanes hidden");
        },
        () => {
            // Tempo and time signature: edits in a row are one undo step.
            check(Transport.bpm === 120 && Transport.meterNumerator === 4 && Transport.meterDenominator === 4,
                  "demo starts at 120 bpm in 4/4");
            // An edit is shown in the clock's order.
            test.turns = [];
            Transport.setTempo(96);
            check(test.turns.join() === "tracks,transport,arrangement,views",
                  "a change shows in the track list, the transport, the arrangement, then the views");
            Transport.setTempo(98.5);
            check(Transport.bpm === 98.5, "tempo set");
            check(Project.undoText === "Change Tempo" && Project.undoText in editNames.names, "tempo edit undoes");
            Transport.setTimeSignature(6, 7);
            check(Transport.meterNumerator === 6 && Transport.meterDenominator === 4, "time signature set, rounded");
            check(Project.undoText === "Change Time Signature" && Project.undoText in editNames.names,
                  "time signature edit undoes");
            Project.undo();
            check(Transport.meterNumerator === 4 && Transport.bpm === 98.5, "undo the time signature");
            Project.undo();
            check(Transport.bpm === 120, "undo the tempo drag in one step");
            Project.redo();
            check(Transport.bpm === 98.5, "redo");
            // The limits the bar offers are the model's, which holds a
            // tempo to them.
            check(Transport.minBpm === 20 && Transport.maxBpm === 999
                  && Transport.minMeterNumerator === 1 && Transport.maxMeterNumerator === 32
                  && Transport.meterDenominators.join() === "1,2,4,8,16,32",
                  "the transport names the limits of tempo and time signature");
            Transport.setTempo(Transport.maxBpm + 1);
            check(Transport.bpm === Transport.maxBpm, "a tempo past the fastest is the fastest");
            Project.undo();
            check(Transport.bpm === 98.5, "undo the fastest tempo");
            Transport.setTimeSignature(3, 4);
            // The metronome, with its settings open, for a screenshot. The
            // transport bar's button shows the window's one action for it
            // and triggers it.
            const arrange = window.pageStack.currentItem;
            const metronome = arrange.transportBar.metronomeButton;
            check(!metronome.checked && !window.transport.metronome.checked, "the metronome starts off");
            metronome.clicked();
            check(Transport.metronome && metronome.checked && window.transport.metronome.checked,
                  "the transport bar's button switches the metronome on");
            metronome.clicked();
            check(!Transport.metronome && !metronome.checked, "and off again");
            window.transport.metronome.trigger();
            check(Transport.metronome && metronome.checked, "the button follows the action");
            // The style draws only a checkable button as switched on.
            check(metronome.checkable, "and can be drawn as switched on");
            check(metronome.QQC2.ToolTip.text.includes("(" + window.transport.metronomeKey + ")"), "and names its key");
            Transport.setCountIn(1);
            check(Transport.metronome && Transport.countInBars === 1, "metronome settings");
            arrange.transportBar.openClickSettings();
        },
        () => {
            shoot(window.title, "arrange-metronome");
            window.pageStack.currentItem.transportBar.closeClickSettings();
            Transport.setMetronomeEnabled(false);
            // Triggering it left the action's binding in place.
            check(!window.transport.metronome.checked
                  && !window.pageStack.currentItem.transportBar.metronomeButton.checked,
                  "the metronome's action and button follow the transport after they were used");
            Transport.setCountIn(0);
            Project.undo();
            Project.undo();
            check(Transport.bpm === 120 && Transport.meterNumerator === 4, "back to the demo's tempo");
        },
        () => {
            const dialog = window.openExport();
            check(dialog.opened || dialog.visible, "open the export dialog");
            check(Exporter.songBars === 12, "demo is twelve bars long");
        },
        () => {
            shoot(window.title, "export");
            // Export as the dialog's Export… button does once a file is
            // chosen, with the dialog's defaults (24-bit WAV). The file name
            // has no extension, so the format's is added.
            const dialog = window.openExport();
            exportUrl = TestHelper.tempFileUrl("demo-export");
            dialog.start(exportUrl);
            check(Exporter.running, "export started");
        },
        () => {
            Transport.toggleLoop(false);
            check(Transport.looping, "loop on");
            Transport.togglePlay();
        },
        () => {
            check(Transport.timeText !== "0:00.0", "playhead moves while playing");
            Transport.togglePlay();
            Transport.toggleLoop(false);
            shoot(window.title, "arrange-played");
        },
        () => {
            // The audio thread reports the playhead a moment after a move.
            if (Transport.timeText !== "0:00.0" && test.waits < 25) {
                return false;
            }
            test.waits = 0;
            check(Transport.timeText === "0:00.0", "stopping returns to where playback started");
            // The transport's keys, through their actions in the sidebar.
            const [toStart, toEnd, previousBar, nextBar] = Array.from(window.transport.menu.children);
            nextBar.trigger();
            nextBar.trigger();
            nextBar.trigger();
            previousBar.trigger();
            test.transportKeys = { toStart, toEnd };
        },
        () => {
            if (Transport.positionText !== "3.1" && test.waits < 25) {
                return false;
            }
            test.waits = 0;
            check(Transport.positionText === "3.1", "three bars on and one back: " + Transport.positionText);
            test.transportKeys.toEnd.trigger();
        },
        () => {
            if (Transport.positionText !== "13.1" && test.waits < 25) {
                return false;
            }
            test.waits = 0;
            check(Transport.positionText === "13.1", "the demo's twelve bars end at 13.1: " + Transport.positionText);
            test.transportKeys.toStart.trigger();
            // The selected track's keys.
            const arrange = window.pageStack.currentItem;
            const [mute, solo, arm] = Array.from(arrange.trackSwitchActions);
            const [previousTrack, nextTrack] = Array.from(arrange.trackStepActions);
            Arrangement.selectTrack(-1);
            check(!mute.enabled, "no track selected: nothing to mute");
            nextTrack.trigger();
            nextTrack.trigger();
            previousTrack.trigger();
            previousTrack.trigger();
            check(Arrangement.selectedTrack === 0 && mute.enabled, "the track keys step from the first track and stop there");
            mute.trigger();
            arm.trigger();
            const track = Tracks.get(0);
            check(track.muted && track.armed, "the keys flip the selected track's switches");
            mute.trigger();
            arm.trigger();
            check(!Tracks.get(0).muted && !Tracks.get(0).armed, "and flip them back");
            solo.trigger();
            check(Tracks.get(0).soloed && !Tracks.get(1).muted, "solo changes no other track");
            solo.trigger();
            check(!Tracks.get(0).soloed, "and ends");
        },
        () => {
            // The export's notification would cover the screenshots below.
            window.hidePassiveNotification();
            window.pageActions[1].trigger();
            check(window.pageStack.currentItem.title === i18nc("@title", "Mix"), "switch to Mix");
        },
        () => {
            // The mixer catches up with the project on its own clock, which
            // a loaded machine can take a few ticks for.
            // The demo's three tracks, its reverb bus and the master.
            if (Mixer.meterLevels().length !== 5 * 5 && test.waits < 25) {
                return false;
            }
            test.waits = 0;
            check(Mixer.meterLevels().length === 5 * 5, "a strip per track");
            const compressor = Mixer.effectNames.indexOf("Compressor");
            check(compressor >= 0 && Mixer.addInsert(0, compressor), "add a compressor to Bass");
            // Play so the meters have something to show.
            window.playAction.trigger();
        },
        () => {
            // The engine swaps in the new graph on its own time, and a busy
            // machine (CI runs several app instances at once) can take more
            // than one step to bring the compressor's meter up.
            const metered = Mixer.meterLevels().some((v, i) => i % 5 < 4 && v > 0) && Mixer.meterLevels()[0 * 5 + 4] >= 0;
            if (!metered && test.waits < 25) {
                return false;
            }
            test.waits = 0;
            check(Project.undoText === "Add Device", "mixer edits undo");
            check(Mixer.meterLevels().some((v, i) => i % 5 < 4 && v > 0), "meters move while playing");
            check(Mixer.meterLevels()[0 * 5 + 4] >= 0, "compressor gain reduction metered");
            Mixer.setSoloed(0, true);
            check(Mixer.anySoloed, "solo");
            Mixer.setSoloed(0, false);
            // Touch-write a fader move on Lead.
            Mixer.setWriting(true);
            Mixer.touch(1, Mixer.VolumeControl, -1, true);
            Mixer.setVolume(1, -12);
            // The metronome's strip switches it by the same action.
            const click = window.pageStack.currentItem.metronomeStrip.switchButton;
            const was = Transport.metronome;
            check(click.checkable && click.checked === was, "the strip's button shows the metronome");
            click.clicked();
            check(Transport.metronome === !was && click.checked === !was && window.transport.metronome.checked === !was,
                  "and switches it");
            click.clicked();
            check(Transport.metronome === was && click.checked === was, "and back");
            shoot(window.title, "mix");
        },
        () => {
            Mixer.setVolume(1, -20);
            Mixer.touch(1, Mixer.VolumeControl, -1, false);
            Mixer.setWriting(false);
            window.playAction.trigger();
        },
        () => {
            check(Project.undoText === "Add Automation Lane", "fader move written as automation");
            check(!Mixer.writeAutomation, "writing off");
            // Routing on Keys (row 2): a send to the reverb bus, tapped
            // before the fader, and the output through the bus and back.
            // Project picks up mixer edits on its clock; tick to read them.
            check(Mixer.addSend(2, 0), "add a send to Reverb");
            Project.tick();
            check(Project.undoText === "Add Send", "sends undo");
            Mixer.setSendPreFader(2, 0, true);
            Project.tick();
            check(Project.undoText === "Change Send Tap", "pre-fader send");
            Mixer.setOutput(2, 1);
            // As a row does after its edit: shown without a beat.
            Project.sync();
            check(Project.undoText === "Change Track Output", "output to the bus");
            Project.undo();
            Mixer.removeSend(1, 0);
            Project.tick();
            check(Project.undoText === "Remove Send", "remove Lead's send");
            Project.undo();
        },
        () => {
            // The mixer has picked up the undo on its clock.
            shoot(window.title, "mix-routing");
        },
        () => {
            // Click the compressor added above: the app goes to its
            // settings, the rows under its track, on the page that lists
            // the track with them.
            const id = Mixer.insertDevice(0, 0);
            check(id !== "" && !PluginEditors.hasEditor(id), "a built-in device has no plugin interface");
            const opened = (rows, device) => {
                const at = rows.findIndex(r => r.device === device);
                return at >= 0 && rows[at].open && rows[at + 1]?.kind === Automation.DeviceParamLane;
            };
            check(!opened(Tracks.get(0).rows, id), "the compressor's rows start closed");
            Arrangement.selectTrack(1);
            Project.tick();
            const before = Project.undoText;
            // The strip's own entry for the effect, as the user clicks it.
            const mix = window.pageStack.currentItem;
            const entry = mix.stripAt(0)?.insertEntry(0) ?? null;
            check(entry !== null && entry.text !== "", "the strip lists its effect");
            entry?.clicked();
            const onNotes = Tracks.get(0).takesNotes;
            const page = window.pageStack.currentItem;
            check(page !== mix && window.pageActions[onNotes ? 2 : 0].checked,
                  "a device clicked in the mixer is shown where its track's rows are");
            check(Tracks.get(0).expanded && opened(Tracks.get(0).rows, id) && Arrangement.selectedTrack === 0,
                  "its track is selected and its rows are open down to its parameters");
            Project.tick();
            check(Project.undoText === before, "which is no edit");
            // Its heading is in sight, with its first parameter.
            const at = Tracks.get(0).rows.findIndex(r => r.device === id);
            const track = onNotes ? page.instrumentList.header(0) : page.trackHeaders.itemAtIndex(0);
            const within = onNotes ? page.instrumentList : page.trackHeaders;
            check(test.inSight(track?.rowHeader(at) ?? null, within) && test.inSight(track?.rowHeader(at + 1) ?? null, within),
                  "the device's heading and its first parameter are in sight");
            // Its parameters are set there: a drag is one undo step, and
            // its switch bypasses it.
            const trackId = test.trackId(0);
            const was = Automation.rowControl(trackId, at + 1).position;
            Automation.beginRowControl(trackId, at + 1);
            Automation.setRowPosition(trackId, at + 1, was < 0.5 ? 0.6 : 0.4);
            Automation.setRowPosition(trackId, at + 1, was < 0.5 ? 0.8 : 0.2);
            Automation.endRowControl(trackId, at + 1);
            Project.tick();
            check(Project.undoText === "Change Parameter" && Automation.rowControl(trackId, at + 1).position !== was,
                  "a parameter's row sets it");
            Project.undo();
            Project.tick();
            check(Project.undoText === before && Automation.rowControl(trackId, at + 1).position === was, "a drag is one undo step");
            Tracks.setDeviceEnabled(id, false);
            Project.tick();
            check(Project.undoText === "Bypass Device" && !Tracks.get(0).rows[at].enabled, "bypass");
            Project.undo();
            window.revealDevice("");
            check(window.pageStack.currentItem === page, "no device, no move");
            test.fold(0, Tracks.get(0));
            window.pageActions[1].trigger();
        },
        () => {
            // The demo's Keys track plays the synth: an instrument's rows
            // are beside its notes, and it becomes the current one.
            const keys = 2;
            const synth = Mixer.instrumentDevice(keys);
            const listed = AppSettings.editInstrumentsShown;
            AppSettings.chooseEditInstrumentsShown(false);
            AppSettings.chooseEditInstrumentsCollapsed(true);
            // Show Instrument Settings, in the menu of the strip's
            // instrument button; a row's own button does not offer it.
            const button = window.pageStack.currentItem.stripAt(keys)?.instrumentButton ?? null;
            check(button !== null && button.settingsOffered, "the strip's instrument button leads to the instrument's settings");
            button?.settingsRequested();
            const edit = window.pageStack.currentItem;
            check(window.pageActions[2].checked && edit.roll.trackIndex === keys, "an instrument is shown on the Edit page, as the current one");
            check(edit.instrumentList.visible && !edit.instrumentList.collapsed, "with the list of tracks in sight");
            const rows = Tracks.get(keys).rows;
            const at = rows.findIndex(r => r.device === synth);
            check(Tracks.get(keys).expanded && at >= 0 && rows[at].kind === Automation.InstrumentGroup && rows[at].open,
                  "and its Instrument heading open");
            const heading = edit.instrumentList.header(keys)?.rowHeader(at) ?? null;
            check(test.inSight(heading, edit.instrumentList) && !heading.instrumentButton.settingsOffered,
                  "in sight, with an instrument button that leads nowhere else");
            // The master's rows are below the tracks there.
            const masterStrip = Tracks.master.strip;
            check(Mixer.addInsert(masterStrip, 0), "an effect on the master");
            const onMaster = Mixer.insertDevice(masterStrip, Mixer.get(masterStrip).inserts.length - 1);
            window.pageActions[1].trigger();
            window.revealDevice(onMaster);
            Tracks.sync();
            const masterRows = Tracks.master.rows;
            const eq = masterRows.findIndex(r => r.device === onMaster);
            check(window.pageActions[2].checked && Tracks.master.expanded && eq >= 0 && masterRows[eq].open,
                  "a device of the master is shown below the tracks");
            const master = window.pageStack.currentItem.instrumentList.master;
            check(test.inSight(master.rowHeader(eq), master) && test.inSight(master.rowHeader(eq + 1), master),
                  "its heading and its first parameter in sight");
            Project.undo();
            // As it was, and back to the mixer.
            test.fold(keys, Tracks.get(keys));
            Tracks.sync();
            test.fold(-1, Tracks.master);
            Arrangement.selectTrack(0);
            AppSettings.chooseEditInstrumentsShown(listed);
            window.pageActions[1].trigger();
        },
        () => {
            // The plugin browser, as a strip's Add Effect menu opens it.
            // The menu is gone before the user picks, as in a track header.
            test.effectStrip = Mixer.get(0).stripId;
            check(Mixer.rowOf(test.effectStrip) === 0, "a strip's id finds its row");
            check(Mixer.rowOf("") === -1 && Mixer.rowOf("1") === -1, "no row for an id that is no strip's");
            const menu = addEffectMenu.createObject(window, { row: 0 });
            for (let i = 0; i < menu.count; i++) {
                if (menu.itemAt(i).icon?.name === "preferences-plugin") {
                    menu.itemAt(i).triggered();
                }
            }
            menu.destroy();
            test.browser = window.pluginBrowser;
            check(test.browser.visible, "plugin browser opens");
            check(Plugins.scanning || Plugins.hasScanned, "plugin scan started");
        },
        () => {
            // Give the background scan a while (smoke.rs points it at the
            // test plugin only).
            if (Plugins.scanning && test.waits < 50) {
                return false;
            }
            // Later steps get their own budget.
            test.waits = 0;
            check(Plugins.hasScanned, "plugin scan finished");
            // What the plugin settings list: a group of folders per format.
            check(Plugins.formats.join(" ") === "CLAP VST3 LV2", "the plugin formats are named");
            check(Plugins.formatFolders(0).length === 0 && Plugins.formatFolders(4).length === 0,
                  "only the three formats have folders");
            shoot(window.title, "plugin-browser");
            if (!window.smokeTest) {
                return;
            }
            // smoke.rs puts the CLAP test plugin in CLAP_PATH; a packaged
            // smoke test runs with whatever plugins the system has.
            Plugins.setFilter("test gain", 1, Plugins.EffectPlugin);
            if (Plugins.count === 0) {
                console.info("smoke test: no test plugin; skipping the plugin checks");
                return;
            }
            console.info("smoke test: checking the test plugin");
            check(Plugins.count === 1, "search finds it");
            Plugins.setFilter("test gain", 0, Plugins.InstrumentPlugin);
            check(Plugins.count === 0, "it is not an instrument");
            Plugins.setFilter("test gain", 1, Plugins.EffectPlugin);
            // A track put in front while the browser is open moves the
            // strip a row on; the plugin must still go to that strip.
            addTrackInFront("Browser Test");
            test.browser.pick(0);
            test.picked = true;
            check(!test.browser.opened, "the browser closes on a pick");
            const row = Mixer.rowOf(test.effectStrip);
            check(row === 1 && Mixer.get(row).stripId === test.effectStrip, "the strip's id follows it to its new row");
            check(Mixer.get(row).inserts.slice(-1)[0] === "DAW Test Gain",
                  "the picked plugin goes to the strip that asked (its inserts: " + Mixer.get(row).inserts + ")");
            check(Mixer.get(0).name === "Browser Test" && Mixer.get(0).inserts.length === 0,
                  "and not to the strip now in its old row");
            test.pickedDevice = Mixer.insertDevice(row, Mixer.get(row).inserts.length - 1);
            test.editorsSeen = PluginEditors.revision;
        },
        () => {
            // The plugin loads in the background; that it has a window of
            // its own is found out on the clock, with no page asking.
            if (test.picked && PluginEditors.revision === test.editorsSeen && test.waits < 100) {
                return false;
            }
            test.waits = 0;
            if (test.picked) {
                check(PluginEditors.revision !== test.editorsSeen && PluginEditors.hasEditor(test.pickedDevice),
                      "a loaded plugin's window is offered without anyone asking");
            }
        },
        () => {
            test.browser.close();
            if (test.picked) {
                Project.tick();
                check(Project.undoText === "Add Device", "the plugin was inserted");
                // The plugin, then the track's move and the track.
                Project.undo();
                Project.undo();
                Project.undo();
                Mixer.sync();
                check(Mixer.rowOf(test.effectStrip) === 0, "the strip is back in its row");
            }
        },
        () => {
            window.pageActions[2].trigger();
            check(window.pageStack.currentItem.roll !== undefined, "switch to Edit");
            check(TestHelper.openFirstNotes(), "show the demo's notes");
            window.pageStack.currentItem.roll.refresh();
        },
        () => {
            const roll = window.pageStack.currentItem.roll;
            check(roll.hasInstrument && window.pageStack.currentItem.title === i18nc("@title %1 is the name of an instrument track", "Edit — %1", roll.instrumentName),
                  "the piano roll shows the instrument with notes");
            // Beside the notes: the instruments, in the Arrange page's
            // track headers.
            const edit = window.pageStack.currentItem;
            check(edit.instrumentList.visible && edit.instrumentList.width > 0
                  && edit.instrumentList.width === window.trackHeaderWidth
                  && edit.instrumentList.header(roll.trackIndex)?.current === true,
                  "the Edit page lists the instruments, as wide as the Arrange page's headers");
            // The list can be put away.
            const listToggle = edit.editActions[23];
            const rollWidth = roll.width;
            listToggle.trigger();
            check(!edit.instrumentsShown && !edit.instrumentList.visible && roll.width > rollWidth, "hide the list of tracks");
            listToggle.trigger();
            check(edit.instrumentsShown && edit.instrumentList.visible && roll.width === rollWidth, "show the list of tracks again");
            // Used, the action still follows the setting.
            AppSettings.chooseEditInstrumentsShown(false);
            check(!listToggle.checked, "the list's action follows the setting after it was used");
            AppSettings.chooseEditInstrumentsShown(true);
            check(listToggle.checked, "in both directions");
            // Below the instruments: the master, which opens to rows like
            // a track's, named by its ID.
            const master = edit.instrumentList.master;
            const masterId = Tracks.master.trackId;
            const masterStrip = () => {
                Mixer.sync();
                return Mixer.get(Tracks.master.strip);
            };
            check(master.visible && !master.expanded && master.rows.length === 0
                  && masterId !== "" && masterStrip().kind === Mixer.MasterStrip,
                  "the master is listed below the tracks, closed, and knows its strip");
            check(master.expandButton.height > 0 && master.height === edit.instrumentList.trackHeight,
                  "its header is as high as a track's");
            master.expandButton.click();
            check(master.expanded && master.rows.length >= 2
                  && master.rowHeader(0).height === edit.instrumentList.laneHeight
                  && master.rows[0].kind === Automation.VolumeLane
                  && master.rows.every(r => r.kind !== Automation.PanLane && r.kind !== Automation.SendsGroup),
                  "the master shows its fader and its effects, and no pan or sends");
            const masterFader = master.rowHeader(0);
            const masterLevel = Automation.rowControl(masterId, 0).value;
            Automation.setRowValue(masterId, 0, -3);
            masterFader.readValue();
            check(Automation.rowControl(masterId, 0).value === -3 && masterFader.clearButton.enabled
                  && masterStrip().volumeDb === -3,
                  "the master's row moves the master's fader");
            Project.undo();
            masterFader.readValue();
            check(Automation.rowControl(masterId, 0).value === masterLevel, "as one undo step");
            // Its Effects row adds an effect to the master's strip, and the
            // effect's heading bypasses and removes it there.
            const masterRows = () => Tracks.master.rows;
            const masterEffects = masterRows().findIndex(r => r.kind === Automation.EffectsGroup);
            const masterInserts = masterStrip().inserts.length;
            Automation.setRowOpen(masterId, masterEffects, true);
            check(master.rowHeader(masterEffects).addAction.visible && Mixer.addInsert(Tracks.master.strip, 0),
                  "the master's Effects row adds an effect");
            Tracks.sync();
            const masterEffect = masterRows().findIndex(r => r.kind === Automation.DeviceGroup && r.item === masterInserts);
            check(masterStrip().inserts.length === masterInserts + 1 && masterEffect > masterEffects
                  && masterRows()[masterEffects].count === masterInserts + 1,
                  "which is a heading under it");
            // With a second effect, the first moves past it from its menu.
            const added = () => masterStrip().inserts.slice(masterInserts);
            // (The rows are made anew when their number changes.)
            const mover = () => master.rowHeader(masterEffect);
            check(mover().moveUpAction.visible && !mover().moveDownAction.enabled, "an only effect has nowhere to move");
            check(Mixer.addInsert(Tracks.master.strip, 1), "a second effect");
            Tracks.sync();
            const order = added();
            check(order.length === 2 && order[0] !== order[1]
                  && mover().moveDownAction.enabled && mover().moveUpAction.enabled === (masterInserts > 0),
                  "the first of two effects can move down");
            mover().moveDownAction.trigger();
            Tracks.sync();
            check(added()[0] === order[1] && added()[1] === order[0] && Project.undoText === "Move Device",
                  "Move Effect Down moves it past the next");
            // The row is the other effect's now, which is first.
            check(mover().moveUpAction.enabled === (masterInserts > 0) && mover().moveDownAction.enabled,
                  "the rows say where each can go after the move");
            const second = master.rowHeader(masterEffect + 1);
            check(second.isEffect && second.moveUpAction.enabled && !second.moveDownAction.enabled, "the last effect moves up only");
            second.moveUpAction.trigger();
            Tracks.sync();
            check(added()[0] === order[0] && added()[1] === order[1], "Move Effect Up moves it back");
            Project.undo();
            Tracks.sync();
            check(added()[0] === order[1] && added()[1] === order[0], "one undo takes one move back");
            Project.undo();
            Tracks.sync();
            check(added()[0] === order[0] && added()[1] === order[1], "and the next the other");
            Project.undo();
            Tracks.sync();
            check(added().length === 1, "and the second effect with the next undo");
            const masterBypass = master.rowHeader(masterEffect).deviceSwitch;
            masterBypass.click();
            check(!masterRows()[masterEffect].enabled && masterRows()[masterEffects].on === masterInserts,
                  "an effect of the master is bypassed from its heading");
            Project.undo();
            master.rowHeader(masterEffect).removeAction.trigger();
            Tracks.sync();
            check(masterStrip().inserts.length === masterInserts
                  && masterRows().filter(r => r.kind === Automation.DeviceGroup).length === masterInserts,
                  "and removed");
            // Remove, add: the master is as it was.
            Project.undo();
            Project.undo();
            Tracks.sync();
            check(masterStrip().inserts.length === masterInserts, "undo takes the effect back off");
            Automation.setRowOpen(masterId, masterEffects, false);
            master.expandButton.click();
            check(!master.expanded && master.rows.length === 0, "the master closes again");
            // Under the velocity lane: the instrument's automation lanes,
            // named beside them, toggled from the toolbar.
            const lanes = roll.laneCount;
            // Arming a control that has no lane for writing gives it one.
            Automation.setExpanded(test.trackId(roll.trackIndex), true);
            const free = Tracks.get(roll.trackIndex).rows.findIndex(r => r.kind <= Automation.DeviceParamLane && r.lane < 0);
            Automation.setRowMode(test.trackId(roll.trackIndex), free, Automation.LaneWrite);
            Automation.setRowMode(test.trackId(roll.trackIndex), free, Automation.LaneRead);
            roll.refresh();
            check(roll.laneCount === lanes + 1 && roll.lanesHeight > 0
                  && roll.lanesHeight <= roll.laneCount * roll.laneHeight,
                  "the Edit page shows the track's automation lanes");
            // The row's eye takes its lane from under the notes and
            // brings it back; the lane is still there.
            const laneTrack = edit.instrumentList.header(roll.trackIndex);
            const eyed = () => laneTrack.rowHeader(free);
            Tracks.sync();
            check(eyed().laneEye.enabled && eyed().laneShown, "a row with a lane has an eye");
            const eyeless = laneTrack.rowHeader(free === 0 ? 1 : 0);
            check(eyeless.lane >= 0 || (eyeless.laneEye.visible && !eyeless.laneEye.enabled && eyeless.laneEye.width === eyed().laneEye.width),
                  "a control without a lane keeps the eye's place, empty");
            const laneUndo = Project.undoText;
            eyed().laneEye.click();
            Tracks.sync();
            roll.refresh();
            check(roll.laneCount === lanes && !eyed().laneShown && eyed().lane >= 0 && Project.undoText === laneUndo,
                  "the eye takes the lane's row from under the notes, and is no undo step");
            check(roll.lanes.length === lanes, "the names beside the rows follow");
            eyed().laneEye.click();
            Tracks.sync();
            roll.refresh();
            check(roll.laneCount === lanes + 1 && eyed().laneShown && roll.lanes.length === lanes + 1,
                  "and brings it back");
            const lanesToggle = edit.editActions[25];
            lanesToggle.trigger();
            check(!edit.lanesShown && roll.lanesHeight === 0, "hide the automation lanes");
            lanesToggle.trigger();
            check(edit.lanesShown && roll.lanesHeight > 0, "show the automation lanes again");
            Project.undo();
            roll.refresh();
            check(roll.laneCount === lanes, "undo removes the lane");
            // A track in front moves the instrument's strip a row on; the Mixer
            // resets its rows, and the strip must survive that.
            test.stripRow = roll.trackIndex;
            addTrackInFront("Strip Test");
            // The current instrument is the selected track's, now the new
            // one; the list beside the notes makes the demo's current again.
            roll.refresh();
            check(roll.trackIndex === 0 && roll.instrumentName === "Strip Test", "a new instrument is the current one");
            const instruments = test.noteRows();
            check(instruments.length === 2 && instruments[1] === test.stripRow + 1,
                  "Tracks says which tracks hold notes");
            // Its notes fade and come back, and are shown again when it
            // becomes the current instrument.
            const list = edit.instrumentList;
            const audio = test.rowWhere(t => t.besideNotes && !t.takesNotes);
            const bus = test.rowWhere(t => !t.besideNotes);
            const listed = list.header(instruments[1]);
            check(listed !== null && listed.visible && listed.height > 0, "the Edit page lists an instrument");
            const audioHeader = list.header(audio);
            check(audio >= 0 && audioHeader !== null && audioHeader.visible && audioHeader.height > 0
                  && !audioHeader.eyeButton.visible && audioHeader.eyePlaceKept
                  && audioHeader.armButton.visible && audioHeader.audioInputButton.visible,
                  "and an audio track: no eye, since it has no notes, and record with its audio input");
            const unlisted = list.header(bus);
            check(bus >= 0 && unlisted !== null && !unlisted.visible && unlisted.height === 0, "and no bus");
            list.setView(instruments[1], PianoRoll.NotesFaded);
            check(roll.noteView(instruments[1]) === PianoRoll.NotesFaded, "fade an instrument's notes");
            // A number that names no view changes nothing.
            list.setView(instruments[1], 7);
            check(roll.noteSetting(instruments[1]) === PianoRoll.NotesFaded, "a view that is none is ignored");
            list.setView(0, PianoRoll.NotesHidden);
            check(roll.noteView(0) === PianoRoll.NotesShown && roll.noteSetting(0) === PianoRoll.NotesHidden,
                  "the current instrument shows in full, however it is set");
            list.setView(0, PianoRoll.NotesShown);
            list.setView(instruments[1], PianoRoll.NotesShown);
            // Each header is the Arrange page's, with an eye that goes
            // round shown, faded and in focus.
            const entry = list.header(instruments[1]);
            check(entry !== null && entry.eyeButton.visible && entry.armButton.visible && entry.midiInputButton.visible
                  && entry.muteButton.visible && entry.soloButton.visible,
                  "an instrument's header: the eye, record with its MIDI input, mute and solo");
            entry.eyeButton.click();
            check(roll.noteSetting(instruments[1]) === PianoRoll.NotesFaded && entry.noteSetting === PianoRoll.NotesFaded
                  && !entry.focused, "the eye fades the notes");
            entry.eyeButton.click();
            check(roll.isFocused(instruments[1]) && entry.focused && entry.noteSetting === PianoRoll.NotesShown,
                  "then puts the instrument in focus");
            entry.eyeButton.click();
            check(!roll.isFocused(instruments[1]) && !entry.focused && roll.noteView(instruments[1]) === PianoRoll.NotesShown,
                  "then shows them as before");
            list.toggleFocus(0);
            check(roll.isFocused(0) && roll.noteView(instruments[1]) === PianoRoll.NotesFaded
                  && roll.noteSetting(instruments[1]) === PianoRoll.NotesShown, "focus fades the others without setting them");
            // Show Notes of…, on a note faded by another's focus: its
            // instrument joins the focus.
            list.showNotes(instruments[1]);
            check(roll.noteView(instruments[1]) === PianoRoll.NotesShown && roll.isFocused(instruments[1]) && roll.isFocused(0),
                  "showing notes that another's focus faded joins the focus");
            list.setView(instruments[1], PianoRoll.NotesFaded);
            list.showNotes(instruments[1]);
            check(roll.noteView(instruments[1]) === PianoRoll.NotesShown, "and ends a fade set while another is in focus");
            list.toggleFocus(instruments[1]);
            list.toggleFocus(0);
            check(!roll.isFocused(0) && roll.noteView(instruments[1]) === PianoRoll.NotesShown, "and the others again");
            // Collapsed, the list is a strip of each instrument's
            // switches, which act as the header's do.
            const fullWidth = list.width;
            const notesWidth = roll.width;
            list.collapseButton.click();
            check(AppSettings.editInstrumentsCollapsed && list.collapsed && list.strip !== null
                  && list.width < fullWidth && roll.width === notesWidth + fullWidth - list.width
                  && !list.master.visible, "the list collapses to a strip and the notes take the room");
        },
        () => {
            const edit = window.pageStack.currentItem;
            const roll = edit.roll;
            const list = edit.instrumentList;
            const instruments = test.noteRows();
            // No frame is drawn between two steps, so the layout is asked.
            list.contentItem.ensurePolished();
            const strip = list.strip;
            const slim = strip.entryAt(instruments[1]);
            const audio = test.rowWhere(t => t.besideNotes && !t.takesNotes);
            const audioEntry = strip.entryAt(audio);
            const other = strip.entryAt(test.rowWhere(t => !t.besideNotes));
            check(slim !== null && slim.visible && slim.height > 0 && !slim.current
                  && slim.pickButton.text === strip.shortName(Tracks.get(instruments[1]).name) && slim.pickButton.text.length === 2
                  && slim.eyeButton.visible && slim.armButton.visible && slim.muteButton.visible && slim.soloButton.visible,
                  "the strip has an instrument's name in short, its eye, record, mute and solo");
            check(other !== null && !other.visible && other.height === 0, "a bus has no place in the strip");
            check(audioEntry !== null && audioEntry.visible && audioEntry.height > 0 && !audioEntry.eyeButton.visible
                  && audioEntry.armButton.visible && audioEntry.muteButton.visible && !audioEntry.current,
                  "an audio track has: its name, record, mute and solo, and no eye");
            const picked = Arrangement.selectedTrack;
            const wasCurrent = roll.trackIndex;
            audioEntry.pickButton.click();
            check(Arrangement.selectedTrack === audio && audioEntry.current && roll.trackIndex === wasCurrent,
                  "its button selects it, and the current instrument stays");
            Arrangement.selectTrack(picked);
            roll.refresh();
            check(roll.trackIndex === wasCurrent && !audioEntry.current, "selection back as it was");
            slim.eyeButton.click();
            check(roll.noteSetting(instruments[1]) === PianoRoll.NotesFaded && slim.eyeButton.setting === PianoRoll.NotesFaded,
                  "the strip's eye fades the notes");
            slim.eyeButton.click();
            check(roll.isFocused(instruments[1]) && slim.eyeButton.inFocus, "then puts the instrument in focus");
            slim.eyeButton.click();
            check(!roll.isFocused(instruments[1]) && roll.noteView(instruments[1]) === PianoRoll.NotesShown,
                  "then shows them as before");
            slim.muteButton.click();
            check(Tracks.get(instruments[1]).muted && slim.muteButton.checked, "the strip mutes its instrument");
            Project.undo();
            check(!Tracks.get(instruments[1]).muted && !slim.muteButton.checked, "undo unmutes it");
            slim.soloButton.click();
            check(Tracks.get(instruments[1]).soloed && slim.soloButton.checked, "the strip solos it");
            Project.undo();
            check(!Tracks.get(instruments[1]).soloed, "undo ends the solo");
            const armed = Tracks.get(instruments[1]).armed;
            slim.armButton.click();
            check(Tracks.get(instruments[1]).armed === !armed && slim.armButton.checked === !armed, "and its record button arms it or ends that");
            Project.undo();
            check(Tracks.get(instruments[1]).armed === armed, "which undo takes back");
            slim.pickButton.click();
            check(roll.trackIndex === instruments[1] && slim.current && !strip.entryAt(0).current
                  && strip.currentIndex === instruments[1],
                  "the strip's first button makes its instrument the current one");
            strip.entryAt(0).pickButton.click();
            check(roll.trackIndex === 0, "and the other one again");
            // The toolbar's button puts the strip away as it does the list.
            const listToggle = edit.editActions[23];
            listToggle.trigger();
            check(!list.visible && AppSettings.editInstrumentsCollapsed, "the Tracks button hides the strip");
            listToggle.trigger();
            check(list.visible && list.collapsed && list.width === list.collapsedWidth, "and shows it again, still collapsed");
            list.collapseButton.click();
            check(!AppSettings.editInstrumentsCollapsed && !list.collapsed && list.strip === null
                  && list.width === window.trackHeaderWidth && list.master.visible
                  && list.header(instruments[1]) !== null,
                  "the same button opens the list again");
            Arrangement.selectTrack(instruments[1]);
            roll.refresh();
            check(roll.trackIndex === test.stripRow + 1, "choosing an instrument makes it the current one");
            // Dragging the velocity lane's edge up makes it taller, but
            // never so tall the notes lose their last three rows.
            const velocity = window.pageStack.currentItem.velocitySize;
            const savedVelocity = velocity.units;
            velocity.begin(roll.velocityHeight, roll.maximumVelocityHeight);
            velocity.drag(Kirigami.Units.gridUnit, false);
            check(Math.abs(roll.velocityHeight - Math.round(velocity.pixels)) < 1, "resize the velocity lane");
            velocity.begin(roll.velocityHeight, roll.maximumVelocityHeight);
            velocity.drag(100000, false);
            check(velocity.pixels <= roll.maximumVelocityHeight + 0.5
                  && roll.velocityHeight === Math.round(Math.min(velocity.pixels, roll.maximumVelocityHeight)),
                  "the velocity lane leaves room for notes");
            velocity.reset();
            check(velocity.units === velocity.defaultUnits, "velocity lane reset");
            velocity.units = savedVelocity;
            AppSettings.setLayoutValue(velocity.key, savedVelocity);
            const notes = TestHelper.pianoNoteCount();
            check(notes === 12, "the demo's instrument has 12 notes");
            // Double-click empty space low in the grid: a note is added,
            // and dragging before letting go sets its length in the same
            // undo step.
            const newX = roll.width * 0.8;
            const newY = roll.height - roll.lanesHeight - roll.velocityHeight - 20;
            roll.press(newX, newY, Qt.LeftButton, 0);
            roll.doubleClick(newX, newY, 0);
            check(TestHelper.pianoNoteCount() === notes + 1, "double-click adds a note");
            roll.motion(newX + Kirigami.Units.gridUnit * 3, newY, 0);
            roll.release(newX + Kirigami.Units.gridUnit * 3, newY, 0);
            check(TestHelper.pianoNoteCount() === notes + 1, "dragging the new note keeps it");
            Project.undo();
            check(TestHelper.pianoNoteCount() === notes, "undo removes it");
            // The toolbar spells the black keys either way.
            const flatsToggle = edit.editActions[26];
            const flats = AppSettings.flatNoteNames;
            flatsToggle.trigger();
            check(AppSettings.flatNoteNames === !flats && roll.flatNoteNames === !flats, "toggle flat note names");
            flatsToggle.trigger();
            check(AppSettings.flatNoteNames === flats && roll.flatNoteNames === flats, "toggle note names back");
            roll.selectAll();
            check(roll.hasSelection, "select all");
            roll.menuKey(roll.keyboardWidth + Kirigami.Units.gridUnit, roll.rulerHeight + Kirigami.Units.gridUnit);
            check(edit.noteMenu.visible && edit.noteMenu.fadedRow === -1 && !edit.pointMenu.visible, "the Menu key opens the notes' menu");
            edit.noteMenu.close();
            // Copy, paste at the playhead, cut: each one undo step.
            check(edit.clipboard.copy.enabled && edit.clipboard.cut.enabled, "selected notes can be copied");
            edit.clipboard.copy.trigger();
            check(roll.hasClipboard && edit.clipboard.paste.enabled, "copied notes can be pasted");
            edit.clipboard.paste.trigger();
            check(TestHelper.pianoNoteCount() === notes * 2, "paste adds the copied notes");
            Project.undo();
            check(TestHelper.pianoNoteCount() === notes, "undo the paste");
            roll.selectAll();
            edit.clipboard.cut.trigger();
            check(TestHelper.pianoNoteCount() === 0 && roll.hasClipboard, "cut takes the notes");
            Project.undo();
            check(TestHelper.pianoNoteCount() === notes, "undo the cut");
            test.transportKeys.toStart.trigger();
            roll.selectAll();
            shoot(window.title, "edit");
        },
        () => {
            const edit = window.pageStack.currentItem;
            check(edit.roll.trackIndex === test.stripRow + 1,
                  "the instrument's track moved a row on (" + test.stripRow + " to " + edit.roll.trackIndex + ")");
            Project.undo();
            Project.undo();
        },
        () => {
            const edit = window.pageStack.currentItem;
            check(edit.roll.trackIndex === test.stripRow, "the instrument's row follows undo");
        },
        () => {
            const keys = TestHelper.pianoKeySum();
            window.pageStack.currentItem.roll.transpose(1);
            check(TestHelper.pianoKeySum() === keys + TestHelper.pianoNoteCount(), "transpose up a semitone");
            Project.undo();
            check(TestHelper.pianoKeySum() === keys, "undo the transpose");
            window.pageActions[0].trigger();
            check(window.pageStack.currentItem.title === i18nc("@title", "Arrange"), "back to Arrange");
            // The notes cut on the Edit page have no place here, and
            // Paste says so.
            const clipboard = window.pageStack.currentItem.clipboard;
            check(Arrangement.hasClipboard && clipboard.paste.enabled, "Paste is there for the notes");
            Project.clearStatus();
            clipboard.paste.trigger();
        },
        () => {
            if (Project.status.context === undefined && test.waits < 10) {
                return false;
            }
            test.waits = 0;
            check(Project.status.context === Project.PasteContext && Project.status.reason === Project.PasteElsewhere
                  && projectMessage.text(Project.status) !== "", "a paste with no place says why: "
                  + projectMessage.text(Project.status));
            Project.clearStatus();
            // Clips: copy them all, paste them at the playhead, undo.
            const clipboard = window.pageStack.currentItem.clipboard;
            const clips = TestHelper.clipCount();
            Arrangement.selectAll();
            // From the first audio track down, where they came from.
            let audio = 0;
            while (Tracks.get(audio).kind !== Tracks.AudioTrack) {
                audio += 1;
            }
            Arrangement.selectTrack(audio);
            check(clipboard.copy.enabled, "selected clips can be copied");
            clipboard.copy.trigger();
            clipboard.paste.trigger();
            check(TestHelper.clipCount() === clips * 2, "paste adds the copied clips");
            Project.undo();
            check(TestHelper.clipCount() === clips, "undo the paste of clips");
            test.transportKeys.toStart.trigger();
            // A time range: the looped stretch, selected on every track.
            Transport.toggleLoop(false);
            window.pageStack.currentItem.timeActions[2].trigger();
        },
        () => {
            if (!Arrangement.hasTimeRange && test.waits < 10) {
                return false;
            }
            test.waits = 0;
            const page = window.pageStack.currentItem;
            const [insertTime, deleteTime] = Array.from(page.timeActions);
            check(Arrangement.hasTimeRange && insertTime.enabled && deleteTime.enabled,
                  "the loop range becomes the time range");
            const steps = [[insertTime, "Insert Time"], [page.editActions[2], "Delete in Time Range"],
                           [deleteTime, "Delete Time"]];
            for (const [action, name] of steps) {
                action.trigger();
                check(Project.undoText === name && name in editNames.names, "time range: " + name);
                Project.undo();
            }
            Transport.toggleLoop(false);
        },
        () => {
            window.playAction.trigger();
            check(Transport.playing, "play");
            window.playAction.trigger();
            check(!Transport.playing, "stop");
        },
        () => {
            // The export ran in the background meanwhile; give a slow
            // machine more time.
            if (Exporter.running && test.waits < 75) {
                return false;
            }
            check(!Exporter.running, "export finished");
            check(exportMessage.context === Project.ExportContext && exportMessage.reason === Project.Exported,
                  "export reported done: " + projectMessage.text(exportMessage));
            check(TestHelper.fileExists(exportUrl + ".wav"), "exported file has its extension");
            console.info("export message:", projectMessage.text(exportMessage));
            // Nothing to export from an empty range: refused up front.
            const refused = Exporter.start(exportUrl, Exporter.Bars, 3, 2, 0, 0, 48000, false);
            check(refused.context === Project.ExportContext && refused.reason === Project.EmptyRange,
                  "empty range refused");
            window.openExport().close();
        },
        () => {
            // A sampler's Sample row lists the samples the sampler was
            // given, and takes files: in place of the one that plays, or
            // as another to switch to. The exported song is the file.
            Tracks.add(Tracks.InstrumentTrack, "Hits");
            let row = -1;
            for (let i = 0; i < Tracks.count; i++) {
                if (Tracks.get(i).name === "Hits") {
                    row = i;
                }
            }
            Automation.setExpanded(test.trackId(row), true);
            const rows = () => Tracks.get(row).rows;
            const sampleRow = () => rows().findIndex(r => r.sampler !== "");
            // The sampler is one of the instruments; which, the rows say.
            Instruments.refresh();
            for (let i = 0; i < Instruments.count && sampleRow() < 0; i++) {
                Tracks.setInstrument(row, i, Instruments.revision);
                Automation.setRowOpen(test.trackId(row), rows().findIndex(r => r.kind === Automation.InstrumentGroup), true);
            }
            const at = sampleRow();
            const instrument = rows().findIndex(r => r.kind === Automation.InstrumentGroup);
            check(at === instrument + 1 && rows()[at].control === "named" && rows()[at].choices.length === 0,
                  "a sampler's Sample row comes first, without a sample (row " + at + ")");
            const sampler = rows()[at].sampler;
            const arrange = window.pageStack.currentItem;
            arrange.trackHeaders?.forceLayout();
            const sampleHeader = arrange.trackHeaders?.itemAtIndex(row)?.rowHeader(at) ?? null;
            const box = sampleHeader?.choiceBox ?? null;
            const shown = () => {
                sampleHeader?.readValue();
                return [box?.visible, box?.enabled, box?.count, box?.currentIndex, box?.displayText].join();
            };
            check(shown() === "true,false,0,-1,No Sample" && sampleHeader.addSampleButton.visible
                  && !sampleHeader.replaceSampleAction.enabled && !sampleHeader.removeSampleAction.enabled,
                  "an empty sampler's row says so and offers to add a sample (" + shown() + ")");
            // The row asks the window for a file: its button adds one.
            const file = exportUrl + ".wav";
            sampleHeader?.addSampleButton.clicked();
            const dialog = window.pickSample(sampler, -1);
            check(dialog.visible && dialog.title === "Add Sample", "the Add Sample button opens the window's file dialog");
            dialog.take(file);
            dialog.close();
            check(rows()[at].choices.length === 1 && rows()[at].choices[0] === "demo-export"
                  && rows()[at].sampleMissing.length === 0 && !rows()[at].automatable,
                  "a first sample is the row's one option: " + rows()[at].choices);
            check(shown() === "true,true,1,0,demo-export" && !sampleHeader.canReset,
                  "which the box shows, with nothing to reset to (" + shown() + ")");
            // Another one goes last and plays.
            Tracks.addSample(sampler, "file://" + TestHelper.makeFilesTest() + "/found/snare.wav");
            check(rows()[at].choices.length === 2 && rows()[at].choices[1] === "snare" && rows()[at].automatable
                  && Automation.rowControl(test.trackId(row), at).choice === 1,
                  "an added sample goes last and plays: " + rows()[at].choices);
            check(shown() === "true,true,2,1,snare", "the box lists the samples and nothing else (" + shown() + ")");
            box?.activated(0);
            check(Automation.rowControl(test.trackId(row), at).choice === 0 && shown() === "true,true,2,0,demo-export",
                  "choosing a sample in the box switches to it");
            // Replace is about the sample the row shows, in its place.
            sampleHeader?.replaceSampleAction.trigger();
            check(dialog.visible && dialog.title === "Replace Sample" && dialog.at === 0, "Replace Sample asks for a file for that place");
            dialog.take("file://" + TestHelper.makeFilesTest() + "/found/snare.wav");
            dialog.close();
            check(rows()[at].choices.length === 2 && rows()[at].choices[0].startsWith("snare")
                  && Automation.rowControl(test.trackId(row), at).choice === 0 && Project.undoText === "Replace Sample",
                  "a replaced sample keeps its place: " + rows()[at].choices);
            Project.undo();
            // A sample whose file has gone shows on its row while the
            // row shows that sample.
            box?.activated(1);
            sampleHeader?.readValue();
            check(!sampleHeader.sampleMissing, "the samples are where the project says");
            // So is Remove.
            sampleHeader?.removeSampleAction.trigger();
            check(rows()[at].choices.length === 1 && rows()[at].choices[0] === "demo-export" && shown() === "true,true,1,0,demo-export",
                  "removing takes the one the row shows off the list: " + rows()[at].choices);
            Project.undo();
            check(rows()[at].choices.length === 2 && Automation.rowControl(test.trackId(row), at).choice === 1, "as one undo step");
        },
        () => {
            // A project with a file outside it and a missing one.
            filesDir = TestHelper.makeFilesTest();
            check(filesDir !== "", "make the files test project");
            const url = "file://" + filesDir + "/Files";
            const result = Project.openProject(url);
            check(result.context === undefined, "open the files test project");
            check(Project.recentProjects.length === 1 && Project.recentProjects[0] === filesDir + "/Files",
                  "an opened project is recent");
            check(Project.fileName(Project.recentProjects[0]) === "Files" && Project.fileName(filesDir + "/Files/") === "Files",
                  "a recent project is called by its folder, with or without a slash at its end");
            check(window.openRecentAction.children.length === 1 && window.openRecentAction.children[0].text === "Files",
                  "the Open Recent menu calls it so");
            check(Project.missingCount === 1 && Project.missingFiles[0] === filesDir + "/moved/snare.wav",
                  "missing file found");
            check(Project.fileName(Project.missingFiles[0]) === "snare.wav", "a missing file is called by its name");
            check(Project.missingClipCount(0) === 1, "missing file's clips counted");
            check(Project.externalCount === 1, "file outside the project found");
            window.opened(result, url);
            check(window.relinkDialog.visible, "relink dialog offered");
        },
        () => {
            shoot(window.title, "relink");
        },
        () => {
            check(Project.relink(0, "file://" + filesDir + "/found/snare.wav") === 1, "relink");
            check(Project.missingCount === 0, "nothing missing after relink");
            check(!window.relinkDialog.opened, "relink dialog closes when nothing is missing");
            check(Project.undoText === "Relink Audio" && Project.undoText in editNames.names, "relink undoes");
            check(Project.externalCount === 2, "both files are outside the project");
            check(Project.collectFiles() === 2, "collect copies both files");
            check(Project.externalCount === 0, "nothing outside the project after collect");
            check(Project.undoText === "Collect Audio Files" && Project.undoText in editNames.names,
                  "collect undoes");
            Project.undo();
            check(Project.externalCount === 2, "undo collect");
            Project.redo();
            check(Project.externalCount === 0, "redo collect");
            // Unsaved changes: replacing the project asks first.
            check(Project.modified, "collect is an unsaved change");
            window.fileActions[0].trigger();
            check(window.unsavedDialog.visible, "New asks about unsaved changes");
        },
        () => {
            shoot(window.title, "unsaved");
        },
        () => {
            window.unsavedDialog.reject();
            check(Tracks.count === 1, "cancel keeps the project");
            window.fileActions[0].trigger();
            window.unsavedDialog.discarded();
            check(!window.unsavedDialog.opened, "discard closes the question");
            check(Tracks.count === 0 && !Project.modified, "discard makes the new project");
            check(!TestHelper.fileExists("file://" + filesDir + "/Files/Files.kadence.autosave"),
                  "discarding removes the autosave");
        },
        () => {
            // The welcome placeholder lists the recent project.
            shoot(window.title, "welcome");
            check(TestHelper.offerTestRecovery(), "leave unsaved work behind");
            Project.tick();
            check(Project.recoveryCount === 1 && Project.recoveryName(0) === "", "unsaved untitled work offered");
            window.recoveryDialog.open();
        },
        () => {
            shoot(window.title, "recover");
        },
        () => {
            const result = Project.recoverSession(0);
            check(result.context === undefined, "recover");
            check(Tracks.count === 1 && Tracks.get(0).name === "Recovered", "recovered tracks");
            check(Project.modified && !Project.savedBefore, "recovered work is unsaved");
            check(Project.recoveryCount === 0 && !window.recoveryDialog.opened, "nothing left to recover");
            // Open Recent goes through the same question.
            window.openRecent(0);
            check(window.unsavedDialog.visible, "Open Recent asks about unsaved changes");
            window.unsavedDialog.discarded();
            check(Project.name === "Files" && Tracks.count === 1, "open recent");
            // A take in progress is unsaved work too, though the project
            // itself has no changes yet.
            Tracks.setArmed(0, true);
            check(Project.save().context === undefined && !Project.modified, "save with the track armed");
            Transport.toggleRecord();
            check(Transport.recording && !Project.modified, "a take in progress is not in the project yet");
        },
        () => {
            // Until the take holds some audio.
            if (Transport.timeText === "0:00.0" && test.waits < 75) {
                return false;
            }
            window.fileActions[0].trigger();
            check(!Transport.recording && Project.undoText === "Record Audio", "New ends the take and keeps it");
            check(window.unsavedDialog.visible, "New asks about the take");
            window.unsavedDialog.reject();
            check(Project.name === "Files" && Tracks.count === 1, "cancel keeps the project and the take");
            Project.undo();
            check(!Project.modified, "without the take nothing is unsaved");
        },
        () => {
            settingsPage = window.openSettings(SettingsPage.Tab.General);
            check(settingsPage !== null, "open settings");
        },
        () => {
            check(settingsPage.currentTab === 0, "settings open on General");
            shoot(settingsPage.Window.window.title, "settings-general");
            settingsPage.currentTab = 1;
        },
        () => {
            shoot(settingsPage.Window.window.title, "settings");
            settingsPage.currentTab = 2;
        },
        () => {
            // The stub offers two devices and a program: hardware is used
            // by default, programs only when turned on.
            const keys = "Midi-Bridge:USB Keyboard (capture)";
            if (Engine.backendKind === Engine.StubBackend) {
                check(AppSettings.midiSourceNames.includes(keys), "stub MIDI device listed");
                check(AppSettings.midiInputNames.includes(keys), "hardware used by default");
                check(!AppSettings.midiInputNames.includes("Sequencer:out"), "programs not used by default");
                check(AppSettings.midiLabel(keys) === "USB Keyboard (capture)", "MIDI label without the program");
                AppSettings.useMidiSource("Sequencer:out", true);
                check(AppSettings.midiInputNames.includes("Sequencer:out"), "turn a program on");
                AppSettings.useMidiSource("Sequencer:out", false);
                check(!AppSettings.midiInputNames.includes("Sequencer:out"), "and off again");
            }
            shoot(settingsPage.Window.window.title, "settings-midi");
        },
        () => {
            if (!window.smokeTest) {
                return;
            }
            // Pick from what the engine offers: the stub has several devices,
            // the real engine (silent without a server) has one.
            const device = Engine.deviceNames.length - 1;
            const rate = Engine.sampleRates[Engine.sampleRates.length - 1];
            const size = Engine.bufferSizes[1];
            check(Engine.applyAudioSettings(device, rate, size), "apply good audio settings");
            check(Engine.deviceIndex === device && Engine.sampleRate === rate && Engine.bufferSize === size,
                  "settings took effect");
            // Without an audio server the real engine reports AudioFailed;
            // only a settings error must be gone.
            check(Engine.errorContext === (Engine.running ? Engine.NoError : Engine.AudioFailed),
                  "only a failed engine reported after good settings");
            check(!Engine.applyAudioSettings(0, 12345, size), "bad sample rate refused");
            check(Engine.sampleRate === rate, "old settings kept after refusal");
            check(Engine.errorContext === Engine.ApplyingSettings
                  && Engine.errorKind === Engine.UnsupportedSampleRate
                  && Engine.errorNumber === 12345, "refusal reported as data");
            check(engineError.text === i18nc("@info %1 is the reason, a full sentence",
                                             "Could not change the audio settings. %1",
                                             i18nc("@info %1 is a number",
                                                   "The audio device does not support a sample rate of %1 Hz.",
                                                   (12345).toLocaleString(Qt.locale(), "f", 0))),
                  "refusal worded in QML");
            check(!Engine.applyAudioSettings(0, rate, 100), "bad buffer size refused");
            check(Engine.errorKind === Engine.UnsupportedBufferSize && Engine.errorNumber === 100
                  && engineError.reason === i18ncp("@info",
                                                   "The audio device does not support a buffer size of %1 sample.",
                                                   "The audio device does not support a buffer size of %1 samples.",
                                                   100),
                  "buffer size refusal worded with plural");
            check(!Engine.applyAudioSettings(Engine.deviceNames.length + 3, rate, size),
                  "unknown device index refused");
            check(Engine.errorKind === Engine.InvalidDeviceChoice
                  && Engine.errorNumber === Engine.deviceNames.length + 3, "bad device index reported");
            // Leave a known state in the config file for the test to read
            // (the stub offers 44100 and 512; a running server may not).
            const finalRate = Engine.sampleRates.includes(44100) ? 44100 : rate;
            const finalSize = Engine.bufferSizes.includes(512) ? 512 : size;
            check(Engine.applyAudioSettings(Math.min(1, device), finalRate, finalSize), "apply final settings");
            check(Engine.errorContext === (Engine.running ? Engine.NoError : Engine.AudioFailed),
                  "settings error cleared by good settings");
        },
        () => {
            // Older Kirigami (KF 6.13 in Debian 13) has no PageStack.closeDialog();
            // the dialog layer is its own window, so close that instead.
            const stack = settingsPage.Kirigami.PageStack;
            if (typeof stack.closeDialog === "function") {
                stack.closeDialog();
            } else {
                settingsPage.Window.window.close();
            }
            window.openAbout();
            check(window.pageStack.layers.depth === 2, "open About");
            window.openAbout();
            check(window.pageStack.layers.depth === 2, "About opened only once");
        },
        () => {
            shoot(window.title, "about");
        },
        () => {
            check(window.aboutAction.checked && !window.pageActions[0].checked,
                  "the drawer marks About while it is open");
            // Picking About again (which unchecks it first) keeps it open
            // and marked.
            window.aboutAction.trigger();
            check(window.pageStack.layers.depth === 2 && window.aboutAction.checked,
                  "picking About again keeps it open and marked");
            // What Escape does.
            window.closeAbout();
            check(window.pageStack.layers.depth === 1 && !window.aboutAction.checked
                  && window.pageActions[0].checked,
                  "closing About marks the page again");
            window.closeAbout();
            check(window.pageStack.layers.depth === 1, "closing About twice is harmless");
            window.openAbout();
        },
        () => {
            // Picking a page in the drawer leaves About.
            window.pageActions[0].trigger();
            check(window.pageStack.layers.depth === 1, "a page action closes About");
            check(window.pageActions[0].checked && !window.aboutAction.checked,
                  "the drawer marks the page again after About");
        }
    ]

    Timer {
        interval: 400
        repeat: true
        running: true
        onTriggered: {
            if (test.step < test.steps.length) {
                // Advance first so a step that throws can't repeat forever.
                const current = test.step;
                test.step += 1;
                try {
                    // A step returning false isn't ready: run it again.
                    if (test.steps[current]() === false) {
                        test.step = current;
                        test.waits += 1;
                    }
                } catch (error) {
                    test.check(false, "step " + current + " threw: " + error);
                }
                return;
            }
            stop();
            console.info("smoke test:", test.failures === 0 ? "passed" : "FAILED");
            TestHelper.removeTempFiles();
            Qt.exit(test.failures === 0 ? 0 : 3);
        }
    }
}
