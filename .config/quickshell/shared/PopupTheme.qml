import QtQuick
import Quickshell
import Quickshell.Io

Scope {
    id: loader
    property string styleOverride: ""
    readonly property string style: styleOverride || (Quickshell.env("XDG_CONFIG_HOME") || Quickshell.env("HOME") + "/.config") + "/waybar/style.css"
    readonly property string defaultsPath: (Quickshell.env("XDG_CONFIG_HOME") || Quickshell.env("HOME") + "/.config") + "/quickshell/shared/popup_defaults.json"
    property var values: ({})
    readonly property bool ready: !!values.surface

    FileView {
        id: defaults
        path: loader.defaultsPath
        blockLoading: false
        onLoaded: {
            try { loader.values = JSON.parse(text()) } catch (e) {}
        }
    }

    Process {
        id: reader
        running: false
        command: [Quickshell.env("HOME") + "/.local/bin/arch", "desktop", "popup-theme", "--style", loader.style]
        stdout: StdioCollector {
            onStreamFinished: {
                if (text.trim()) loader.values = JSON.parse(text)
            }
        }
    }
    Timer {
        id: refresh
        interval: 120
        onTriggered: {
            if (reader.running) restart()
            else reader.running = true
        }
    }
    Instantiator {
        model: loader.values.sources || [loader.style]
        delegate: FileView {
            required property string modelData
            path: modelData
            watchChanges: true
            onFileChanged: { reload(); refresh.restart() }
        }
    }
}
