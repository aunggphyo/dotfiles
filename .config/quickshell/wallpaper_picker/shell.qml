pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts
import Quickshell
import Quickshell.Io
import Quickshell.Wayland
import "." as Spotlight

ShellRoot {
    id: root
    Spotlight.PopupTheme { id: popupTheme }
    readonly property var theme: popupTheme.values
    readonly property var metrics: theme.spotlight || ({})
    readonly property bool themeReady: popupTheme.ready
    readonly property Item card: panel.card
    readonly property string title: Quickshell.env("ARCH_WALLPAPER_TITLE")
    property bool opened: true
    property bool loaded: false
    property bool submitting: false
    property var wallpapers: []
    property var previews: []
    property int selectedIndex: 0
    readonly property var results: {
        const words = search.text.toLowerCase().trim().split(/\s+/).filter(Boolean);
        return words.length ? wallpapers.filter(item => words.every(word => item.name.toLowerCase().includes(word))) : wallpapers;
    }

    function close() {
        if (submitting)
            return;
        opened = false;
        if (!panel.visible) Qt.quit();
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

    function applySelection(index: int) {
        const wallpaper = results[index];
        if (wallpaper && !submitting) {
            submitting = true;
            resultFile.setText(String(wallpaper.index));
        }
    }

    onResultsChanged: {
        selectedIndex = 0;
        if (grid)
            grid.positionViewAtBeginning();
    }

    IpcHandler {
        target: "wallpaper"
        function close(): void { root.close(); }
    }

    Timer {
        // The IPC handler is registered once the event loop starts.
        running: true
        interval: 0
        onTriggered: if (resultFile.path.length) resultFile.setText("ready")
    }

    FileView {
        id: resultFile
        path: Quickshell.env("ARCH_WALLPAPER_RESULT")
        preload: false
        atomicWrites: true
        onSaved: {
            if (root.submitting) {
                root.submitting = false;
                root.close();
            }
        }
        onSaveFailed: Qt.exit(1)
    }

    FileView {
        path: Quickshell.env("ARCH_WALLPAPER_MODEL")
        blockLoading: false
        watchChanges: true
        onFileChanged: reload()
        onLoaded: {
            const data = text();
            if (data.length) {
                const items = JSON.parse(data);
                root.previews = items.map(item => item.thumbnail);
                if (!root.loaded) {
                    root.wallpapers = items;
                    root.loaded = true;
                }
            }
        }
    }

    Spotlight.SpotlightPopup {
        id: panel
        theme: root.theme
        preferredWidth: root.metrics.wallpaperWidth ?? 0
        opened: root.opened && root.themeReady
        WlrLayershell.namespace: "wallpaper-picker"
        onDismissed: root.close()
        onExited: if (!root.opened) Qt.quit()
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
                readonly property int rows: !root.loaded ? (root.metrics.gridMaxRows ?? 0)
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
                    model: root.results
                    currentIndex: -1
                    keyNavigationEnabled: false
                    boundsBehavior: Flickable.StopAtBounds
                    reuseItems: true
                    clip: true

                    delegate: Spotlight.SpotlightGridItem {
                        id: tile
                        required property int index
                        required property var modelData
                        theme: root.theme
                        width: grid.cellWidth - grid.parent.gap
                        height: grid.cellHeight - grid.parent.gap
                        name: modelData.name
                        thumbnail: root.previews[modelData.index]
                            ? "file://" + root.previews[modelData.index].split("/").map(encodeURIComponent).join("/") : ""
                        selected: index === root.selectedIndex

                        HoverHandler {
                            cursorShape: Qt.PointingHandCursor
                            onHoveredChanged: if (hovered) root.selectedIndex = tile.index
                        }
                        TapHandler { onTapped: root.applySelection(tile.index) }
                    }
                }

                Spotlight.SpotlightLabel {
                    anchors.centerIn: parent
                    visible: !root.results.length
                    theme: root.theme
                    secondary: true
                    text: !root.loaded ? "Loading wallpapers…" : search.text.trim() ? "No matching wallpapers" : "No wallpapers found"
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
