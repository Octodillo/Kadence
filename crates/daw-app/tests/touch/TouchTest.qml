// SPDX-License-Identifier: GPL-3.0-or-later

import QtQuick
import QtTest

import io.github.octodillo.daw

// Drives the app with injected touches (`kadence --test-script` loads this
// file; see tests/smoke.rs). It is not part of the app, which must not need
// the QtTest module.
Item {
    id: test

    // The application window, set by the loader.
    property var window
    property int step: 0
    property int failures: 0
    property Item roll
    property Item mute
    // A note of the demo's clip: a point inside it, and its right end.
    property point note
    property real noteEnd
    // The height of all key rows before a pinch.
    property real rows

    TestEvent {
        id: events
    }

    function check(ok: bool, what: string): void {
        if (!ok) {
            failures += 1;
            console.error("touch test: FAILED: " + what);
        }
    }

    // A finger put down on `item` at `from`, slid to `to` and lifted.
    function slide(item: Item, from: point, to: point): void {
        events.touchEvent(item).press(0, item, from.x, from.y).commit();
        const steps = Math.max(1, Math.ceil(Math.hypot(to.x - from.x, to.y - from.y) / 6));
        for (let i = 1; i <= steps; ++i) {
            const x = from.x + (to.x - from.x) * i / steps;
            const y = from.y + (to.y - from.y) * i / steps;
            events.touchEvent(item).move(0, item, x, y).commit();
        }
        events.touchEvent(item).release(0, item, to.x, to.y).commit();
    }

    // Every item under `item` for which `wanted` holds.
    function find(item: Item, wanted: var): list<Item> {
        let found = wanted(item) ? [item] : [];
        for (const child of item.children) {
            found = found.concat(find(child, wanted));
        }
        return found;
    }

    // Whether a note is at (x, y) of the roll, as a mouse sees it.
    function noteAt(x: real, y: real): bool {
        roll.mouseReach();
        return !roll.touchPans(x, y);
    }

    // Finds a note of the open clip with empty space after it.
    function findNote(): bool {
        const bottom = roll.height - roll.velocityHeight - roll.lanesHeight - 4;
        for (let y = roll.rulerHeight + 4; y < bottom; y += 3) {
            for (let x = roll.keyboardWidth + 6; x < roll.width - 300; x += 4) {
                if (!noteAt(x, y)) {
                    continue;
                }
                let end = x;
                while (noteAt(end + 1, y)) {
                    end += 1;
                }
                let free = true;
                for (let beyond = end + 2; beyond < end + 200; beyond += 2) {
                    free = free && !noteAt(beyond, y);
                }
                if (free) {
                    note = Qt.point((x + end) / 2, y);
                    noteEnd = end + 1;
                    return true;
                }
                x = end;
            }
        }
        return false;
    }

    readonly property list<var> steps: [
        () => {
            check(TestHelper.loadDemoProject(), "load the demo project");
        },
        () => {
            // A tap on a track header's button, with the finger sliding a
            // little as fingers do: more than Qt's drag distance, less than
            // a finger's slop.
            const buttons = find(window.pageStack.currentItem.trackHeaders,
                                 i => i.checkable === true && i.text === "Mute" && i.visible);
            check(buttons.length > 0, "find a Mute button");
            mute = buttons[0];
            const slop = Finger.slop(Screen.pixelDensity);
            const slid = Qt.styleHints.startDragDistance + 2;
            check(slid < slop, "a finger's slop (" + slop + ") is more than the drag distance");
            const middle = Qt.point(mute.width / 2, mute.height / 2);
            slide(mute, middle, Qt.point(middle.x, middle.y + slid));
        },
        () => {
            check(mute.checked, "a tap that slides a little presses a track header's button");
            // Slid well past the slop, the finger scrolls the tracks instead.
            const middle = Qt.point(mute.width / 2, mute.height / 2);
            slide(mute, middle, Qt.point(middle.x, middle.y + 4 * Finger.slop(Screen.pixelDensity)));
        },
        () => {
            check(mute.checked, "a long slide over a button does not press it");
            window.pageActions[2].trigger();
            check(TestHelper.openFirstMidiClip(), "open the demo's MIDI clip");
            window.pageStack.currentItem.roll.refresh();
        },
        () => {
            roll = window.pageStack.currentItem.roll;
            check(findNote(), "find a note with room after it");
            // Sideways: the page row must not take the drag for a swipe.
            slide(roll, note, Qt.point(note.x + 120, note.y));
        },
        () => {
            check(noteAt(note.x + 120, note.y) && noteAt(noteEnd + 110, note.y),
                  "a finger drags a note sideways all the way");
            Project.undo();
            roll.refresh();
        },
        () => {
            check(findNote(), "find the note again");
            // From just beside the note's end, where a mouse finds nothing:
            // a finger reaches it and resizes the note.
            const beside = noteEnd + Math.max(3, 2 * Finger.known(Screen.pixelDensity));
            check(!noteAt(beside, note.y), "the space beside the note is empty");
            slide(roll, Qt.point(beside, note.y), Qt.point(beside + 90, note.y));
        },
        () => {
            check(noteAt(noteEnd + 60, note.y) && noteAt(note.x, note.y),
                  "a finger beside a note's end makes the note longer");
            Project.undo();
            roll.refresh();
        },
        () => {
            // Two fingers moving apart zoom time and the keys.
            check(findNote(), "find the note once more");
            test.rows = roll.contentHeight;
            const y = note.y;
            const x = noteEnd;
            const pinch = events.touchEvent(roll);
            pinch.press(0, roll, x - 40, y - 40).press(1, roll, x + 40, y + 40).commit();
            for (let apart = 50; apart <= 80; apart += 10) {
                events.touchEvent(roll).move(0, roll, x - apart, y - apart).move(1, roll, x + apart, y + apart).commit();
            }
            events.touchEvent(roll).release(0, roll, x - 80, y - 80).release(1, roll, x + 80, y + 80).commit();
        },
        () => {
            check(roll.contentHeight > test.rows * 1.05, "a pinch makes the key rows taller");
            const width = noteEnd - note.x;
            check(findNote() && noteEnd - note.x > width * 1.05, "a pinch zooms time");
        },
    ]

    Timer {
        interval: 400
        repeat: true
        running: test.window !== undefined && test.window !== null
        onTriggered: {
            if (test.step < test.steps.length) {
                test.steps[test.step]();
                test.step += 1;
                return;
            }
            running = false;
            console.log(test.failures === 0 ? "touch test: passed" : "touch test: failed");
            Qt.exit(test.failures === 0 ? 0 : 1);
        }
    }
}
