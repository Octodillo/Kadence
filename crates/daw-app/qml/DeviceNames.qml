// SPDX-License-Identifier: GPL-3.0-or-later

pragma Singleton

import QtQuick

// Translates the names the built-in devices give themselves, their
// settings and the choices of those settings, which daw-devices keeps in
// English: DeviceNames.name("Compressor"). Everything that shows such a
// name words it here. tests/device_names.rs checks that the table matches
// the devices. An unknown name (a plugin's, a renamed device) is shown as
// it is. The lookup is by text alone, so a plugin or a renamed device
// that is called exactly what a built-in is called gets that built-in's
// translation; telling them apart needs the bridge to say where a name
// came from.
QtObject {
    readonly property var names: ({
        "1/1": i18nc("@label choice of a device setting", "1/1"),
        "1/16": i18nc("@label choice of a device setting", "1/16"),
        "1/16 dotted": i18nc("@label choice of a device setting", "1/16 dotted"),
        "1/16 triplet": i18nc("@label choice of a device setting", "1/16 triplet"),
        "1/2": i18nc("@label choice of a device setting", "1/2"),
        "1/2 dotted": i18nc("@label choice of a device setting", "1/2 dotted"),
        "1/2 triplet": i18nc("@label choice of a device setting", "1/2 triplet"),
        "1/32": i18nc("@label choice of a device setting", "1/32"),
        "1/4": i18nc("@label choice of a device setting", "1/4"),
        "1/4 dotted": i18nc("@label choice of a device setting", "1/4 dotted"),
        "1/4 triplet": i18nc("@label choice of a device setting", "1/4 triplet"),
        "1/8": i18nc("@label choice of a device setting", "1/8"),
        "1/8 dotted": i18nc("@label choice of a device setting", "1/8 dotted"),
        "1/8 triplet": i18nc("@label choice of a device setting", "1/8 triplet"),
        "Accent First Beat": i18nc("@label name of a device setting", "Accent First Beat"),
        "Amp Attack": i18nc("@label name of a device setting", "Amp Attack"),
        "Amp Decay": i18nc("@label name of a device setting", "Amp Decay"),
        "Amp Release": i18nc("@label name of a device setting", "Amp Release"),
        "Amp Sustain": i18nc("@label name of a device setting", "Amp Sustain"),
        "Attack": i18nc("@label name of a device setting", "Attack"),
        "Band-pass": i18nc("@label choice of a device setting", "Band-pass"),
        "Beats per Bar": i18nc("@label name of a device setting", "Beats per Bar"),
        "Click During Playback": i18nc("@label name of a device setting", "Click During Playback"),
        "Compressor": i18nc("@label name of a built-in device", "Compressor"),
        "Cutoff": i18nc("@label name of a device setting", "Cutoff"),
        "Damping": i18nc("@label name of a device setting", "Damping"),
        "Delay": i18nc("@label name of a built-in device", "Delay"),
        "Division": i18nc("@label name of a device setting", "Division"),
        "Feedback": i18nc("@label name of a device setting", "Feedback"),
        "Filter Attack": i18nc("@label name of a device setting", "Filter Attack"),
        "Filter Decay": i18nc("@label name of a device setting", "Filter Decay"),
        "Filter Env Amount": i18nc("@label name of a device setting", "Filter Env Amount"),
        "Filter Release": i18nc("@label name of a device setting", "Filter Release"),
        "Filter Sustain": i18nc("@label name of a device setting", "Filter Sustain"),
        "Filter Type": i18nc("@label name of a device setting", "Filter Type"),
        "Gain": i18nc("@label name of a device setting", "Gain"),
        "High Cut": i18nc("@label name of a device setting", "High Cut"),
        "High Shelf Frequency": i18nc("@label name of a device setting", "High Shelf Frequency"),
        "High Shelf Gain": i18nc("@label name of a device setting", "High Shelf Gain"),
        "High-pass": i18nc("@label choice of a device setting", "High-pass"),
        "High-pass Frequency": i18nc("@label name of a device setting", "High-pass Frequency"),
        "Invert Left": i18nc("@label name of a device setting", "Invert Left"),
        "Invert Right": i18nc("@label name of a device setting", "Invert Right"),
        "Key Tracking": i18nc("@label name of a device setting", "Key Tracking"),
        "Key-mapped": i18nc("@label choice of a device setting", "Key-mapped"),
        "Knee": i18nc("@label name of a device setting", "Knee"),
        "Low Shelf Frequency": i18nc("@label name of a device setting", "Low Shelf Frequency"),
        "Low Shelf Gain": i18nc("@label name of a device setting", "Low Shelf Gain"),
        "Low-pass": i18nc("@label choice of a device setting", "Low-pass"),
        "Low-pass Frequency": i18nc("@label name of a device setting", "Low-pass Frequency"),
        "Makeup Gain": i18nc("@label name of a device setting", "Makeup Gain"),
        "Metronome": i18nc("@label name of a built-in device", "Metronome"),
        "Mix": i18nc("@label name of a device setting", "Mix"),
        "Mode": i18nc("@label name of a device setting", "Mode"),
        "One-shot": i18nc("@label choice of a device setting", "One-shot"),
        "Osc 1 Wave": i18nc("@label name of a device setting", "Osc 1 Wave"),
        "Osc 2 Detune": i18nc("@label name of a device setting", "Osc 2 Detune"),
        "Osc 2 Pitch": i18nc("@label name of a device setting", "Osc 2 Pitch"),
        "Osc 2 Wave": i18nc("@label name of a device setting", "Osc 2 Wave"),
        "Osc Mix": i18nc("@label name of a device setting", "Osc Mix"),
        "Output": i18nc("@label name of a device setting", "Output"),
        "Pan": i18nc("@label name of a device setting", "Pan"),
        "Parametric EQ": i18nc("@label name of a built-in device", "Parametric EQ"),
        "Peak 1 Frequency": i18nc("@label name of a device setting", "Peak 1 Frequency"),
        "Peak 1 Gain": i18nc("@label name of a device setting", "Peak 1 Gain"),
        "Peak 1 Q": i18nc("@label name of a device setting", "Peak 1 Q"),
        "Peak 2 Frequency": i18nc("@label name of a device setting", "Peak 2 Frequency"),
        "Peak 2 Gain": i18nc("@label name of a device setting", "Peak 2 Gain"),
        "Peak 2 Q": i18nc("@label name of a device setting", "Peak 2 Q"),
        "Ping-pong": i18nc("@label name of a device setting", "Ping-pong"),
        "Pitch": i18nc("@label name of a device setting", "Pitch"),
        "Pitch Bend Range": i18nc("@label name of a device setting", "Pitch Bend Range"),
        "Pre-delay": i18nc("@label name of a device setting", "Pre-delay"),
        "Ratio": i18nc("@label name of a device setting", "Ratio"),
        "Release": i18nc("@label name of a device setting", "Release"),
        "Resonance": i18nc("@label name of a device setting", "Resonance"),
        "Reverb": i18nc("@label name of a built-in device", "Reverb"),
        "Room Size": i18nc("@label name of a device setting", "Room Size"),
        "Sample": i18nc("@label name of a device setting", "Sample"),
        "Sampler": i18nc("@label name of a built-in device", "Sampler"),
        "Saw": i18nc("@label choice of a device setting", "Saw"),
        "Sine": i18nc("@label choice of a device setting", "Sine"),
        "Square": i18nc("@label choice of a device setting", "Square"),
        "Subtractive Synth": i18nc("@label name of a built-in device", "Subtractive Synth"),
        "Tempo Sync": i18nc("@label name of a device setting", "Tempo Sync"),
        "Threshold": i18nc("@label name of a device setting", "Threshold"),
        "Time": i18nc("@label name of a device setting", "Time"),
        "Triangle": i18nc("@label choice of a device setting", "Triangle"),
        "Tune": i18nc("@label name of a device setting", "Tune"),
        "Utility": i18nc("@label name of a built-in device", "Utility"),
        "Velocity Sensitivity": i18nc("@label name of a device setting", "Velocity Sensitivity"),
        "Voices": i18nc("@label name of a device setting", "Voices"),
        "Volume": i18nc("@label name of a device setting", "Volume"),
        "Width": i18nc("@label name of a device setting", "Width")
    })

    function name(text: string): string {
        // Its own keys only: "constructor" is not a device.
        return Object.prototype.hasOwnProperty.call(names, text) ? names[text] : text;
    }
}
