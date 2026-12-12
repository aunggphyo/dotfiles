pragma ComponentBehavior: Bound

import QtQuick
import Quickshell.Widgets
import "." as Shared
// Quickshell resolves directory imports inside this shell. Components link to shared/.
import "." as Spotlight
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

                Spotlight.SpotlightHeader {
                    id: headerRow
                    theme: root.theme
                    fontFamily: root.fontFamily
                    fontWeight: root.fontWeight
                    Spotlight.SpotlightSearchField {
                        theme: root.theme
                        id: search
                        placeholderText: "Google Search"
                        Keys.onEscapePressed: root.setOpened(false)
                        onAccepted: root.submitSearch()
                    }
                }

                Rectangle {
                    Layout.fillWidth: true
                    Layout.preferredHeight: 1
                    color: root.borderColor
                }

                Spotlight.SpotlightFooter {
                    id: footerRow
                    theme: root.theme
                    fontFamily: root.fontFamily
                    fontWeight: root.fontWeight
                    shortcuts: [{ keys: ["Esc"], label: "Close", sep: true }]
                    description: "Search via default browser"
                    Spotlight.SpotlightAction {
                        id: searchButton
                        theme: root.theme
                        fontFamily: root.fontFamily
                        fontWeight: root.fontWeight
                        text: "Search"
                        enabled: search.text.trim().length > 0
                        onClicked: root.submitSearch()
                    }
                }
            }
        }
    }
}
