pragma Singleton
import QtQuick
import Quickshell
import Quickshell.Hyprland
import Quickshell.Io

Scope {
    id: motion
    property var tokens: ({})
    property bool compositorMotion: true
    readonly property bool enabled: compositorMotion && Quickshell.env("ARCH_REDUCED_MOTION") !== "1"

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
        onLoaded: motion.tokens = JSON.parse(text())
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
