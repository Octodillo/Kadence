// SPDX-License-Identifier: MIT

import QtQuick
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import org.kde.kirigami as Kirigami

import io.github.octodillo.daw

// Above the arrange view: where the playhead is (bar.beat as the engine
// counts it, and time), the tempo and time signature in effect there, and
// the metronome. Every tempo and meter change is an undoable Project edit.
QQC2.ToolBar {
    id: bar

    position: QQC2.ToolBar.Header

    // The button that switches the metronome; for the self test.
    readonly property alias metronomeButton: metronomeButton

    // Opens the metronome settings; the self test uses it for a screenshot.
    function openClickSettings(): void {
        clickPopup.open();
    }

    function closeClickSettings(): void {
        clickPopup.close();
    }

    // The controls set their own values when used, which replaces a plain
    // binding; follow the project (undo, moving the playhead) from here.
    Connections {
        target: Transport
        function onBpmChanged() { tempoField.value = Math.round(Transport.bpm * tempoField.scale); }
        function onMeterNumeratorChanged() { numeratorField.value = Transport.meterNumerator; }
        function onMeterDenominatorChanged() { denominatorField.currentIndex = Transport.meterDenominators.indexOf(Transport.meterDenominator); }
    }

    contentItem: Flow {
        spacing: Kirigami.Units.largeSpacing

        // Bar.beat and time. During a count-in the playhead waits, so say so.
        RowLayout {
            spacing: Kirigami.Units.smallSpacing
            height: tempoField.implicitHeight

            // Wide enough for bar 999 and an hour, so the rest of the bar
            // stays put while the numbers grow (all digits are as wide as
            // each other with tnum).
            QQC2.Label {
                id: positionLabel
                readonly property string countInText: i18nc("@info:status the metronome counts in before recording", "Count-in")
                Layout.minimumWidth: Math.ceil(Math.max(positionMetrics.advanceWidth, countInMetrics.advanceWidth))
                text: Transport.countingIn ? countInText : Transport.positionText
                font.pointSize: Kirigami.Theme.defaultFont.pointSize * 1.4
                font.features: { "tnum": 1 }
                Accessible.name: i18nc("@info:accessible", "Playhead position in bars and beats")

                TextMetrics {
                    id: positionMetrics
                    font: positionLabel.font
                    text: "000.00"
                }
                TextMetrics {
                    id: countInMetrics
                    font: positionLabel.font
                    text: positionLabel.countInText
                }
            }
            QQC2.Label {
                id: timeLabel
                Layout.minimumWidth: Math.ceil(timeMetrics.advanceWidth)
                text: Transport.timeText
                font.features: { "tnum": 1 }
                opacity: 0.7
                Accessible.name: i18nc("@info:accessible", "Playhead position in minutes and seconds")

                TextMetrics {
                    id: timeMetrics
                    font: timeLabel.font
                    text: "00:00.0"
                }
            }
        }

        RowLayout {
            spacing: Kirigami.Units.smallSpacing
            height: tempoField.implicitHeight

            QQC2.Label {
                text: i18nc("@label:spinbox", "Tempo:")
            }

            // The value is hundredths of a beat per minute: SpinBox is
            // integer only.
            QQC2.SpinBox {
                id: tempoField

                readonly property int scale: 100

                from: Transport.minBpm * scale
                to: Transport.maxBpm * scale
                stepSize: scale
                value: Math.round(Transport.bpm * scale)
                editable: true
                wheelEnabled: true
                Layout.preferredWidth: Kirigami.Units.gridUnit * 6
                textFromValue: (v, locale) => Number(v / scale).toLocaleString(locale, "f", v % scale === 0 ? 0 : 2)
                valueFromText: (text, locale) => Math.round(Number.fromLocaleString(locale, text) * scale)
                validator: DoubleValidator {
                    bottom: Transport.minBpm
                    top: Transport.maxBpm
                    decimals: 2
                    notation: DoubleValidator.StandardNotation
                }
                onValueModified: Transport.setTempo(value / scale)

                QQC2.ToolTip.text: i18nc("@info:tooltip", "Tempo in beats per minute at the playhead. Scroll or drag up and down to change it.")
                QQC2.ToolTip.visible: hovered && !dragger.active
                QQC2.ToolTip.delay: Kirigami.Units.toolTipDelay
                Accessible.name: i18nc("@info:accessible", "Tempo in beats per minute")

                // Drag up for faster: one beat per minute every few pixels.
                DragHandler {
                    id: dragger
                    target: null
                    xAxis.enabled: false
                    property real startValue: 0
                    onActiveChanged: if (active) startValue = Transport.bpm
                    onTranslationChanged: {
                        if (active) {
                            const steps = Math.round(-translation.y / (Kirigami.Units.gridUnit / 3));
                            Transport.setTempo(startValue + steps);
                        }
                    }
                }
            }

            QQC2.Label {
                text: i18nc("@label unit after the tempo, beats per minute", "BPM")
                opacity: 0.7
            }

            QQC2.ToolButton {
                text: i18nc("@action:button tap tempo", "Tap")
                display: QQC2.AbstractButton.TextOnly
                onClicked: Transport.tap()
                QQC2.ToolTip.text: i18nc("@info:tooltip", "Tap along to set the tempo")
                QQC2.ToolTip.visible: hovered
                QQC2.ToolTip.delay: Kirigami.Units.toolTipDelay
            }
        }

        RowLayout {
            spacing: Kirigami.Units.smallSpacing
            height: tempoField.implicitHeight

            QQC2.Label {
                text: i18nc("@label:spinbox", "Time signature:")
            }
            QQC2.SpinBox {
                id: numeratorField
                from: Transport.minMeterNumerator
                to: Transport.maxMeterNumerator
                value: Transport.meterNumerator
                editable: true
                wheelEnabled: true
                Layout.preferredWidth: Kirigami.Units.gridUnit * 4
                onValueModified: Transport.setTimeSignature(value, Transport.meterDenominator)
                Accessible.name: i18nc("@info:accessible", "Beats per bar")
            }
            QQC2.Label {
                text: "/"
            }
            QQC2.ComboBox {
                id: denominatorField
                model: Transport.meterDenominators
                currentIndex: Transport.meterDenominators.indexOf(Transport.meterDenominator)
                onActivated: (index) => Transport.setTimeSignature(Transport.meterNumerator, Transport.meterDenominators[index])
                Accessible.name: i18nc("@info:accessible", "Beat note value")
            }
        }

        RowLayout {
            spacing: 0
            height: tempoField.implicitHeight

            QQC2.ToolButton {
                id: metronomeButton
                // Shows the window's one metronome action and triggers it
                // (see TransportActions). Checkable, or the style does not
                // draw it as switched on; its own toggle on a click leaves
                // the binding of `checked` in place.
                readonly property TransportActions transport: applicationWindow().transport
                icon.name: transport.metronome.icon.name
                text: transport.metronome.text
                display: QQC2.AbstractButton.IconOnly
                checkable: true
                // A click on a button that cannot trigger would switch the button alone.
                enabled: transport.metronome.enabled
                checked: transport.metronome.checked
                onClicked: transport.metronome.trigger()
                QQC2.ToolTip.text: transport.metronomeToolTip
                QQC2.ToolTip.visible: hovered
                QQC2.ToolTip.delay: Kirigami.Units.toolTipDelay
            }
            QQC2.ToolButton {
                id: clickMenuButton
                icon.name: "arrow-down"
                display: QQC2.AbstractButton.IconOnly
                text: i18nc("@action:button", "Metronome Settings")
                checked: clickPopup.visible
                onClicked: clickPopup.visible ? clickPopup.close() : clickPopup.open()
                QQC2.ToolTip.text: text
                QQC2.ToolTip.visible: hovered
                QQC2.ToolTip.delay: Kirigami.Units.toolTipDelay

                QQC2.Popup {
                    id: clickPopup
                    // Right-aligned under the button, inside the window.
                    x: clickMenuButton.width - width
                    y: clickMenuButton.height
                    margins: Kirigami.Units.smallSpacing
                    // A press on the button closes it through the button,
                    // rather than closing it and opening it again.
                    // Escape closes it below and not by this policy: Qt
                    // keeps the keys of the transport from working under
                    // a popup that closes on Escape, and these settings
                    // are tried out while playing.
                    closePolicy: QQC2.Popup.CloseOnPressOutsideParent
                    padding: Kirigami.Units.largeSpacing
                    focus: true

                    contentItem: Kirigami.FormLayout {
                        focus: true
                        Keys.onEscapePressed: {
                            clickPopup.close();
                            // Wherever in the popup the focus was.
                            clickMenuButton.forceActiveFocus();
                        }

                        MetronomeLevel {
                            Kirigami.FormData.label: i18nc("@label:slider", "Level:")
                            implicitWidth: Kirigami.Units.gridUnit * 10
                            QQC2.ToolTip.text: i18nc("@info:tooltip %1 is a level in decibels", "%1 dB", ValueText.number(level, 1))
                            QQC2.ToolTip.visible: hovered || pressed
                        }
                        CountInBox {
                            Kirigami.FormData.label: i18nc("@label:listbox", "Count-in before recording:")
                        }
                    }
                }
            }
        }
    }
}
