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

    // A side of a button: what a finger hits well, and no less than a
    // sound of two letters needs.
    readonly property real side: Kirigami.Units.gridUnit * 2

    padding: Kirigami.Units.smallSpacing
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
