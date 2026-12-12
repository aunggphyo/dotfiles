pragma Singleton
import QtQuick
import Quickshell
import Quickshell.Hyprland
import Quickshell.Io

Scope {
    id: motion
    property var tokens: ({})
    property bool tokensReady: false
    property bool configReady: false
    readonly property bool ready: tokensReady && configReady
    readonly property int standardEasing: Easing.OutCubic
    readonly property int enterEasing: Easing.OutCubic
    readonly property int exitEasing: Easing.InCubic
    property bool compositorMotion: true
    property bool configMotion: true
    readonly property bool enabled: configMotion && compositorMotion && Quickshell.env("ARCH_REDUCED_MOTION") !== "1"

    readonly property bool tracing: Quickshell.env("ARCH_POPUP_TRACE") === "1"

    function trace(name: string, stage: string) {
        if (tracing)
            console.info("arch-popup", name, stage);
    }

    function duration(name: string): int {
        return enabled ? (tokens[name] ?? 0) : 0;
    }

    FileView {
        path: (Quickshell.env("XDG_CONFIG_HOME") || Quickshell.env("HOME") + "/.config") + "/quickshell/shared/popup_motion.json"
        blockLoading: false
        watchChanges: true
        onFileChanged: reload()
        onLoadFailed: motion.tokensReady = true
        onLoaded: {
            try {
                motion.tokens = JSON.parse(text());
            } catch (error) {
                console.warn("Invalid popup motion settings", error);
            }
            motion.tokensReady = true;
        }
    }

    FileView {
        path: (Quickshell.env("XDG_CONFIG_HOME") || Quickshell.env("HOME") + "/.config") + "/quickshell/config.json"
        onLoadFailed: motion.configReady = true
        printErrors: false // Optional for a standalone calendar installation.
        blockLoading: false
        watchChanges: true
        onFileChanged: reload()
        onLoaded: {
            try {
                motion.configMotion = JSON.parse(text()).features?.animations !== false;
            } catch (error) {
                // Retain the last preference during a partial config write.
            }
            motion.configReady = true;
        }
    }

    Process {
        id: preference
        running: true
        command: ["hyprctl", "-j", "getoption", "animations:enabled"]
        stdout: StdioCollector {
            onStreamFinished: {
                try {
                    const enabled = JSON.parse(text).bool;
                    if (typeof enabled === "boolean")
                        motion.compositorMotion = enabled;
                } catch (error) {
                    // Keep the last successful reading.
                }
            }
        }
    }

    Connections {
        target: Hyprland
        function onRawEvent(event) {
            if (event.name === "configreloaded")
                preference.running = true;
        }
    }
}
