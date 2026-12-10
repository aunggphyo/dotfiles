pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import Quickshell
import Quickshell.Hyprland
import Quickshell.Io
import Quickshell.Wayland

ShellRoot {
    id: root

    readonly property string configHome: Quickshell.env("XDG_CONFIG_HOME") || Quickshell.env("HOME") + "/.config"
    readonly property string desktopHelper: Quickshell.env("HOME") + "/.local/bin/arch"
    property var theme: ({})
    property bool themeReady: false

    Process {
        running: true
        command: [root.desktopHelper, "desktop", "popup-theme", "--style", root.configHome + "/hypr/waybar/style.css"]
        stdout: StdioCollector { id: themeOutput }
        onExited: (code, status) => {
            if (code !== 0 || status !== 0 || !themeOutput.text) {
                console.warn("Could not read the Waybar popup theme.");
                Qt.quit();
                return;
            }
            root.theme = JSON.parse(themeOutput.text);
            root.themeReady = true;
        }
    }

    PanelWindow {
        id: panel

        screen: Quickshell.screens.find(display => display.name === Hyprland.focusedMonitor?.name) ?? Quickshell.screens[0]
        visible: root.themeReady
        anchors.top: true
        margins.top: 8
        implicitWidth: Math.round((screen?.width || 1400) * 0.4)
        implicitHeight: card.implicitHeight
        exclusionMode: ExclusionMode.Normal
        color: "transparent"
        WlrLayershell.layer: WlrLayer.Overlay
        WlrLayershell.namespace: "web-search"
        WlrLayershell.keyboardFocus: WlrKeyboardFocus.OnDemand

        HyprlandFocusGrab {
            windows: [panel]
            active: panel.visible
            onCleared: Qt.quit()
        }

        Rectangle {
            id: card
            anchors.fill: parent
            implicitHeight: layout.implicitHeight + border.width * 2
            color: root.theme.surface || "transparent"
            opacity: root.theme.opacity ?? 1
            radius: root.theme.radius || 0
            border.width: root.theme.borderWidth || 0
            border.color: root.theme.border || "transparent"

            ColumnLayout {
                id: layout
                anchors.fill: parent
                anchors.margins: card.border.width
                spacing: 0

                RowLayout {
                    Layout.fillWidth: true
                    Layout.leftMargin: root.theme.sectionPaddingX || 16
                    Layout.rightMargin: root.theme.sectionPaddingX || 16
                    Layout.topMargin: root.theme.searchPaddingY || 8
                    Layout.bottomMargin: root.theme.searchPaddingY || 8
                    spacing: 0

                    Text {
                        text: ""
                        Layout.preferredWidth: 34
                        color: root.theme.muted || "transparent"
                        font.family: root.theme.fontFamily || Qt.application.font.family
                        font.pointSize: 16
                        font.weight: Font.Normal
                    }

                    TextField {
                        id: search
                        Layout.fillWidth: true
                        focus: true
                        placeholderText: "Google Search"
                        placeholderTextColor: root.theme.muted || "transparent"
                        color: root.theme.text || "transparent"
                        selectionColor: root.theme.accent || "transparent"
                        selectedTextColor: root.theme.surface || "transparent"
                        font.family: root.theme.fontFamily || Qt.application.font.family
                        font.pointSize: 14
                        font.weight: Font.Normal
                        padding: 0
                        background: null
                        Keys.onEscapePressed: Qt.quit()
                        onAccepted: {
                            const query = text.trim();
                            if (query)
                                Quickshell.execDetached([root.desktopHelper, "rofisearch", "--query", query]);
                            Qt.quit();
                        }
                    }

                    Text {
                        text: "ESC"
                        color: root.theme.muted || "transparent"
                        font.family: root.theme.fontFamily || Qt.application.font.family
                        font.pointSize: 9
                        font.weight: Font.Normal
                    }
                }

                Rectangle {
                    Layout.fillWidth: true
                    implicitHeight: card.border.width
                    color: root.theme.border || "transparent"
                }

                Text {
                    text: "Search via default browser"
                    Layout.fillWidth: true
                    Layout.leftMargin: root.theme.sectionPaddingX || 16
                    Layout.rightMargin: root.theme.sectionPaddingX || 16
                    Layout.topMargin: root.theme.footerPaddingY || 4
                    Layout.bottomMargin: root.theme.footerPaddingY || 4
                    color: root.theme.muted || "transparent"
                    font.family: root.theme.fontFamily || Qt.application.font.family
                    font.pointSize: 11
                    font.weight: Font.Normal
                }
            }
        }
    }
}
