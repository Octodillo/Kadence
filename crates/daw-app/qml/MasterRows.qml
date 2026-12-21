// SPDX-License-Identifier: GPL-3.0-or-later

import QtQuick
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import org.kde.kirigami as Kirigami

import io.github.octodillo.daw

// The master, pinned below the list of instruments: it has no track of its
// own to unfold, yet every sound goes through its effects. It opens to the
// same rows as a track (see RowHeader), which address it by
// Tracks.masterTrack.
Column {
    id: master

    property bool open: false
    // The most the open rows take; past it they scroll.
    property real maximumRowsHeight: Kirigami.Units.gridUnit * 12

    QQC2.ItemDelegate {
        width: parent.width
        text: i18nc("@title the track every sound goes through", "Master")
        icon.name: master.open ? "arrow-down" : "arrow-right"
        onClicked: master.open = !master.open
        Accessible.description: master.open
            ? i18nc("@info:whatsthis", "Open: the master's controls show below")
            : i18nc("@info:whatsthis", "Closed: opens the master's controls")
    }

    QQC2.ScrollView {
        id: scroll
        visible: master.open
        width: parent.width
        height: Math.min(column.implicitHeight, master.maximumRowsHeight)
        QQC2.ScrollBar.horizontal.policy: QQC2.ScrollBar.AlwaysOff
        contentWidth: availableWidth
        clip: true

        Column {
            id: column
            width: scroll.availableWidth
            Repeater {
                model: master.open ? Tracks.masterRows : []
                delegate: RowHeader {
                    required property var modelData
                    required index
                    width: column.width
                    height: Math.round(Kirigami.Units.gridUnit * 2)
                    track: Tracks.masterTrack
                    // The master's strip comes after every track's.
                    strip: Tracks.count
                    info: modelData
                }
            }
        }
    }
}
