pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts
import Quickshell
import Quickshell.Io
import Quickshell.Wayland
import "." as Spotlight
import "motion" as Motion
import Quickshell.Hyprland

ShellRoot {
    id: root
    property var sessionTheme: null
    Spotlight.PopupTheme { id: popupTheme; active: !root.sessionTheme }
    readonly property var theme: (sessionTheme ?? popupTheme).values
    readonly property var metrics: theme.spotlight || ({})
    readonly property bool themeReady: (sessionTheme ?? popupTheme).ready
    readonly property Item card: panel.card
    property string title: ""
    property string output: ""
    property bool opened: false
    property string loadError: ""
    property var snapshots: ({})
    readonly property var snapshot: snapshots[title]?.output === output ? snapshots[title] : null
    property Socket transport: null
    property bool backendReady: false
    property var requested: new Set()
    property string queuedKey: ""
    property int selectedIndex: 0
    readonly property string query: search.text.toLowerCase().trim()
    readonly property var results: {
        const items = snapshot?.items ?? [];
        const words = query.split(/\s+/).filter(Boolean);
        return words.length ? items.filter(item => words.every(word => item.searchName.includes(word))) : items;
    }
    Motion.PopupRows { id: viewRows }

    function close() {
        opened = false;
        backendReady = false;
        queuedKey = "";
        const previous = transport;
        transport = null;
        if (previous) {
            previous.connected = false;
            previous.destroy();
        }
        if (!sessionTheme)
            idleUnload.restart();
    }

    function toggle(menu: string, path: string): bool {
        const toggledOff = opened && title === menu;
        close();
        if (toggledOff)
            return false;
        idleUnload.stop();
        title = menu;
        output = Hyprland.focusedMonitor?.name ?? "";
        loadError = "";
        requested = new Set();
        search.clear();
        selectedIndex = 0;
        synchronizeResults();
        grid.positionViewAtBeginning();
        transport = client.createObject(root, { path });
        opened = true;
        transport.connected = true;
        search.forceActiveFocus();
        return true;
    }

    function moveSelection(step: int) {
        if (!results.length)
            return;
        select((selectedIndex + step + results.length) % results.length);
    }

    function moveRow(step: int) {
        const rows = Math.ceil(results.length / grid.columns);
        if (rows < 2)
            return;
        const row = (Math.floor(selectedIndex / grid.columns) + step + rows) % rows;
        select(Math.min(row * grid.columns + selectedIndex % grid.columns, results.length - 1));
    }

    function select(index: int) {
        selectedIndex = index;
        grid.positionViewAtIndex(index, GridView.Contain);
    }

    function send(index: int, preview: bool) {
        transport.write(JSON.stringify({ index, preview }) + "\n");
        transport.flush();
    }

    function applySelection(index: int) {
        const wallpaper = results[index];
        if (!wallpaper || !transport)
            return;
        if (!backendReady) {
            queuedKey = wallpaper.key;
            return;
        }
        send(wallpaper.index, false);
        close();
    }

    function requestPreview(key: string) {
        const wallpaper = snapshot?.byKey.get(key);
        if (!opened || !backendReady || !wallpaper || wallpaper.thumbnail || requested.has(key))
            return;
        requested.add(key);
        send(wallpaper.index, true);
    }

    function synchronizeResults() {
        viewRows.reconcile(results.map(item => item.key));
        selectedIndex = Math.min(selectedIndex, Math.max(0, results.length - 1));
    }
    onResultsChanged: Qt.callLater(synchronizeResults)
    onQueryChanged: {
        selectedIndex = 0;
        grid.positionViewAtBeginning();
    }

    Component.onCompleted: {
        const path = Quickshell.env("ARCH_WALLPAPER_SOCKET");
        if (path)
            toggle(Quickshell.env("ARCH_WALLPAPER_TITLE"), path);
    }

    Timer { id: idleUnload; interval: 60000; onTriggered: Qt.quit() }

    Motion.PopupCommand {
        name: "wallpaper"
        receive: args => root.toggle(...args)
    }

    Component {
        id: client
        Socket {
            id: connection
            onConnectedChanged: if (!connected && root.transport === connection) root.close()
            onError: if (!connected && root.transport === connection) root.close()
            parser: SplitParser {
                onRead: line => {
                    if (root.transport !== connection)
                        return;
                    const data = JSON.parse(line);
                    if (data.error) {
                        root.loadError = data.error;
                        const snapshots = Object.assign({}, root.snapshots);
                        delete snapshots[root.title];
                        root.snapshots = snapshots;
                        return;
                    }
                    if (data.items) {
                        const selectedKey = root.results[root.selectedIndex]?.key;
                        const items = data.items.map((item, index) =>
                            Object.assign(item, { index, searchName: item.name.toLowerCase() }));
                        const byKey = new Map(items.map(item => [item.key, item]));
                        const previews = new Map(items.filter(item => item.thumbnail)
                            .map(item => [item.key, item.thumbnail]));
                        root.snapshots = Object.assign({}, root.snapshots, {
                            [root.title]: { output: root.output, items, byKey, previews }
                        });
                        const retained = root.results.findIndex(item => item.key === selectedKey);
                        if (retained >= 0)
                            root.selectedIndex = retained;
                        root.backendReady = true;
                        const queued = byKey.get(root.queuedKey);
                        root.queuedKey = "";
                        if (queued) {
                            root.send(queued.index, false);
                            root.close();
                        }
                        return;
                    }
                    const snapshot = root.snapshot;
                    const item = snapshot?.items[data.index];
                    if (item && data.thumbnail) {
                        snapshot.previews.set(item.key, data.thumbnail);
                        ++root.previewRevision;
                    }
                }
            }
        }
    }

    property int previewRevision: 0
    function previewFor(key: string): string {
        const revision = previewRevision;
        return snapshot?.previews.get(key) ?? "";
    }

    Spotlight.SpotlightPopup {
        id: panel
        theme: root.theme
        preferredWidth: root.metrics.wallpaperWidth ?? 0
        opened: root.opened && root.themeReady
        WlrLayershell.namespace: "wallpaper-picker"
        onDismissed: root.close()
        contentLayout: layout
        polishLayoutOnOpen: false
        naturalContentHeight: headerRow.implicitHeight + footerRow.implicitHeight
            + 2 * (root.metrics.separatorThickness ?? 0) + gridBody.implicitHeight + 2 * gridBody.inset

        ColumnLayout {
            id: layout
            anchors.fill: parent
            spacing: 0

            Spotlight.SpotlightHeader {
                id: headerRow
                theme: root.theme
                Spotlight.SpotlightSearchField {
                    id: search
                    theme: root.theme
                    placeholderText: root.title === "Wallpaper" ? "Search wallpapers…" : root.title
                    Keys.onLeftPressed: event => {
                        if (text.length && cursorPosition > 0) event.accepted = false;
                        else root.moveSelection(-1);
                    }
                    Keys.onRightPressed: event => {
                        if (text.length && cursorPosition < text.length) event.accepted = false;
                        else root.moveSelection(1);
                    }
                    Keys.onUpPressed: root.moveRow(-1)
                    Keys.onDownPressed: root.moveRow(1)
                    Keys.onEscapePressed: root.close()
                    onAccepted: root.applySelection(root.selectedIndex)
                }
            }

            Spotlight.SpotlightSeparator { theme: root.theme }

            Item {
                id: gridBody
                readonly property int inset: root.metrics.listPadding ?? 0
                readonly property int gap: root.metrics.gridGap ?? 0
                readonly property int rows: !root.snapshot && !root.loadError ? 1
                    : Math.min(root.metrics.gridMaxRows ?? 0, Math.ceil(root.results.length / grid.columns))
                Layout.fillWidth: true
                Layout.margins: inset
                Layout.fillHeight: true
                Layout.minimumHeight: 0
                Layout.preferredHeight: implicitHeight
                implicitHeight: rows ? rows * grid.cellHeight - gap : (root.metrics.itemHeight ?? 0)

                FontMetrics {
                    id: filenameMetrics
                    font.family: root.theme.fontFamily ?? Qt.application.font.family
                    font.weight: Font.Normal
                    font.pixelSize: root.metrics.wallpaperFontSize ?? 1
                }

                GridView {
                    id: grid
                    anchors.top: parent.top
                    anchors.bottom: parent.bottom
                    x: Math.floor(leftover / 2)
                    width: cellWidth * columns
                    readonly property int availableWidth: Math.max(0, panel.card.width - 2 * gridBody.inset + gridBody.gap)
                    readonly property int leftover: availableWidth - cellWidth * columns
                    readonly property int columns: Math.max(1, Math.min(root.metrics.gridColumns ?? 1,
                        Math.floor(availableWidth / ((root.metrics.gridMinimumTileWidth ?? 1) + parent.gap))))
                    cellWidth: Math.floor(availableWidth / columns)
                    cellHeight: Math.round((cellWidth - parent.gap) * 9 / 16)
                        + Math.ceil(filenameMetrics.height) + (root.metrics.itemPaddingY ?? 0) + parent.gap
                    model: viewRows
                    currentIndex: -1
                    keyNavigationEnabled: false
                    boundsBehavior: Flickable.StopAtBounds
                    reuseItems: true
                    clip: true

                    delegate: Spotlight.SpotlightGridItem {
                        id: tile
                        required property int index
                        required property string entryKey
                        readonly property string previewPath: root.previewFor(entryKey)
                        readonly property string previewRequest: root.backendReady && !previewPath ? entryKey : ""
                        onPreviewRequestChanged: if (previewRequest) root.requestPreview(previewRequest)
                        Component.onCompleted: if (previewRequest) root.requestPreview(previewRequest)
                        theme: root.theme
                        width: grid.cellWidth - grid.parent.gap
                        height: grid.cellHeight - grid.parent.gap
                        name: root.snapshot?.byKey.get(entryKey)?.name ?? ""
                        thumbnail: previewPath
                            ? "file://" + previewPath.split("/").map(encodeURIComponent).join("/") : ""
                        selected: index === root.selectedIndex

                        HoverHandler {
                            cursorShape: Qt.PointingHandCursor
                            onPointChanged: if (hovered && panel.pointerMoved(point.scenePosition)) root.selectedIndex = tile.index
                        }
                        TapHandler { onTapped: root.applySelection(tile.index) }
                    }
                }

                Spotlight.SpotlightLabel {
                    anchors.centerIn: parent
                    visible: !root.results.length
                    theme: root.theme
                    secondary: true
                    text: root.loadError || (!root.snapshot ? "Loading wallpapers…" : root.query ? "No matching wallpapers" : "No wallpapers found")
                }
            }

            Spotlight.SpotlightSeparator { theme: root.theme }

            Spotlight.SpotlightFooter {
                id: footerRow
                theme: root.theme
                shortcuts: [{ keys: ["←", "↑", "↓", "→"], label: "Navigate" }, { keys: ["Esc"], label: "Close" }]
                Spotlight.SpotlightAction {
                    theme: root.theme
                    text: "Apply"
                    enabled: root.results.length > 0
                    onClicked: root.applySelection(root.selectedIndex)
                }
            }
        }
    }
}
