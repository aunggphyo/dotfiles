pragma Singleton
pragma ComponentBehavior: Bound

import QtQuick
import Quickshell
import Quickshell.Io

Singleton {
    id: root

    // Keep the last complete frame available while the overview reopens.
    property var snapshot: ({
        occupied: [], visible: {}, addresses: [], byAddress: {}, stack: {}, monitors: []
    })
    readonly property var monitors: snapshot.monitors

    Timer {
        id: retry
        interval: 500
    }

    Process {
        running: GlobalStates.overviewOpen && !retry.running
        command: [Quickshell.env("HOME") + "/.local/bin/arch", "desktop", "overview-snapshot", "--watch"]
        stdout: SplitParser {
            onRead: line => {
                if (GlobalStates.overviewOpen && line)
                    root.snapshot = JSON.parse(line);
            }
        }
        onExited: {
            if (GlobalStates.overviewOpen)
                retry.restart();
        }
    }
}
