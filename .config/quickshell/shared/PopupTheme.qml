import "PopupDefaults.js" as Defaults
import QtQuick
import Quickshell
import Quickshell.Io

Scope {
    id: loader
    readonly property string style: (Quickshell.env("XDG_CONFIG_HOME") || Quickshell.env("HOME") + "/.config") + "/hypr/waybar/style.css"
    property var values: Defaults.values
    readonly property bool ready: !!values.surface

    Process {
        id: reader
        running: true
        command: [Quickshell.env("HOME") + "/.local/bin/arch", "desktop", "popup-theme", "--sync", "--style", loader.style]
        stdout: StdioCollector {
            onStreamFinished: {
                if (text.trim()) loader.values = JSON.parse(text)
            }
        }
    }
    Timer {
        id: refresh
        interval: 80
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
