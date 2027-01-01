// SPDX-License-Identifier: MIT

import QtQuick
import QtQuick.Controls as QQC2
import org.kde.kirigami as Kirigami

import io.github.octodillo.daw

// The Edit page: the piano roll with the notes of every instrument along
// the whole song and the audio clips behind them, and the list of the
// instrument and audio tracks at its left, which says how each
// instrument's notes show and which instrument is the current one: the
// selected track's, which takes new notes. All editing goes through
// PianoRoll.
Kirigami.Page {
    id: page

    // Touch drags on the piano roll pan and edit; the page row must not
    // take them for swiping between pages (see ArrangePage).
    Kirigami.ColumnView.preventStealing: true

    property list<Kirigami.Action> transportActions

    // The placeholder's button was pressed: notes need an instrument track.
    signal instrumentWanted()

    // The velocity lane's height, dragged at its upper edge. The lane gets
    // less when the window is too short to leave the notes three rows.
    readonly property LayoutSize velocitySize: LayoutSize {
        key: "VelocityLaneHeight"
        defaultUnits: 4
        minimumUnits: 2
        maximumUnits: 20
    }
    readonly property bool instrumentsShown: AppSettings.editInstrumentsShown
    // What an instrument's header menu does to its track. The keys for
    // them belong to the Arrange page, which shows the selected track.
    readonly property TrackActions selected: TrackActions {
        active: page.visible
        onRenameRequested: (row) => instrumentList.rename(row)
    }
    readonly property bool lanesShown: AppSettings.editLanesShown
    readonly property alias roll: roll
    // A focused fader or combo box has the arrow keys before they
    // transpose, and a combo box the letters (see KeyFocus).
    readonly property KeyFocus keys: applicationWindow().keyFocus
    readonly property bool arrowKeysFree: !keys.arrows
    readonly property alias instrumentList: instrumentList
    readonly property alias noteMenu: noteMenu
    readonly property alias pointMenu: pointMenu
    readonly property alias lyricFields: lyricFields
    readonly property alias ipaPalette: sounds
    readonly property alias verseDialog: verseDialog

    title: roll.hasInstrument ? i18nc("@title %1 is the name of an instrument track", "Edit — %1", roll.instrumentName)
                              : i18nc("@title", "Edit")
    padding: 0

    Kirigami.Theme.colorSet: Kirigami.Theme.View
    Kirigami.Theme.inherit: false

    readonly property ClipboardActions clipboard: ClipboardActions {
        target: roll
        active: page.visible
        hasSelection: roll.hasSelection || roll.hasPoints
        pasteTooltip: i18nc("@info:tooltip", "Paste at the mouse pointer, or else at the playhead")
    }

    readonly property Kirigami.Action pasteToRow: Kirigami.Action {
        text: i18nc("@action:inmenu paste notes with their pitches moved to the row under the mouse pointer", "Paste at Pointer Pitch")
        icon.name: "edit-paste"
        shortcut: "Ctrl+Shift+V"
        enabled: page.clipboard.paste.enabled
        displayHint: Kirigami.DisplayHint.AlwaysHide
        onTriggered: roll.pasteToRow()
    }

    // Begins typing lyrics at the first selected note.
    readonly property Kirigami.Action editLyrics: Kirigami.Action {
        text: i18nc("@action:inmenu type the words sung on the selected notes", "Edit Lyrics")
        icon.name: "edit-rename"
        // Enter is its key while the keyboard is the notes' (see
        // `pointer`): as a shortcut it would take Enter from every
        // button and text field of the window.
        enabled: page.visible && roll.hasSelection
        displayHint: Kirigami.DisplayHint.AlwaysHide
        onTriggered: roll.editLyrics()
    }
    readonly property Kirigami.Action lyricsFromText: Kirigami.Action {
        text: i18nc("@action:inmenu spread a text over the selected notes as their lyrics", "Lyrics from Text…")
        icon.name: "insert-text"
        enabled: page.visible && roll.hasSelection
        displayHint: Kirigami.DisplayHint.AlwaysHide
        onTriggered: verseDialog.open()
    }
    readonly property Kirigami.Action showLyrics: Kirigami.Action {
        text: i18nc("@action:button show the words sung on the notes", "Lyrics")
        icon.name: "draw-text"
        checkable: true
        checked: AppSettings.editLyricsShown
        enabled: page.visible
        tooltip: i18nc("@info:tooltip", "Write the lyrics of the notes on them")
        onToggled: AppSettings.chooseEditLyricsShown(checked)
    }

    readonly property list<Kirigami.Action> editActions: [
        Kirigami.Action {
            text: i18nc("@action:button", "Quantize")
            icon.name: "snap-nodes-cusp"
            shortcut: page.keys.letters ? "" : "Q"
            enabled: page.visible && roll.hasSelection
            tooltip: i18nc("@info:tooltip", "Move the selected notes onto the grid")
            onTriggered: roll.quantize(1.0, false)
        },
        Kirigami.Action {
            text: i18nc("@action:inmenu", "Quantize Starts and Ends")
            shortcut: page.keys.letters ? "" : "Shift+Q"
            enabled: page.visible && roll.hasSelection
            displayHint: Kirigami.DisplayHint.AlwaysHide
            onTriggered: roll.quantize(1.0, true)
        },
        Kirigami.Action {
            text: i18nc("@action:inmenu", "Quantize 50%")
            enabled: page.visible && roll.hasSelection
            displayHint: Kirigami.DisplayHint.AlwaysHide
            onTriggered: roll.quantize(0.5, false)
        },
        Kirigami.Action {
            separator: true
            displayHint: Kirigami.DisplayHint.AlwaysHide
        },
        Kirigami.Action {
            text: i18nc("@action:inmenu", "Transpose Up")
            icon.name: "go-up"
            shortcut: page.arrowKeysFree ? "Up" : ""
            enabled: page.visible && roll.hasSelection
            displayHint: Kirigami.DisplayHint.AlwaysHide
            onTriggered: roll.transpose(1)
        },
        Kirigami.Action {
            text: i18nc("@action:inmenu", "Transpose Down")
            icon.name: "go-down"
            shortcut: page.arrowKeysFree ? "Down" : ""
            enabled: page.visible && roll.hasSelection
            displayHint: Kirigami.DisplayHint.AlwaysHide
            onTriggered: roll.transpose(-1)
        },
        Kirigami.Action {
            text: i18nc("@action:inmenu", "Octave Up")
            shortcut: page.arrowKeysFree ? "Shift+Up" : ""
            enabled: page.visible && roll.hasSelection
            displayHint: Kirigami.DisplayHint.AlwaysHide
            onTriggered: roll.transpose(12)
        },
        Kirigami.Action {
            text: i18nc("@action:inmenu", "Octave Down")
            shortcut: page.arrowKeysFree ? "Shift+Down" : ""
            enabled: page.visible && roll.hasSelection
            displayHint: Kirigami.DisplayHint.AlwaysHide
            onTriggered: roll.transpose(-12)
        },
        Kirigami.Action {
            text: i18nc("@action:inmenu", "Legato")
            enabled: page.visible && roll.hasSelection
            displayHint: Kirigami.DisplayHint.AlwaysHide
            onTriggered: roll.legato()
        },
        Kirigami.Action {
            text: i18nc("@action:inmenu", "Glue")
            enabled: page.visible && roll.hasSelection
            displayHint: Kirigami.DisplayHint.AlwaysHide
            onTriggered: roll.glue()
        },
        Kirigami.Action {
            text: i18nc("@action:inmenu", "Fix Overlaps")
            enabled: page.visible && roll.hasSelection
            displayHint: Kirigami.DisplayHint.AlwaysHide
            onTriggered: roll.fixOverlaps()
        },
        Kirigami.Action {
            text: i18nc("@action:inmenu", "Humanize")
            enabled: page.visible && roll.hasSelection
            displayHint: Kirigami.DisplayHint.AlwaysHide
            onTriggered: roll.humanize()
        },
        Kirigami.Action {
            text: i18nc("@action:inmenu", "Reverse")
            enabled: page.visible && roll.hasSelection
            displayHint: Kirigami.DisplayHint.AlwaysHide
            onTriggered: roll.reverse()
        },
        Kirigami.Action {
            text: roll.selectionMuted ? i18nc("@action:inmenu", "Unmute Notes")
                                      : i18nc("@action:inmenu", "Mute Notes")
            icon.name: "audio-volume-muted"
            shortcut: page.keys.letters ? "" : "M"
            enabled: page.visible && roll.hasSelection
            displayHint: Kirigami.DisplayHint.AlwaysHide
            onTriggered: roll.toggleMute()
        },
        Kirigami.Action {
            separator: true
            displayHint: Kirigami.DisplayHint.AlwaysHide
        },
        Kirigami.Action {
            text: i18nc("@action:inmenu", "Split at Playhead")
            icon.name: "edit-cut"
            shortcut: "Ctrl+E"
            enabled: page.visible && roll.hasSelection
            displayHint: Kirigami.DisplayHint.AlwaysHide
            onTriggered: roll.splitAtPlayhead()
        },
        Kirigami.Action {
            text: i18nc("@action:inmenu", "Duplicate")
            icon.name: "edit-duplicate"
            shortcut: "Ctrl+D"
            enabled: page.visible && roll.hasSelection
            displayHint: Kirigami.DisplayHint.AlwaysHide
            onTriggered: roll.duplicate()
        },
        Kirigami.Action {
            text: i18nc("@action:inmenu", "Delete")
            icon.name: "edit-delete"
            shortcut: StandardKey.Delete
            enabled: page.visible && (roll.hasSelection || roll.hasPoints)
            displayHint: Kirigami.DisplayHint.AlwaysHide
            onTriggered: roll.deleteSelection()
        },
        Kirigami.Action {
            text: i18nc("@action:inmenu", "Select All")
            icon.name: "edit-select-all"
            shortcut: StandardKey.SelectAll
            enabled: page.visible && roll.hasInstrument
            displayHint: Kirigami.DisplayHint.AlwaysHide
            onTriggered: roll.selectAll()
        },
        Kirigami.Action {
            text: i18nc("@action:inmenu select the looped stretch of time and its notes", "Select Loop Range")
            shortcut: "Ctrl+Shift+L"
            enabled: page.visible && roll.hasInstrument && Transport.looping
            displayHint: Kirigami.DisplayHint.AlwaysHide
            onTriggered: roll.selectLoopRange()
        },
        Kirigami.Action {
            separator: true
            displayHint: Kirigami.DisplayHint.AlwaysHide
        },
        Kirigami.Action {
            text: i18nc("@action:inmenu", "Zoom In")
            icon.name: "zoom-in"
            shortcut: StandardKey.ZoomIn
            enabled: page.visible
            displayHint: Kirigami.DisplayHint.AlwaysHide
            onTriggered: roll.zoom(1.5)
        },
        Kirigami.Action {
            text: i18nc("@action:inmenu", "Zoom Out")
            icon.name: "zoom-out"
            shortcut: StandardKey.ZoomOut
            enabled: page.visible
            displayHint: Kirigami.DisplayHint.AlwaysHide
            onTriggered: roll.zoom(1 / 1.5)
        },
        Kirigami.Action {
            text: i18nc("@action:button show the list of tracks beside the notes", "Tracks")
            icon.name: "view-list-details"
            checkable: true
            checked: page.instrumentsShown
            enabled: page.visible
            tooltip: i18nc("@info:tooltip", "Show the list of tracks beside the notes")
            onToggled: AppSettings.chooseEditInstrumentsShown(checked)
        },
        Kirigami.Action {
            text: i18nc("@action:button", "Preview Notes")
            icon.name: "audio-volume-high"
            checkable: true
            checked: AppSettings.previewNotes
            enabled: page.visible
            tooltip: i18nc("@info:tooltip", "Play keys and notes through the track's instrument as you press or move them")
            onToggled: AppSettings.choosePreviewNotes(checked)
        },
        Kirigami.Action {
            text: i18nc("@action:button", "Automation")
            icon.name: "draw-bezier-curves"
            checkable: true
            checked: page.lanesShown
            enabled: page.visible
            tooltip: i18nc("@info:tooltip", "Show the automation lanes of the instrument under the notes")
            onToggled: AppSettings.chooseEditLanesShown(checked)
        },
        Kirigami.Action {
            text: i18nc("@action:button", "Flats")
            icon.name: "music-note-16th"
            checkable: true
            checked: AppSettings.flatNoteNames
            enabled: page.visible
            tooltip: i18nc("@info:tooltip", "Name the black keys as flats (B♭) instead of sharps (A♯)")
            onToggled: AppSettings.chooseFlatNoteNames(checked)
        }
    ]

    // QML list literals can't spread lists, so name each entry.
    actions: [
        page.transportActions[0],
        page.transportActions[1],
        page.clipboard.cut,
        page.clipboard.copy,
        page.clipboard.paste,
        page.pasteToRow,
        page.editLyrics,
        page.lyricsFromText,
        page.editActions[0],
        page.editActions[1],
        page.editActions[2],
        page.editActions[3],
        page.editActions[4],
        page.editActions[5],
        page.editActions[6],
        page.editActions[7],
        page.editActions[8],
        page.editActions[9],
        page.editActions[10],
        page.editActions[11],
        page.editActions[12],
        page.editActions[13],
        page.editActions[14],
        page.editActions[15],
        page.editActions[16],
        page.editActions[17],
        page.editActions[18],
        page.editActions[19],
        page.editActions[20],
        page.editActions[21],
        page.editActions[22],
        page.editActions[23],
        page.editActions[24],
        page.editActions[25],
        page.showLyrics,
        page.editActions[26]
    ]

    // The list's headers read the Mixer (outputs, effects, sends), so its
    // rows follow the project while the list is on screen.
    function refresh(): void {
        if (page.visible && page.instrumentsShown) {
            Mixer.sync();
        }
        // The list's rows are the Tracks model's.
        Tracks.sync();
        roll.refresh();
        instrumentList.revision++;
    }
    onInstrumentsShownChanged: page.refresh()
    // Brings row `heading` of those under the track in `row` into view,
    // in the list of tracks; the master's (`row` -1) are below it.
    // The track is the selected one by now, so the roll makes it the
    // current instrument.
    function revealRow(row: int, heading: int): void {
        AppSettings.showEditInstrumentRows();
        page.refresh();
        instrumentList.revealRow(row, heading);
    }
    Connections {
        target: UiClock
        function onRevised() { page.refresh(); }
    }
    Connections {
        target: UiClock
        enabled: page.visible
        function onFrame() { roll.refresh(); }
    }
    onVisibleChanged: if (visible) page.refresh()
    InstrumentList {
        id: instrumentList
        anchors {
            left: parent.left
            top: parent.top
            bottom: parent.bottom
        }
        width: collapsed ? collapsedWidth : applicationWindow().trackHeaderWidth
        // Also without an instrument: the master's rows are here.
        visible: page.instrumentsShown
        collapsed: AppSettings.editInstrumentsCollapsed
        onCollapseRequested: (on) => AppSettings.chooseEditInstrumentsCollapsed(on)
        roll: roll
        trackActions: page.selected.track
        trackSwitchActions: page.selected.switches
        onUsed: pointer.forceActiveFocus()
    }
    Kirigami.Separator {
        id: listEdge
        anchors {
            left: instrumentList.visible ? instrumentList.right : parent.left
            top: parent.top
            bottom: parent.bottom
        }
        visible: instrumentList.visible
    }

    Item {
        id: notesArea
        anchors {
            left: listEdge.visible ? listEdge.right : parent.left
            top: parent.top
            right: parent.right
            bottom: parent.bottom
        }

        PianoRoll {
            id: roll
            anchors {
                left: parent.left
                top: parent.top
                right: vbar.left
                bottom: hbar.top
            }
            rulerHeight: Math.round(Kirigami.Units.gridUnit * 1.4)
            keyboardWidth: Kirigami.Units.gridUnit * 3
            readonly property real maximumVelocityHeight: Math.max(page.velocitySize.minimumPixels, height - rulerHeight - lanesHeight - Kirigami.Units.gridUnit * 3)
            velocityHeight: Math.round(Math.min(page.velocitySize.pixels, maximumVelocityHeight))
            lanesShown: page.lanesShown
            lyricsShown: AppSettings.editLyricsShown
            lyricFieldsWidth: lyricFields.implicitWidth
            lyricFieldsHeight: lyricFields.implicitHeight
            // What the palette of sounds takes of the roll's bottom.
            lyricCover: Math.max(0, height - (sounds.y - notesArea.y))
            laneHeight: Math.round(Kirigami.Units.gridUnit * 2.5)
            flatNoteNames: AppSettings.flatNoteNames
            backgroundColor: Kirigami.Theme.backgroundColor
            alternateBackgroundColor: Kirigami.Theme.alternateBackgroundColor
            textColor: Kirigami.Theme.textColor
            disabledTextColor: Kirigami.Theme.disabledTextColor
            highlightColor: Kirigami.Theme.highlightColor
            highlightedTextColor: Kirigami.Theme.highlightedTextColor
            negativeColor: Kirigami.Theme.negativeTextColor

            onWidthChanged: refresh()
            onHeightChanged: refresh()
            onVelocityHeightChanged: refresh()
            onLanesShownChanged: refresh()
            onLyricsShownChanged: refresh()
            onLyricFieldsWidthChanged: refresh()
            onLyricFieldsHeightChanged: refresh()
            onLyricCoverChanged: refresh()
            onLaneHeightChanged: refresh()
            onFlatNoteNamesChanged: refresh()
            onBackgroundColorChanged: refresh()
            onTextColorChanged: refresh()
            onHighlightColorChanged: refresh()
            Component.onCompleted: refresh()

            onNoteMenuRequested: (x, y, byPointer) => noteMenu.openAt(x, y, byPointer ? roll.fadedRowAt(x, y) : -1, byPointer)
            onPointMenuRequested: (x, y, shape) => {
                pointMenu.shape = shape;
                pointMenu.popup(roll, x, y);
            }

            Accessible.role: Accessible.Canvas
            Accessible.name: i18nc("@info:accessible", "Piano roll")
        }

        CanvasPointer {
            id: pointer
            anchors.fill: roll
            canvas: roll
            middleDrags: true
            enabled: page.visible && roll.hasInstrument

            onDoubleClicked: (m) => {
                if (m.button === Qt.LeftButton) {
                    roll.doubleClick(m.x, m.y, m.modifiers);
                }
            }
            onWheel: (w) => {
                const by = Wheel.pixels(w);
                roll.wheel(w.x, w.y, by.x, by.y, w.modifiers);
                w.accepted = true;
            }
            // What a right click would open, for the selection: no place
            // on the grid is the keyboard's.
            onMenuKeyPressed: roll.menuKey(roll.keyboardWidth + Kirigami.Units.gridUnit, roll.rulerHeight + Kirigami.Units.gridUnit)

            Keys.onLeftPressed: (e) => roll.nudge(-1)
            Keys.onRightPressed: (e) => roll.nudge(1)
            Keys.onReturnPressed: (e) => page.editLyrics.trigger()
            Keys.onEnterPressed: (e) => page.editLyrics.trigger()
        }

        LyricFields {
            id: lyricFields
            roll: roll
            onDone: pointer.forceActiveFocus()
        }

        LyricsFromText {
            id: verseDialog
            roll: roll
        }

        // Between the notes and the velocity lane: drag it to resize the
        // lane (up is taller), double-click for the default.
        SplitHandle {
            visible: roll.hasInstrument
            enabled: page.visible
            // The roll draws the lane's edge itself.
            lineVisible: false
            x: roll.x
            width: roll.width
            y: roll.y + roll.height - roll.lanesHeight - roll.velocityHeight - height / 2
            onStarted: page.velocitySize.begin(roll.velocityHeight, roll.maximumVelocityHeight)
            onMoved: (delta, done) => page.velocitySize.drag(-delta, done)
            onCanceled: page.velocitySize.cancel()
            onReset: page.velocitySize.reset()
            Accessible.ignored: true
        }

        // What each automation lane under the velocity lane controls, beside
        // it in the keyboard's column.
        Column {
            x: roll.x
            y: roll.y + roll.height - roll.lanesHeight
            width: roll.keyboardWidth
            height: roll.lanesHeight
            visible: roll.hasInstrument && roll.lanesHeight > 0
            clip: true

            Repeater {
                model: roll.hasInstrument ? roll.lanes : []

                QQC2.Label {
                    // One lane, as the `lanes` role of Tracks describes it.
                    required property var modelData
                    width: roll.keyboardWidth
                    // Rows share the space when many lanes would not fit.
                    height: roll.lanesHeight / Math.max(1, roll.laneCount)
                    leftPadding: Kirigami.Units.smallSpacing
                    rightPadding: Kirigami.Units.smallSpacing
                    verticalAlignment: Text.AlignVCenter
                    elide: Text.ElideRight
                    font: Kirigami.Theme.smallFont
                    text: laneName.text(modelData.kind, modelData.detail, modelData.param)
                    QQC2.ToolTip.text: text
                    QQC2.ToolTip.visible: tip.hovered && truncated
                    QQC2.ToolTip.delay: Kirigami.Units.toolTipDelay
                    HoverHandler {
                        id: tip
                    }
                }
            }
        }
        RowName {
            id: laneName
        }

        // Where one finger of a pinch is, which the pinch does not say
        // itself; the other is as far the other side of its centre.
        // Watching only.
        PointHandler {
            id: oneFinger
            target: null
            enabled: pinchZoom.enabled
            acceptedDevices: PointerDevice.TouchScreen
        }

        // Two-finger zoom on touch screens: each axis by how far the
        // fingers lie along it.
        PinchHandler {
            id: pinchZoom
            target: null
            enabled: page.visible && roll.hasInstrument
            property real last: 1
            onActiveChanged: last = 1
            onActiveScaleChanged: {
                // Without a finger there is no direction: zoom both.
                const at = oneFinger.point.position;
                const dx = oneFinger.active ? 2 * (at.x - centroid.position.x) : 0;
                const dy = oneFinger.active ? 2 * (at.y - centroid.position.y) : 0;
                roll.pinchAlong(activeScale / last, dx, dy, centroid.position.x, centroid.position.y);
                last = activeScale;
            }
        }

        Kirigami.PlaceholderMessage {
            anchors.centerIn: roll
            width: roll.width - Kirigami.Units.gridUnit * 4
            visible: !roll.hasInstrument
            icon.name: "audio-midi"
            text: i18nc("@info:placeholder", "No instrument yet")
            explanation: i18nc("@info:placeholder", "Notes belong to an instrument track. Add one to write notes here.")
            helpfulAction: Kirigami.Action {
                text: i18nc("@action:button", "Add Instrument Track")
                icon.name: "list-add"
                onTriggered: page.instrumentWanted()
            }
        }

        QQC2.ScrollBar {
            id: hbar
            anchors {
                left: parent.left
                right: vbar.left
                bottom: parent.bottom
            }
            orientation: Qt.Horizontal
            policy: QQC2.ScrollBar.AlwaysOn
            visible: roll.hasInstrument
            // Scroll a generous 64 bars past the left edge.
            readonly property real span: Math.max(roll.width, roll.scrollX + roll.width * 4)
            size: Math.min(1, roll.width / span)
            position: roll.scrollX / span
            onPositionChanged: if (pressed) roll.scrollTo(position * span, roll.scrollY)
        }

        QQC2.ScrollBar {
            id: vbar
            anchors {
                top: parent.top
                right: parent.right
                bottom: hbar.top
                topMargin: roll.rulerHeight
                bottomMargin: roll.velocityHeight + roll.lanesHeight
            }
            orientation: Qt.Vertical
            policy: QQC2.ScrollBar.AsNeeded
            visible: roll.hasInstrument
            readonly property real rows: Math.max(1, roll.height - roll.rulerHeight - roll.velocityHeight - roll.lanesHeight)
            size: roll.contentHeight > rows ? rows / roll.contentHeight : 1
            position: roll.contentHeight > 0 ? roll.scrollY / roll.contentHeight : 0
            onPositionChanged: if (pressed) roll.scrollTo(roll.scrollX, position * roll.contentHeight)
        }
    }

    // While the IPA of a lyric is typed: the sounds the Choir can sing,
    // at the page's bottom as an on-screen keyboard is, from where the
    // notes begin or as far before as it needs, over whatever is there.
    // The roll brings each note that is typed on into view over it and
    // keeps the fields over it (`lyricCover`), also while the spelling
    // is typed, so that Tab moves nothing.
    IpaPalette {
        id: sounds
        x: Math.max(0, Math.min(notesArea.x + roll.keyboardWidth, parent.width - width))
        y: parent.height - height
        visible: lyricFields.sung.activeFocus
        rows: roll.ipaPalette()
        maximumWidth: parent.width
        onPicked: (sound) => lyricFields.put(lyricFields.sung, sound)
    }

    // On an automation lane: the selected points' shape.
    PointMenu {
        id: pointMenu
        clipboard: page.clipboard
        onShapeChosen: (shape) => roll.setPointShape(shape)
        onDeleteChosen: roll.deletePoints()
    }

    // Built while it is open, as every menu that shows an action (see
    // LazyMenu).
    LazyMenu {
        id: noteMenu
        // The row in Tracks of the faded instrument whose note the menu
        // was opened on, or -1. The pointer goes through a faded note, so
        // the menu says whose it is and offers to show them.
        property int fadedRow: -1

        // Where Paste goes: where the menu was opened with the pointer, or
        // the playhead from the keyboard, as (-1, -1).
        property point pasteAt: Qt.point(-1, -1)

        function openAt(x: real, y: real, fadedRow: int, byPointer: bool): void {
            noteMenu.fadedRow = fadedRow;
            noteMenu.pasteAt = byPointer ? Qt.point(x, y) : Qt.point(-1, -1);
            noteMenu.popup(roll, x, y);
        }

        menu: QQC2.Menu {
            QQC2.MenuItem {
                visible: noteMenu.fadedRow >= 0
                height: visible ? implicitHeight : 0
                text: visible
                    ? i18nc("@action:inmenu %1 is the name of an instrument track whose notes are faded", "Show Notes of %1", Tracks.get(noteMenu.fadedRow).name)
                    : ""
                icon.name: "view-visible"
                onTriggered: instrumentList.showNotes(noteMenu.fadedRow)
            }
            QQC2.MenuSeparator {
                visible: noteMenu.fadedRow >= 0
                height: visible ? implicitHeight : 0
            }
            QQC2.MenuItem { action: page.clipboard.cut }
            QQC2.MenuItem { action: page.clipboard.copy }
            QQC2.MenuItem {
                // Not the action: the pointer is on the menu by now.
                text: page.clipboard.paste.text
                icon.name: page.clipboard.paste.icon.name
                enabled: page.clipboard.paste.enabled
                onTriggered: roll.pasteAt(noteMenu.pasteAt.x, noteMenu.pasteAt.y)
            }
            QQC2.MenuSeparator {}
            QQC2.MenuItem { action: page.editLyrics }
            QQC2.MenuItem { action: page.lyricsFromText }
            QQC2.MenuItem { action: page.editActions[0] }
            QQC2.MenuItem { action: page.editActions[4] }
            QQC2.MenuItem { action: page.editActions[5] }
            QQC2.MenuItem { action: page.editActions[8] }
            QQC2.MenuItem { action: page.editActions[13] }
            QQC2.MenuSeparator {}
            QQC2.MenuItem { action: page.editActions[17] }
            QQC2.MenuItem { action: page.editActions[18] }
        }
    }
}
