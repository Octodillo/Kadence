// SPDX-License-Identifier: GPL-3.0-or-later

import QtQuick
import QtQuick.Controls as QQC2
import org.kde.kirigami as Kirigami

import io.github.octodillo.daw

// Mutes the track in row `track` of Tracks. Ctrl+click solos it instead,
// or ends its solo: while any track is soloed the tracks that are not are
// silent, and none of their own settings change. The icon is the state: a
// speaker, a crossed speaker when muted, headphones when soloed.
QQC2.ToolButton {
    required property int track
    required property bool muted
    required property bool soloed

    icon.name: soloed ? "headphones" : muted ? "audio-volume-muted" : "audio-volume-high"
    display: QQC2.AbstractButton.IconOnly
    text: i18nc("@action:button", "Mute")
    onClicked: Tracks.setMuted(track, !muted)
    Accessible.checkable: true
    Accessible.checked: muted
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
