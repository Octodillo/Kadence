// SPDX-License-Identifier: MIT

import QtQuick
import QtTest

import io.github.octodillo.daw

import "../script"

// Drives the app with injected touches (`kadence --test-script` loads this
// file; see tests/smoke.rs). It is not part of the app, which must not need
// the QtTest module.
ScriptedTest {
    id: test

    name: "touch test"
    readonly property Item arrange: window.pageStack.currentItem
    property Item roll
    property Item mute
    // A note of the demo's instrument: a point inside it, and its right end.
    property point note
    property real noteEnd
    // Before a pinch: the note's width, the height of all key rows and
    // how far down the rows are scrolled.
    property real noteWidth
    property real rows
    property real scrolled
    // When the finger that slid before staying put had slid.
    property real slidAt
    // Where the pinch's fingers meet.
    property point pinchAt
    // The same in words, for a failure's message.
    property string pinched
    // For the effect drag: the first track's strip, how many effects it
    // had, the names of the two added, and their headings.
    property int effectStrip
    property int effectsBefore
    property var effectNames
    property var effectRows: []
    // What undo would take back before the drags, and where the headers'
    // list was.
    property string effectUndo
    property real listAt

    // The names of the two effects the test added, as the strip has them.
    function addedEffects(): var {
        Mixer.sync();
        return Mixer.get(effectStrip).inserts.slice(effectsBefore);
    }

    // Whether the two are in the order they were added, or swapped.
    function sameOrder(swapped: bool): bool {
        const now = addedEffects();
        return now[0] === effectNames[swapped ? 1 : 0] && now[1] === effectNames[swapped ? 0 : 1];
    }

    // The headings of the two added effects, once they are laid out.
    function findEffectRows(): bool {
        const at = place => find(arrange.trackHeaders, i => i.isEffect === true && i.item === place && i.visible)[0] ?? null;
        const rows = [at(effectsBefore), at(effectsBefore + 1)];
        effectRows = rows.every(r => r !== null && r.dragHandle.width > 0) ? rows : [];
        return effectRows.length === 2;
    }

    // A finger drags the effect of `row` by its handle `dy` down the list.
    function dragEffect(row: Item, dy: real): void {
        const handle = row.dragHandle;
        const middle = Qt.point(handle.width / 2, handle.height / 2);
        slide(handle, middle, Qt.point(middle.x, middle.y + dy));
    }

    // The same by a quick finger, whose one move is all of the way: the
    // drag begins where it ends. (The slower drag became this now and
    // then: Qt merges the moves that arrive before a frame into one.)
    function flickEffect(row: Item, dy: real): void {
        const handle = row.dragHandle;
        const middle = Qt.point(handle.width / 2, handle.height / 2);
        events.touchEvent(handle).press(0, handle, middle.x, middle.y).commit();
        events.touchEvent(handle).move(0, handle, middle.x, middle.y + dy).commit();
        events.touchEvent(handle).release(0, handle, middle.x, middle.y + dy).commit();
    }

    // And by a quick mouse.
    function flickEffectByMouse(row: Item, dy: real): void {
        const handle = row.dragHandle;
        const middle = Qt.point(handle.width / 2, handle.height / 2);
        events.mousePress(handle, middle.x, middle.y, Qt.LeftButton, Qt.NoModifier, -1);
        events.mouseMove(handle, middle.x, middle.y + dy, -1, Qt.LeftButton, Qt.NoModifier);
        events.mouseRelease(handle, middle.x, middle.y + dy, Qt.LeftButton, Qt.NoModifier, -1);
    }

    TestEvent {
        id: events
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

    // The two fingers of the pinch, each `apart` from where they meet.
    function spread(apart: real): void {
        const at = pinchAt;
        events.touchEvent(roll).move(0, roll, at.x - apart, at.y - apart).move(1, roll, at.x + apart, at.y + apart).commit();
    }

    // The same, the fingers level with each other.
    function spreadLevel(apart: real): void {
        const at = pinchAt;
        events.touchEvent(roll).move(0, roll, at.x - apart, at.y).move(1, roll, at.x + apart, at.y).commit();
    }

    // The first track header's Mute button, once it is laid out.
    function findMute(): bool {
        const text = i18nc("@action:button", "Mute");
        const buttons = find(arrange.trackHeaders, i => i.Accessible.checkable === true && i.text === text && i.visible);
        mute = buttons.length > 0 ? buttons[0] : null;
        return mute !== null && mute.width > 0;
    }

    // Whether a note is at (x, y) of the roll, as a mouse sees it (no
    // finger is down while the test looks).
    function noteAt(x: real, y: real): bool {
        return !roll.touchPans(x, y);
    }

    // Where the note at (x, y) starts.
    function noteStart(x: real, y: real): real {
        let start = x;
        while (start > roll.keyboardWidth && noteAt(start - 1, y)) {
            start -= 1;
        }
        return start;
    }

    // The width of the note after a pinch about its end, or 0 if it is not
    // found. The first finger scrolls the view a little before the second
    // makes it a pinch, so the note is looked for: in its row, which the
    // scroll position and the rows' height give, and by its end, the only
    // one near where it was (there is room after it, and the note itself
    // before it).
    function pinchedWidth(): real {
        const row = (note.y + scrolled - roll.rulerHeight) * roll.contentHeight / rows;
        const y = row - roll.scrollY + roll.rulerHeight;
        for (let x = noteEnd - 50; x < noteEnd + 50; ++x) {
            if (noteAt(x, y) && !noteAt(x + 1, y)) {
                return x + 1 - noteStart(x, y);
            }
        }
        return 0;
    }

    // Finds a note in the roll with empty space after it.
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
                // Room before its end too, for a finger of a pinch.
                if (free && end - roll.keyboardWidth > 100) {
                    note = Qt.point((x + end) / 2, y);
                    noteEnd = end + 1;
                    return true;
                }
                x = end;
            }
        }
        return false;
    }

    // The app takes its own time over a touch (a layout, a frame, a
    // gesture's timer), so each touch is followed by a step that waits for
    // what it should bring.
    steps: [
        {
            act: () => check(TestHelper.loadStressProject(40, 2, false), "load a project with many tracks")
        },
        {
            what: "find a Mute button, on more tracks than fit",
            expect: () => findMute() && arrange.view.contentHeight > arrange.view.height
        },
        {
            // A tap on a track header's button, with the finger sliding a
            // little as fingers do: more than Qt's drag distance, which the
            // headers' scrolling used to take the touch at.
            act: () => {
                const slid = Qt.styleHints.startDragDistance + 1;
                const most = arrange.view.tapSlide(Screen.pixelDensity);
                check(slid < most, "a tap may slide (" + most + ") further than the drag distance");
                const middle = Qt.point(mute.width / 2, mute.height / 2);
                slide(mute, middle, Qt.point(middle.x, middle.y - slid));
            }
        },
        {
            what: "a tap that slides a little presses a track header's button",
            expect: () => mute.Accessible.checked && arrange.view.scrollY === 0
        },
        {
            // Slid well past that, the finger scrolls the tracks instead.
            act: () => {
                const middle = Qt.point(mute.width / 2, mute.height / 2);
                const far = 4 * arrange.view.tapSlide(Screen.pixelDensity);
                slide(mute, middle, Qt.point(middle.x, middle.y - far));
            }
        },
        {
            what: "a long slide over a button scrolls the tracks and leaves the button alone",
            expect: () => arrange.view.scrollY > 0 && mute.Accessible.checked
        },
        {
            act: () => {
                check(TestHelper.loadDemoProject(), "load the demo project");
                window.pageActions[2].trigger();
                // In a window this small the notes need the width: the
                // list of instruments is put away, as on a small screen.
                const edit = window.pageStack.currentItem;
                if (edit.instrumentsShown) {
                    edit.editActions[23].trigger();
                }
                check(TestHelper.openFirstNotes(), "show the demo's notes");
            }
        },
        {
            what: "find a note with room after it",
            expect: () => {
                roll = window.pageStack.currentItem.roll ?? null;
                roll?.refresh();
                return roll !== null && findNote();
            }
        },
        {
            // A finger that stays on a note: the pointer's timer runs while
            // the view says the touch may still become a long press.
            act: () => {
                events.touchEvent(roll).press(0, roll, note.x, note.y).commit();
                check(roll.touchHolding, "a finger that came down is waited on");
            }
        },
        {
            what: "a finger held on a note opens the notes' menu",
            expect: () => window.pageStack.currentItem.noteMenu.opened && !roll.touchHolding
        },
        {
            act: () => {
                events.touchEvent(roll).release(0, roll, note.x, note.y).commit();
                window.pageStack.currentItem.noteMenu.close();
            }
        },
        {
            // A closing menu still takes the touches.
            what: "the notes' menu closes",
            expect: () => !window.pageStack.currentItem.noteMenu.opened
        },
        {
            // A finger that slides first is not a long press, however long
            // it then stays: from the empty space after the note, further
            // than a held finger may slide.
            act: () => {
                const x = noteEnd + 30;
                const slid = Qt.styleHints.startDragDistance + 2;
                check(roll.touchPans(x, note.y), "the space after the note is empty for a finger too");
                events.touchEvent(roll).press(0, roll, x, note.y).commit();
                check(roll.touchHolding, "a finger on empty space is waited on too");
                events.touchEvent(roll).move(0, roll, x, note.y + slid).commit();
                slidAt = Date.now();
            }
        },
        {
            // The window hands a finger's move on with its next frame.
            what: "a finger that has slid is no longer waited on",
            expect: () => !roll.touchHolding
        },
        {
            what: "wait longer than a long press takes",
            expect: () => Date.now() - slidAt > Qt.styleHints.mousePressAndHoldInterval + 300
        },
        {
            act: () => {
                check(!window.pageStack.currentItem.noteMenu.opened, "a finger that slid opens no menu by staying");
                const x = noteEnd + 30;
                const slid = Qt.styleHints.startDragDistance + 2;
                // Slid less than a tap may, the lift is a tap on empty
                // space, which deselects. The slide scrolled the rows a
                // little.
                events.touchEvent(roll).release(0, roll, x, note.y + slid).commit();
                roll.refresh();
                check(findNote(), "find the note after the long presses");
            }
        },
        {
            // Sideways: the page row must not take the drag for a swipe.
            act: () => slide(roll, note, Qt.point(note.x + 120, note.y))
        },
        {
            what: "a finger drags a note sideways all the way",
            expect: () => noteAt(note.x + 120, note.y) && noteAt(noteEnd + 110, note.y)
        },
        {
            act: () => {
                Project.undo();
                roll.refresh();
                check(findNote(), "find the note again");
                // From just beside the note's end, where a mouse finds
                // nothing: a finger reaches it and resizes the note.
                const beside = noteEnd + 6;
                check(!noteAt(beside, note.y), "the space beside the note is empty");
                slide(roll, Qt.point(beside, note.y), Qt.point(beside + 90, note.y));
            }
        },
        {
            what: "a finger beside a note's end makes the note longer",
            expect: () => noteAt(noteEnd + 60, note.y) && noteAt(note.x, note.y)
        },
        {
            // Two fingers moving apart about the note's end zoom time and
            // the keys, and the end stays between them.
            act: () => {
                Project.undo();
                roll.refresh();
                check(findNote(), "find the note once more");
                rows = roll.contentHeight;
                scrolled = roll.scrollY;
                noteWidth = noteEnd - noteStart(note.x, note.y);
                // Both fingers on the notes, whichever row the note is in.
                const top = roll.rulerHeight + 90;
                const bottom = roll.height - roll.velocityHeight - roll.lanesHeight - 90;
                const y = Math.max(top, Math.min(bottom, note.y));
                const x = noteEnd;
                pinched = "fingers about " + x + ", " + y + " for the note at " + note + " in a roll of "
                    + roll.width + " x " + roll.height + ", rows from " + rows + " at " + scrolled;
                pinchAt = Qt.point(x, y);
                events.touchEvent(roll).press(0, roll, x - 40, y - 40).press(1, roll, x + 40, y + 40).commit();
            }
        },
        // The fingers move apart at a finger's pace, a step at a time.
        { act: () => spread(50) },
        { act: () => spread(60) },
        { act: () => spread(70) },
        { act: () => spread(80) },
        {
            act: () => {
                const at = pinchAt;
                events.touchEvent(roll).release(0, roll, at.x - 80, at.y - 80).release(1, roll, at.x + 80, at.y + 80).commit();
            }
        },
        {
            what: "a pinch makes the key rows taller",
            more: () => pinched + " to " + roll.contentHeight + " at " + roll.scrollY,
            expect: () => roll.contentHeight > rows * 1.05
        },
        {
            what: "a pinch makes the note between the fingers wider",
            more: () => pinched + ": " + noteWidth + " to " + pinchedWidth(),
            expect: () => pinchedWidth() > noteWidth * 1.05
        },
        // Fingers moving apart side by side zoom only time.
        {
            act: () => {
                rows = roll.contentHeight;
                const at = pinchAt;
                events.touchEvent(roll).press(0, roll, at.x - 40, at.y).press(1, roll, at.x + 40, at.y).commit();
            }
        },
        { act: () => spreadLevel(50) },
        { act: () => spreadLevel(60) },
        { act: () => spreadLevel(70) },
        { act: () => spreadLevel(80) },
        {
            act: () => {
                const at = pinchAt;
                events.touchEvent(roll).release(0, roll, at.x - 80, at.y).release(1, roll, at.x + 80, at.y).commit();
            }
        },
        {
            what: "a level pinch leaves the key rows as tall",
            more: () => rows + " to " + roll.contentHeight,
            expect: () => Math.abs(roll.contentHeight - rows) < 0.5
        },
        // An effect dragged by its handle onto another takes its place,
        // down or up the chain: the headers' list must not scroll with the
        // finger instead. Let go off the effects it moves nothing. (A drag
        // that is taken away is not tried: the test can lift a finger but
        // has no way to take its grab.)
        {
            act: () => {
                window.pageActions[0].trigger();
                const track = Tracks.get(0);
                effectStrip = track.strip;
                Mixer.sync();
                effectsBefore = Mixer.get(effectStrip).inserts.length;
                check(Mixer.addInsert(effectStrip, 0) && Mixer.addInsert(effectStrip, 1), "two effects on the first track");
                effectNames = addedEffects();
                check(effectNames.length === 2 && effectNames[0] !== effectNames[1], "which differ");
                Automation.setExpanded(track.trackId, true);
                Tracks.sync();
                const group = Tracks.get(0).rows.findIndex(r => r.kind === Automation.EffectsGroup);
                Automation.setRowOpen(track.trackId, group, true);
                Tracks.sync();
            }
        },
        {
            what: "find the two added effects' headings",
            expect: () => findEffectRows()
        },
        {
            act: () => {
                effectUndo = Project.undoText;
                check(effectUndo !== "" && effectUndo !== "Move Device", "nothing has moved yet");
                listAt = arrange.trackHeaders.contentY;
                // Past the last effect: on no effect.
                dragEffect(effectRows[0], 3 * effectRows[0].height);
            }
        },
        {
            what: "an effect let go off the effects stays where it was",
            more: () => effectNames + " to " + addedEffects(),
            expect: () => sameOrder(false) && Project.undoText === effectUndo && !effectRows.some(r => r.dropHere)
        },
        {
            act: () => dragEffect(effectRows[0], effectRows[0].height)
        },
        {
            what: "a finger drags an effect onto the next one's place, in one undo step",
            more: () => effectNames + " to " + addedEffects(),
            expect: () => sameOrder(true) && Project.undoText === "Move Device"
                && arrange.trackHeaders.contentY === listAt && !effectRows.some(r => r.dropHere)
        },
        {
            // The dragged effect is the second row's now.
            act: () => dragEffect(effectRows[1], -effectRows[1].height)
        },
        {
            what: "and back up onto the one before",
            more: () => effectNames + " to " + addedEffects(),
            expect: () => sameOrder(false) && Project.undoText === "Move Device"
        },
        {
            act: () => {
                Project.undo();
                check(sameOrder(true), "undo takes the second drag back");
                Project.undo();
            }
        },
        {
            what: "each drag was one undo step",
            more: () => effectUndo + " and " + Project.undoText,
            expect: () => sameOrder(false) && Project.undoText === effectUndo
        },
        {
            act: () => flickEffect(effectRows[0], effectRows[0].height)
        },
        {
            what: "a drag that begins with the finger's last move lands where the finger is",
            more: () => effectNames + " to " + addedEffects(),
            expect: () => sameOrder(true) && Project.undoText === "Move Device" && !effectRows.some(r => r.dropHere)
        },
        {
            act: () => Project.undo()
        },
        {
            what: "and is one undo step",
            more: () => effectUndo + " and " + Project.undoText,
            expect: () => sameOrder(false) && Project.undoText === effectUndo
        },
        {
            act: () => flickEffectByMouse(effectRows[0], effectRows[0].height)
        },
        {
            what: "a mouse's quick drag lands too",
            more: () => effectNames + " to " + addedEffects(),
            expect: () => sameOrder(true) && Project.undoText === "Move Device" && !effectRows.some(r => r.dropHere)
        },
        {
            act: () => Project.undo()
        },
        {
            what: "as one undo step",
            more: () => effectUndo + " and " + Project.undoText,
            expect: () => sameOrder(false) && Project.undoText === effectUndo
        },
    ]
}
