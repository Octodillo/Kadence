// SPDX-License-Identifier: MIT

import QtQuick
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import org.kde.kirigami as Kirigami

import io.github.octodillo.daw

// The master, below a list of tracks: every sound goes through it, but it
// is no track of the list and has no header there. It shows the same rows
// as a track (see RowHeader): its fader and its effects.
Column {
    id: master

    // The master as Tracks gives it: `trackId`, `strip`, `expanded`, `rows`.
    readonly property var info: Tracks.master
    readonly property bool expanded: info.expanded === true
    readonly property list<var> rows: info.rows ?? []
    // The most the rows take; past it they scroll.
    property real maximumRowsHeight: Kirigami.Units.gridUnit * 12
    readonly property real rowHeight: Math.round(Kirigami.Units.gridUnit * 2)

    readonly property alias header: header

    // The header of row `i`, or null.
    function rowHeader(i: int): RowHeader {
        return rowHeaders.itemAt(i) as RowHeader;
    }

    QQC2.ItemDelegate {
        id: header

        width: master.width
        text: i18nc("@title the track every sound goes through", "Master")
        icon.name: master.expanded ? "arrow-down" : "arrow-right"
        onClicked: Automation.setExpanded(master.info.trackId, !master.expanded)
        Accessible.description: master.expanded
            ? i18nc("@info:whatsthis", "Hides the master's controls")
            : i18nc("@info:whatsthis", "Shows the master's controls")
    }

    QQC2.ScrollView {
        id: scroll

        visible: master.expanded
        width: master.width
        height: Math.min(column.implicitHeight, master.maximumRowsHeight)
        contentWidth: availableWidth
        QQC2.ScrollBar.horizontal.policy: QQC2.ScrollBar.AlwaysOff
        clip: true

        Column {
            id: column

            width: scroll.availableWidth

            Repeater {
                id: rowHeaders

                model: master.rows.length
                delegate: RowHeader {
                    required index
                    width: column.width
                    height: master.rowHeight
                    trackId: master.info.trackId
                    strip: master.info.strip
                    info: master.rows[index] ?? null
                }
            }
        }
    }
}
