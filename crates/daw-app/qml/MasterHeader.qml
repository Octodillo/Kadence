// SPDX-License-Identifier: MIT

import QtQuick
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import org.kde.kirigami as Kirigami

import io.github.octodillo.daw

// The master, below a list of tracks: every sound goes through it, but it
// is no track of the list and has no header there. Its header has the
// button of a track's that shows its rows, and the rows are a track's (see
// RowHeader): its fader and its effects.
//
// The rows can arm automation, as the Mix page's Write can record it for
// the master; no view draws the master's lanes yet.
Column {
    id: master

    // The master as Tracks gives it: `trackId`, `strip`, `expanded`, `rows`.
    readonly property var info: Tracks.master
    readonly property string trackId: info.trackId ?? ""
    readonly property bool expanded: info.expanded === true
    readonly property list<var> rows: info.rows ?? []
    // The heights of the header and of a row, as the list's tracks have
    // them.
    required property real headerHeight
    required property real rowHeight
    // The most the rows take; past it they scroll.
    property real maximumRowsHeight: rowHeight * 6

    readonly property alias expandButton: expandButton

    // The header was used: the editor wants the keyboard back.
    signal used()

    // The header of row `i`, or null.
    function rowHeader(i: int): RowHeader {
        return rowHeaders.itemAt(i) as RowHeader;
    }

    // Scrolls row `i` into view, with the row after it, if they are not:
    // to the top, so that what is under a heading shows as far as there
    // is room.
    function revealRow(i: int): void {
        // From the rows, not from the view: rows that have just come are
        // laid out later.
        const flick = scroll.contentItem as Flickable;
        const all = master.rows.length * master.rowHeight;
        const shown = Math.min(all, master.maximumRowsHeight);
        const top = i * master.rowHeight;
        if (top < flick.contentY || top + 2 * master.rowHeight > flick.contentY + shown) {
            flick.contentY = Math.max(0, Math.min(top, all - shown));
        }
    }

    // Closes what the rows have open (see TrackHeader.dismiss).
    function dismiss(): void {
        for (let i = 0; i < rowHeaders.count; ++i) {
            rowHeaders.itemAt(i).dismiss();
        }
    }

    // Another project has another master.
    onTrackIdChanged: dismiss()

    RowLayout {
        width: master.width
        height: master.headerHeight
        spacing: Kirigami.Units.smallSpacing

        // Where a track has its colour.
        Item {
            Layout.preferredWidth: Kirigami.Units.smallSpacing
        }
        QQC2.ToolButton {
            id: expandButton

            Layout.alignment: Qt.AlignVCenter
            icon.name: master.expanded ? "arrow-down" : "arrow-right"
            display: QQC2.AbstractButton.IconOnly
            text: master.expanded ? i18nc("@action:button", "Hide Controls") : i18nc("@action:button", "Show Controls")
            onClicked: {
                Automation.setExpanded(master.trackId, !master.expanded);
                master.used();
            }
            QQC2.ToolTip.text: text
            QQC2.ToolTip.visible: hovered
            QQC2.ToolTip.delay: Kirigami.Units.toolTipDelay
        }
        QQC2.Label {
            Layout.fillWidth: true
            Layout.alignment: Qt.AlignVCenter
            text: i18nc("@title name of the master bus", "Master")
            textFormat: Text.PlainText
            elide: Text.ElideRight
        }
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
                    trackId: master.trackId
                    strip: master.info.strip ?? -1
                    info: master.rows[index] ?? null
                }
            }
        }
    }
}
