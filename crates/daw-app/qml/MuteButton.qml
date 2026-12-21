// SPDX-License-Identifier: GPL-3.0-or-later

import QtQuick
import QtQuick.Controls as QQC2
import org.kde.kirigami as Kirigami

import io.github.octodillo.daw

// Mutes the track in row `track` of Tracks. Ctrl+click mutes every other
// track instead, and again brings them back.
QQC2.ToolButton {
    required property int track
    required property bool muted

    icon.name: "audio-volume-muted"
    checkable: true
    checked: muted
    display: QQC2.AbstractButton.IconOnly
    text: i18nc("@action:button", "Mute")
    onToggled: Tracks.setMuted(track, checked)
    QQC2.ToolTip.text: i18nc("@info:tooltip", "Mute (Ctrl+click: mute the other tracks)")
    QQC2.ToolTip.visible: hovered
    QQC2.ToolTip.delay: Kirigami.Units.toolTipDelay
    // Instead of the button's own click.
    CtrlClickArea {
        onClicked: Tracks.muteOthers(parent.track)
    }
}
