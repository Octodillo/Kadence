// SPDX-License-Identifier: MIT

pragma Singleton

import QtQuick

import io.github.octodillo.daw

// The application's one clock, as views see it. `Clock` (Rust) says what
// is polled, how often and in which order; this object owns the timer
// that triggers it and passes each of its steps to the object that shows
// it. Views that show polled state listen to the signals below while they
// are on screen rather than keep a timer of their own.
//
// It also has a change to the project shown, in the order `Clock` gives:
// see `revised`.
//
// It runs from its first use, which is the pages' own (they listen to it).
QtObject {
    id: clock

    // The project changed, whoever changed it (`Project.revision` or
    // `Automation.revision` moved). Tracks, Transport and Arrangement have
    // followed already, so a view that listens here lays out against the
    // tracks, lanes and selection as they are now. Views redraw from this,
    // not from the two revisions.
    signal revised()

    // About 30 times a second: `seconds` since the last one. For meters
    // and controls that follow playback.
    signal ticked(real seconds)
    // About ten times a second, after `ticked`: for state that changes
    // behind the app's back and need not look live (a plugin's own window).
    signal slow()
    // Every display frame while the transport runs, after the beat: for
    // views that draw the playhead.
    signal frame()

    property Timer timer: Timer {
        interval: Clock.interval
        repeat: true
        running: true
        onTriggered: Clock.trigger()
    }
    property Connections steps: Connections {
        target: Clock
        function onProjectTurn() { Project.sync(); }
        function onTransportTurn() { Transport.sync(); }
        function onPluginsTurn() { Plugins.sync(); }
        function onExportTurn() { Exporter.poll(); }
        function onBeat(seconds) { clock.ticked(seconds); }
        function onSlow() { clock.slow(); }
        function onAudioTurn() { Engine.poll(); }
        function onMidiTurn() { AppSettings.refreshMidi(); }
        function onFrame() { clock.frame(); }
        function onTracksTurn() { Tracks.sync(); }
        function onArrangementTurn() { Arrangement.sync(); }
        function onViewsTurn() { clock.revised(); }
    }

    // A change is shown in the order `Clock.revise` takes: the track list,
    // the transport and the arrangement, then everything that listens to
    // `revised`. Tracks and Arrangement follow the project only through
    // here (and Transport on every beat as well).
    property Connections projectChanges: Connections {
        target: Project
        function onRevisionChanged() { Clock.revise(); }
    }
    property Connections laneChanges: Connections {
        target: Automation
        function onRevisionChanged() { Clock.revise(); }
    }
    // An edit made through another bridge shows everywhere at once, not on
    // the next beat: the project's revision moves, and `revise` follows.
    property Connections trackEdits: Connections {
        target: Tracks
        function onEdited() { Project.sync(); }
    }
    property Connections transportEdits: Connections {
        target: Transport
        function onEdited() { Project.sync(); }
    }
    property Connections arrangementEdits: Connections {
        target: Arrangement
        function onEdited() { Project.sync(); }
    }
}
