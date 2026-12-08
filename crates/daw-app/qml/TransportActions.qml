// SPDX-License-Identifier: GPL-3.0-or-later

import QtQml
import QtQuick
import org.kde.kirigami as Kirigami

import io.github.octodillo.daw

// The transport's actions and their keys, which work on every page: Play
// and Record for the pages' toolbars, the rest for the sidebar. The keys
// step aside for a focused control that uses them (see KeyFocus).
QtObject {
    id: actions

    required property KeyFocus keys

    readonly property Kirigami.Action play: Kirigami.Action {
        text: Transport.playing ? i18nc("@action:button", "Stop") : i18nc("@action:button", "Play")
        icon.name: Transport.playing ? "media-playback-stop" : "media-playback-start"
        shortcut: actions.keys.space ? "" : "Space"
        displayHint: Kirigami.DisplayHint.KeepVisible
        onTriggered: Transport.togglePlay()
    }

    readonly property Kirigami.Action record: Kirigami.Action {
        text: Transport.recording ? i18nc("@action:button", "Stop Recording") : i18nc("@action:button", "Record")
        icon.name: "media-record"
        shortcut: actions.keys.letters ? "" : "R"
        tooltip: i18nc("@info:tooltip", "Record onto the armed tracks; with none armed, record MIDI into the open clip or onto the selected instrument track")
        displayHint: Kirigami.DisplayHint.KeepVisible
        onTriggered: Transport.toggleRecord()
    }

    // The sidebar's Transport entry: everything else, so that each key can
    // be looked up there.
    readonly property Kirigami.Action menu: Kirigami.Action {
        text: i18nc("@action:inmenu", "Transport")
        icon.name: "media-playback-playing"

        Kirigami.Action {
            text: i18nc("@action:inmenu", "Go to Start")
            icon.name: "media-skip-backward"
            shortcut: actions.keys.homeAndEnd ? "" : "Home"
            onTriggered: Transport.goToStart()
        }
        Kirigami.Action {
            text: i18nc("@action:inmenu", "Go to End")
            icon.name: "media-skip-forward"
            shortcut: actions.keys.homeAndEnd ? "" : "End"
            tooltip: i18nc("@info:tooltip", "Move the playhead to the end of the last clip")
            onTriggered: Transport.goToEnd()
        }
        Kirigami.Action {
            text: i18nc("@action:inmenu", "Previous Bar")
            icon.name: "media-seek-backward"
            shortcut: ","
            tooltip: i18nc("@info:tooltip", "Move the playhead back to the start of the bar, then a bar at a time")
            onTriggered: Transport.previousBar()
        }
        Kirigami.Action {
            text: i18nc("@action:inmenu", "Next Bar")
            icon.name: "media-seek-forward"
            shortcut: "."
            onTriggered: Transport.nextBar()
        }
        // Stop leaves reverb and delay tails ringing; this cuts them off.
        Kirigami.Action {
            text: i18nc("@action:inmenu", "Stop All Sound")
            icon.name: "media-playback-stop"
            shortcut: actions.keys.space ? "" : "Shift+Space"
            tooltip: i18nc("@info:tooltip", "Stop playback and cut off every effect tail and held note")
            onTriggered: Transport.stopAllSound()
        }
        Kirigami.Action {
            separator: true
        }
        Kirigami.Action {
            text: i18nc("@action:inmenu", "Metronome")
            icon.name: "chronometer"
            shortcut: actions.keys.letters ? "" : "C"
            checkable: true
            checked: Transport.metronome
            onTriggered: {
                Transport.setMetronomeEnabled(checked);
                // Toggling replaced the binding; follow the setting again.
                checked = Qt.binding(() => Transport.metronome);
            }
        }
        Kirigami.Action {
            text: i18nc("@action:inmenu", "Follow Playhead")
            icon.name: "go-jump"
            shortcut: actions.keys.letters ? "" : "Shift+F"
            tooltip: i18nc("@info:tooltip", "Scroll the timeline to keep the playhead in view while playing")
            checkable: true
            checked: AppSettings.followPlayhead
            onTriggered: {
                AppSettings.chooseFollowPlayhead(checked);
                // Toggling replaced the binding; follow the setting again.
                checked = Qt.binding(() => AppSettings.followPlayhead);
            }
        }
    }
}
