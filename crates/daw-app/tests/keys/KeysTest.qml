// SPDX-License-Identifier: MIT

import QtQuick
import QtTest

import io.github.octodillo.daw

import "../script"

// Presses keys while a dialog is open (`kadence --test-script` loads this
// file; see tests/smoke.rs): they are the dialog's, and none of them acts
// on the project behind it. Under the metronome's settings, which are
// tried out while playing, the keys of the transport go on working.
ScriptedTest {
    id: test

    name: "key test"
    // The Arrange page, which is in front at the start.
    property Item arrange
    // Its selected track.
    readonly property var track: arrange?.selected.selectedInfo ?? null
    property var exporting
    // The button that opens the metronome's settings; checked while they
    // are open.
    property Item metronomeSettings

    TestEvent {
        id: events
    }

    // The transport bar's metronome button.
    readonly property Item metronomeButton: window.pageStack.currentItem.transportBar.metronomeButton
    function clickMetronome(): void {
        events.mouseClick(metronomeButton, metronomeButton.width / 2, metronomeButton.height / 2, Qt.LeftButton, Qt.NoModifier, -1);
    }

    function press(key: int, modifiers: int): void {
        events.keyClick(key, modifiers, -1);
    }

    // Keys of the window, of the transport and of the page, each of which
    // would leave a mark: the playhead at the start and from there (or
    // from where it was) two bars on, the metronome on, the track muted,
    // soloed and armed, a take running, the new track undone, the Mix
    // page in front, another track selected.
    function pressUnderDialog(): void {
        press(Qt.Key_Home, Qt.NoModifier);
        press(Qt.Key_Period, Qt.NoModifier);
        press(Qt.Key_Period, Qt.NoModifier);
        press(Qt.Key_Period, Qt.NoModifier);
        press(Qt.Key_Comma, Qt.NoModifier);
        press(Qt.Key_C, Qt.NoModifier);
        press(Qt.Key_M, Qt.NoModifier);
        press(Qt.Key_S, Qt.NoModifier);
        press(Qt.Key_R, Qt.ShiftModifier);
        press(Qt.Key_R, Qt.NoModifier);
        press(Qt.Key_Z, Qt.ControlModifier);
        press(Qt.Key_2, Qt.ControlModifier);
        press(Qt.Key_Up, Qt.NoModifier);
    }

    // What of that shows, for a failure's message.
    function marks(): string {
        return "position " + Transport.positionText + ", metronome " + Transport.metronome + ", playing " + Transport.playing
                + ", recording " + Transport.recording + ", tracks " + Tracks.count + ", selected " + Arrangement.selectedTrack
                + ", muted " + track?.muted + ", soloed " + track?.soloed + ", armed " + track?.armed
                + ", page " + window.pageStack.currentItem;
    }

    // Whether only the keys pressed with no dialog open have acted: `bar`
    // is where one press of the next-bar key each time has brought the
    // playhead, and each press of the metronome's key switches it.
    function untouched(bar: int, metronome: bool): bool {
        return Transport.positionText === bar + ".1" && Transport.metronome === metronome && !Transport.playing
                && !Transport.recording && Tracks.count === 2 && Arrangement.selectedTrack === 1 && track !== null
                && !track.muted && !track.soloed && !track.armed && window.pageStack.currentItem === arrange;
    }

    steps: [
        {
            // Two tracks, the second selected, with nothing in the way of
            // their keys.
            act: () => {
                arrange = window.pageStack.currentItem;
                press(Qt.Key_T, Qt.ControlModifier);
                press(Qt.Key_T, Qt.ControlModifier);
            }
        },
        {
            what: "Ctrl+T adds a track with no dialog open",
            more: marks,
            expect: () => Tracks.count === 2 && Arrangement.selectedTrack === 1 && Transport.positionText === "1.1"
        },
        {
            act: () => window.unsavedDialog.open()
        },
        {
            what: "the Save Changes dialog opens and takes the keyboard",
            expect: () => window.unsavedDialog.opened && window.activeFocusItem !== arrange
        },
        {
            act: pressUnderDialog
        },
        {
            // Escape is the dialog's own key.
            act: () => press(Qt.Key_Escape, Qt.NoModifier)
        },
        {
            what: "Escape closes the dialog",
            expect: () => !window.unsavedDialog.visible
        },
        {
            // One press each now: had the keys acted under the dialog, the
            // playhead would be at another bar (Home shows under the next
            // dialog, where it is not at the start) and the metronome off
            // again.
            act: () => {
                press(Qt.Key_Period, Qt.NoModifier);
                press(Qt.Key_C, Qt.NoModifier);
            }
        },
        {
            what: "keys pressed under the Save Changes dialog leave the project alone, and work again after it",
            more: marks,
            expect: () => untouched(2, true)
        },
        {
            // The same under a dialog with controls of its own.
            act: () => exporting = window.openExport()
        },
        {
            what: "the Export dialog opens",
            expect: () => exporting.opened
        },
        {
            act: pressUnderDialog
        },
        {
            act: () => exporting.close()
        },
        {
            what: "the Export dialog closes",
            expect: () => !exporting.visible
        },
        {
            act: () => {
                press(Qt.Key_Period, Qt.NoModifier);
                press(Qt.Key_C, Qt.NoModifier);
            }
        },
        {
            what: "keys pressed under the Export dialog leave the project alone, and work again after it",
            more: marks,
            expect: () => untouched(3, false)
        },
        {
            // A real press of the metronome's button: the button switches
            // itself and then triggers the window's action, and the two
            // must end up agreeing.
            act: () => clickMetronome()
        },
        {
            what: "a click on the metronome's button switches it on, and the button shows it",
            more: marks,
            expect: () => Transport.metronome && metronomeButton.checked && window.transport.metronome.checked
        },
        {
            act: () => clickMetronome()
        },
        {
            what: "and a second click switches it off",
            more: marks,
            expect: () => !Transport.metronome && !metronomeButton.checked && !window.transport.metronome.checked
        },
        {
            // Not under the metronome's settings: there the keys of the
            // transport work, and Escape still closes them.
            act: () => {
                const text = i18nc("@action:button", "Metronome Settings");
                const buttons = find(window.contentItem, i => i.text === text && i.visible && i.clicked !== undefined);
                check(buttons.length === 1, "find the Metronome Settings button (" + buttons.length + ")");
                metronomeSettings = buttons[0];
                metronomeSettings.clicked();
            }
        },
        {
            what: "the metronome's settings open",
            expect: () => metronomeSettings.checked
        },
        {
            act: () => {
                press(Qt.Key_Period, Qt.NoModifier);
                press(Qt.Key_C, Qt.NoModifier);
            }
        },
        {
            what: "the keys of the transport work with the metronome's settings open",
            more: marks,
            expect: () => untouched(4, true) && metronomeSettings.checked
        },
        {
            act: () => press(Qt.Key_Space, Qt.NoModifier)
        },
        {
            what: "Space plays with the metronome's settings open",
            expect: () => Transport.playing
        },
        {
            act: () => press(Qt.Key_Space, Qt.NoModifier)
        },
        {
            what: "Space stops with the metronome's settings open",
            expect: () => !Transport.playing && metronomeSettings.checked
        },
        {
            act: () => press(Qt.Key_Escape, Qt.NoModifier)
        },
        {
            what: "Escape closes the metronome's settings",
            expect: () => !metronomeSettings.checked
        }
    ]
}
