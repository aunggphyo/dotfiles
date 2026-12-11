pragma ComponentBehavior: Bound
import QtQuick
import "." as Icons
import Quickshell.Widgets
import "." as Shared
import QtQuick.Controls
import QtQuick.Layouts
import Quickshell
import Quickshell.Io
import Quickshell.Wayland
import Quickshell.Hyprland

ShellRoot {
    id: root
    Shared.PopupTheme { id: popupTheme }
    readonly property var theme: popupTheme.values
    readonly property string exe: Quickshell.env("BATTERY_MENU_EXECUTABLE") || (Quickshell.env("HOME") + "/.local/bin/arch")
    property var info: ({ percentage: 0, state: "unknown", state_label: "Battery", time_remaining: "", power_profile: "balanced", health: null })
    property bool closing: false
    property bool ready: false
    readonly property bool contentReady: ready && popupTheme.ready
    // Retain this small initialized surface briefly, then release its resources.
    property bool wanted: true
    property string popupScreen: Quickshell.env("BATTERY_MENU_SCREEN")
    property int popupTop: Math.max(8, Number(Quickshell.env("BATTERY_MENU_TOP")) || 46)
    property int popupLeft: Math.max(8, Number(Quickshell.env("BATTERY_MENU_LEFT")) || 8)
    Timer { id: idleUnload; interval: 60000; onTriggered: Qt.quit() }
    function toggle(screen: string, top: int, left: int) {
        if (wanted && !closing) { close(); return; }
        idleUnload.stop(); quitTimer.stop(); departure.stop();
        popupScreen = screen; popupTop = top; popupLeft = left;
        closing = false; wanted = true;
        tooltipRevision++;
        tooltipGuard.write("acquire " + tooltipRevision + "\n");
        if (panel.visible) { entrance.restart(); grabDelay.restart(); card.forceActiveFocus(); }
        refresh();
        Qt.callLater(panel.reveal);
    }
    function releaseTooltip() {
        tooltipReady = false;
        tooltipRevision++;
        if (tooltipGuard.running) tooltipGuard.write("release " + tooltipRevision + "\n");
    }
    property int tooltipRevision: 0
    property bool tooltipReady: false
    Process {
        id: tooltipGuard
        command: [root.exe, "__tooltip-guard", "custom-battery", "--persistent"]
        running: true
        stdinEnabled: true
        stdout: SplitParser {
            onRead: line => {
                if (line === "ready " + root.tooltipRevision && root.wanted && !root.closing) {
                    root.tooltipReady = true
                    if (root.contentReady) Qt.callLater(panel.reveal)
                }
            }
        }
        onExited: {
            root.tooltipReady = false
            if (root.wanted && !root.closing) root.close()
        }
    }
    onContentReadyChanged: if (contentReady) Qt.callLater(panel.reveal)
    property bool localSet: false
    readonly property string fontFamily: "JetBrainsMono Nerd Font"
    readonly property color primary: root.theme.text
    readonly property color secondary: root.theme.muted
    readonly property color accent: root.theme.accent
    readonly property var allProfiles: [
        { id: "performance", icon: "zap", label: "Performance" },
        { id: "balanced", icon: "scale", label: "Balanced" },
        { id: "power-saver", icon: "leaf", label: "Power Saver" }
    ]
    readonly property var profiles: {
        const avail = root.info.available_profiles || []
        if (!avail || !avail.length) return root.allProfiles
        return root.allProfiles.filter(p => avail.indexOf(p.id) !== -1)
    }

    function iconFor() {
        const p = Math.max(0, Math.min(100, Number(info.percentage || 0)))
        const icons = ["battery","battery-low","battery-low","battery-low","battery-medium","battery-medium","battery-medium","battery-medium","battery-full","battery-full","battery-full"]
        return icons[Math.floor(p / 10)]
    }
    function statusIcon() {
        if (info.state === "charging") return "battery-charging"
        if (info.state === "plugged") return "plug"
        return "battery-full"
    }
    function batteryTimeLabel() {
        if (info.state === "full") return "Full"
        if (info.state !== "charging" && info.state !== "discharging") return ""
        if (typeof info.time_remaining !== "string") return ""
        // Compact the backend's existing "H h M min" estimate without inventing a time.
        const duration = info.time_remaining.trim().match(/^(?:(\d+)\s*h\s*)?(?:(\d+)\s*(?:min|m))?$/)
        if (!duration) return ""
        const minutes = Number(duration[1] || 0) * 60 + Number(duration[2] || 0)
        if (!Number.isSafeInteger(minutes) || minutes <= 0) return ""
        const hours = Math.floor(minutes / 60)
        const remainder = minutes % 60
        const parts = []
        if (hours > 0) parts.push(hours + "h")
        if (remainder > 0) parts.push(remainder + "m")
        const time = parts.join(" ")
        return info.state === "charging" ? "Full in " + time : time + " left"
    }
    function refresh() { if (!statusProc.running) statusProc.running = true }
    function close() {
        if (closing) return
        closing = true
        wanted = false
        refreshDelay.stop()
        grabDelay.stop()
        grab.active = false
        entrance.stop(); departure.start(); quitTimer.start()
    }
    function setProfile(id) {
        if (!id || id === info.power_profile) return
        root.localSet = true
        info = Object.assign({}, info, { power_profile: id })
        Quickshell.execDetached([root.exe, "cycle-power-profile", "--quiet", id])
        refreshDelay.restart()
    }

    Timer { id: quitTimer; interval: 220; onTriggered: { panel.visible = false; idleUnload.restart() } }
    Timer { interval: 1500; running: root.wanted && !root.closing; repeat: true; onTriggered: root.refresh() }
    Timer { id: refreshDelay; interval: 250; onTriggered: root.refresh() }

    Process {
        id: statusProc
        running: true
        command: [root.exe, "waybar-battery"]
        stdout: StdioCollector {
            onStreamFinished: {
                try {
                    const v = JSON.parse(text)
                    if (v && v.text !== "") {
                        root.info = Object.assign({}, root.info, v)
                        root.ready = true
                    }
                } catch (e) {}
            }
        }
    }
    Process {
        id: setProc
        onExited: root.refresh()
    }
    Process {
        id: extWatch
        running: root.wanted && !root.closing
        command: ["gdbus", "monitor", "--system", "--dest", "org.freedesktop.UPower.PowerProfiles", "--object-path", "/org/freedesktop/UPower/PowerProfiles"]
        stdout: SplitParser {
            onRead: line => {
                if (line.indexOf("ActiveProfile") === -1) return
                const m = line.match(/ActiveProfile.*<'([^']+)'>/)
                if (m && m[1]) {
                    const p = m[1]
                    if (root.localSet) { root.localSet = false; root.refresh(); return }
                    if (p !== root.info.power_profile) {
                        info = Object.assign({}, info, { power_profile: p })
                    }
                }
                root.refresh()
            }
        }
    }

    IpcHandler { target: "batteryMenu"; function close(): void { root.close() } function toggle(screen: string, top: int, left: int): void { root.toggle(screen, top, left) } }

    component Label: Text {
        color: root.primary
        font.family: root.fontFamily
        font.pixelSize: 12
        renderType: Text.QtRendering
    }

    PanelWindow {
        id: panel
        visible: false
        property bool opened: false
        function reveal() {
            if (!root.wanted || !root.contentReady || !root.tooltipReady || root.closing || visible) return
            // Include conditional rows in the first window size before mapping it.
            content.ensurePolished()
            visible = true
        }
        screen: Quickshell.screens.find(s => s.name === root.popupScreen) ?? Quickshell.screens[0]
        anchors.top: true
        anchors.left: true
        margins.top: root.popupTop
        margins.left: root.popupLeft
        implicitWidth: 290
        implicitHeight: card.implicitHeight
        exclusionMode: ExclusionMode.Ignore
        color: "transparent"
        WlrLayershell.namespace: "waybar-battery-menu"
        WlrLayershell.layer: WlrLayer.Overlay
        WlrLayershell.keyboardFocus: root.wanted && !root.closing ? WlrKeyboardFocus.OnDemand : WlrKeyboardFocus.None
        mask: Region { item: card }

        HyprlandFocusGrab {
            id: grab
            windows: [panel]
            onCleared: root.close()
        }
        onVisibleChanged: {
            if (visible) {
                opened = true
                entrance.start()
                grabDelay.start()
                card.forceActiveFocus()
            } else {
                if (opened) root.releaseTooltip()
                if (opened && !root.closing) root.close()
            }
        }
        Component.onCompleted: if (root.contentReady) Qt.callLater(panel.reveal)
        Timer { id: grabDelay; interval: 30; onTriggered: if (root.wanted && !root.closing && panel.visible) grab.active = true }

        ClippingRectangle {
            contentInsideBorder: false
            id: card
            width: 290
            implicitHeight: content.implicitHeight
            color: root.theme.surface
            radius: root.theme.panelRadius
            border.width: 1
            border.color: root.theme.border
            focus: true
            Keys.onEscapePressed: root.close()
            opacity: 0
            transform: Translate { id: slide; y: -6 }
            ParallelAnimation {
                id: entrance
                NumberAnimation { target: card; property: "opacity"; from: 0; to: root.theme.opacity ?? 1; duration: 120; easing.type: Easing.OutCubic }
                NumberAnimation { target: slide; property: "y"; from: -6; to: 0; duration: 120; easing.type: Easing.OutCubic }
            }
            ParallelAnimation {
                id: departure
                NumberAnimation { target: card; property: "opacity"; to: 0; duration: 90; easing.type: Easing.InCubic }
                NumberAnimation { target: slide; property: "y"; to: -4; duration: 90; easing.type: Easing.InCubic }
                onFinished: panel.visible = false
            }

            Rectangle {
                id: tipBubble
                visible: false
                z: 50
                color: root.theme.surface
                border.width: 1
                border.color: root.theme.border
                radius: root.theme.controlRadius
                implicitWidth: tipLabel.implicitWidth + 14
                implicitHeight: tipLabel.implicitHeight + 8
                width: implicitWidth
                height: implicitHeight
                Label { id: tipLabel; anchors.centerIn: parent; font.pixelSize: 11; color: root.primary }
            }
            ColumnLayout {
                id: content
                width: parent.width
                spacing: 0

                ColumnLayout {
                    Layout.fillWidth: true
                    Layout.leftMargin: 14; Layout.rightMargin: 14
                    Layout.topMargin: 12; Layout.bottomMargin: 12
                    spacing: 8
                    RowLayout {
                        Layout.fillWidth: true
                        spacing: 10
                        Layout.alignment: Qt.AlignVCenter
                        Icons.LucideIcon { Layout.alignment: Qt.AlignVCenter; text: root.iconFor(); font.pixelSize: 18; color: root.primary }
                        Label { Layout.fillWidth: true; Layout.alignment: Qt.AlignVCenter; text: Number(root.info.percentage || 0) + "%"; font.pixelSize: 16; font.weight: Font.DemiBold }
                        RowLayout {
                            Layout.alignment: Qt.AlignVCenter
                            spacing: 6
                            Icons.LucideIcon {
                                text: root.statusIcon()
                                font.pixelSize: 13
                                color: (root.info.state === "charging" || root.info.state === "plugged") ? "#8fa88b" : root.secondary
                            }
                            Label {
                                visible: text.length > 0
                                text: root.batteryTimeLabel()
                                horizontalAlignment: Text.AlignRight
                                color: root.secondary
                                font.pixelSize: 11
                            }
                        }
                    }
                    Item {
                        id: batterySegments
                        Layout.fillWidth: true
                        implicitHeight: 8
                        readonly property int segmentCount: 24
                        readonly property real level: Math.max(0, Math.min(100, Number(root.info.percentage || 0)))
                        readonly property color fillColor: root.info.state === "charging"
                            ? root.theme.success
                            : level <= 15 && (root.info.state === "discharging" || root.info.state === "empty")
                                ? root.theme.error : root.primary
                        Row {
                            id: segmentRow
                            anchors.fill: parent
                            spacing: 3
                            Repeater {
                                model: batterySegments.segmentCount
                                delegate: Rectangle {
                                    id: segment
                                    required property int index
                                    readonly property real fill: Math.max(0, Math.min(1, batterySegments.level / 100 * batterySegments.segmentCount - index))
                                    width: Math.max(0, (batterySegments.width - (batterySegments.segmentCount - 1) * segmentRow.spacing) / batterySegments.segmentCount)
                                    height: batterySegments.height
                                    radius: 2
                                    color: root.theme.hoverBorder
                                    Rectangle {
                                        width: segment.width * segment.fill
                                        height: parent.height
                                        radius: parent.radius
                                        color: batterySegments.fillColor
                                    }
                                }
                            }
                        }
                    }
                }

                Rectangle { Layout.fillWidth: true; implicitHeight: 1; color: root.theme.border }

                RowLayout {
                    Layout.fillWidth: true
                    Layout.leftMargin: 14; Layout.rightMargin: 14
                    Layout.topMargin: 10; Layout.bottomMargin: 10
                    spacing: 8
                    Label { Layout.fillWidth: true; text: "Power Mode"; font.pixelSize: 12 }
                    Rectangle {
                        color: "transparent"
                        border.width: 1
                        border.color: root.theme.border
                        radius: root.theme.rowRadius
                        implicitWidth: modeRow.implicitWidth + 4
                        implicitHeight: modeRow.implicitHeight + 4
                        RowLayout {
                            id: modeRow
                            anchors.centerIn: parent
                            spacing: 2
                            Repeater {
                                model: root.profiles
                                delegate: Button {
                                    id: modeBtn
                                    required property var modelData
                                    readonly property bool active: root.info.power_profile === modelData.id
                                    implicitWidth: 30
                                    implicitHeight: 24
                                    padding: 2
                                    hoverEnabled: true
                                    Accessible.name: modelData.label
                                    onClicked: { tipDelay.stop(); tipBubble.visible = false; root.setProfile(modelData.id) }
                                    onHoveredChanged: {
                                        if (hovered) { tipDelay.restart() } else { tipDelay.stop(); tipBubble.visible = false }
                                    }
                                    contentItem: Icons.LucideIcon {
                                        text: modeBtn.modelData.icon
                                        horizontalAlignment: Text.AlignHCenter
                                        verticalAlignment: Text.AlignVCenter
                                        font.pixelSize: 14
                                        color: modeBtn.active ? root.primary : root.secondary
                                    }
                                    background: Rectangle {
                                        radius: root.theme.compactRadius
                                        color: modeBtn.active ? root.theme.hoverBorder : (modeBtn.hovered ? root.theme.hover : "transparent")
                                    }
                                    Timer {
                                        id: tipDelay
                                        interval: 800
                                        onTriggered: if (modeBtn.hovered) {
                                            tipLabel.text = modeBtn.modelData.label
                                            const p = modeBtn.mapToItem(card, modeBtn.width / 2, 0)
                                            tipBubble.x = Math.max(8, Math.min(card.width - tipBubble.width - 8, p.x - tipBubble.width / 2))
                                            tipBubble.y = p.y - tipBubble.height - 8
                                            tipBubble.visible = true
                                        }
                                    }
                                }
                            }
                        }
                    }
                }

                Rectangle { visible: root.info.health !== null && root.info.health !== undefined; Layout.fillWidth: true; implicitHeight: 1; color: root.theme.border }
                RowLayout {
                    visible: root.info.health !== null && root.info.health !== undefined
                    Layout.fillWidth: true
                    Layout.leftMargin: 14; Layout.rightMargin: 14
                    Layout.topMargin: 12; Layout.bottomMargin: 12
                    spacing: 8
                    Icons.LucideIcon { text: "heart-pulse"; font.pixelSize: 13; color: root.secondary }
                    Label { Layout.fillWidth: true; text: "Battery health"; color: root.secondary; font.pixelSize: 11 }
                    Label { text: Math.round(Number(root.info.health || 0)) + "%"; color: root.secondary; font.pixelSize: 11 }
                }
            }
        }
    }
}
