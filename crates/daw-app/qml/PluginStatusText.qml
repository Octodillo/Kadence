// SPDX-License-Identifier: MIT

pragma Singleton

import QtQuick

// Words why a device's plugin doesn't play, from the status the bridges
// name ("crashed", "missing", "failed", "waiting", "loading",
// "unavailable"; "running" and "" say nothing), for everything that shows
// it: PluginStatusText.text(status, error).
QtObject {
    // `error` is the plugin's own message for "failed", if it gave one.
    function text(status: string, error: string): string {
        switch (status) {
        case "crashed":
            return i18nc("@info", "The plugin stopped working and is bypassed.");
        case "missing":
            return i18nc("@info", "The plugin isn't installed on this computer, so it is bypassed.");
        case "failed":
            return error
                ? i18nc("@info %1 is the plugin's own error message", "The plugin couldn't be loaded, so it is bypassed: %1", error)
                : i18nc("@info", "The plugin couldn't be loaded, so it is bypassed.");
        case "waiting":
            return i18nc("@info", "Kadence is still looking for the installed plugins. This one is bypassed until it is found.");
        case "loading":
            return i18nc("@info", "The plugin is loading. It is bypassed until it is ready.");
        case "unavailable":
            return i18nc("@info", "Plugins can't be loaded right now, so this one is bypassed.");
        }
        return "";
    }

    // How grave it is: "error" for a plugin that broke, "information"
    // for one that is on its way, "warning" for the rest.
    function severity(status: string): string {
        switch (status) {
        case "crashed":
        case "failed":
            return "error";
        case "waiting":
        case "loading":
            return "information";
        }
        return "warning";
    }

    // A plugin that plays, but may drop out.
    function notRealtime(): string {
        return i18nc("@info", "This plugin got no real-time priority, so its sound may drop out while the computer is busy. RealtimeKit (rtkit) grants it to a limited number of programs; allowing your user real-time priority, often by joining the realtime or audio group, lifts the limit.");
    }
}
