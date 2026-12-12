pragma ComponentBehavior: Bound
import QtQuick
import Quickshell
import Quickshell.Io

SocketServer {
    id: server
    required property string name
    required property var receive
    readonly property string runtime: Quickshell.env("XDG_RUNTIME_DIR")
    readonly property string display: Quickshell.env("WAYLAND_DISPLAY")
    readonly property string configHome: Quickshell.env("XDG_CONFIG_HOME") || Quickshell.env("HOME") + "/.config"

    active: runtime.length > 0 && /^[a-zA-Z0-9_-]+$/.test(display)
    path: runtime + "/arch-popup-" + display + "-" + name
    handler: Socket {
        id: client
        parser: SplitParser {
            onRead: line => {
                let status = "unavailable";
                try {
                    const request = JSON.parse(line);
                    if (request.configHome === server.configHome)
                        status = server.receive(request.args) ? "opened" : "closed";
                } catch (error) {
                    console.warn("Arch popup command:", error);
                }
                client.write(status + "\n");
                client.flush();
                client.connected = false;
            }
        }
    }
}
