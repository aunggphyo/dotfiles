pragma ComponentBehavior: Bound
import QtQuick
import Quickshell.Io

Process {
    id: lease
    required property string executable
    required property string module
    required property bool wanted
    property int revision: 0

    command: [executable, "__tooltip-guard", module, "--persistent"]
    running: true
    stdinEnabled: true

    function synchronize() {
        if (running)
            write((wanted ? "acquire " : "release ") + (++revision) + "\n");
    }

    onStarted: synchronize()
    onWantedChanged: synchronize()
}
