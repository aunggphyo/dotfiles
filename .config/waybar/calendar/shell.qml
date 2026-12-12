pragma ComponentBehavior: Bound
import QtQuick
import "calendar.js" as Calendar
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
    Shared.PopupTheme {
        id: popupTheme
        styleOverride: Quickshell.env("CALENDAR_STYLE") || ""
    }
    readonly property var theme: popupTheme.values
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
    property bool wanted: true
    property string popupScreen: Quickshell.env("CALENDAR_SCREEN")
    property int popupTop: Math.max(8, Number(Quickshell.env("CALENDAR_TOP")) || 46)
    property int popupLeft: Math.max(8, Number(Quickshell.env("CALENDAR_LEFT")) || 8)
    Timer { id: idleUnload; interval: 60000; onTriggered: Qt.quit() }
    function toggle(screen: string, top: int, left: int) {
        if (wanted && !closing) { close(); return; }
        idleUnload.stop(); quitTimer.stop(); departure.stop();
        popupScreen = screen; popupTop = top; popupLeft = left;
        closing = false; wanted = true;
        tooltipRevision++;
        tooltipGuard.write("acquire " + tooltipRevision + "\n");
        if (panel.visible) { entrance.restart(); grabDelay.restart(); card.forceActiveFocus(); }
        today = new Date(); selected = today;
        requestMonth(today.getFullYear(), today.getMonth());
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
        command: [Quickshell.env("CALENDAR_EXECUTABLE") || Quickshell.env("HOME") + "/.local/bin/arch", "__tooltip-guard", "clock", "--persistent"]
        running: true
        stdinEnabled: true
        stdout: SplitParser {
            onRead: line => {
                if (line === "ready " + root.tooltipRevision && root.wanted && !root.closing) {
                    root.tooltipReady = true
                    panel.visible = true
                }
            }
        }
        onExited: {
            root.tooltipReady = false
            if (root.wanted && !root.closing) root.close()
        }
    }
    property bool closing: false
    readonly property string fontFamily: "JetBrainsMono Nerd Font"
    readonly property color primary: root.theme.text
    readonly property color secondary: root.theme.muted
    readonly property color muted: root.theme.muted
    readonly property color accent: root.theme.accent

    function close() {
        if (closing) return;
        closing = true
        wanted = false
        grabDelay.stop()
        grab.active = false;
        entrance.stop();
        departure.start();
        // Keep IPC alive through the outside-click release so the clock cannot reopen it.
        quitTimer.start();
    }
    function changeMonth(delta) {
        requestMonth(month.getFullYear(), month.getMonth() + delta);
    }
    function goToday() {
        today = new Date();
        selected = today;
        requestMonth(today.getFullYear(), today.getMonth());
    }
    Timer { id: quitTimer; interval: 250; onTriggered: { panel.visible = false; idleUnload.restart() } }
    Timer { interval: 1000; running: root.wanted && !root.closing; repeat: true; onTriggered: root.today = new Date() }
    IpcHandler { target: "calendar"; function close(): void { root.close(); } function toggle(screen: string, top: int, left: int): void { root.toggle(screen, top, left); } }

    component Label: Text {
        color: root.primary
        font.family: root.fontFamily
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
            Label { anchors.centerIn: parent; visible: !control.text.startsWith("chevron-"); text: control.text }
            Icons.LucideIcon { anchors.centerIn: parent; visible: control.text.startsWith("chevron-"); text: visible ? control.text : ""; color: root.primary; font.pixelSize: 14 }
        }
        background: Rectangle {
            radius: root.theme.controlRadius
            color: control.hovered || control.down ? root.theme.hoverBorder : root.theme.hover
        }
    }
    component CalendarIcon: Icons.LucideIcon {
        text: "calendar-days"
        color: root.secondary
        font.pixelSize: 16
        implicitWidth: 16
        implicitHeight: 16
    }

    PanelWindow {
        id: panel
        visible: false
        screen: Quickshell.screens.find(s => s.name === root.popupScreen) ?? Quickshell.screens[0]
        anchors.top: true
        margins.top: root.popupTop
        implicitWidth: 460
        implicitHeight: 280
        exclusionMode: ExclusionMode.Ignore
        color: "transparent"
        WlrLayershell.namespace: "waybar-calendar"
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
                entrance.start()
                grabDelay.start()
                card.forceActiveFocus()
            } else {
                root.releaseTooltip()
                if (root.wanted && !root.closing) root.close()
            }
        }
        Timer {
            id: grabDelay
            interval: 30
            onTriggered: if (root.wanted && !root.closing && panel.visible) grab.active = true
        }
        ClippingRectangle {
            contentInsideBorder: false
            id: card
            width: 460; height: 280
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
            ColumnLayout {
                anchors.fill: parent
                anchors.margins: 12
                spacing: 8
                RowLayout {
                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    spacing: 12
                    Rectangle {
                        Layout.preferredWidth: 160
                        Layout.fillHeight: true
                        color: root.theme.surface
                        radius: root.theme.rowRadius
                        border.width: 1
                        border.color: root.theme.border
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
                                font.pixelSize: 48; font.bold: true
                            }
                            Label {
                                Layout.alignment: Qt.AlignHCenter
                                text: Qt.formatDate(root.selected, "MMMM")
                                font.pixelSize: 12
                            }
                            Rectangle {
                                Layout.fillWidth: true; Layout.topMargin: 5; Layout.bottomMargin: 5
                                implicitHeight: 1; color: root.theme.border
                            }
                            Label {
                                Layout.alignment: Qt.AlignHCenter
                                text: root.selected.getFullYear(); color: root.secondary; font.pixelSize: 11
                            }
                            Action {
                                Layout.alignment: Qt.AlignHCenter; Layout.topMargin: 5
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
                                    text: modelData; color: index >= 5 ? root.muted : root.secondary; font.pixelSize: 10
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
                                    enabled: true
                                    hoverEnabled: true
                                    Accessible.name: Qt.formatDate(modelData, "dddd, MMMM d, yyyy")
                                    Accessible.role: Accessible.Button
                                    onClicked: {
                                        root.selected = modelData;
                                        root.requestMonth(modelData.getFullYear(), modelData.getMonth());
                                    }
                                    contentItem: Label {
                                        text: dateButton.modelData.getDate()
                                        font.pixelSize: 11
                                        horizontalAlignment: Text.AlignHCenter; verticalAlignment: Text.AlignVCenter
                                        color: dateButton.isSelected ? root.theme.surface : !dateButton.inMonth ? root.muted : dateButton.index % 7 >= 5 ? root.secondary : root.primary
                                    }
                                    background: Item {
                                        Rectangle {
                                            anchors.centerIn: parent; width: 24; height: 24; radius: root.theme.controlRadius
                                            color: dateButton.isSelected ? root.accent : dateButton.hovered || dateButton.down ? root.theme.hover : "transparent"
                                            border.width: (dateButton.isToday && !dateButton.isSelected) || dateButton.activeFocus ? 1 : 0
                                            border.color: root.accent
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
                    color: root.theme.border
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
