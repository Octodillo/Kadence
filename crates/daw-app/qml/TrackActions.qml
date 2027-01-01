// SPDX-License-Identifier: MIT

import QtQuick
import org.kde.kirigami as Kirigami

import io.github.octodillo.daw

// What a track header's context menu does to the selected track (the menu
// selects its track as it opens), for a page that shows track headers.
// The page whose headers show which track is selected also gives them
// their keys.
QtObject {
    id: actions

    // The page is in front.
    required property bool active
    // The keys reach these actions; then `keyFocus` says when they step
    // aside for a control that uses the same keys.
    property bool shortcuts: false
    property KeyFocus keyFocus: null
    // The header of the track in row `row` is to take a new name.
    signal renameRequested(int row)

    readonly property bool trackSelected: Arrangement.selectedTrack >= 0 && Arrangement.selectedTrack < Tracks.count
    // The selected track's row as Tracks has it now, or null.
    readonly property var selectedInfo: Project.revision >= 0 && trackSelected ? Tracks.get(Arrangement.selectedTrack) : null
    readonly property bool arrowKeys: shortcuts && !(keyFocus?.arrows ?? false)
    readonly property bool letterKeys: shortcuts && !(keyFocus?.letters ?? false)

    // Rename, move up, move down, delete, and a separator after them.
    readonly property list<Kirigami.Action> track: [
        Kirigami.Action {
            text: i18nc("@action:inmenu", "Rename Track…")
            icon.name: "edit-rename"
            shortcut: actions.shortcuts ? "F2" : ""
            enabled: actions.active && actions.trackSelected
            displayHint: Kirigami.DisplayHint.AlwaysHide
            onTriggered: actions.renameRequested(Arrangement.selectedTrack)
        },
        Kirigami.Action {
            text: i18nc("@action:inmenu", "Move Track Up")
            icon.name: "go-up"
            shortcut: actions.arrowKeys ? "Alt+Up" : ""
            enabled: actions.active && actions.trackSelected && Arrangement.selectedTrack > 0
            displayHint: Kirigami.DisplayHint.AlwaysHide
            onTriggered: Tracks.moveTrack(Arrangement.selectedTrack, Arrangement.selectedTrack - 1)
        },
        Kirigami.Action {
            text: i18nc("@action:inmenu", "Move Track Down")
            icon.name: "go-down"
            shortcut: actions.arrowKeys ? "Alt+Down" : ""
            enabled: actions.active && actions.trackSelected && Arrangement.selectedTrack < Tracks.count - 1
            displayHint: Kirigami.DisplayHint.AlwaysHide
            onTriggered: Tracks.moveTrack(Arrangement.selectedTrack, Arrangement.selectedTrack + 1)
        },
        Kirigami.Action {
            text: i18nc("@action:inmenu", "Delete Track")
            icon.name: "edit-delete"
            enabled: actions.active && actions.trackSelected
            displayHint: Kirigami.DisplayHint.AlwaysHide
            onTriggered: Tracks.remove(Arrangement.selectedTrack)
        },
        Kirigami.Action {
            separator: true
            displayHint: Kirigami.DisplayHint.AlwaysHide
        }
    ]

    // The track's switches, which its header shows as buttons: mute, solo,
    // arm.
    readonly property list<Kirigami.Action> switches: [
        Kirigami.Action {
            text: i18nc("@action:inmenu", "Mute Track")
            icon.name: "audio-volume-muted"
            shortcut: actions.letterKeys ? "M" : ""
            enabled: actions.active && actions.trackSelected
            checkable: true
            checked: actions.selectedInfo?.muted ?? false
            displayHint: Kirigami.DisplayHint.AlwaysHide
            onTriggered: {
                Tracks.toggleSelectedMuted();
                // Show what the track says now, also if the project
                // refused the change (see "A control's own change" in
                // gotchas.md).
                checked = Qt.binding(() => actions.selectedInfo?.muted ?? false);
            }
        },
        Kirigami.Action {
            text: i18nc("@action:inmenu", "Solo Track")
            icon.name: "audio-headphones"
            shortcut: actions.letterKeys ? "S" : ""
            enabled: actions.active && actions.trackSelected
            checkable: true
            checked: actions.selectedInfo?.soloed ?? false
            displayHint: Kirigami.DisplayHint.AlwaysHide
            onTriggered: {
                Tracks.toggleSelectedSoloed();
                checked = Qt.binding(() => actions.selectedInfo?.soloed ?? false);
            }
        },
        Kirigami.Action {
            text: i18nc("@action:inmenu", "Arm Track for Recording")
            icon.name: "media-record"
            shortcut: actions.letterKeys ? "Shift+R" : ""
            // A bus does not record.
            enabled: actions.active && (actions.selectedInfo?.canRecord ?? false)
            checkable: true
            checked: actions.selectedInfo?.armed ?? false
            displayHint: Kirigami.DisplayHint.AlwaysHide
            onTriggered: {
                Tracks.toggleSelectedArmed();
                checked = Qt.binding(() => actions.selectedInfo?.armed ?? false);
            }
        }
    ]
}
