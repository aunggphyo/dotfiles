pragma ComponentBehavior: Bound

import QtQuick
import "." as Icons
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
    readonly property color popupSurface: theme.surface || "transparent"
    readonly property color foreground: theme.text || "transparent"
    readonly property color secondary: theme.muted || "transparent"
    readonly property int borderWidth: theme.outline ?? 1
    readonly property color borderColor: theme.border || "transparent"
    readonly property color hoverBorder: theme.hoverBorder || borderColor
    readonly property color highlight: theme.hover || "transparent"
    readonly property color highlightText: theme.hoverText || "transparent"
    readonly property color accent: theme.accent || "transparent"
    readonly property string fontFamily: theme.fontFamily || Qt.application.font.family
    readonly property int fontWeight: Font.Normal
    readonly property var layouts: [
        { id: "dwindle", name: "Dwindle", description: "Spiral" },
        { id: "master", name: "Master", description: "Stack" },
        { id: "scrolling", name: "Scrolling", description: "Horizontal" },
        { id: "monocle", name: "Monocle", description: "Single window" }
    ]
    property string activeLayout: ""
    readonly property var results: searchLayouts(search.text)
    property int selectedIndex: 0
    property string loadError: ""

    FontMetrics {
        id: applicationFontMetrics
        font.family: root.fontFamily
        font.weight: root.fontWeight
        font.pixelSize: 15
    }

    // Keep the existing case-insensitive, name-only layout search and order.
    function searchLayouts(query: string): var {
        const words = query.toLowerCase().trim().split(/\s+/).filter(Boolean);
        return layouts.filter(layout => words.every(word => layout.name.toLowerCase().includes(word)));
    }

    function moveSelection(step: int) {
        if (!results.length)
            return;
        selectedIndex = (selectedIndex + step + results.length) % results.length;
        resultList.positionViewAtIndex(selectedIndex, ListView.Contain);
    }

    function applyLayout(index: int) {
        const layout = results[index];
        if (layout && !applyProcess.running) {
            applyProcess.command = [desktopHelper, "hyprlayoutmodule", "--" + layout.id];
            applyProcess.running = true;
        }
    }

    function setOpened(value: bool) {
        opened = value;
        if (value) {
            idleUnload.stop(); search.clear(); selectedIndex = 0;
            if (!currentLayoutProcess.running) currentLayoutProcess.running = true;
            Qt.callLater(() => { if (root.opened) search.forceActiveFocus(); });
        } else idleUnload.restart();
    }

    Timer { id: idleUnload; interval: 60000; onTriggered: Qt.quit() }
    IpcHandler {
        target: "workspaceLayout"
        function toggle(): void { root.setOpened(!root.opened); }
        function close(): void { root.setOpened(false); }
    }
    onResultsChanged: {
        selectedIndex = 0;
        if (resultList)
            resultList.positionViewAtBeginning();
    }

    Process {
        id: currentLayoutProcess
        running: true
        command: [root.desktopHelper, "changelayout", "--current"]
        stdout: StdioCollector {
            onStreamFinished: root.activeLayout = text.trim()
        }
    }

    Process {
        id: applyProcess
        stderr: StdioCollector {
            onStreamFinished: if (text.trim()) root.loadError = text.trim()
        }
        onExited: (code, status) => {
            if (code === 0 && status === 0) root.setOpened(false);
            else if (!root.loadError) root.loadError = "Could not apply workspace layout.";
        }
    }

    PanelWindow {
        id: panel
        readonly property double displayScale: Hyprland.focusedMonitor?.scale || 1
        readonly property int cardWidth: Math.min(
            Math.round((screen?.width || 1400) * 0.8),
            displayScale > 1.25 ? 680 : 700
        )

        screen: Quickshell.screens.find(display => display.name === Hyprland.focusedMonitor?.name) ?? Quickshell.screens[0]
        // Remap on open so hotplug and focus changes cannot strand the preloaded surface.
        visible: root.opened && root.themeReady
        // Keep room for the soft drop shadow as the result count changes.
        implicitWidth: cardWidth + 36
        implicitHeight: card.implicitHeight + 36
        exclusionMode: ExclusionMode.Ignore
        color: "transparent"
        WlrLayershell.layer: WlrLayer.Overlay
        WlrLayershell.namespace: "workspace-layout"
        WlrLayershell.keyboardFocus: root.opened ? WlrKeyboardFocus.OnDemand : WlrKeyboardFocus.None
        mask: Region { item: root.opened ? card : null }

        HyprlandFocusGrab {
            windows: [panel]
            active: root.opened && panel.visible
            onCleared: root.setOpened(false)
        }

        RectangularShadow {
            visible: root.opened
            anchors.fill: card
            radius: card.radius
            blur: 18
            offset: Qt.vector2d(0, 6)
            color: "#48000000"
        }

        ClippingRectangle {
            contentInsideBorder: false
            id: card
            visible: root.opened
            anchors.centerIn: parent
            width: panel.cardWidth
            height: implicitHeight
            implicitHeight: layout.implicitHeight
            Behavior on height {
                enabled: root.opened && panel.visible && search.activeFocus
                NumberAnimation { duration: 140; easing.type: Easing.OutCubic }
            }
            clip: true
            radius: root.theme.panelRadius
            color: root.popupSurface
            border.width: root.borderWidth
            border.color: root.borderColor
            opacity: root.theme.opacity ?? 1

            ColumnLayout {
                id: layout
                anchors.fill: parent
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

                    Icons.LucideIcon {
                        Layout.alignment: Qt.AlignVCenter
                        verticalAlignment: Text.AlignVCenter
                        text: "search"
                        color: root.secondary
                        font.family: root.fontFamily
                        font.weight: root.fontWeight
                        font.pixelSize: 22
                    }

                    TextField {
                        id: search
                        Layout.fillWidth: true
                        focus: true
                        placeholderText: "Search workspace layouts…"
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
                        Layout.minimumHeight: 0
                        Layout.alignment: Qt.AlignVCenter
                        background: null
                        verticalAlignment: TextInput.AlignVCenter

                        Keys.onUpPressed: root.moveSelection(-1)
                        Keys.onDownPressed: root.moveSelection(1)
                        Keys.onEscapePressed: root.setOpened(false)
                        onAccepted: root.applyLayout(root.selectedIndex)
                    }
                }

                Rectangle {
                    Layout.fillWidth: true
                    Layout.preferredHeight: 1
                    color: root.borderColor
                }

                ListView {
                    id: resultList
                    readonly property int iconSize: 40
                    readonly property int rowPaddingY: 6
                    readonly property int rowHeight: Math.ceil(Math.max(iconSize, applicationFontMetrics.height)) + 2 * rowPaddingY
                    readonly property int maxRows: 8
                    readonly property int visibleRows: Math.min(maxRows, Math.max(1, root.results.length))

                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    Layout.minimumHeight: rowHeight
                    Layout.preferredHeight: visibleRows * rowHeight + (visibleRows - 1) * spacing
                    Layout.leftMargin: root.theme.listPaddingX || 8
                    Layout.rightMargin: root.theme.listPaddingX || 8
                    Layout.topMargin: root.theme.listPaddingY
                    Layout.bottomMargin: root.theme.listPaddingY
                    clip: true
                    model: root.results
                    currentIndex: -1
                    keyNavigationEnabled: false
                    boundsBehavior: Flickable.StopAtBounds
                    spacing: 2

                    Text {
                        anchors.centerIn: parent
                        visible: !!root.loadError || (!root.results.length && !!search.text)
                        text: root.loadError || "No matching layouts"
                        color: root.secondary
                        font.family: root.fontFamily
                        font.weight: root.fontWeight
                        font.pixelSize: 13
                    }

                    delegate: Rectangle {
                        id: row
                        required property int index
                        required property var modelData
                        readonly property bool selected: index === root.selectedIndex
                        width: ListView.view.width
                        height: resultList.rowHeight
                        radius: root.theme.rowRadius
                        color: selected ? root.highlight : "transparent"
                        border.width: selected ? 1 : 0
                        border.color: selected ? root.hoverBorder : "transparent"

                        RowLayout {
                            anchors.fill: parent
                            anchors.leftMargin: 10
                            anchors.rightMargin: 10
                            anchors.topMargin: resultList.rowPaddingY
                            anchors.bottomMargin: resultList.rowPaddingY
                            spacing: root.theme.iconGap || 12

                            Icons.LucideIcon {
                                Layout.preferredWidth: resultList.iconSize
                                Layout.preferredHeight: resultList.iconSize
                                Layout.minimumWidth: resultList.iconSize
                                Layout.maximumWidth: resultList.iconSize
                                Layout.minimumHeight: resultList.iconSize
                                Layout.maximumHeight: resultList.iconSize
                                Layout.alignment: Qt.AlignVCenter
                                source: "file://" + root.configHome + "/arch/icons/workspace-layout/" + row.modelData.id + ".svg"
                                font.pixelSize: resultList.iconSize
                                color: row.selected ? root.highlightText : root.foreground
                            }

                            Item {
                                Layout.fillWidth: true
                                Layout.fillHeight: true

                                RowLayout {
                                    anchors.left: parent.left
                                    anchors.verticalCenter: parent.verticalCenter
                                    width: Math.min(implicitWidth, parent.width)
                                    spacing: 6

                                    Text {
                                        Layout.fillWidth: true
                                        Layout.alignment: Qt.AlignVCenter
                                        verticalAlignment: Text.AlignVCenter
                                        text: row.modelData.name
                                        textFormat: Text.PlainText
                                        elide: Text.ElideRight
                                        font.family: root.fontFamily
                                        font.weight: root.fontWeight
                                        font.pixelSize: 15
                                        color: row.selected ? root.highlightText : root.foreground
                                    }

                                    // Reserve the dot's space even when this layout is inactive.
                                    Rectangle {
                                        Layout.preferredWidth: 5
                                        Layout.preferredHeight: 5
                                        Layout.alignment: Qt.AlignVCenter
                                        radius: width / 2
                                        color: root.theme.success || "transparent"
                                        opacity: row.modelData.id === root.activeLayout ? 1 : 0
                                    }
                                }
                            }

                            Text {
                                Layout.alignment: Qt.AlignVCenter
                                verticalAlignment: Text.AlignVCenter
                                text: row.modelData.description
                                color: row.selected ? root.foreground : root.secondary
                                font.family: root.fontFamily
                                font.weight: root.fontWeight
                                font.pixelSize: 12
                            }
                        }

                        HoverHandler {
                            id: hover
                            cursorShape: Qt.PointingHandCursor
                            onHoveredChanged: if (hovered) root.selectedIndex = row.index
                        }
                        TapHandler {
                            onTapped: root.applyLayout(row.index)
                        }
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

                        Repeater {
                            model: [
                                { keys: ["↑", "↓"], label: "Navigate", sep: true },
                                { keys: ["Esc"], label: "Close", sep: false }
                            ]
                            delegate: RowLayout {
                                id: shortcutGroup
                                required property var modelData
                                spacing: 5
                                Layout.alignment: Qt.AlignVCenter

                                Repeater {
                                    model: shortcutGroup.modelData.keys
                                    delegate: Rectangle {
                                        id: cap
                                        required property string modelData
                                        implicitWidth: capText.implicitWidth + 10
                                        implicitHeight: capText.implicitHeight + 4
                                        radius: root.theme.badgeRadius
                                        color: root.highlight
                                        border.width: 1
                                        border.color: root.borderColor
                                        Layout.alignment: Qt.AlignVCenter

                                        Text {
                                            id: capText
                                            anchors.centerIn: parent
                                            text: cap.modelData
                                            color: root.secondary
                                            font.family: root.fontFamily
                                            font.weight: root.fontWeight
                                            font.pixelSize: 12
                                        }
                                    }
                                }

                                Text {
                                    text: shortcutGroup.modelData.label
                                    color: root.secondary
                                    font.family: root.fontFamily
                                    font.weight: root.fontWeight
                                    font.pixelSize: 12
                                    Layout.alignment: Qt.AlignVCenter
                                }

                                Text {
                                    visible: shortcutGroup.modelData.sep
                                    text: "·"
                                    color: root.secondary
                                    font.family: root.fontFamily
                                    font.weight: root.fontWeight
                                    font.pixelSize: 12
                                    Layout.leftMargin: 2
                                    Layout.rightMargin: 2
                                    Layout.alignment: Qt.AlignVCenter
                                }
                            }
                        }
                    }

                    Item { Layout.fillWidth: true }

                    Button {
                        id: openButton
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
                        enabled: root.results.length > 0
                        onClicked: root.applyLayout(root.selectedIndex)
                        contentItem: RowLayout {
                            spacing: 6
                            Text {
                                text: "Apply"
                                font.family: root.fontFamily
                                font.weight: root.fontWeight
                                font.pixelSize: 12
                                color: openButton.hovered ? root.highlightText : (openButton.enabled ? root.foreground : root.secondary)
                                verticalAlignment: Text.AlignVCenter
                            }
                            Rectangle {
                                implicitWidth: enterCapText.implicitWidth + 10
                                implicitHeight: enterCapText.implicitHeight + 4
                                radius: root.theme.badgeRadius
                                color: root.highlight
                                border.width: 1
                                border.color: openButton.hovered || openButton.enabled ? root.hoverBorder : root.borderColor
                                Text {
                                    id: enterCapText
                                    anchors.centerIn: parent
                                    text: "↵"
                                    color: openButton.hovered ? root.highlightText : (openButton.enabled ? root.foreground : root.secondary)
                                    font.family: root.fontFamily
                                    font.weight: root.fontWeight
                                    font.pixelSize: 12
                                }
                            }
                        }
                        background: Rectangle {
                            color: openButton.hovered ? root.highlight : "transparent"
                            implicitWidth: 0
                            implicitHeight: 0
                            radius: root.theme.controlRadius
                            border.width: openButton.hovered ? 1 : 0
                            border.color: root.hoverBorder
                        }
                    }
                }
            }
        }
    }
}
