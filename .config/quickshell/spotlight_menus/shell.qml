pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import Quickshell
import Quickshell.Io
import Quickshell.Wayland
import "." as Spotlight
import "motion" as Shared

ShellRoot {
    id: root
    Spotlight.PopupTheme { id: popupTheme }
    readonly property var theme: popupTheme.values
    readonly property var metrics: theme.spotlight || ({})
    property string kind: ""
    property bool opened: false
    readonly property bool emoji: kind === "emoji"
    readonly property bool clipboard: kind === "clipboard"
    readonly property bool shortcuts: kind === "shortcuts"
    readonly property bool monitors: kind === "monitors"
    readonly property string placeholder: ({
        emoji: "Search emojis…",
        clipboard: "Search clipboard history…",
        effects: "Search wallpaper effects…",
        shortcuts: "Search keyboard shortcuts…",
        monitors: "Search monitor layouts…"
    })[kind] ?? ""
    readonly property var categories: [
        { label: "Recent", icon: "clock" },
        { label: "Smileys & emotion", icon: "smile" },
        { label: "People & body", icon: "heart-pulse" },
        { label: "Animals & nature", icon: "leaf" },
        { label: "Food & drink", icon: "cup" },
        { label: "Travel & places", icon: "map-pin" },
        { label: "Activities", icon: "gamepad" },
        { label: "Objects", icon: "folder-open" },
        { label: "Symbols", icon: "circle-dot" },
        { label: "Flags", icon: "flag" }
    ]
    readonly property string query: search.text.trim()
    property string category: categories[1].label
    property bool loaded: false
    property bool pending: false
    property var rows: []
    property Socket transport: null
    property int selectedIndex: 0
    readonly property var results: {
        const words = query.toLowerCase().split(/\s+/).filter(Boolean);
        const output = [];
        for (let index = 0; index < rows.length; index++) {
            const row = rows[index];
            if (words.length) {
                const searchable = row.searchable;
                if (!words.every(word => searchable.includes(word)))
                    continue;
            } else if (emoji && (category === "Recent" ? !row.active : row.group !== category)) {
                continue;
            }
            output.push({ row, index });
        }
        return output;
    }
    readonly property var selection: results[selectedIndex]
    readonly property bool canApply: !shortcuts && loaded && !pending && (!!selection || (emoji && query.length > 0))
    readonly property string emptyText: !loaded ? "Loading…"
        : query ? "No matches"
        : emoji && category === "Recent" ? "No recently used emojis"
        : clipboard ? "Clipboard history is empty" : "No results"

    onResultsChanged: {
        selectedIndex = 0;
        content.item?.view.positionViewAtBeginning();
    }

    function move(step: int, vertical: bool) {
        if (!results.length)
            return;
        const view = content.item.view;
        if (emoji && vertical) {
            const columns = view.columns;
            const rowCount = Math.ceil(results.length / columns);
            if (rowCount < 2)
                return;
            const newRow = (Math.floor(selectedIndex / columns) + step + rowCount) % rowCount;
            selectedIndex = Math.min(newRow * columns + selectedIndex % columns, results.length - 1);
        } else {
            selectedIndex = (selectedIndex + step + results.length) % results.length;
        }
        view.positionViewAtIndex(selectedIndex, ListView.Contain);
    }

    function request(action: string, item: var) {
        if (pending || !transport?.connected)
            return;
        pending = true;
        transport.write(JSON.stringify({ action, index: item?.index, text: action === "copy-text" ? query : undefined }) + "\n");
        transport.flush();
        if (action === "apply" || action === "copy-text") {
            opened = false;
            idleUnload.restart();
        }
    }

    function apply() {
        if (canApply)
            request(selection ? "apply" : "copy-text", selection);
    }

    property bool refreshQueued: false
    function refreshHistory(menu: string) {
        if (!opened || kind !== menu)
            return;
        refreshQueued = pending;
        if (!pending)
            request("refresh", null);
    }

    function close() {
        opened = false;
        const previous = transport;
        transport = null;
        if (previous) {
            previous.connected = false;
            previous.destroy();
        }
        if (!popup.visible)
            rows = [];
        idleUnload.restart();
    }

    function toggle(menu: string, path: string): bool {
        const toggledOff = opened && kind === menu;
        close();
        if (toggledOff)
            return false;

        idleUnload.stop();
        loaded = false;
        pending = false;
        refreshQueued = false;
        rows = [];
        category = categories[1].label;
        kind = menu;
        search.clear();
        selectedIndex = 0;
        transport = client.createObject(root, { path });
        transport.connected = true;
        opened = true;
        search.forceActiveFocus();
        return true;
    }

    Component.onCompleted: {
        const path = Quickshell.env("ARCH_SPOTLIGHT_SOCKET");
        if (path)
            toggle(Quickshell.env("ARCH_SPOTLIGHT_MENU"), path);
        else
            idleUnload.start();
    }

    Timer { id: idleUnload; interval: 60000; onTriggered: Qt.quit() }

    Shared.PopupCommand {
        name: "spotlightMenus"
        receive: args => {
            if (args[0] === "refresh") {
                root.refreshHistory(args[1]);
                return true;
            }
            return root.toggle(...args);
        }
    }

    IpcHandler {
        target: "spotlightMenus"
        function close(): void { root.close(); }
        function toggle(menu: string, path: string): bool { return root.toggle(menu, path); }
    }

    Component {
        id: client
        Socket {
            id: connection
            onConnectedChanged: {
                if (!connected && root.transport === connection)
                    root.close();
            }
            onError: {
                if (!connected && root.transport === connection)
                    root.close();
            }
            parser: SplitParser {
                onRead: line => {
                    if (root.transport !== connection)
                        return;
                    const wasLoaded = root.loaded;
                    const oldIndex = root.selectedIndex;
                    root.rows = JSON.parse(line).map(row => {
                        row.searchable = [row.label, row.detail, row.group, row.keys.join("+"), row.keys.join(" ")]
                            .join(" ").toLowerCase();
                        return row;
                    });
                    if (!wasLoaded && root.emoji && root.rows.some(row => row.active))
                        root.category = "Recent";
                    root.loaded = true;
                    Shared.PopupMotion.trace(root.kind, "model-ready");
                    if (wasLoaded) {
                        root.selectedIndex = Math.max(0, Math.min(oldIndex, root.results.length - 1));
                        if (root.results.length)
                            content.item?.view.positionViewAtIndex(root.selectedIndex, ListView.Contain);
                    }
                    root.pending = false;
                    if (root.refreshQueued)
                        root.refreshHistory(root.kind);
                }
            }
        }
    }

    component MenuIcon: Spotlight.SpotlightIcon {
        id: icon
        source: ["smile", "cup", "gamepad", "flag", "scan-line", "layers", "circle-half", "paintbrush", "focus"].includes(text)
            ? Qt.resolvedUrl("icons/" + text + ".svg")
            : iconName ? "file://" + configHome + "/arch/icons/lucide/" + iconName + ".svg" : ""
        color: root.theme.muted ?? "transparent"
    }

    component IconButton: Button {
        id: button
        required property string glyph
        property bool active: false
        implicitWidth: root.metrics.headerActionSize ?? 0
        implicitHeight: implicitWidth
        focusPolicy: Qt.NoFocus
        padding: 0
        Accessible.name: text
        ToolTip.visible: hovered
        ToolTip.text: text
        ToolTip.delay: 500

        background: Rectangle {
            radius: root.metrics.itemRadius ?? 0
            color: button.active || button.hovered ? (root.theme.hover ?? "transparent") : "transparent"
            Behavior on color {
                enabled: !button.down
                ColorAnimation { duration: Shared.PopupMotion.duration(button.active ? "active" : "hover") }
            }
        }
        contentItem: MenuIcon {
            text: button.glyph
            color: !button.enabled || !(button.active || button.hovered)
                ? (root.theme.muted ?? "transparent") : (root.theme.hoverText ?? "transparent")
            font.pixelSize: root.metrics.headerActionIconSize ?? 1
        }
    }

    component Heading: Spotlight.SpotlightLabel {
        theme: root.theme
        secondary: true
        leftPadding: root.metrics.itemPaddingX ?? 0
        verticalAlignment: Text.AlignVCenter
        height: root.metrics.sectionHeight ?? 0
    }

    Spotlight.SpotlightPopup {
        id: popup
        theme: root.theme
        opened: root.opened && popupTheme.ready
        WlrLayershell.namespace: "arch-spotlight-menus"
        onDismissed: root.close()
        onExited: if (!root.opened && !root.transport) root.rows = []
        contentLayout: layout

        ColumnLayout {
            id: layout
            anchors.fill: parent
            spacing: 0

            Spotlight.SpotlightHeader {
                theme: root.theme

                Spotlight.SpotlightSearchField {
                    id: search
                    theme: root.theme
                    placeholderText: root.placeholder
                    onAccepted: root.apply()
                    Keys.onEscapePressed: root.close()
                    Keys.onUpPressed: root.move(-1, true)
                    Keys.onDownPressed: root.move(1, true)
                    Keys.onLeftPressed: event => {
                        if (root.emoji && (!text.length || cursorPosition === 0))
                            root.move(-1, false);
                        else
                            event.accepted = false;
                    }
                    Keys.onRightPressed: event => {
                        if (root.emoji && (!text.length || cursorPosition === text.length))
                            root.move(1, false);
                        else
                            event.accepted = false;
                    }
                    Keys.onDeletePressed: event => {
                        if (root.clipboard && !root.pending &&
                            (event.modifiers & (Qt.ControlModifier | Qt.AltModifier))) {
                            if (event.modifiers & Qt.AltModifier)
                                root.request("clear", null);
                            else if (root.selection)
                                root.request("delete", root.selection);
                        } else {
                            event.accepted = false;
                        }
                    }
                }

                IconButton {
                    visible: root.clipboard
                    enabled: root.rows.length > 0 && !root.pending
                    glyph: "trash"
                    text: "Clear history"
                    onClicked: root.request("clear", null)
                }
            }

            Spotlight.SpotlightSeparator { theme: root.theme }

            Item {
                id: categoriesBar
                visible: root.emoji && !root.query
                Layout.fillWidth: true
                implicitHeight: root.metrics.emojiCategoryHeight ?? 0
                Layout.minimumHeight: implicitHeight
                Layout.maximumHeight: implicitHeight

                RowLayout {
                    anchors.fill: parent
                    anchors.leftMargin: root.metrics.headerInset ?? 0
                    anchors.rightMargin: anchors.leftMargin
                    spacing: root.metrics.itemSpacing ?? 0
                    Repeater {
                        model: root.categories
                        delegate: Item {
                            id: categorySlot
                            required property var modelData
                            Layout.fillWidth: true
                            Layout.fillHeight: true
                            IconButton {
                                anchors.centerIn: parent
                                width: Math.min(parent.width, root.metrics.emojiCategoryHeight ?? 0)
                                text: categorySlot.modelData.label
                                glyph: categorySlot.modelData.icon
                                active: text === root.category
                                onClicked: {
                                    root.category = text;
                                    search.forceActiveFocus();
                                }
                            }
                        }
                    }
                }
            }
            Spotlight.SpotlightSeparator {
                visible: categoriesBar.visible
                theme: root.theme
            }

            Loader {
                id: content
                clip: true
                Layout.fillWidth: true
                Layout.fillHeight: true
                Layout.minimumHeight: 0
                Layout.preferredHeight: item?.implicitHeight ?? 0
                sourceComponent: root.emoji ? emojiContent : listContent
            }

            Spotlight.SpotlightSeparator { theme: root.theme }

            Spotlight.SpotlightFooter {
                theme: root.theme
                shortcuts: [
                    { keys: root.emoji ? ["←", "↑", "↓", "→"] : ["↑", "↓"], label: "Navigate" },
                    { keys: ["Esc"], label: "Close" }
                ]
                Spotlight.SpotlightAction {
                    theme: root.theme
                    visible: !root.shortcuts
                    enabled: root.canApply
                    text: root.emoji ? "Copy" : root.clipboard ? "Paste"
                        : root.selection?.row.management ? "Open" : "Apply"
                    onClicked: root.apply()
                }
            }
        }
    }

    Component {
        id: listContent
        Item {
            id: listArea
            readonly property alias view: list
            readonly property int inset: root.metrics.listPadding ?? 0
            readonly property int visibleRows: Math.min(root.results.length, root.metrics.maxListRows ?? 1)
            readonly property int headings: root.results.slice(0, visibleRows).filter(
                (item, index) => item.row.group && item.row.group !== root.results[index - 1]?.row.group).length
            implicitHeight: 2 * inset + (visibleRows
                ? visibleRows * list.rowHeight + (visibleRows - 1) * list.spacing
                    + headings * (root.metrics.sectionHeight ?? 0)
                : list.rowHeight)

            Spotlight.SpotlightList {
                id: list
                anchors.fill: parent
                anchors.margins: listArea.inset
                theme: root.theme
                model: root.results

                delegate: Column {
                    id: entry
                    required property int index
                    required property var modelData
                    readonly property var row: modelData.row
                    readonly property bool picked: index === root.selectedIndex
                    width: ListView.view.width

                    Heading {
                        width: parent.width
                        visible: !!entry.row.group && entry.row.group !== root.results[entry.index - 1]?.row.group
                        text: entry.row.group
                    }
                    Spotlight.SpotlightListItem {
                        id: item
                        width: parent.width
                        height: implicitHeight
                        theme: root.theme
                        selected: entry.picked

                        Item {
                            id: iconSlot
                            visible: !root.shortcuts
                            Layout.preferredWidth: root.monitors ? (root.metrics.monitorIconWidth ?? 0) : size
                            Layout.preferredHeight: size
                            readonly property int size: root.metrics.itemIconSize ?? 1

                            MenuIcon {
                                anchors.centerIn: parent
                                visible: !entry.row.screens.length
                                font.pixelSize: iconSlot.size
                                text: entry.row.icon
                            }
                            Loader {
                                anchors.fill: parent
                                active: entry.row.screens.length > 0
                                sourceComponent: MonitorDiagram {
                                    screens: entry.row.screens
                                    ink: root.theme.muted ?? "transparent"
                                    strokeWidth: root.metrics.separatorThickness ?? 1
                                }
                            }
                        }

                        ColumnLayout {
                            spacing: 0
                            Layout.fillWidth: true
                            Layout.minimumWidth: 0

                            Item {
                                Layout.fillWidth: true
                                implicitHeight: name.implicitHeight
                                Spotlight.SpotlightLabel {
                                    id: name
                                    theme: root.theme
                                    selected: entry.picked
                                    text: entry.row.label
                                    width: Math.max(0, Math.min(implicitWidth, parent.width -
                                        (indicator.visible ? indicator.width + indicator.anchors.leftMargin : 0)))
                                }
                                Rectangle {
                                    id: indicator
                                    visible: entry.row.active
                                    width: root.metrics.activeIndicatorSize ?? 0
                                    height: width
                                    radius: width / 2
                                    anchors.left: name.right
                                    anchors.leftMargin: root.metrics.keyGroupSpacing ?? 0
                                    anchors.verticalCenter: parent.verticalCenter
                                    color: root.theme.success ?? "transparent"
                                }
                            }
                            Spotlight.SpotlightLabel {
                                visible: root.clipboard && !!entry.row.detail
                                theme: root.theme
                                secondary: true
                                text: entry.row.detail
                                Layout.fillWidth: true
                            }
                        }

                        Spotlight.SpotlightLabel {
                            visible: !root.clipboard && !!entry.row.detail
                            theme: root.theme
                            secondary: true
                            text: entry.row.detail
                            Layout.maximumWidth: item.width / 2
                            horizontalAlignment: Text.AlignRight
                        }

                        RowLayout {
                            visible: root.shortcuts
                            spacing: root.metrics.keyGroupSpacing ?? 0
                            Repeater {
                                model: entry.row.keys
                                delegate: Spotlight.SpotlightKeycap {
                                    required property string modelData
                                    theme: root.theme
                                    label: modelData
                                }
                            }
                        }

                        IconButton {
                            id: deleteButton
                            visible: root.clipboard
                            enabled: !root.pending
                            glyph: "trash"
                            text: "Delete entry"
                            onClicked: root.request("delete", entry.modelData)
                        }

                        HoverHandler {
                            cursorShape: root.shortcuts ? Qt.ArrowCursor : Qt.PointingHandCursor
                            onHoveredChanged: if (hovered) root.selectedIndex = entry.index
                        }
                        TapHandler {
                            onTapped: point => {
                                if (deleteButton.visible && deleteButton.contains(deleteButton.mapFromItem(item, point.position)))
                                    return;
                                root.selectedIndex = entry.index;
                                root.apply();
                            }
                        }
                    }
                }
            }

            Spotlight.SpotlightLabel {
                anchors.centerIn: parent
                visible: !root.results.length
                theme: root.theme
                secondary: true
                text: root.emptyText
            }
        }
    }

    Component {
        id: emojiContent
        Item {
            id: emojiArea
            readonly property alias view: grid
            readonly property int inset: root.metrics.listPadding ?? 0
            readonly property int headingHeight: heading.visible ? heading.height : 0
            implicitHeight: 2 * inset + (root.results.length
                ? headingHeight + grid.cellHeight
                    * Math.min(root.metrics.emojiMaxRows ?? 1, Math.ceil(root.results.length / grid.columns))
                : (root.metrics.itemHeight ?? 0))

            Heading {
                id: heading
                x: emojiArea.inset
                y: emojiArea.inset
                width: parent.width - 2 * x
                visible: !root.query && !!root.results.length
                text: root.category
            }

            GridView {
                id: grid
                y: emojiArea.inset + emojiArea.headingHeight
                height: Math.max(0, emojiArea.height - y - emojiArea.inset)
                x: Math.floor((parent.width - width) / 2)
                width: cellWidth * columns
                readonly property int available: Math.max(0, emojiArea.width - 2 * emojiArea.inset)
                readonly property int columns: Math.max(1, Math.min(root.metrics.emojiColumns ?? 1,
                    Math.floor(available / (root.metrics.emojiCellMinimum ?? 1))))
                cellWidth: Math.floor(available / columns)
                cellHeight: Math.min(cellWidth, root.metrics.emojiCellMaximum ?? 0)
                reuseItems: true
                clip: true
                keyNavigationEnabled: false
                currentIndex: -1
                boundsBehavior: Flickable.StopAtBounds
                model: root.results

                delegate: Item {
                    id: cell
                    required property var modelData
                    required property int index
                    width: grid.cellWidth
                    height: grid.cellHeight
                    Rectangle {
                        anchors.centerIn: parent
                        width: Math.max(0, cell.height - (root.metrics.itemSpacing ?? 0))
                        height: width
                        radius: root.metrics.itemRadius ?? 0
                        color: cell.index === root.selectedIndex ? (root.theme.hover ?? "transparent") : "transparent"
                        Behavior on color { ColorAnimation { duration: Shared.PopupMotion.duration("selection") } }
                        Text {
                            anchors.centerIn: parent
                            font.family: "Noto Color Emoji"
                            font.weight: Font.Normal
                            font.pixelSize: root.metrics.emojiGlyphSize ?? 1
                            renderType: Text.NativeRendering
                            textFormat: Text.PlainText
                            text: cell.modelData.row.label
                        }
                        HoverHandler {
                            cursorShape: Qt.PointingHandCursor
                            onHoveredChanged: if (hovered) root.selectedIndex = cell.index
                        }
                        TapHandler {
                            onTapped: {
                                root.selectedIndex = cell.index;
                                root.apply();
                            }
                        }
                    }
                }
            }

            Spotlight.SpotlightLabel {
                anchors.centerIn: parent
                visible: !root.results.length
                theme: root.theme
                secondary: true
                text: root.emptyText
            }
        }
    }
}
