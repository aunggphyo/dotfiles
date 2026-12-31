pragma ComponentBehavior: Bound
import QtQuick
import "." as Icons
import Quickshell.Widgets
import "." as Shared
import "motion" as Motion
import QtQuick.Controls
import QtQuick.Layouts
import Quickshell
import Quickshell.Io
import Quickshell.Wayland
import Quickshell.Hyprland

ShellRoot {
    id: root
    property var sessionTheme: null
    Loader {
        id: localTheme
        active: !root.sessionTheme
        sourceComponent: Shared.PopupTheme {}
    }
    readonly property var themeSource: sessionTheme ?? localTheme.item
    readonly property var theme: themeSource?.values ?? ({})
    readonly property string exe: Quickshell.env("BATTERY_MENU_EXECUTABLE") || (Quickshell.env("HOME") + "/.local/bin/arch")
    property var info: ({ percentage: 0, state: "unknown", state_label: "Battery", time_remaining: "", power_profile: "balanced", health: null })
    property bool wanted: !sessionTheme
    property string popupScreen: Quickshell.env("BATTERY_MENU_SCREEN")
    property int popupTop: Math.max(6, Number(Quickshell.env("BATTERY_MENU_TOP")) || 46)
    property int popupLeft: Math.max(6, Number(Quickshell.env("BATTERY_MENU_LEFT")) || 6)
    property bool popupBottom: Quickshell.env("BATTERY_MENU_BOTTOM") === "1"
    Timer { id: idleUnload; interval: 60000; onTriggered: if (!root.sessionTheme) Qt.quit() }
    function toggle(screen: string, distance: int, left: int, bottom: bool) {
        if (wanted) { close(); return; }
        idleUnload.stop();
        popupScreen = screen;
        popupTop = distance;
        popupLeft = left;
        popupBottom = bottom;
        wanted = true;
    }
    Motion.TooltipLease {
        executable: root.exe
        module: "custom-battery"
        wanted: root.wanted
    }
    property bool statusReady: false
    property bool statusUnavailable: false
    readonly property bool showHealth: statusReady && info.health != null
    readonly property string fontFamily: "JetBrainsMono Nerd Font"
    readonly property color primary: (root.theme.text ?? "transparent")
    readonly property color secondary: (root.theme.muted ?? "transparent")
    readonly property color accent: (root.theme.accent ?? "transparent")
    readonly property var allProfiles: [
        { id: "performance", icon: "zap", label: "Performance" },
        { id: "balanced", icon: "scale", label: "Balanced" },
        { id: "power-saver", icon: "leaf", label: "Power Saver" }
    ]
    property var profiles: allProfiles
    property string profileSet: ""

    function iconFor() {
        const p = Math.max(0, Math.min(100, Number(info.percentage || 0)))
        const icons = ["battery","battery-low","battery-low","battery-low","battery-medium","battery-medium","battery-medium","battery-medium","battery-full","battery-full","battery-full"]
        return icons[Math.floor(p / 10)]
    }
    function batteryTimeLabel() {
        if (statusUnavailable) return "—"
        if (!statusReady) return "Calculating…"
        if (info.state === "full") return "Fully charged"
        if (info.state === "plugged") return "Not charging"
        if (info.state !== "charging" && info.state !== "discharging") return "—"
        if (typeof info.time_remaining !== "string") return "—"
        // Compact the backend's existing "H h M min" estimate without inventing a time.
        const duration = info.time_remaining.trim().match(/^(?:(\d+)\s*h\s*)?(?:(\d+)\s*(?:min|m))?$/)
        if (!duration || (duration[1] && Number(duration[2]) >= 60)) return "—"
        const minutes = Number(duration[1] || 0) * 60 + Number(duration[2] || 0)
        if (!Number.isSafeInteger(minutes) || minutes <= 0) return "—"
        const hours = Math.floor(minutes / 60)
        const remainder = minutes % 60
        const parts = []
        if (hours > 0) parts.push(hours + "h")
        if (remainder > 0) parts.push(remainder + "m")
        const time = parts.join(" ")
        return info.state === "charging" ? "Full in " + time : time + " left"
    }
    function close() {
        wanted = false;
        if (!root.sessionTheme) idleUnload.restart();
    }

    function setProfile(id) {
        if (!id || id === info.power_profile) return;
        info = Object.assign({}, info, { power_profile: id });
        Quickshell.execDetached([root.exe, "cycle-power-profile", "--quiet", id]);
    }

    Process {
        running: true
        command: [root.exe, "waybar-battery", "--watch-quiet"]
        onExited: root.statusUnavailable = true
        stdout: SplitParser {
            onRead: line => {
                try {
                    const value = JSON.parse(line);
                    root.statusUnavailable = !value.text;
                    if (value.text) {
                        const available = value.available_profiles ?? [];
                        const signature = available.join(",");
                        if (signature !== root.profileSet) {
                            root.profileSet = signature;
                            root.profiles = available.length
                                ? root.allProfiles.filter(p => available.includes(p.id)) : root.allProfiles;
                        }
                        root.info = value;
                        root.statusReady = true;
                        Motion.PopupMotion.trace("waybar-battery-menu", "model-ready");
                    }
                } catch (error) { root.statusUnavailable = true; }
            }
        }
    }

    Motion.PopupCommand {
        name: "batteryMenu"
        receive: args => { root.toggle(...args); return root.wanted; }
    }

    IpcHandler {
        target: "batteryMenu"
        function close(): void { root.close(); }
        function toggle(screen: string, distance: int, left: int, bottom: bool): void {
            root.toggle(screen, distance, left, bottom);
        }
    }

    component Label: Text {
        color: root.primary
        font.family: root.fontFamily
        font.weight: Font.Medium
        font.pixelSize: 12
        renderType: Text.QtRendering
    }

    Motion.AnchoredPopup {
        id: panel
        card: card
        opened: root.wanted && (root.themeSource?.ready ?? false)
            && (root.statusReady || root.statusUnavailable)
        screen: Quickshell.screens.find(s => s.name === root.popupScreen) ?? Quickshell.screens[0]
        anchorDistance: root.popupTop
        anchorLeft: root.popupLeft
        bottom: root.popupBottom
        dynamicHeight: true
        naturalContentHeight: batterySummary.implicitHeight + 24 + 1
            + powerModeRow.implicitHeight + 16
            + (root.showHealth ? 1 + healthRow.implicitHeight + 24 : 0)
        WlrLayershell.namespace: "waybar-battery-menu"
        onDismissed: root.close()

        ClippingRectangle {
            contentInsideBorder: false
            id: card
            width: 290
            implicitHeight: content.implicitHeight
            readonly property color baseSurface: root.theme.surface ?? "transparent"
            // ClippingRectangle accepts a single fill. Use the gradient midpoint.
            readonly property color tone: root.theme.hoverText ?? baseSurface
            readonly property color smoke: Qt.tint(baseSurface, Qt.rgba(tone.r, tone.g, tone.b, 0.0125))
            color: Qt.rgba(smoke.r, smoke.g, smoke.b, baseSurface.a * (root.theme.glassAlpha ?? 0.95))
            radius: (root.theme.panelRadius ?? 0)
            border.width: root.theme.outline ?? 1
            border.color: root.theme.border ?? "transparent"
            focus: true
            Keys.onEscapePressed: root.close()
            height: panel.presentationHeight
            y: panel.cardY
            clip: true
            opacity: panel.fade * (root.theme.opacity ?? 1)

            Rectangle {
                id: tipBubble
                property bool shown: false
                visible: opacity > 0
                opacity: shown ? 1 : 0
                Behavior on opacity {
                    NumberAnimation {
                        duration: Motion.PopupMotion.duration(tipBubble.shown ? "hover" : "instant")
                        easing.type: Motion.PopupMotion.standardEasing
                    }
                }
                z: 50
                color: card.color
                border.width: root.theme.outline ?? 1
                border.color: card.border.color
                radius: (root.theme.controlRadius ?? 0)
                implicitWidth: tipLabel.implicitWidth + 14
                implicitHeight: tipLabel.implicitHeight + 8
                width: implicitWidth
                height: implicitHeight
                Label { id: tipLabel; font.weight: Font.Normal; anchors.centerIn: parent; font.pixelSize: 11; color: root.primary }
            }
            ColumnLayout {
                id: content
                width: parent.width
                spacing: 0

                ColumnLayout {
                    id: batterySummary
                    Layout.fillWidth: true
                    Layout.leftMargin: 12; Layout.rightMargin: 12
                    Layout.topMargin: 12; Layout.bottomMargin: 12
                    spacing: 8
                    RowLayout {
                        Layout.fillWidth: true
                        spacing: 8
                        Layout.alignment: Qt.AlignVCenter
                        Icons.LucideIcon { Layout.alignment: Qt.AlignVCenter; text: root.iconFor(); font.pixelSize: 18; color: root.primary }
                        Label { Layout.fillWidth: true; Layout.alignment: Qt.AlignVCenter; text: root.statusReady ? Number(root.info.percentage || 0) + "%" : "—"; font.pixelSize: 16; font.weight: Font.Medium }
                        Label {
                            Layout.alignment: Qt.AlignRight | Qt.AlignVCenter
                            text: root.batteryTimeLabel()
                            horizontalAlignment: Text.AlignRight
                            color: root.secondary
                            font.pixelSize: 11
                            font.features: ({ "tnum": 1 })
                        }
                    }
                    Item {
                        id: batterySegments
                        Layout.fillWidth: true
                        implicitHeight: 8
                        readonly property int segmentCount: 24
                        readonly property real level: Math.max(0, Math.min(100, Number(root.info.percentage || 0)))
                        readonly property color fillColor: root.info.state === "charging"
                            ? (root.theme.success ?? "transparent")
                            : level <= 15 && (root.info.state === "discharging" || root.info.state === "empty")
                                ? (root.theme.error ?? "transparent") : root.primary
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
                                    color: (root.theme.hoverBorder ?? "transparent")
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

                Rectangle { Layout.fillWidth: true; implicitHeight: 1; color: (root.theme.border ?? "transparent") }

                RowLayout {
                    id: powerModeRow
                    Layout.fillWidth: true
                    Layout.leftMargin: 12; Layout.rightMargin: 12
                    Layout.topMargin: 8; Layout.bottomMargin: 8
                    spacing: 8
                    Label { Layout.fillWidth: true; text: "Power Mode"; font.weight: Font.DemiBold; font.pixelSize: 12 }
                    Rectangle {
                        color: "transparent"
                        border.width: root.theme.outline ?? 1
                        border.color: (root.theme.border ?? "transparent")
                        radius: (root.theme.rowRadius ?? 0)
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
                                    onClicked: { tipDelay.stop(); tipBubble.shown = false; root.setProfile(modelData.id) }
                                    onHoveredChanged: {
                                        if (hovered) { tipDelay.restart() } else { tipDelay.stop(); tipBubble.shown = false }
                                    }
                                    contentItem: Icons.LucideIcon {
                                        text: modeBtn.modelData.icon
                                        horizontalAlignment: Text.AlignHCenter
                                        verticalAlignment: Text.AlignVCenter
                                        font.pixelSize: 14
                                        color: modeBtn.active ? root.primary : root.secondary
                                        Behavior on color {
                                            enabled: !modeBtn.down
                                            ColorAnimation { duration: Motion.PopupMotion.duration("active") }
                                        }
                                    }
                                    background: Rectangle {
                                        radius: (root.theme.compactRadius ?? 0)
                                        color: modeBtn.active ? (root.theme.hoverBorder ?? "transparent") : (modeBtn.hovered ? (root.theme.hover ?? "transparent") : "transparent")
                                        Behavior on color {
                                            enabled: !modeBtn.down
                                            ColorAnimation { duration: Motion.PopupMotion.duration(modeBtn.active ? "active" : "hover") }
                                        }
                                    }
                                    Timer {
                                        id: tipDelay
                                        interval: 800
                                        onTriggered: if (panel.opened && modeBtn.hovered) {
                                            tipLabel.text = modeBtn.modelData.label
                                            const p = modeBtn.mapToItem(card, modeBtn.width / 2, 0)
                                            tipBubble.x = Math.max(8, Math.min(card.width - tipBubble.width - 8, p.x - tipBubble.width / 2))
                                            tipBubble.y = p.y - tipBubble.height - 8
                                            tipBubble.shown = true
                                        }
                                    }
                                }
                            }
                        }
                    }
                }

                Rectangle { visible: root.showHealth; Layout.fillWidth: true; implicitHeight: 1; color: (root.theme.border ?? "transparent") }
                RowLayout {
                    id: healthRow
                    visible: root.showHealth
                    Layout.fillWidth: true
                    Layout.leftMargin: 12; Layout.rightMargin: 12
                    Layout.topMargin: 12; Layout.bottomMargin: 12
                    spacing: 8
                    Icons.LucideIcon { text: "heart-pulse"; font.pixelSize: 13; color: root.secondary }
                    Label { Layout.fillWidth: true; text: "Battery health"; color: root.secondary; font.pixelSize: 11 }
                    Label { text: root.statusReady ? Math.round(Number(root.info.health || 0)) + "%" : "—"; color: root.secondary; font.pixelSize: 11 }
                }
            }
        }
    }
}
