pragma ComponentBehavior: Bound

import QtQuick
import "." as Spotlight
import "motion" as Motion
import QtQuick.Layouts
import Quickshell
import Quickshell.Io
import Quickshell.Wayland

ShellRoot {
    id: root

    readonly property string configHome: Quickshell.env("XDG_CONFIG_HOME") || Quickshell.env("HOME") + "/.config"
    readonly property string desktopHelper: Quickshell.env("HOME") + "/.local/bin/arch"
    Spotlight.PopupTheme { id: popupTheme }
    readonly property var theme: popupTheme.values
    readonly property bool themeReady: popupTheme.ready
    property bool opened: Quickshell.env("ARCH_LAUNCHER_PRELOAD") !== "1"
    property var apps: []
    property string appsJson: ""
    readonly property var results: searchApps(search.text)
    readonly property var appsById: new Map(apps.map(app => [app.id, app]))
    Motion.PopupRows { id: appRows }
    property alias selectedIndex: panel.selectedIndex
    property string loadError: ""
    property bool refreshRequested: false
    readonly property string fallbackIcon: Quickshell.hasThemeIcon("application-x-executable")
        ? "application-x-executable" : "application-default-icon"

    // Resolve icons lazily once per application snapshot, even when a
    // recycled delegate returns to an app after scrolling or filtering.
    function iconSource(app: var): string {
        if (!app)
            return "";
        if (app.iconSource === undefined)
            app.iconSource = app.icon.startsWith("/") ? "file://" + app.icon : Quickshell.iconPath(app.icon, fallbackIcon);
        return app.iconSource;
    }

    function searchApps(query: string): var {
        const words = query.toLowerCase().trim().split(/\s+/).filter(Boolean);
        if (!words.length)
            return apps;

        const matches = [];
        for (const app of apps) {
            const { searchName: name, nameWords, searchCategories: categories } = app;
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
        panel.moveSelection(resultList, results.length, step, 1);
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
            synchronizeApps();
            resultList.positionViewAtBeginning();
            if (!appProcess.running)
                appProcess.running = true;
        }
        opened = value;
        if (value)
            Qt.callLater(() => { if (root.opened) search.forceActiveFocus(); });
    }

    Motion.PopupCommand {
        name: "launcher"
        receive: args => { root.setOpened(!root.opened); return root.opened; }
    }

    IpcHandler {
        target: "launcher"
        function toggle(): void { root.setOpened(!root.opened); }
        function close(): void { root.setOpened(false); }
        function refresh(): void {
            if (appProcess.running) {
                root.refreshRequested = true;
                appProcess.running = false;
            } else if (!root.refreshRequested) {
                appProcess.running = true;
            }
        }
    }

    onResultsChanged: Qt.callLater(synchronizeApps)
    function synchronizeApps() {
        appRows.reconcile(results.map(app => app.id));
        selectedIndex = Math.min(selectedIndex, Math.max(0, results.length - 1));
    }

    Process {
        id: appProcess
        running: true
        command: [root.desktopHelper, "desktop", "launcher-apps", "--watch"]
        stdout: SplitParser {
            onRead: line => {
                if (line.trim() && root.appsJson !== line) {
                    const selected = root.results[root.selectedIndex]?.id;
                    root.apps = JSON.parse(line).map(app => {
                        app.searchName = app.name.toLowerCase();
                        app.nameWords = app.searchName.split(/[\s()._+\-/]+/);
                        app.searchCategories = app.categories.toLowerCase();
                        return app;
                    });
                    const retained = root.results.findIndex(app => app.id === selected);
                    if (retained >= 0)
                        root.selectedIndex = retained;
                    Motion.PopupMotion.trace("spotlight", "model-ready");
                    root.appsJson = line
                    root.loadError = ""
                }
            }
        }
        onExited: (code, status) => {
            if (root.refreshRequested) {
                root.refreshRequested = false;
                appProcess.running = true;
            } else if (code !== 0 || status !== 0) {
                root.loadError = "Could not load applications.";
            }
        }
    }

    readonly property Item card: panel.card
    readonly property var metrics: theme.spotlight || ({})

    Spotlight.SpotlightPopup {
        id: panel
        theme: root.theme
        opened: root.opened && root.themeReady
        WlrLayershell.namespace: "spotlight"
        onDismissed: root.setOpened(false)
        contentLayout: layout
        polishLayoutOnOpen: false
        naturalContentHeight: headerRow.implicitHeight + footerRow.implicitHeight
            + 2 * (root.metrics.separatorThickness ?? 0) + resultList.naturalHeight

        ColumnLayout {
            id: layout
            anchors.fill: parent
            spacing: 0

            Spotlight.SpotlightHeader {
                id: headerRow
                theme: root.theme
                Spotlight.SpotlightSearchField {
                    theme: root.theme
                    id: search
                    placeholderText: "Search applications..."
                    onTextChanged: {
                        root.selectedIndex = 0;
                        resultList.positionViewAtBeginning();
                    }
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

            Spotlight.SpotlightSeparator { theme: root.theme }

            Spotlight.SpotlightList {
                id: resultList
                theme: root.theme
                model: appRows
                itemCount: root.appsJson || root.loadError ? root.results.length : (root.metrics.maxListRows ?? 1)

                Spotlight.SpotlightLabel {
                    anchors.centerIn: parent
                    theme: root.theme
                    secondary: true
                    visible: !root.appsJson || !!root.loadError || (!root.results.length && !!search.text)
                    text: root.loadError || (!root.appsJson ? "Loading applications…" : "No matching applications")
                }

                delegate: Spotlight.SpotlightListItem {
                    id: row
                    required property int index
                    required property string entryKey
                    readonly property var app: root.appsById.get(entryKey)
                    theme: root.theme
                    selected: index === root.selectedIndex
                    width: ListView.view.width

                    Image {
                        readonly property int logicalSize: root.metrics.applicationIconSize ?? 0
                        Layout.preferredWidth: logicalSize
                        Layout.preferredHeight: logicalSize
                        fillMode: Image.PreserveAspectFit
                        asynchronous: true
                        cache: true
                        source: root.iconSource(row.app)
                        sourceSize: Qt.size(logicalSize, logicalSize)
                    }

                    Spotlight.SpotlightLabel {
                        Layout.fillWidth: true
                        theme: root.theme
                        selected: row.selected
                        text: row.app?.name ?? ""
                    }

                    Spotlight.SpotlightLabel {
                        theme: root.theme
                        secondary: true
                        text: "Application"
                    }

                    HoverHandler {
                        cursorShape: Qt.PointingHandCursor
                        onPointChanged: if (hovered) panel.hoverIndex(row.index, point.scenePosition)
                    }
                    TapHandler {
                        onTapped: root.openApp(row.index)
                    }
                }
            }

            Spotlight.SpotlightSeparator { theme: root.theme }

            Spotlight.SpotlightFooter {
                id: footerRow
                theme: root.theme
                Spotlight.SpotlightAction {
                    id: openButton
                    theme: root.theme
                    text: "Open"
                    enabled: root.results.length > 0
                    onClicked: root.openApp(root.selectedIndex)
                }
            }
        }
    }
}
