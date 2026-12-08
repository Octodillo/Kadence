// SPDX-License-Identifier: GPL-3.0-or-later

pragma Singleton

import QtQuick

// Sizes for fingers on a touch screen, which are a matter of millimetres,
// not pixels: Qt's drag distance of 10 pixels is about a millimetre on a
// dense screen, less than a fingertip slides while tapping.
QtObject {
    // How far a finger may slide and still be tapping, in pixels, on a
    // screen with `density` pixels to the millimetre (Screen.pixelDensity):
    // 4 mm, and never less than a mouse's drag distance.
    function slop(density: real): real {
        return Math.max(Qt.styleHints.startDragDistance, 4 * known(density));
    }

    // `density`, or 0 from a screen that does not know its size.
    function known(density: real): real {
        return isFinite(density) && density > 0 ? density : 0;
    }
}
