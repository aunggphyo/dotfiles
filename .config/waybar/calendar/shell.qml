pragma ComponentBehavior: Bound
import QtQuick
import "calendar.js" as Calendar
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
    Shared.PopupTheme {
        id: popupTheme; active: !root.sessionTheme
        styleOverride: Quickshell.env("CALENDAR_STYLE") || ""
    }
    readonly property var theme: (sessionTheme ?? popupTheme).values
    property date today: new Date()
    property date selected: today
    property date month: today
    property var cells: []
    function requestMonth(year, month) {
        root.month = Calendar.day(year, month, 1);
        root.cells = Calendar.cells(year, month);
    }
    Component.onCompleted: requestMonth(today.getFullYear(), today.getMonth())
    // Retain this small initialized surface briefly, then release its resources.
    property bool wanted: !sessionTheme
    property string popupScreen: Quickshell.env("CALENDAR_SCREEN")
    property int popupTop: Math.max(6, Number(Quickshell.env("CALENDAR_TOP")) || 46)
    property bool popupBottom: Quickshell.env("CALENDAR_BOTTOM") === "1"
    Timer { id: idleUnload; interval: 60000; onTriggered: if (!root.sessionTheme) Qt.quit() }
    function toggle(screen: string, distance: int, bottom: bool) {
        if (wanted) { close(); return; }
        idleUnload.stop();
        popupScreen = screen;
        popupTop = distance;
        popupBottom = bottom;
        goToday();
        wanted = true;
    }
    Motion.TooltipLease {
        executable: Quickshell.env("CALENDAR_EXECUTABLE") || Quickshell.env("HOME") + "/.local/bin/arch"
        module: "clock"
        wanted: panel.visible
    }
    readonly property string fontFamily: "JetBrainsMono Nerd Font"
    readonly property color primary: (root.theme.text ?? "transparent")
    readonly property color secondary: (root.theme.muted ?? "transparent")
    readonly property color muted: (root.theme.muted ?? "transparent")
    readonly property color accent: (root.theme.accent ?? "transparent")

    function close() {
        wanted = false;
        if (!root.sessionTheme) idleUnload.restart();
    }
    function changeMonth(delta) {
        requestMonth(month.getFullYear(), month.getMonth() + delta);
    }
    function goToday() {
        const now = new Date();
        if (!Calendar.same(today, now)) today = now;
        if (!Calendar.same(selected, now)) selected = now;
        if (month.getFullYear() !== now.getFullYear() || month.getMonth() !== now.getMonth())
            requestMonth(now.getFullYear(), now.getMonth());
    }
    Timer { interval: 1000; running: root.wanted; repeat: true; onTriggered: {
        const now = new Date();
        if (!Calendar.same(root.today, now)) root.today = now;
    } }
    Motion.PopupCommand {
        name: "calendar"
        receive: args => { root.toggle(...args); return root.wanted; }
    }

    IpcHandler {
        target: "calendar"
        function close(): void { root.close(); }
        function toggle(screen: string, distance: int, bottom: bool): void { root.toggle(screen, distance, bottom); }
    }

    component Label: Text {
        color: root.primary
        font.family: root.fontFamily
        font.weight: Font.Normal
        font.pixelSize: 12
        renderType: Text.QtRendering
    }
    component Action: Button {
        id: control
        property string description: text
        enabled: true
        implicitWidth: 28
        implicitHeight: 28
        hoverEnabled: true
        Accessible.name: description
        contentItem: Item {
            Label { anchors.centerIn: parent; visible: !control.text.startsWith("chevron-"); text: control.text; font.weight: Font.Medium }
            Icons.LucideIcon { anchors.centerIn: parent; visible: control.text.startsWith("chevron-"); text: visible ? control.text : ""; color: root.primary; font.pixelSize: 14 }
        }
        background: Rectangle {
            radius: (root.theme.controlRadius ?? 0)
            color: control.hovered || control.down ? (root.theme.hoverBorder ?? "transparent") : (root.theme.hover ?? "transparent")
            Behavior on color {
                enabled: !control.down
                ColorAnimation { duration: Motion.PopupMotion.duration("hover") }
            }
        }
    }
    component CalendarIcon: Icons.LucideIcon {
        text: "calendar-days"
        color: root.secondary
        font.pixelSize: 16
        implicitWidth: 16
        implicitHeight: 16
    }

    Motion.AnchoredPopup {
        id: panel
        card: card
        opened: root.wanted && (root.sessionTheme ?? popupTheme).ready
        screen: Quickshell.screens.find(s => s.name === root.popupScreen) ?? Quickshell.screens[0]
        anchorDistance: root.popupTop
        bottom: root.popupBottom
        centered: true
        WlrLayershell.namespace: "waybar-calendar"
        onDismissed: root.close()

        ClippingRectangle {
            contentInsideBorder: false
            id: card
            width: 484; height: 280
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
            y: panel.cardY
            opacity: panel.fade * (root.theme.opacity ?? 1)
            ColumnLayout {
                anchors.fill: parent
                anchors.margins: 12
                spacing: 8
                RowLayout {
                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    spacing: 12
                    Rectangle {
                        Layout.preferredWidth: 184
                        Layout.fillHeight: true
                        color: Qt.rgba(card.tone.r, card.tone.g, card.tone.b, 0.05)
                        radius: (root.theme.rowRadius ?? 0)
                        border.width: root.theme.outline ?? 1
                        border.color: root.theme.border ?? "transparent"
                        ColumnLayout {
                            anchors.centerIn: parent
                            width: parent.width - 20
                            spacing: 4
                            Label {
                                Layout.alignment: Qt.AlignHCenter
                                text: Qt.formatDate(root.selected, "dddd").toUpperCase()
                                color: root.secondary; font.pixelSize: 9; font.letterSpacing: 0.7
                            }
                            Label {
                                Layout.alignment: Qt.AlignHCenter
                                text: root.selected.getDate()
                                font.pixelSize: 48; font.weight: Font.Medium
                            }
                            Label {
                                Layout.alignment: Qt.AlignHCenter
                                text: Qt.formatDate(root.selected, "MMMM")
                                font.pixelSize: 12
                            }
                            Rectangle {
                                Layout.fillWidth: true; Layout.topMargin: 4; Layout.bottomMargin: 4
                                Layout.leftMargin: -9; Layout.rightMargin: -9
                                implicitHeight: 1; color: (root.theme.border ?? "transparent")
                            }
                            Label {
                                Layout.alignment: Qt.AlignHCenter
                                text: root.selected.getFullYear(); color: root.secondary; font.pixelSize: 11
                            }
                            Action {
                                Layout.alignment: Qt.AlignHCenter; Layout.topMargin: 4
                                text: "Today"; implicitWidth: 64; implicitHeight: 26
                                onClicked: root.goToday()
                            }
                        }
                    }
                    ColumnLayout {
                        Layout.fillWidth: true
                        Layout.fillHeight: true
                        spacing: 4
                        RowLayout {
                            Layout.fillWidth: true
                            spacing: 4
                            Label {
                                Layout.fillWidth: true
                                text: Qt.formatDate(root.month, "MMMM yyyy")
                                font.weight: Font.DemiBold; font.pixelSize: 12
                            }
                            Action { text: "chevron-left"; implicitWidth: 24; implicitHeight: 24; description: "Previous month"; onClicked: root.changeMonth(-1) }
                            Action { text: "chevron-right"; implicitWidth: 24; implicitHeight: 24; description: "Next month"; onClicked: root.changeMonth(1) }
                        }
                        GridLayout {
                            Layout.fillWidth: true
                            Layout.fillHeight: true
                            columns: 7
                            columnSpacing: 0
                            rowSpacing: 1
                            Repeater {
                                model: ["M", "T", "W", "T", "F", "S", "S"]
                                Label {
                                    required property string modelData
                                    required property int index
                                    Layout.fillWidth: true; Layout.preferredWidth: 40; Layout.preferredHeight: 18
                                    horizontalAlignment: Text.AlignHCenter; verticalAlignment: Text.AlignVCenter
                                    text: modelData; font.weight: Font.Medium; color: index >= 5 ? (root.theme.error ?? root.muted) : root.secondary; font.pixelSize: 10
                                }
                            }
                            Repeater {
                                model: root.cells
                                Button {
                                    id: dateButton
                                    required property date modelData
                                    required property int index
                                    readonly property bool isToday: modelData.toDateString() === root.today.toDateString()
                                    readonly property bool isSelected: modelData.toDateString() === root.selected.toDateString()
                                    readonly property bool inMonth: modelData.getMonth() === root.month.getMonth()
                                    Layout.fillWidth: true; Layout.fillHeight: true
                                    Layout.preferredWidth: 40; Layout.preferredHeight: 26
                                    enabled: inMonth
                                    hoverEnabled: inMonth
                                    opacity: inMonth ? 1 : 0
                                    Accessible.ignored: !inMonth
                                    Accessible.name: Qt.formatDate(modelData, "dddd, MMMM d, yyyy")
                                    Accessible.role: Accessible.Button
                                    onClicked: {
                                        root.selected = modelData;
                                        root.requestMonth(modelData.getFullYear(), modelData.getMonth());
                                    }
                                    contentItem: Label {
                                        text: dateButton.modelData.getDate()
                                        font.weight: dateButton.isSelected || dateButton.isToday ? Font.Medium : Font.Normal
                                        font.pixelSize: 11
                                        horizontalAlignment: Text.AlignHCenter; verticalAlignment: Text.AlignVCenter
                                        color: dateButton.isSelected ? (root.theme.surface ?? "transparent")
                                            : !dateButton.inMonth ? root.muted
                                            : dateButton.index % 7 < 5 ? root.primary
                                            : dateButton.isToday ? root.secondary : (root.theme.error ?? root.secondary)
                                    }
                                    background: Item {
                                        Rectangle {
                                            anchors.centerIn: parent; width: 24; height: 24; radius: (root.theme.controlRadius ?? 0)
                                            color: dateButton.isSelected ? root.accent : dateButton.hovered || dateButton.down ? (root.theme.hover ?? "transparent") : "transparent"
                                            Behavior on color { ColorAnimation { duration: Motion.PopupMotion.duration("hover"); easing.type: Easing.OutCubic } }
                                            border.width: (dateButton.isToday && !dateButton.isSelected) || dateButton.activeFocus ? 1 : 0
                                            border.color: root.theme.activeBorder ?? root.theme.border
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                Rectangle {
                    Layout.fillWidth: true
                    Layout.leftMargin: -12
                    Layout.rightMargin: -12
                    implicitHeight: 1
                    color: (root.theme.border ?? "transparent")
                }
                RowLayout {
                    Layout.fillWidth: true
                    Layout.preferredHeight: 20
                    spacing: 8
                    CalendarIcon {}
                    Label {
                        Layout.fillWidth: true
                        text: Qt.formatDate(root.selected, "dddd, d MMMM yyyy")
                        color: root.secondary; font.pixelSize: 10
                    }
                    Label { text: "Calendar"; color: root.muted; font.pixelSize: 10 }
                }
            }
        }
    }
}
