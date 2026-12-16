pragma Singleton
pragma ComponentBehavior: Bound

import QtQuick
import Quickshell
import Quickshell.Io
import Quickshell.Hyprland

/**
 * Provides access to some Hyprland data not available in Quickshell.Hyprland.
 */
Singleton {
    id: root
    property var windowList: []
    property var addresses: []
    property var windowByAddress: ({})
    property var monitors: []
    property bool dirty: false

    function refresh() {
        dirty = true;
        if (GlobalStates.overviewOpen && !refreshTimer.running)
            refreshTimer.start();
    }

    Connections {
        target: GlobalStates
        function onOverviewOpenChanged() { if (GlobalStates.overviewOpen) root.refresh(); }
    }

    Connections {
        target: Hyprland
        function onRawEvent(event) {
            if (GlobalStates.overviewOpen && (event.name === "custom" && event.data === "arch-window-order"
                || /^(openwindow|closewindow|movewindow|workspace|focusedmon|monitor|activewindow|changefloatingmode|fullscreen|configreloaded|windowtitle|moveworkspace|openlayer|closelayer|pin|togglegroup|moveintogroup|moveoutofgroup)/.test(event.name)))
                root.refresh();
        }
    }

    Timer {
        id: refreshTimer
        interval: 24
        onTriggered: {
            if (GlobalStates.overviewOpen && !snapshot.running && root.dirty) {
                root.dirty = false;
                snapshot.running = true;
            }
        }
    }

    Process {
        id: snapshot
        command: [Quickshell.env("HOME") + "/.local/bin/arch", "desktop", "overview-snapshot"]
        stdout: StdioCollector { id: data }
        onExited: (code, status) => {
            if (code === 0 && status === 0) {
                const result = JSON.parse(data.text);
                const byAddress = {};
                for (const win of result.clients) byAddress[win.address] = win;
                root.windowList = result.clients;
                root.windowByAddress = byAddress;
                root.addresses = result.clients.map(win => win.address);
                root.monitors = result.monitors;
            }
            if (root.dirty) root.refresh();
        }
    }

    Component.onCompleted: refresh()
}
