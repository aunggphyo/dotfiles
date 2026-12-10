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
    readonly property string desktopHelper: Quickshell.env("HOME") + "/.local/bin/dotfiles-desktop"
    readonly property var waybarColors: readWaybarColors(waybarStyle.text())
    // Match the Waybar clock's calendar popup card.
    readonly property color popupSurface: "#202124"
    readonly property color foreground: waybarColors.text
    readonly property color secondary: waybarColors.muted
    readonly property int borderWidth: 1
    readonly property color borderColor: waybarColors.border
    readonly property color panelBorderColor: waybarColors.active_border
    readonly property color highlight: waybarColors.hover
    readonly property color highlightText: waybarColors.hover_text
    readonly property color highlightBorder: waybarColors.hover_border
    readonly property string fontFamily: "JetBrainsMono Nerd Font"
    property var apps: []
    readonly property var results: searchApps(search.text)
    property int selectedIndex: 0
    property string loadError: ""

    function readWaybarColors(css: string): var {
        const colors = {
            text: "#D1D1D6",
            muted: "#98989D",
            border: "#2C2C2E",
            active_border: "#48484A",
            hover: "#252527",
            hover_text: "#F0F0F2",
            hover_border: "#38383A"
        };
        const definitions = /^\s*@define-color\s+waybar_(\w+)\s+(#[\da-f]{6})\s*;/gim;
        let match;
        while ((match = definitions.exec(css)) !== null) {
            if (Object.prototype.hasOwnProperty.call(colors, match[1]))
                colors[match[1]] = match[2];
        }
        return colors;
    }

    FileView {
        id: waybarStyle
        path: root.configHome + "/hypr/waybar/style.css"
        blockLoading: true
        watchChanges: true
        onFileChanged: reload()
    }

    function searchApps(query: string): var {
        const words = query.toLowerCase().trim().split(/\s+/).filter(Boolean);
        if (!words.length)
            return apps;

        const matches = [];
        for (const app of apps) {
            const name = app.name.toLowerCase();
            const nameWords = name.split(/[\s()._+\-/]+/);
            const categories = app.categories.toLowerCase();
            let rank = 0;
            for (const word of words) {
                if (name.startsWith(word))
                    continue;
                if (nameWords.some(part => part.startsWith(word)))
                    rank += 1;
                else if (name.includes(word))
                    rank += 2;
                else if (categories.includes(word))
                    rank += 3;
                else {
                    rank = -1;
                    break;
                }
            }
            if (rank >= 0)
                matches.push({ app, rank });
        }
        return matches.sort((a, b) => a.rank - b.rank).map(match => match.app);
    }

    function moveSelection(step: int) {
        if (!results.length)
            return;
        selectedIndex = (selectedIndex + step + results.length) % results.length;
        resultList.positionViewAtIndex(selectedIndex, ListView.Contain);
    }

    function openApp(index: int) {
        const app = results[index];
        if (app) {
            Quickshell.execDetached([desktopHelper, "--desktop", "launch-app", app.id]);
            Qt.quit();
        }
    }

    function openRofi(mode: string) {
        panel.visible = false;
        Quickshell.execDetached(["rofi", "-show", mode, "-modi", "filebrowser,run,window",
            "-sort", "-sorting-method", "fzf", "-matching", "normal", "-config",
            configHome + "/hypr/rofi/config.rasi"]);
        Qt.quit();
    }

    onResultsChanged: {
        selectedIndex = 0;
        if (resultList)
            resultList.positionViewAtBeginning();
    }

    Process {
        running: true
        command: [root.desktopHelper, "--desktop", "launcher-apps"]
        stdout: StdioCollector {
            id: appData
        }
        onExited: (code, status) => {
            if (code === 0 && status === 0 && appData.text)
                root.apps = JSON.parse(appData.text);
            else
                root.loadError = "Could not load applications.";
        }
    }

    PanelWindow {
        id: panel

        screen: Quickshell.screens.find(display => display.name === Hyprland.focusedMonitor?.name) ?? null
        implicitWidth: 560
        implicitHeight: card.implicitHeight
        exclusionMode: ExclusionMode.Ignore
        color: "transparent"
        WlrLayershell.layer: WlrLayer.Overlay
        WlrLayershell.namespace: "spotlight"
        WlrLayershell.keyboardFocus: WlrKeyboardFocus.OnDemand

        HyprlandFocusGrab {
            windows: [panel]
            active: panel.visible
            onCleared: Qt.quit()
        }

        Rectangle {
            id: card
            readonly property int contentInset: 24
            anchors.fill: parent
            implicitHeight: layout.implicitHeight + 2 * border.width
            radius: 18
            color: root.popupSurface
            border.width: root.borderWidth
            border.color: root.panelBorderColor

            ColumnLayout {
                id: layout
                anchors.fill: parent
                anchors.margins: card.border.width
                spacing: 0

                RowLayout {
                    Layout.leftMargin: card.contentInset
                    Layout.rightMargin: card.contentInset
                    Layout.preferredHeight: 60
                    spacing: 12

                    Text {
                        text: ""
                        color: root.secondary
                        font.family: root.fontFamily
                        font.pixelSize: 22
                    }

                    TextField {
                        id: search
                        Layout.fillWidth: true
                        focus: true
                        placeholderText: "Search applications…"
                        placeholderTextColor: root.secondary
                        color: root.foreground
                        selectionColor: root.highlightBorder
                        selectedTextColor: root.highlightText
                        font.family: root.fontFamily
                        font.pixelSize: 19
                        padding: 0
                        background: null

                        Keys.onUpPressed: root.moveSelection(-1)
                        Keys.onDownPressed: root.moveSelection(1)
                        Keys.onEscapePressed: Qt.quit()
                        onAccepted: root.openApp(root.selectedIndex)
                        Keys.onPressed: event => {
                            if ((event.modifiers & Qt.ControlModifier) && event.key === Qt.Key_Tab)
                                root.openRofi(event.modifiers & Qt.ShiftModifier ? "window" : "filebrowser");
                            else if ((event.modifiers & Qt.ControlModifier) && event.key === Qt.Key_Backtab)
                                root.openRofi("window");
                            else if ((event.modifiers & Qt.ShiftModifier) && event.key === Qt.Key_Right)
                                root.openRofi("filebrowser");
                            else if ((event.modifiers & Qt.ShiftModifier) && event.key === Qt.Key_Left)
                                root.openRofi("window");
                            else
                                return;
                            event.accepted = true;
                        }
                    }
                }

                Rectangle {
                    Layout.fillWidth: true
                    Layout.preferredHeight: root.borderWidth
                    color: root.highlightBorder
                }

                ListView {
                    id: resultList
                    readonly property int rowHeight: 40
                    readonly property int visibleRows: 8
                    readonly property int rowInset: 12
                    Layout.fillWidth: true
                    Layout.preferredHeight: visibleRows * rowHeight + (visibleRows - 1) * spacing
                    Layout.leftMargin: card.contentInset - rowInset
                    Layout.rightMargin: Layout.leftMargin
                    Layout.topMargin: 8
                    Layout.bottomMargin: 8
                    clip: true
                    model: root.results
                    currentIndex: -1
                    keyNavigationEnabled: false
                    boundsBehavior: Flickable.StopAtBounds
                    spacing: 4

                    Text {
                        anchors.centerIn: parent
                        visible: !!root.loadError || (!root.results.length && !!search.text)
                        text: root.loadError || "No matching applications"
                        color: root.secondary
                        font.family: root.fontFamily
                        font.pixelSize: 13
                    }

                    delegate: Rectangle {
                        id: row
                        required property int index
                        required property var modelData
                        readonly property bool selected: index === root.selectedIndex
                        width: ListView.view.width
                        height: resultList.rowHeight
                        radius: 8
                        color: selected ? root.highlight : "transparent"

                        RowLayout {
                            anchors.fill: parent
                            anchors.leftMargin: resultList.rowInset
                            anchors.rightMargin: resultList.rowInset
                            spacing: 12

                            Image {
                                readonly property int iconSize: 32
                                Layout.preferredWidth: iconSize
                                Layout.preferredHeight: iconSize
                                source: row.modelData.icon.startsWith("/") ? "file://" + row.modelData.icon
                                    : Quickshell.iconPath(row.modelData.icon, "application-x-executable")
                                sourceSize: Qt.size(iconSize, iconSize)
                            }

                            Text {
                                Layout.fillWidth: true
                                text: row.modelData.name
                                textFormat: Text.PlainText
                                elide: Text.ElideRight
                                font.family: root.fontFamily
                                font.pixelSize: 15
                                color: row.selected ? root.highlightText : root.foreground
                            }

                            Text {
                                text: "Application"
                                color: row.selected ? root.foreground : root.secondary
                                font.family: root.fontFamily
                                font.pixelSize: 12
                            }
                        }

                        HoverHandler { cursorShape: Qt.PointingHandCursor }
                        TapHandler { onTapped: root.openApp(row.index) }
                    }
                }

                Rectangle {
                    Layout.fillWidth: true
                    Layout.preferredHeight: root.borderWidth
                    color: root.highlightBorder
                }

                RowLayout {
                    Layout.leftMargin: card.contentInset
                    Layout.rightMargin: card.contentInset
                    Layout.preferredHeight: 50

                    Text {
                        Layout.fillWidth: true
                        text: "↑ ↓  Navigate    ·    Esc  Close"
                        color: root.secondary
                        font.family: root.fontFamily
                        font.pixelSize: 12
                    }

                    Button {
                        id: openButton
                        text: "Open  ↵"
                        focusPolicy: Qt.NoFocus
                        enabled: root.results.length > 0
                        font.family: root.fontFamily
                        font.pixelSize: 12
                        onClicked: root.openApp(root.selectedIndex)
                        contentItem: Text {
                            text: openButton.text
                            font: openButton.font
                            color: openButton.hovered ? root.highlightText : (openButton.enabled ? root.foreground : root.secondary)
                            verticalAlignment: Text.AlignVCenter
                            horizontalAlignment: Text.AlignHCenter
                        }
                        background: Rectangle {
                            color: openButton.hovered ? root.highlight : root.popupSurface
                            radius: 8
                            border.width: root.borderWidth
                            border.color: openButton.hovered ? root.highlightBorder : root.borderColor
                        }
                    }
                }
            }
        }
    }
}
