// SPDX-License-Identifier: MIT

import QtQuick
import QtQuick.Controls as QQC2
import org.kde.kirigami as Kirigami

import io.github.octodillo.daw

// Mutes the track in row `track` of Tracks. Its own button and SoloButton
// show both states: a soloed track plays even while muted, and is muted
// again when the solo ends.
QQC2.ToolButton {
    id: button

    required property int track
    required property bool muted

    icon.name: muted ? "audio-volume-muted" : "audio-volume-high"
    display: QQC2.AbstractButton.IconOnly
    text: i18nc("@action:button", "Mute")
    checkable: true
    checked: muted
    Accessible.checkable: true
    Accessible.checked: muted
    onToggled: {
        Tracks.setMuted(track, checked);
        // What the track says, also if the project refused the change
        // (see "A control's own change" in gotchas.md).
        checked = Qt.binding(() => button.muted);
    }
    QQC2.ToolTip.text: i18nc("@info:tooltip", "Mute. A soloed track plays all the same.")
    QQC2.ToolTip.visible: hovered
    QQC2.ToolTip.delay: Kirigami.Units.toolTipDelay
}
