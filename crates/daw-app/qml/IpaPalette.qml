// SPDX-License-Identifier: MIT

import QtQuick
import QtQuick.Controls as QQC2
import org.kde.kirigami as Kirigami

// The sounds the Choir can sing, for picking by pointer or finger where
// there is no IPA keyboard: a button to each, in the rows the program
// gives. A button never takes the keyboard, so picking leaves it in the
// field that is typed in.
QQC2.Pane {
    id: sounds

    // A row to each entry, its sounds parted by spaces.
    required property list<string> rows

    // A sound was picked: its IPA spelling.
    signal picked(sound: string)

    // The most room it has from side to side.
    required property real maximumWidth

    // The most sounds a row has.
    readonly property int columns: Math.max(1, ...rows.map((row) => row.split(" ").length))
    // A side of a button: what a finger hits well and a sound of two
    // letters needs, or what the room leaves of that.
    readonly property real side: Math.min(Kirigami.Units.gridUnit * 2, Math.floor((maximumWidth - leftPadding - rightPadding) / columns))

    padding: Kirigami.Units.smallSpacing
    // A tool area on the page, told from it by the window's colours and
    // a line along the sides that meet the page.
    Kirigami.Theme.colorSet: Kirigami.Theme.Window
    Kirigami.Theme.inherit: false
    background: Rectangle {
        color: Kirigami.Theme.backgroundColor

        Kirigami.Separator {
            anchors {
                left: parent.left
                top: parent.top
                right: parent.right
            }
        }
        Kirigami.Separator {
            anchors {
                left: parent.left
                top: parent.top
                bottom: parent.bottom
            }
        }
    }
    Accessible.role: Accessible.Grouping
    Accessible.name: i18nc("@info:accessible a group of buttons, one for each sound of speech", "Sounds the Choir can sing")

    contentItem: Column {
        Repeater {
            model: sounds.rows

            Row {
                id: row
                required property string modelData

                Repeater {
                    model: row.modelData.split(" ")

                    QQC2.ToolButton {
                        required property string modelData

                        width: sounds.side
                        height: sounds.side
                        text: modelData
                        focusPolicy: Qt.NoFocus
                        onClicked: sounds.picked(modelData)
                    }
                }
            }
        }
    }
}
