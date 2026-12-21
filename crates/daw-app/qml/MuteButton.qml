// SPDX-License-Identifier: GPL-3.0-or-later

import QtQuick
import QtQuick.Controls as QQC2
import org.kde.kirigami as Kirigami

import io.github.octodillo.daw

// Mutes the track in row `track` of Tracks. Ctrl+click solos it instead,
// or ends its solo: while any track is soloed the tracks that are not are
// silent, and none of their own settings change. A soloed track shows
// headphones in place of the speaker, so the state reads at a glance.
QQC2.ToolButton {
    required property int track
    required property bool muted
    required property bool soloed

    icon.name: soloed ? "audio-headphones" : "audio-volume-muted"
    checkable: true
    checked: muted
    highlighted: soloed
    display: QQC2.AbstractButton.IconOnly
    text: i18nc("@action:button", "Mute")
    onToggled: Tracks.setMuted(track, checked)
    QQC2.ToolTip.text: soloed
        ? i18nc("@info:tooltip", "Soloed: the other tracks are silent (Ctrl+click: end the solo)")
        : i18nc("@info:tooltip", "Mute (Ctrl+click: solo)")
    QQC2.ToolTip.visible: hovered
    QQC2.ToolTip.delay: Kirigami.Units.toolTipDelay
    // Instead of the button's own click.
    CtrlClickArea {
        onClicked: Tracks.setSoloed(parent.track, !parent.soloed)
    }
}
