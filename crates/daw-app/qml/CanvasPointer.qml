// SPDX-License-Identifier: MIT

import QtQuick

// The pointer and keyboard focus of a painted editor (the timeline, the
// piano roll): lay it over the `canvas` it serves. A mouse or pen edits. A
// finger is the canvas's to make sense of: this tells it that one came
// down, slid, lifted, was held for a long press or was taken away (the
// `touch…` calls), and the canvas scrolls, edits, taps or asks for the
// context menu (see `daw_arrange::TouchSequence`). A second finger can
// take the touch over for a pinch. Menu or Shift+F10
// emits `menuKeyPressed`. With `middleDrags`, holding the middle button
// drags the view: the canvas's `dragView` gets each step with where the drag
// began and whether Ctrl is held.
//
// The canvas provides press, motion, release, hover, cancelDrag, the
// touch calls and touchHolding, fingerReach, mouseReach, cursorShape and,
// with `middleDrags`, dragView (an
// ArrangeView or a PianoRoll; QML has no type for the pair). Users add what
// differs: the wheel, double clicks and their own keys.
MouseArea {
    id: pointer

    required property Item canvas
    signal menuKeyPressed()
    property bool middleDrags: false

    acceptedButtons: Qt.LeftButton | Qt.RightButton | Qt.MiddleButton
    hoverEnabled: true
    preventStealing: true
    cursorShape: dragging ? Qt.ClosedHandCursor : canvas.cursorShape
    activeFocusOnTab: true

    // The middle button is dragging the view.
    property bool dragging: false
    // Buttons pressed during that drag, whose releases are not the canvas's.
    property int ignored: Qt.NoButton
    // Whether the canvas was last told that a finger is pointing.
    property bool finger: false
    // Where the middle button's drag of the view began and was last.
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

    onPressed: (m) => {
        // Another button during a middle drag does nothing, and neither
        // does its release, whenever that comes.
        if (dragging) {
            ignored |= m.button;
            return;
        }
        forceActiveFocus();
        if (middleDrags && m.button === Qt.MiddleButton && pressedButtons === Qt.MiddleButton) {
            start = Qt.point(m.x, m.y);
            last = start;
            dragging = true;
            return;
        }
        // A second finger must be able to take the touch over for the
        // pinch; a mouse drag keeps its grab.
        preventStealing = !touchPoint.active;
        pointWith(touchPoint.active);
        if (finger) {
            canvas.touchPress(m.x, m.y, m.button, m.modifiers,
                              Qt.styleHints.startDragDistance, Screen.pixelDensity);
        } else {
            canvas.press(m.x, m.y, m.button, m.modifiers);
        }
    }
    onPositionChanged: (m) => {
        if (!pressed) {
            // Only a mouse hovers.
            pointWith(false);
            canvas.hover(m.x, m.y);
            return;
        }
        if (dragging) {
            canvas.dragView(start.x, start.y, m.x - last.x, m.y - last.y,
                            (m.modifiers & Qt.ControlModifier) !== 0);
            last = Qt.point(m.x, m.y);
            return;
        }
        if (finger) {
            // Where the finger the touch began with is, while it is
            // down: when a second one lands, the mouse position Qt makes
            // from the touch can jump between them.
            const tracked = touchPoint.active;
            const at = tracked ? touchPoint.point.position : Qt.point(m.x, m.y);
            canvas.touchMove(m.x, m.y, m.modifiers, tracked, at.x, at.y);
        } else {
            canvas.motion(m.x, m.y, m.modifiers);
        }
    }
    onReleased: (m) => {
        if (ignored & m.button) {
            ignored &= ~m.button;
            return;
        }
        if (dragging) {
            dragging = false;
        } else if (finger) {
            canvas.touchRelease(m.x, m.y, m.modifiers);
        } else {
            canvas.release(m.x, m.y, m.modifiers);
        }
        // A finger that lifted is over nothing: only a mouse hovers.
        const lifted = finger;
        pointWith(false);
        // The drag may have ended over something else, or off the canvas
        // (no exit comes after a release).
        if (containsMouse && !lifted) {
            canvas.hover(m.x, m.y);
        } else {
            canvas.hover(-1, -1);
        }
    }
    // A double tap is the canvas's own gesture from its second press on
    // (it may go on as a drag), not a scroll or a held finger. Users handle
    // the double click itself.
    onDoubleClicked: canvas.touchDoubleTap()
    // Off the canvas: nothing is hovered.
    onExited: if (!pressed) canvas.hover(-1, -1)
    onCanceled: {
        dragging = false;
        ignored = Qt.NoButton;
        canvas.touchCancel();
        pointWith(false);
    }

    // Whether the press under way is a finger. Watches only: the MouseArea
    // still gets the press, as a mouse event.
    PointHandler {
        id: touchPoint
        acceptedDevices: PointerDevice.TouchScreen
    }

    // A long press with a finger opens the context menu: the canvas says
    // while a finger is held still where there is one.
    Timer {
        interval: Qt.styleHints.mousePressAndHoldInterval
        running: pointer.canvas.touchHolding
        onTriggered: pointer.canvas.touchHeld()
    }

    Keys.onEscapePressed: canvas.cancelDrag()
    Keys.forwardTo: [menuKey]
    MenuKey {
        id: menuKey
        onRequested: pointer.menuKeyPressed()
    }
}
