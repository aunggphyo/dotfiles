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
    readonly property color foreground: "#E8EAED"
    readonly property color secondary: "#A1A7B3"
    readonly property color borderColor: "#383A40"
    readonly property string fontFamily: "JetBrainsMono Nerd Font"
    property var apps: []
    readonly property var results: searchApps(search.text)
    property int selectedIndex: 0
    property string loadError: ""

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
            anchors.fill: parent
            implicitHeight: layout.implicitHeight + 2
            radius: 6
            color: "#202124"
            border.color: root.borderColor

            ColumnLayout {
                id: layout
                anchors.fill: parent
                anchors.margins: 1
                spacing: 0

                RowLayout {
                    Layout.leftMargin: 18
                    Layout.rightMargin: 18
                    Layout.preferredHeight: 54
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
                    Layout.preferredHeight: 1
                    color: root.borderColor
                }

                ListView {
                    id: resultList
                    Layout.fillWidth: true
                    Layout.preferredHeight: 355
                    Layout.margins: 5
                    clip: true
                    model: root.results
                    currentIndex: -1
                    keyNavigationEnabled: false
                    boundsBehavior: Flickable.StopAtBounds
                    spacing: 3

                    Text {
                        anchors.centerIn: parent
                        visible: !!root.loadError || (!root.results.length && !!search.text)
                        text: root.loadError || "No matching applications"
                        color: root.secondary
                        font.family: root.fontFamily
                        font.pixelSize: 13
                    }

                    delegate: Item {
                        id: row
                        required property int index
                        required property var modelData
                        width: ListView.view.width
                        height: 40

                        RowLayout {
                            anchors.fill: parent
                            anchors.leftMargin: 16
                            anchors.rightMargin: 16
                            spacing: 12

                            Image {
                                Layout.preferredWidth: 24
                                Layout.preferredHeight: 24
                                source: row.modelData.icon.startsWith("/") ? "file://" + row.modelData.icon
                                    : Quickshell.iconPath(row.modelData.icon, "application-x-executable")
                                sourceSize.width: 24
                                sourceSize.height: 24
                            }

                            Text {
                                Layout.fillWidth: true
                                text: row.modelData.name
                                textFormat: Text.PlainText
                                elide: Text.ElideRight
                                font.family: root.fontFamily
                                font.pixelSize: 15
                                color: root.selectedIndex === row.index ? "#89B4FA" : root.foreground
                            }

                            Text {
                                text: "Application"
                                color: root.secondary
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
                    Layout.preferredHeight: 1
                    color: root.borderColor
                }

                RowLayout {
                    Layout.leftMargin: 19
                    Layout.rightMargin: 19
                    Layout.preferredHeight: 47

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
                            color: openButton.enabled ? root.foreground : root.secondary
                            verticalAlignment: Text.AlignVCenter
                            horizontalAlignment: Text.AlignHCenter
                        }
                        background: Rectangle {
                            color: "transparent"
                            radius: 8
                            border.color: root.borderColor
                        }
                    }
                }
            }
        }
    }
}
