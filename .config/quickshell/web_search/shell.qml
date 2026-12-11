pragma ComponentBehavior: Bound

import QtQuick
import Quickshell.Widgets
import "." as Shared
import QtQuick.Controls.Basic
import QtQuick.Layouts
import QtQuick.Effects
import Quickshell
import Quickshell.Hyprland
import Quickshell.Io
import Quickshell.Wayland

ShellRoot {
    id: root

    readonly property string configHome: Quickshell.env("XDG_CONFIG_HOME") || Quickshell.env("HOME") + "/.config"
    readonly property string desktopHelper: Quickshell.env("HOME") + "/.local/bin/arch"
    readonly property string waybarStylePath: configHome + "/hypr/waybar/style.css"
    Shared.PopupTheme { id: popupTheme }
    readonly property var theme: popupTheme.values
    readonly property bool themeReady: popupTheme.ready
    property bool opened: true
    Timer { id: idleUnload; interval: 60000; onTriggered: Qt.quit() }
    function setOpened(value: bool) {
        opened = value;
        if (value) {
            idleUnload.stop(); search.clear();
            Qt.callLater(() => { if (root.opened) search.forceActiveFocus(); });
        } else idleUnload.restart();
    }
    IpcHandler {
        target: "search"
        function toggle(): void { root.setOpened(!root.opened); }
        function close(): void { root.setOpened(false); }
    }

    readonly property color popupSurface: theme.surface || "#1c1c1e"
    readonly property color foreground: theme.text || "#d1d1d6"
    readonly property color secondary: theme.muted || "#98989d"
    readonly property int borderWidth: theme.outline ?? 1
    readonly property color borderColor: theme.border || "#2c2c2e"
    readonly property color hoverBorder: theme.hoverBorder || "#38383a"
    readonly property color highlight: theme.hover || "#252527"
    readonly property color highlightText: theme.hoverText || "#f0f0f2"
    readonly property color accent: theme.accent || "#f0f0f2"
    readonly property string fontFamily: theme.fontFamily || "JetBrainsMono Nerd Font"
    readonly property int fontWeight: Font.Normal

    function submitSearch() {
        const query = search.text.trim();
        if (query)
            Quickshell.execDetached([root.desktopHelper, "rofisearch", "--query", query]);
        root.setOpened(false);
    }

    PanelWindow {
        id: panel
        readonly property double displayScale: Hyprland.focusedMonitor?.scale || 1
        readonly property int cardWidth: Math.min(
            Math.round((screen?.width || 1400) * 0.8),
            displayScale > 1.25 ? 680 : 700
        )

        screen: Quickshell.screens.find(display => display.name === Hyprland.focusedMonitor?.name) ?? Quickshell.screens[0]
        visible: root.opened && root.themeReady
        implicitWidth: cardWidth + 36
        implicitHeight: layout.implicitHeight + 36
        exclusionMode: ExclusionMode.Ignore
        color: "transparent"
        WlrLayershell.layer: WlrLayer.Overlay
        WlrLayershell.namespace: "web-search"
        WlrLayershell.keyboardFocus: root.opened ? WlrKeyboardFocus.OnDemand : WlrKeyboardFocus.None
        mask: Region { item: card }

        HyprlandFocusGrab {
            windows: [panel]
            active: root.opened && panel.visible
            onCleared: root.setOpened(false)
        }

        RectangularShadow {
            visible: panel.visible
            anchors.fill: card
            radius: card.radius
            blur: 18
            offset: Qt.vector2d(0, 6)
            color: "#48000000"
        }

        ClippingRectangle {
            contentInsideBorder: false
            id: card
            anchors.centerIn: parent
            width: panel.cardWidth
            height: layout.implicitHeight
            clip: true
            radius: root.theme.panelRadius
            color: root.popupSurface
            border.width: root.borderWidth
            border.color: root.borderColor
            opacity: root.theme.opacity ?? 1

            ColumnLayout {
                id: layout
                width: card.width
                spacing: 0

                RowLayout {
                    id: headerRow
                    Layout.fillWidth: true
                    Layout.minimumHeight: 24
                    Layout.leftMargin: 16
                    Layout.rightMargin: 16
                    Layout.topMargin: root.theme.searchPaddingY
                    Layout.bottomMargin: root.theme.searchPaddingY
                    spacing: root.theme.iconGap || 12

                    Text {
                        Layout.alignment: Qt.AlignVCenter
                        verticalAlignment: Text.AlignVCenter
                        text: ""
                        color: root.secondary
                        font.family: root.fontFamily
                        font.weight: root.fontWeight
                        font.pixelSize: 20
                    }

                    TextField {
                        id: search
                        Layout.fillWidth: true
                        Layout.minimumHeight: 0
                        Layout.alignment: Qt.AlignVCenter
                        focus: true
                        placeholderText: "Google Search"
                        placeholderTextColor: root.secondary
                        color: root.foreground
                        selectionColor: root.accent
                        selectedTextColor: root.popupSurface
                        font.family: root.fontFamily
                        font.weight: root.fontWeight
                        font.pixelSize: 19
                        padding: 0
                        leftInset: 0
                        rightInset: 0
                        topInset: 0
                        bottomInset: 0
                        background: null
                        verticalAlignment: TextInput.AlignVCenter
                        Keys.onEscapePressed: root.setOpened(false)
                        onAccepted: root.submitSearch()
                    }
                }

                Rectangle {
                    Layout.fillWidth: true
                    Layout.preferredHeight: 1
                    color: root.borderColor
                }

                RowLayout {
                    id: footerRow
                    Layout.fillWidth: true
                    Layout.minimumHeight: 20
                    Layout.leftMargin: 16
                    Layout.rightMargin: 16
                    Layout.topMargin: root.theme.footerPaddingY
                    Layout.bottomMargin: root.theme.footerPaddingY
                    spacing: 8

                    RowLayout {
                        Layout.alignment: Qt.AlignVCenter
                        spacing: 6

                        Rectangle {
                            implicitWidth: escCapText.implicitWidth + 10
                            implicitHeight: escCapText.implicitHeight + 4
                            radius: root.theme.badgeRadius
                            color: root.highlight
                            border.width: 1
                            border.color: root.borderColor
                            Layout.alignment: Qt.AlignVCenter

                            Text {
                                id: escCapText
                                anchors.centerIn: parent
                                text: "Esc"
                                color: root.secondary
                                font.family: root.fontFamily
                                font.weight: root.fontWeight
                                font.pixelSize: 12
                            }
                        }

                        Text {
                            text: "Close"
                            color: root.secondary
                            font.family: root.fontFamily
                            font.weight: root.fontWeight
                            font.pixelSize: 12
                            Layout.alignment: Qt.AlignVCenter
                        }

                        Text {
                            text: "·"
                            color: root.secondary
                            font.family: root.fontFamily
                            font.weight: root.fontWeight
                            font.pixelSize: 12
                            Layout.leftMargin: 2
                            Layout.rightMargin: 2
                            Layout.alignment: Qt.AlignVCenter
                        }

                        Text {
                            text: "Search via default browser"
                            color: root.secondary
                            font.family: root.fontFamily
                            font.weight: root.fontWeight
                            font.pixelSize: 12
                            Layout.alignment: Qt.AlignVCenter
                        }
                    }

                    Item { Layout.fillWidth: true }

                    Button {
                        id: searchButton
                        focusPolicy: Qt.NoFocus
                        padding: 0
                        leftPadding: 8
                        rightPadding: 6
                        topPadding: 3
                        bottomPadding: 3
                        topInset: 0
                        bottomInset: 0
                        leftInset: 0
                        rightInset: 0
                        Layout.minimumHeight: 0
                        Layout.alignment: Qt.AlignVCenter
                        enabled: search.text.trim().length > 0
                        onClicked: root.submitSearch()
                        contentItem: RowLayout {
                            spacing: 6
                            Text {
                                text: "Search"
                                font.family: root.fontFamily
                                font.weight: root.fontWeight
                                font.pixelSize: 12
                                color: searchButton.hovered ? root.highlightText : (searchButton.enabled ? root.foreground : root.secondary)
                                verticalAlignment: Text.AlignVCenter
                            }
                            Rectangle {
                                implicitWidth: enterCapText.implicitWidth + 10
                                implicitHeight: enterCapText.implicitHeight + 4
                                radius: root.theme.badgeRadius
                                color: root.highlight
                                border.width: 1
                                border.color: searchButton.hovered || searchButton.enabled ? root.hoverBorder : root.borderColor
                                Text {
                                    id: enterCapText
                                    anchors.centerIn: parent
                                    text: "↵"
                                    color: searchButton.hovered ? root.highlightText : (searchButton.enabled ? root.foreground : root.secondary)
                                    font.family: root.fontFamily
                                    font.weight: root.fontWeight
                                    font.pixelSize: 12
                                }
                            }
                        }
                        background: Rectangle {
                            color: searchButton.hovered ? root.highlight : "transparent"
                            implicitWidth: 0
                            implicitHeight: 0
                            radius: root.theme.controlRadius
                            border.width: searchButton.hovered ? 1 : 0
                            border.color: root.hoverBorder
                        }
                    }
                }
            }
        }
    }
}
