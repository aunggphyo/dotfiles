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
    readonly property bool sessionHost: Quickshell.env("ARCH_MENUS_PRELOAD") === "1"
    readonly property var theme: popupTheme.values
    readonly property var metrics: theme.spotlight || ({})
    property string kind: ""
    property bool opened: false
    readonly property bool emoji: kind === "emoji"
    readonly property bool clipboard: kind === "clipboard"
    readonly property bool shortcuts: kind === "shortcuts"
    readonly property bool monitors: kind === "monitors"
    readonly property bool showCategories: emoji && !query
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
    property bool categoryChosen: false
    property bool listPrepared: false
    property bool emojiPrepared: false
    property var snapshots: ({})
    readonly property var snapshot: snapshots[kind]
    readonly property bool loaded: !!snapshot
    readonly property var rows: snapshot?.rows ?? []
    property bool backendReady: false
    property bool pending: false
    property var queuedAction: null
    property string clipboardPath: ""
    property int clipboardReserve: -1
    property Socket transport: null
    property int selectedIndex: 0
    readonly property var results: {
        if (!snapshot)
            return [];
        if (emoji && !query)
            return snapshot.groups[category] ?? [];
        if (!query)
            return snapshot.entries;
        const words = query.toLowerCase().split(/\s+/).filter(Boolean);
        const output = [];
        for (let index = 0; index < rows.length; index++) {
            const row = rows[index];
            if (words.length) {
                const searchable = row.searchable;
                if (!words.every(word => searchable.includes(word)))
                    continue;
            }
            output.push(snapshot.entries[index]);
        }
        return output;
    }
    readonly property var selection: results[selectedIndex]
    readonly property bool canApply: !shortcuts && loaded && !pending && (!!selection || (emoji && query.length > 0))
    readonly property string emptyText: !loaded ? "Loading…"
        : query ? "No matches"
        : emoji && category === "Recent" ? "No recently used emojis"
        : clipboard ? "Clipboard history is empty" : "No results"

    readonly property var entriesByKey: snapshot?.byKey ?? new Map()
    readonly property var emptyRow: ({ label: "", detail: "", icon: "", group: "",
        active: false, keys: [], screens: [] })
    readonly property Item activeView: (emoji ? emojiLoader.item?.view : listLoader.item?.view) ?? null
    property var presentedResults: null
    Shared.PopupRows { id: viewRows }

    function resetSelection() {
        selectedIndex = 0;
        activeView?.positionViewAtBeginning();
    }

    onResultsChanged: Qt.callLater(synchronizeResults)
    function synchronizeResults() {
        if (presentedResults === results)
            return;
        presentedResults = results;
        viewRows.reconcile(results.map(entry => entry.key));
        selectedIndex = Math.max(0, Math.min(selectedIndex, results.length - 1));
    }
    onQueryChanged: resetSelection()
    onCategoryChanged: resetSelection()

    function move(step: int, vertical: bool) {
        if (!results.length)
            return;
        const view = activeView;
        if (!view)
            return;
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
        if (pending || !transport)
            return;
        if (!backendReady || !transport.connected) {
            if (action === "apply" || action === "copy-text")
                queuedAction = { action, key: item?.key, text: query };
            return;
        }
        sendAction(action, item?.index, query);
    }

    function sendAction(action: string, index: var, text: string) {
        pending = true;
        transport.write(JSON.stringify({ action, index, text: action === "copy-text" ? text : undefined }) + "\n");
        transport.flush();
        if (action === "apply" || action === "copy-text") {
            opened = false;
            if (!sessionHost) idleUnload.restart();
        }
    }

    function apply() {
        if (canApply)
            request(selection ? "apply" : "copy-text", selection);
    }

    function buildSnapshot(rows, serial, previous, isEmoji: bool) {
        const entries = [];
        const groups = Object.create(null);
        const occurrences = new Map();
        const previousByKey = previous?.byKey;
        for (let index = 0; index < rows.length; index++) {
            let row = rows[index];
            const base = row.key || JSON.stringify([row.label, row.detail, row.group, row.keys]);
            const ordinal = occurrences.get(base) ?? 0;
            occurrences.set(base, ordinal + 1);
            const key = JSON.stringify([base, ordinal]);
            const old = previousByKey?.get(key);
            if (old && old.row.active === row.active && old.row.detail === row.detail &&
                    old.row.label === row.label && old.row.icon === row.icon &&
                    old.row.group === row.group && old.row.management === row.management &&
                    JSON.stringify(old.row.keys) === JSON.stringify(row.keys) &&
                    JSON.stringify(old.row.screens) === JSON.stringify(row.screens)) {
                row = rows[index] = old.row;
            } else {
                row.searchable = [row.label, row.detail, row.group, row.keys.join("+"), row.keys.join(" ")]
                    .join(" ").toLowerCase();
            }
            const entry = old && old.row === row && old.index === index ? old : { row, index, key };
            entries.push(entry);
            if (isEmoji) {
                if (!groups[row.group])
                    groups[row.group] = [];
                groups[row.group].push(entry);
                if (row.active) {
                    if (!groups.Recent)
                        groups.Recent = [];
                    groups.Recent.push(entry);
                }
            }
        }
        return { rows, serial, entries, groups, byKey: new Map(entries.map(entry => [entry.key, entry])) };
    }

    property bool refreshQueued: false
    function updateRecent(text: string) {
        const cached = snapshots.emoji;
        if (!cached)
            return;
        const counts = new Map();
        for (const line of text.split("\n")) {
            const [glyph, count] = line.split("\t");
            if (glyph && Number(count) > 0)
                counts.set(glyph, Number(count));
        }
        const recent = cached.entries.filter(entry => counts.has(entry.row.label));
        recent.sort((a, b) => counts.get(b.row.label) - counts.get(a.row.label));
        const previous = cached.groups.Recent ?? [];
        if (recent.length === previous.length && recent.every((entry, i) => entry === previous[i]))
            return;
        const groups = Object.assign({}, cached.groups, { Recent: recent });
        snapshots = Object.assign({}, snapshots, { emoji: Object.assign({}, cached, { groups, serial: "" }) });
    }

    function invalidateHistory(menu: string) {
        const old = snapshots[menu];
        if (old && menu === "emoji") {
            // Keep the catalog but hide recent records as soon as storage changes.
            const groups = Object.assign({}, old.groups, { Recent: [] });
            snapshots = Object.assign({}, snapshots, { emoji: Object.assign({}, old, { groups, serial: "" }) });
            emojiUsage.reload();
        } else if (old && menu === "clipboard") {
            clipboardReserve = opened && clipboard
                ? Math.min(results.length, metrics.maxListRows ?? 1) : -1;
            const remaining = Object.assign({}, snapshots);
            delete remaining.clipboard;
            snapshots = remaining;
        }
        if (!opened || kind !== menu)
            return;
        if (!backendReady || pending) {
            refreshQueued = true;
        } else {
            request("refresh", null);
        }
    }

    function close() {
        opened = false;
        queuedAction = null;
        const previous = transport;
        transport = null;
        if (previous) {
            previous.connected = false;
            previous.destroy();
        }
        if (!sessionHost) idleUnload.restart();
    }

    function toggle(menu: string, path: string): bool {
        const toggledOff = opened && kind === menu;
        close();
        if (toggledOff)
            return false;

        idleUnload.stop();
        backendReady = false;
        pending = false;
        refreshQueued = false;
        // Cache only clipboard snapshots backed by a known, watched store.
        if (menu === "clipboard" && !clipboardPath)
            invalidateHistory(menu);
        clipboardReserve = -1;
        categoryChosen = false;
        if (menu === "emoji")
            emojiPrepared = true;
        else
            listPrepared = true;
        kind = menu;
        category = emoji && snapshot?.groups.Recent?.length ? "Recent" : categories[1].label;
        search.clear();
        resetSelection();
        synchronizeResults();
        transport = client.createObject(root, { path });
        transport.connected = true;
        opened = true;
        search.forceActiveFocus();
        return true;
    }

    FileView {
        // Watch metadata only. The database contents stay with Cliphist.
        path: root.clipboardPath
        preload: false
        watchChanges: true
        onFileChanged: root.invalidateHistory("clipboard")
    }

    FileView {
        id: emojiUsage
        path: (Quickshell.env("XDG_STATE_HOME") || Quickshell.env("HOME") + "/.local/state") + "/rofi-emoji/usage"
        preload: false
        printErrors: false
        watchChanges: true
        onFileChanged: root.invalidateHistory("emoji")
        onLoaded: root.updateRecent(text())
    }

    Component.onCompleted: {
        const path = Quickshell.env("ARCH_SPOTLIGHT_SOCKET");
        if (path)
            toggle(Quickshell.env("ARCH_SPOTLIGHT_MENU"), path);
        else if (!sessionHost)
            idleUnload.start();
    }

    Timer { id: idleUnload; interval: 60000; onTriggered: if (!root.sessionHost) Qt.quit() }

    // These views share one Qt process and one theme watcher. Their backend
    // work and rendering remain independent of the host's visibility.
    Instantiator {
        model: root.sessionHost ? [
            "../web_search/shell.qml",
            "../workspace_layout/shell.qml",
            "../battery_menu/shell.qml",
            "../../waybar/calendar/shell.qml",
            "../shared/Connectivity.qml",
            "../wallpaper_picker/shell.qml"
        ] : []
        delegate: Loader {
            required property string modelData
            asynchronous: true
            // Use an absolute file URL for sibling shell configurations.
            Component.onCompleted: {
                const directory = Quickshell.shellDir.split("/").map(encodeURIComponent).join("/");
                setSource("file://" + directory + "/" + modelData, { sessionTheme: popupTheme });
            }
        }
    }

    Process {
        running: root.sessionHost
        command: [Quickshell.env("HOME") + "/.local/bin/arch", "__emoji-catalog"]
        stdout: StdioCollector {
            onStreamFinished: {
                if (!text || root.snapshots.emoji || (root.emoji && root.opened))
                    return;
                const snapshot = root.buildSnapshot(JSON.parse(text), text, null, true);
                root.snapshots = Object.assign({}, root.snapshots, { emoji: snapshot });
                root.emojiPrepared = true;
                emojiUsage.reload();
            }
        }
    }

    Shared.PopupCommand {
        name: "spotlightMenus"
        receive: args => {
            if (args[0] === "refresh") {
                root.invalidateHistory(args[1]);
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
                    root.backendReady = true;
                    root.pending = false;
                    if (root.snapshot?.serial === line && !root.refreshQueued && !root.queuedAction) {
                        Shared.PopupMotion.trace(root.kind, "model-ready");
                        return;
                    }
                    if (root.refreshQueued) {
                        root.refreshQueued = false;
                        root.request("refresh", null);
                        return;
                    }
                    const old = root.snapshot;
                    const wasLoaded = !!old;
                    const focusedKey = root.selection?.key;
                    let data = JSON.parse(line);
                    if (!Array.isArray(data)) {
                        if (root.clipboard)
                            root.clipboardPath = data.watchPath ?? "";
                        data = data.rows;
                    }
                    if (old?.serial !== line) {
                        const next = root.buildSnapshot(data, line, old, root.emoji);
                        root.snapshots = Object.assign({}, root.snapshots, { [root.kind]: next });
                        if (!wasLoaded && root.emoji && !root.categoryChosen && !root.query &&
                                next.groups.Recent?.length)
                            root.category = "Recent";
                        const retained = root.results.findIndex(entry => entry.key === focusedKey);
                        if (retained >= 0)
                            root.selectedIndex = retained;
                    }
                    Shared.PopupMotion.trace(root.kind, "model-ready");
                    if (root.queuedAction) {
                        const queued = root.queuedAction;
                        root.queuedAction = null;
                        const entry = root.snapshot.byKey.get(queued.key);
                        if (entry || queued.action === "copy-text")
                            root.sendAction(queued.action, entry?.index, queued.text);
                    }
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
        font.weight: Font.DemiBold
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
        contentLayout: layout
        polishLayoutOnOpen: false
        // The body sizes are model metrics, independent of view allocation.
        naturalContentHeight: (root.metrics.headerHeight ?? 0) + (root.metrics.footerHeight ?? 0)
            + (root.metrics.separatorThickness ?? 0) * (root.showCategories ? 3 : 2)
            + (root.showCategories ? categoriesBar.implicitHeight : 0) + body.implicitHeight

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
                visible: root.showCategories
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
                                    root.categoryChosen = true;
                                    root.category = text;
                                    search.forceActiveFocus();
                                }
                            }
                        }
                    }
                }
            }
            Spotlight.SpotlightSeparator {
                visible: root.showCategories
                theme: root.theme
            }

            Item {
                id: body
                clip: true
                Layout.fillWidth: true
                Layout.fillHeight: true
                Layout.minimumHeight: 0
                Layout.preferredHeight: implicitHeight
                implicitHeight: (root.emoji ? emojiLoader.item : listLoader.item)?.implicitHeight
                    ?? (root.metrics.itemHeight ?? 0)

                Loader {
                    id: listLoader
                    anchors.fill: parent
                    active: root.listPrepared
                    visible: !root.emoji
                    sourceComponent: listContent
                }
                Loader {
                    id: emojiLoader
                    anchors.fill: parent
                    active: root.emojiPrepared
                    visible: root.emoji
                    sourceComponent: emojiContent
                }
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
            readonly property int visibleRows: root.loaded
                ? Math.min(root.results.length, root.metrics.maxListRows ?? 1)
                : root.clipboard ? Math.max(1, root.clipboardReserve) : (root.metrics.maxListRows ?? 1)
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
                model: root.emoji ? null : viewRows

                delegate: Column {
                    id: entry
                    required property int index
                    required property string entryKey
                    readonly property var row: root.entriesByKey.get(entryKey)?.row ?? root.emptyRow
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
                            onClicked: root.request("delete", root.entriesByKey.get(entry.entryKey))
                        }

                        HoverHandler {
                            cursorShape: root.shortcuts ? Qt.ArrowCursor : Qt.PointingHandCursor
                            onPointChanged: if (hovered && popup.pointerMoved(point.scenePosition)) root.selectedIndex = entry.index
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
            readonly property bool reserving: !root.loaded && !root.query && root.category !== "Recent"
            readonly property int visibleRows: reserving ? (root.metrics.emojiMaxRows ?? 1)
                : Math.min(root.metrics.emojiMaxRows ?? 1, Math.ceil(root.results.length / grid.columns))
            readonly property int headingHeight: !root.query && (root.results.length > 0 || reserving)
                ? (root.metrics.sectionHeight ?? 0) : 0
            implicitHeight: 2 * inset + (visibleRows
                ? headingHeight + grid.cellHeight * visibleRows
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
                readonly property int available: Math.max(0, popup.card.width - 2 * emojiArea.inset)
                readonly property int columns: Math.max(1, Math.min(root.metrics.emojiColumns ?? 1,
                    Math.floor(available / (root.metrics.emojiCellMinimum ?? 1))))
                cellWidth: Math.floor(available / columns)
                cellHeight: Math.min(cellWidth, root.metrics.emojiCellMaximum ?? 0)
                reuseItems: true
                clip: true
                keyNavigationEnabled: false
                currentIndex: -1
                boundsBehavior: Flickable.StopAtBounds
                model: root.emoji ? viewRows : null

                delegate: Item {
                    id: cell
                    required property string entryKey
                    required property int index
                    width: grid.cellWidth
                    height: grid.cellHeight
                    Rectangle {
                        anchors.centerIn: parent
                        width: Math.max(0, cell.height - (root.metrics.itemSpacing ?? 0))
                        height: width
                        radius: root.metrics.itemRadius ?? 0
                        color: cell.index === root.selectedIndex ? (root.theme.hover ?? "transparent") : "transparent"
                        Behavior on color { ColorAnimation { duration: Shared.PopupMotion.duration("selection"); easing.type: Easing.OutCubic } }
                        Text {
                            anchors.centerIn: parent
                            font.family: "Noto Color Emoji"
                            font.weight: Font.Normal
                            font.pixelSize: root.metrics.emojiGlyphSize ?? 1
                            renderType: Text.NativeRendering
                            textFormat: Text.PlainText
                            text: root.entriesByKey.get(cell.entryKey)?.row.label ?? ""
                        }
                        HoverHandler {
                            cursorShape: Qt.PointingHandCursor
                            onPointChanged: if (hovered && popup.pointerMoved(point.scenePosition)) root.selectedIndex = cell.index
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
