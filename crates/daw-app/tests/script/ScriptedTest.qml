// SPDX-License-Identifier: MIT

import QtQuick

import io.github.octodillo.daw

// A test that drives the running app step by step (`kadence --test-script`
// loads the file that is one; see tests/smoke.rs). It logs
// "<name>: passed" or "<name>: failed" and quits with 0 or 1.
Item {
    id: test

    // The application window, set by the loader.
    property var window
    // What the log calls the test.
    required property string name
    // What happens, in order. A step with `act` does something. A step
    // with `expect` waits until that holds, as the app takes its own time
    // over what was done, and fails when it has not come to hold in
    // `patience`, with `what` and what `more` gives.
    property list<var> steps
    readonly property int patience: 5000
    property int step: 0
    // How often the step under way was asked whether it holds.
    property int asked: 0
    property int failures: 0

    function check(ok: bool, what: string): void {
        if (!ok) {
            failures += 1;
            console.error(name + ": FAILED: " + what);
        }
    }

    // Every item under `item` for which `wanted` holds.
    function find(item: Item, wanted: var): list<Item> {
        let found = wanted(item) ? [item] : [];
        for (const child of item.children) {
            found = found.concat(find(child, wanted));
        }
        return found;
    }

    function finish(): void {
        timer.running = false;
        TestHelper.removeTempFiles();
        console.log(name + (failures === 0 ? ": passed" : ": failed"));
        Qt.exit(failures === 0 ? 0 : 1);
    }

    // One step: done, or (an expectation that does not hold yet) again at
    // the next tick.
    function advance(): void {
        if (step >= steps.length) {
            finish();
            return;
        }
        const now = steps[step];
        if (now.act !== undefined) {
            now.act();
        } else if (!now.expect()) {
            asked += 1;
            if (asked * timer.interval < patience) {
                return;
            }
            check(false, now.more === undefined ? now.what : now.what + " (" + now.more() + ")");
        }
        step += 1;
        asked = 0;
    }

    Timer {
        id: timer
        interval: 50
        repeat: true
        running: test.window !== undefined && test.window !== null
        // Whether a step is under way: delivering an event runs the event
        // loop, and so this timer.
        property bool busy: false
        onTriggered: {
            if (busy) {
                return;
            }
            busy = true;
            try {
                test.advance();
            } catch (error) {
                // A step that throws must not be tried for ever.
                test.check(false, "step " + test.step + " threw: " + error);
                test.finish();
            }
            busy = false;
        }
    }
}
