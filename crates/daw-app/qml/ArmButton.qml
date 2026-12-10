// SPDX-License-Identifier: GPL-3.0-or-later

import QtQuick
import QtQuick.Controls as QQC2
import org.kde.kirigami as Kirigami

import io.github.octodillo.daw

// Arms the track in row `track` of Tracks for recording. Breeze's record
// icon is always red, so the light is drawn: a ring when off, filled red
// when armed.
QQC2.ToolButton {
    id: button

    required property int track
    required property bool armed

    contentItem: Item {
        implicitWidth: Kirigami.Units.iconSizes.smallMedium
        implicitHeight: Kirigami.Units.iconSizes.smallMedium
        Rectangle {
            anchors.centerIn: parent
            width: Math.round(parent.width * 0.6)
            height: width
            radius: width / 2
            color: button.checked ? Kirigami.Theme.negativeTextColor : "transparent"
            border.width: 2
            border.color: button.checked ? Kirigami.Theme.negativeTextColor : Kirigami.Theme.textColor
        }
    }
    checkable: true
    checked: armed
    display: QQC2.AbstractButton.IconOnly
    text: i18nc("@action:button arm track for recording", "Arm")
    onToggled: Tracks.setArmed(track, checked)
    QQC2.ToolTip.text: i18nc("@info:tooltip", "Arm for recording. An armed instrument track plays what you play live.")
    QQC2.ToolTip.visible: hovered
    QQC2.ToolTip.delay: Kirigami.Units.toolTipDelay
}
