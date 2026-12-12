//@ pragma Env QT_LOGGING_RULES=qt.qpa.wayland.textinput=false
import QtQuick
import Quickshell
import "./modules"
import "./common"

ShellRoot {
    id: root

    Appearance { id: m3 }

    Hyprview {
        id: view
        liveCapture: true
        moveCursorToActiveWindow: false
    }

    Component.onCompleted: {
        const layout = Quickshell.env("ARCH_EXPOSE_LAYOUT");
        if (layout) {
            view.layoutAlgorithm = layout;
            view.toggleExpose();
        }
    }
}
