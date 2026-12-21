// SPDX-License-Identifier: GPL-3.0-or-later

import QtQuick

// The pointer and keyboard focus of a painted editor (the timeline, the
// piano roll): lay it over the `canvas` it serves. A mouse or pen edits. A
// finger scrolls where `canvas.touchPans` says the space is empty and edits
// elsewhere; a tap there is a click, holding still asks for the context
// menu as a right click does (where `holds` says there is one), and a
// second finger can take the touch over for a pinch. Menu or Shift+F10
// emits `menuKeyPressed`. With `middleDrags`, holding the middle button
// drags the view: it pans, or with Ctrl zooms about where the drag began.
//
// The canvas provides press, motion, release, hover, cancelDrag, wheel,
// touchPans, fingerReach, mouseReach, tapSlide and cursorShape (an
// ArrangeView or a PianoRoll; QML has no type for the pair). Users add what
// differs: the wheel, double clicks and their own keys.
MouseArea {
    id: pointer

    required property Item canvas
    // Whether holding a finger still at (x, y) asks for the context menu.
    // Where there is none, a held finger goes on with what it does (a key
    // sounding, a bar about to be dragged).
    property var holds: (x, y) => true
    signal menuKeyPressed()
    property bool middleDrags: false

    acceptedButtons: Qt.LeftButton | Qt.RightButton | Qt.MiddleButton
    hoverEnabled: true
    preventStealing: true
    cursorShape: dragging ? Qt.ClosedHandCursor : canvas.cursorShape
    activeFocusOnTab: true

    // A finger is scrolling the view.
    property bool panning: false
    // Whether the finger has slid further than one that is tapping does.
    property bool moved: false
    // The middle button is dragging the view.
    property bool dragging: false
    // Whether the canvas was last told that a finger is pointing.
    property bool finger: false
    property point last
    property point start

    // Tells the canvas what is pointing, as it reaches further for a
    // finger than for a mouse. A finger points only while it is down: the
    // wheel and the hover that follow are a mouse's.
    function pointWith(finger: bool): void {
        if (finger) {
            canvas.fingerReach(Screen.pixelDensity);
        } else if (pointer.finger) {
            canvas.mouseReach();
        }
        pointer.finger = finger;
    }

    function holdMenu(): void {
        if (panning) {
            panning = false;
        } else {
            canvas.cancelDrag();
        }
        canvas.press(start.x, start.y, Qt.RightButton, 0);
        canvas.release(start.x, start.y, 0);
    }

    // The middle drag moved by (dx, dy): as the wheel does, so that the
    // content follows the pointer. With Ctrl, right zooms time in and up
    // zooms the keys in.
    function dragView(m, dx: real, dy: real): void {
        if (!(m.modifiers & Qt.ControlModifier)) {
            canvas.wheel(m.x, m.y, dx, dy, 0);
            return;
        }
        if (dx !== 0) {
            canvas.wheel(start.x, start.y, 0, dx, Qt.ControlModifier);
        }
        if (dy !== 0) {
            canvas.wheel(start.x, start.y, 0, -dy, Qt.ControlModifier | Qt.ShiftModifier);
        }
    }

    onPressed: (m) => {
        // Another button during a middle drag does nothing.
        if (dragging) {
            return;
        }
        forceActiveFocus();
        if (middleDrags && m.button === Qt.MiddleButton && pressedButtons === Qt.MiddleButton) {
            start = Qt.point(m.x, m.y);
            last = start;
            dragging = true;
            return;
        }
        start = Qt.point(m.x, m.y);
        last = start;
        moved = false;
        // A second finger must be able to take the touch over for the
        // pinch; a mouse drag keeps its grab.
        preventStealing = !touchPoint.active;
        pointWith(touchPoint.active);
        if (touchPoint.active) {
            if (holds(m.x, m.y)) {
                hold.restart();
            }
            if (m.button === Qt.LeftButton && canvas.touchPans(m.x, m.y)) {
                panning = true;
                return;
            }
        }
        canvas.press(m.x, m.y, m.button, m.modifiers);
    }
    onPositionChanged: (m) => {
        if (!pressed) {
            // Only a mouse hovers.
            pointWith(false);
            canvas.hover(m.x, m.y);
            return;
        }
        if (dragging) {
            dragView(m, m.x - last.x, m.y - last.y);
            last = Qt.point(m.x, m.y);
            return;
        }
        // A finger that is going somewhere is not held still: by the time
        // the canvas takes the slide for a drag, no menu may open over it.
        // A tap on empty space allows for more (the view scrolls under it
        // meanwhile, by less than the finger is wide).
        const slid = Math.hypot(m.x - start.x, m.y - start.y);
        if (slid > Qt.styleHints.startDragDistance) {
            hold.stop();
        }
        if (slid > canvas.tapSlide(Screen.pixelDensity)) {
            moved = true;
        }
        if (panning) {
            // Follow the finger the touch began with: while a second one
            // lands, the mouse position Qt makes from the touch can jump
            // between them. Once that finger lifts, stop: the other one is
            // somewhere else entirely.
            if (touchPoint.active) {
                const at = touchPoint.point.position;
                canvas.wheel(at.x, at.y, at.x - last.x, at.y - last.y, 0);
                last = at;
            }
        } else {
            canvas.motion(m.x, m.y, m.modifiers);
        }
    }
    onReleased: (m) => {
        hold.stop();
        if (dragging) {
            if (m.button !== Qt.MiddleButton) {
                return;
            }
            dragging = false;
        } else if (panning) {
            panning = false;
            if (!moved) {
                // A tap on empty space: select or deselect as a click
                // would.
                canvas.press(start.x, start.y, Qt.LeftButton, 0);
                canvas.release(start.x, start.y, 0);
            }
        } else {
            canvas.release(m.x, m.y, m.modifiers);
        }
        pointWith(false);
        // The drag may have ended over something else, or off the canvas
        // (no exit comes after a release).
        if (containsMouse) {
            canvas.hover(m.x, m.y);
        } else {
            canvas.hover(-1, -1);
        }
    }
    // A double tap is the canvas's own gesture from its second press on
    // (it may go on as a drag), not a scroll or a held finger. Users handle
    // the double click itself.
    onDoubleClicked: {
        hold.stop();
        panning = false;
    }
    // Off the canvas: nothing is hovered.
    onExited: if (!pressed) canvas.hover(-1, -1)
    onCanceled: {
        hold.stop();
        panning = false;
        dragging = false;
        canvas.cancelDrag();
        pointWith(false);
    }

    // Whether the press under way is a finger. Watches only: the MouseArea
    // still gets the press, as a mouse event.
    PointHandler {
        id: touchPoint
        acceptedDevices: PointerDevice.TouchScreen
    }

    // A long press with a finger opens the context menu.
    Timer {
        id: hold
        interval: Qt.styleHints.mousePressAndHoldInterval
        onTriggered: pointer.holdMenu()
    }

    Keys.onEscapePressed: canvas.cancelDrag()
    Keys.forwardTo: [menuKey]
    MenuKey {
        id: menuKey
        onRequested: pointer.menuKeyPressed()
    }
}
