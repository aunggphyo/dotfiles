pragma ComponentBehavior: Bound

import QtQuick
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
    property var theme: ({})
    property bool themeReady: false
    property bool opened: Quickshell.env("ARCH_LAUNCHER_PRELOAD") !== "1"
    readonly property color popupSurface: theme.surface || "transparent"
    readonly property color foreground: theme.text || "transparent"
    readonly property color secondary: theme.muted || "transparent"
    readonly property int borderWidth: 1
    readonly property color borderColor: theme.border || "transparent"
    readonly property color hoverBorder: theme.hoverBorder || borderColor
    readonly property color highlight: theme.hover || "transparent"
    readonly property color highlightText: theme.hoverText || "transparent"
    readonly property color accent: theme.accent || "transparent"
    readonly property string fontFamily: theme.fontFamily || Qt.application.font.family
    readonly property int fontWeight: Font.Normal
    property var apps: []
    property string appsJson: ""
    readonly property var results: searchApps(search.text)
    property int selectedIndex: 0
    property string loadError: ""

    FontMetrics {
        id: applicationFontMetrics
        font.family: root.fontFamily
        font.weight: root.fontWeight
        font.pixelSize: 15
    }

    Process {
        id: themeProcess
        running: true
        command: [root.desktopHelper, "desktop", "popup-theme", "--style", root.waybarStylePath]
        stdout: StdioCollector {
            id: themeOutput
        }
        onExited: (code, status) => {
            if (code === 0 && status === 0 && themeOutput.text) {
                root.theme = JSON.parse(themeOutput.text);
                root.themeReady = true;
            } else {
                console.warn("Could not read the Waybar popup theme.");
            }
        }
    }

    Timer {
        id: themeRefresh
        interval: 80
        onTriggered: {
            if (themeProcess.running)
                restart();
            else
                themeProcess.running = true;
        }
    }

    Instantiator {
        model: root.theme.sources || [root.waybarStylePath]
        delegate: FileView {
            required property string modelData
            path: modelData
            watchChanges: true
            onFileChanged: {
                reload();
                themeRefresh.restart();
            }
        }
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
                matches.push({
                    app,
                    rank
                });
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
            Quickshell.execDetached([desktopHelper, "desktop", "launch-app", app.id]);
            root.setOpened(false);
        }
    }

    function openRofi(mode: string) {
        root.setOpened(false);
        Quickshell.execDetached(["rofi", "-show", mode, "-modi", "filebrowser,run,window", "-sort", "-sorting-method", "fzf", "-matching", "normal", "-config", configHome + "/hypr/rofi/config.rasi"]);
    }

    function setOpened(value: bool) {
        if (value) {
            search.clear();
            selectedIndex = 0;
            resultList.positionViewAtBeginning();
            if (!appProcess.running)
                appProcess.running = true;
        }
        opened = value;
        if (value)
            Qt.callLater(() => search.forceActiveFocus());
    }

    IpcHandler {
        target: "launcher"
        function toggle(): void { root.setOpened(!root.opened); }
        function close(): void { root.setOpened(false); }
    }

    onResultsChanged: {
        selectedIndex = 0;
        if (resultList)
            resultList.positionViewAtBeginning();
    }

    Process {
        id: appProcess
        running: true
        command: [root.desktopHelper, "desktop", "launcher-apps"]
        stdout: StdioCollector {
            id: appData
        }
        onExited: (code, status) => {
            if (code === 0 && status === 0 && appData.text) {
                if (root.appsJson !== appData.text) {
                    root.appsJson = appData.text;
                    root.apps = JSON.parse(appData.text);
                }
                root.loadError = "";
            } else {
                root.loadError = "Could not load applications.";
            }
        }
    }

    PanelWindow {
        id: panel
        readonly property double displayScale: Hyprland.focusedMonitor?.scale || 1
        readonly property int cardWidth: Math.min(
            Math.round((screen?.width || 1400) * 0.8),
            displayScale > 1.25 ? 680 : 700
        )

        screen: Quickshell.screens.find(display => display.name === Hyprland.focusedMonitor?.name) ?? null
        // Map once during preload so the first shortcut reuses the Wayland surface.
        visible: root.themeReady
        // The surrounding transparent area holds the soft drop shadow without reallocating the surface.
        implicitWidth: cardWidth + 36
        implicitHeight: layout.implicitHeight + 36
        exclusionMode: ExclusionMode.Ignore
        color: "transparent"
        WlrLayershell.layer: WlrLayer.Overlay
        WlrLayershell.namespace: "spotlight"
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

        Rectangle {
            id: card
            visible: root.opened
            anchors.centerIn: parent
            width: panel.cardWidth
            height: implicitHeight
            implicitHeight: layout.implicitHeight - (resultList.maxRows - resultList.visibleRows) * (resultList.rowHeight + resultList.spacing)
            Behavior on height {
                enabled: root.opened && panel.visible && search.activeFocus
                NumberAnimation { duration: 140; easing.type: Easing.OutCubic }
            }
            clip: true
            radius: 13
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
                    Layout.topMargin: 11
                    Layout.bottomMargin: 11
                    spacing: root.theme.iconGap || 12

                    Text {
                        Layout.alignment: Qt.AlignVCenter
                        verticalAlignment: Text.AlignVCenter
                        text: ""
                        color: root.secondary
                        font.family: root.fontFamily
                        font.weight: root.fontWeight
                        font.pixelSize: 22
                    }

                    TextField {
                        id: search
                        Layout.fillWidth: true
                        focus: true
                        placeholderText: "Search applications..."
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
                    Layout.leftMargin: 1
                    Layout.rightMargin: 1
                    Layout.preferredHeight: 1
                    color: root.borderColor
                }

                ListView {
                    id: resultList
                    readonly property int iconSize: 40
                    readonly property int rowPaddingY: 2
                    readonly property int rowHeight: Math.ceil(Math.max(iconSize, applicationFontMetrics.height)) + 2 * rowPaddingY
                    readonly property int maxRows: 8
                    readonly property int visibleRows: Math.min(maxRows, Math.max(1, root.results.length))

                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    Layout.minimumHeight: rowHeight
                    Layout.preferredHeight: maxRows * rowHeight + (maxRows - 1) * spacing
                    Layout.leftMargin: root.theme.listPaddingX || 8
                    Layout.rightMargin: root.theme.listPaddingX || 8
                    Layout.topMargin: 6
                    Layout.bottomMargin: 6
                    clip: true
                    model: root.results
                    currentIndex: -1
                    keyNavigationEnabled: false
                    boundsBehavior: Flickable.StopAtBounds
                    spacing: 2

                    Text {
                        anchors.centerIn: parent
                        visible: !!root.loadError || (!root.results.length && !!search.text)
                        text: root.loadError || "No matching applications"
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
                        radius: 7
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

                            Image {
                                Layout.preferredWidth: resultList.iconSize
                                Layout.preferredHeight: resultList.iconSize
                                Layout.minimumWidth: resultList.iconSize
                                Layout.maximumWidth: resultList.iconSize
                                Layout.minimumHeight: resultList.iconSize
                                Layout.maximumHeight: resultList.iconSize
                                Layout.alignment: Qt.AlignVCenter
                                fillMode: Image.PreserveAspectFit
                                smooth: true
                                asynchronous: true
                                source: row.modelData.icon.startsWith("/") ? "file://" + row.modelData.icon : Quickshell.iconPath(row.modelData.icon, "application-x-executable")
                                sourceSize: Qt.size(resultList.iconSize * Math.max(2, panel.screen?.devicePixelRatio ?? 1), resultList.iconSize * Math.max(2, panel.screen?.devicePixelRatio ?? 1))
                            }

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

                            Text {
                                Layout.alignment: Qt.AlignVCenter
                                verticalAlignment: Text.AlignVCenter
                                text: "Application"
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
                            onTapped: root.openApp(row.index)
                        }
                    }
                }

                Rectangle {
                    Layout.fillWidth: true
                    Layout.leftMargin: 1
                    Layout.rightMargin: 1
                    Layout.preferredHeight: 1
                    color: root.borderColor
                }

                RowLayout {
                    id: footerRow
                    Layout.fillWidth: true
                    Layout.minimumHeight: 20
                    Layout.leftMargin: 16
                    Layout.rightMargin: 16
                    Layout.topMargin: 8
                    Layout.bottomMargin: 8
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
                                        radius: 5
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
                        onClicked: root.openApp(root.selectedIndex)
                        contentItem: RowLayout {
                            spacing: 6
                            Text {
                                text: "Open"
                                font.family: root.fontFamily
                                font.weight: root.fontWeight
                                font.pixelSize: 12
                                color: openButton.hovered ? root.highlightText : (openButton.enabled ? root.foreground : root.secondary)
                                verticalAlignment: Text.AlignVCenter
                            }
                            Rectangle {
                                implicitWidth: enterCapText.implicitWidth + 10
                                implicitHeight: enterCapText.implicitHeight + 4
                                radius: 5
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
                            radius: 6
                            border.width: openButton.hovered ? 1 : 0
                            border.color: root.hoverBorder
                        }
                    }
                }
            }
        }
    }
}
