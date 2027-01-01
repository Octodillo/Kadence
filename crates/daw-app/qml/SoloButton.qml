// SPDX-License-Identifier: MIT

import QtQuick
import QtQuick.Controls as QQC2
import org.kde.kirigami as Kirigami

import io.github.octodillo.daw

// Solos the track in row `track` of Tracks: while any track is soloed, the
// tracks that are not are silent, and none of their own settings change.
QQC2.ToolButton {
    id: button

    required property int track
    required property bool soloed

    icon.name: "audio-headphones"
    display: QQC2.AbstractButton.IconOnly
    text: i18nc("@action:button", "Solo")
    checkable: true
    checked: soloed
    Accessible.checkable: true
    Accessible.checked: soloed
    onToggled: {
        Tracks.setSoloed(track, checked);
        // What the track says, also if the project refused the change.
        checked = Qt.binding(() => button.soloed);
    }
    QQC2.ToolTip.text: i18nc("@info:tooltip", "Solo: silence the tracks that are not soloed")
    QQC2.ToolTip.visible: hovered
    QQC2.ToolTip.delay: Kirigami.Units.toolTipDelay
}
