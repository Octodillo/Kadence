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

    // A side of a button.
    required property real side

    padding: Kirigami.Units.smallSpacing
    focusPolicy: Qt.NoFocus
    Accessible.role: Accessible.Grouping
    Accessible.name: i18nc("@label accessible name of a group of buttons", "Sounds the Choir can sing")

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
                        Accessible.name: modelData
                        onClicked: sounds.picked(modelData)
                    }
                }
            }
        }
    }
}
