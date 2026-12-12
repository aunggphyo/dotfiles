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
    property var sessionTheme: null
    Spotlight.PopupTheme { id: popupTheme; active: !root.sessionTheme }
    readonly property var theme: (sessionTheme ?? popupTheme).values
    readonly property var metrics: theme.spotlight || ({})
    readonly property var footerTheme: Object.assign({}, theme, {
        spotlight: Object.assign({}, metrics, {
            shortcutSpacing: 10, keyGroupSpacing: 4, keycapRadius: 3,
            keycapHeight: (metrics.footerFontSize ?? 11) + 7
        })
    })
    readonly property string executable: Quickshell.env("ARCH_CLEAN_EXECUTABLE")
        || Quickshell.env("HOME") + "/.local/bin/arch"
    readonly property var tabs: ["History", "Packages", "Build", "Projects", "System"]
    readonly property var categories: [
        [
            ["clipboard", "Clipboard", "clipboard", "Copied text and images"],
            ["emoji", "Emoji", "smile", "Recent emoji and usage counts"],
            ["launcher", "Applications", "list-video", "The launcher keeps no launch history"],
            ["search", "Search", "search", "Arch keeps no search history"],
            ["notifications", "Notifications", "bell", "Notifications stored in memory"],
            ["wallpaper", "Wallpapers", "image", "Arch keeps no selection history"],
            ["ssh", "SSH", "terminal", "Arch keeps no connection history"],
            ["shell", "Shell history", "clock", "Saved commands in the history file"]
        ], [
            ["bun-cache", "Bun", "download", "Package cache"],
            ["npm-cache", "npm", "download", "Download cache"],
            ["pnpm-cache", "pnpm", "download", "Unused store entries"],
            ["yarn-cache", "Yarn", "download", "Package cache"],
            ["go-modules", "Go", "download", "Module cache"],
            ["cargo-old", "Cargo", "server", "Redundant cached versions"],
            ["pacman-old", "Pacman", "server", "Old package versions"],
            ["aur-cache", "AUR", "server", "Package archives built by yay and paru"]
        ], [
            ["go-build", "Go", "zap", "Build cache"],
            ["go-test", "Go", "clock", "Expire cached test results"],
            ["cargo-targets", "Cargo", "terminal", "Generated target directories"],
            ["next-build", "Next.js", "terminal", "Generated build output"],
            ["turbo-build", "Turborepo", "zap", "Build cache"],
            ["vite-build", "Vite", "zap", "Dependency cache"]
        ], [
            ["node-modules", "node_modules", "folder-open", "Installed dependencies across projects"]
        ], [
            ["cache", "Application cache", "server", "Wallpaper previews and weather forecasts"],
            ["thumbnails", "Thumbnails", "image", "Cached PNG thumbnails"]
        ]
    ]
    readonly property var allIds: categories.reduce((ids, tab) => ids.concat(tab.map(item => item[0])), [])
    readonly property var defaultIds: ["clipboard", "emoji", "notifications", "cache"]
    readonly property var historyAndApp: categories[0].map(item => item[0]).concat(["cache"])
    readonly property var projectIds: ["cargo-targets", "next-build", "turbo-build", "vite-build", "node-modules"]
    readonly property int rowHeight: metrics.itemHeight ?? 46
    readonly property int reviewScrollStep: Math.max(30, (metrics.itemHeight ?? 42) - 12)
    readonly property int tabsHeight: 36
    property bool opened: !sessionTheme
    property bool processReady: false
    property bool busy: false
    property bool executing: false
    property bool scanning: true
    property bool duplicates: true
    property bool clearClipboard: false
    property string page: "select"
    property string problem: ""
    property string progress: ""
    property int activeTab: 0
    property int currentRow: -1
    property int hoveredRow: -1
    property int serial: 0
    property int scanId: 0
    property int estimateId: 0
    property int reviewId: 0
    property var rows: ({})
    property var shellAll: null
    property var selected: ({})
    property var reviewIds: []
    property var preview: null
    property var result: null
    property var estimate: null
    readonly property var chosen: allIds.filter(id => selected[id] && metadata(id).status === "ready")
    readonly property bool confirmShell: reviewIds.includes("shell")
    readonly property bool confirmProjects: reviewIds.some(id => projectIds.includes(id))
    readonly property string summary: page === "result" ? "Confirmed reclaimed space" : "Estimated disk space"
    readonly property var summaryValue: page === "result" ? result : page === "review" ? preview : estimate

    Timer { id: idle; interval: 60000; onTriggered: if (!root.sessionTheme) Qt.quit() }

    function metadata(id: string): var {
        return (id === "shell" && !duplicates ? shellAll : rows[id]) ?? { status: "loading" };
    }

    function size(bytes: var): string {
        const units = ["B", "KiB", "MiB", "GiB", "TiB"];
        let unit = 0;
        while (bytes >= 1024 && unit < units.length - 1) {
            bytes /= 1024;
            ++unit;
        }
        return bytes.toFixed(unit ? 2 : 0) + " " + units[unit];
    }

    function detail(record: var, resultPage: bool): string {
        switch (record.status) {
        case "loading": return "Scanning…";
        case "unavailable": return "Unavailable";
        case "failed": return resultPage && record.entries > 0 ? record.entries + " removed" : "Skipped";
        case "empty": return "Empty";
        }
        if (record.bytes > 0 && (resultPage || record.id !== "shell" && record.id !== "emoji"))
            return size(record.bytes);
        if (record.entries !== null && record.entries !== undefined)
            return record.entries + (resultPage ? " removed" : record.entries === 1 ? " item" : " items");
        return resultPage ? (record.bytes === 0 ? "0 B" : "Done") : record.bytes === 0 ? "0 B" : "Size unknown";
    }

    function changeTab(index: int) {
        hoveredRow = -1;
        activeTab = (index + tabs.length) % tabs.length;
        currentRow = -1;
        layout.forceActiveFocus(Qt.TabFocusReason);
        tabLists.itemAt(activeTab)?.positionViewAtBeginning();
        restoreRow();
    }

    function navigable(index: int): bool {
        const item = categories[activeTab][index];
        if (!item || !canSelect(item[0]))
            return false;
        // Offscreen rows may not have a delegate yet.
        const row = tabLists.itemAt(activeTab)?.itemAtIndex(index);
        return !row || (row.enabled && row.visible);
    }

    // Scan results arrive one row at a time. Keep a valid choice as they arrive.
    onRowsChanged: restoreRow()
    onShellAllChanged: restoreRow()
    function restoreRow() {
        if (page === "select" && !navigable(currentRow)) {
            currentRow = -1;
            navigate(1);
        }
    }

    function navigate(delta: int) {
        if (page !== "select") {
            information.contentY = Math.max(0, Math.min(information.contentHeight - information.height,
                information.contentY + delta * reviewScrollStep));
            return;
        }
        hoveredRow = -1;
        const count = categories[activeTab].length;
        let index = currentRow < 0 && delta < 0 ? 0 : currentRow;
        for (let step = 0; step < count; ++step) {
            index = (index + delta + count) % count;
            if (navigable(index)) {
                currentRow = index;
                tabLists.itemAt(activeTab)?.positionViewAtIndex(index, ListView.Contain);
                return;
            }
        }
        currentRow = -1;
    }

    function canSelect(id: string): bool {
        return metadata(id).status === "ready" || (id === "shell"
            && (rows.shell?.status === "ready" || shellAll?.status === "ready"));
    }

    function setTarget(id: string, value: bool) {
        if (!canSelect(id))
            return;
        selected = Object.assign({}, selected, { [id]: value });
        if (id === "clipboard" && !value)
            clearClipboard = false;
        updateEstimate();
    }

    function setDuplicates(value: bool) {
        duplicates = value;
        updateEstimate();
    }

    function send(action: string, id: int, scope: var, confirmed: bool) {
        worker.write(JSON.stringify({
            action, request_id: id, confirmed,
            options: {
                categories: scope,
                shell_mode: scope.includes("shell") ? (action === "scan" || duplicates ? "duplicates" : "all") : null,
                clear_clipboard: scope.includes("clipboard") && clearClipboard && action !== "scan",
                confirm_shell: confirmed && confirmShell,
                confirm_projects: confirmed && confirmProjects
            }
        }) + "\n");
    }

    function scan() {
        scanning = true;
        if (processReady)
            send("scan", scanId = ++serial, allIds, false);
    }

    function updateEstimate() {
        const scope = chosen;
        estimateId = ++serial;
        if (!scope.length) {
            estimate = { known_bytes: 0, unknown_bytes: false };
        } else if (scope.every(id => historyAndApp.includes(id))) {
            const amounts = scope.map(id => metadata(id).bytes);
            estimate = {
                known_bytes: amounts.reduce((total, bytes) => total + (bytes ?? 0), 0),
                unknown_bytes: amounts.some(bytes => bytes === null || bytes === undefined)
            };
        } else {
            // Only the worker can deduplicate overlapping project paths.
            estimate = null;
            if (processReady && !scanning)
                send("estimate", estimateId, scope, false);
        }
    }

    function applyMetadata(record: var) {
        rows = Object.assign({}, rows, { [record.id]: record });
        if (!(record.id in selected) && defaultIds.includes(record.id) && record.status === "ready")
            selected = Object.assign({}, selected, { [record.id]: true });
    }

    function requestReview() {
        if (!processReady)
            return;
        busy = true;
        preview = null;
        send("preview", reviewId = ++serial, reviewIds, false);
    }

    function enter() {
        if (busy || !processReady)
            return;
        if (page === "select" && chosen.length) {
            reviewIds = chosen;
            page = "review";
            information.contentY = 0;
            requestReview();
        } else if (page === "review" && preview?.rows.some(row => row.status === "ready")) {
            executing = true;
            busy = true;
            progress = "";
            page = "progress";
            send("execute", reviewId = ++serial, reviewIds, true);
        } else if (page === "result") {
            close();
        }
    }

    function back() {
        if (executing) {
            progress = "Cancellation requested…";
            send("cancel", ++serial, [], false);
        } else if (page === "review") {
            ++reviewId;
            busy = false;
            page = "select";
            problem = "";
            scan();
        } else {
            close();
        }
    }

    function toggle(): bool {
        if (opened) {
            close();
            return false;
        }
        idle.stop();
        problem = "";
        if (!executing) {
            duplicates = true;
            clearClipboard = false;
            page = "select";
            changeTab(0);
        }
        opened = true;
        layout.forceActiveFocus();
        if (!executing)
            scan();
        return true;
    }

    function close() {
        hoveredRow = -1;
        opened = false;
        if (!executing) {
            scanId = ++serial;
            reviewId = ++serial;
            estimateId = ++serial;
            busy = false;
            if (!sessionTheme)
                idle.restart();
        }
    }

    Shared.PopupCommand { name: "cleanup"; receive: () => root.toggle() }

    Process {
        id: worker
        command: [root.executable, "__cleanup-ui"]
        running: root.executing || root.opened
        stdinEnabled: true
        onStarted: {
            root.processReady = true;
            root.scan();
        }
        stdout: SplitParser {
            onRead: line => {
                try {
                    const message = JSON.parse(line);
                    if (message.request_id === root.scanId && root.opened) {
                        if (message.row) {
                            root.applyMetadata(message.row);
                            if (message.shell_all) root.shellAll = message.shell_all;
                            root.updateEstimate();
                        } else {
                            if (message.shell_all) root.shellAll = message.shell_all;
                            root.scanning = false;
                            root.problem = message.error ?? "";
                            root.updateEstimate();
                        }
                    } else if (message.request_id === root.estimateId && root.opened) {
                        root.estimate = { known_bytes: message.estimate, unknown_bytes: message.unknown_bytes };
                    } else if (message.request_id === root.reviewId) {
                        if (message.progress) {
                            root.progress = message.progress.path;
                            return;
                        }
                        root.problem = message.error ?? "";
                        root.busy = false;
                        if (root.executing) {
                            root.executing = false;
                            root.result = message.error ? null : message;
                            root.page = "result";
                            for (const id of root.reviewIds) {
                                const next = Object.assign({}, root.rows);
                                delete next[id];
                                root.rows = next;
                            }
                            root.shellAll = null;
                            if (!root.opened && !root.sessionTheme)
                                idle.restart();
                        } else {
                            root.preview = message.error ? null : message;
                        }
                    }
                } catch (error) {
                    root.problem = "Invalid response from the cleanup backend.";
                }
            }
        }
        onExited: {
            root.processReady = false;
            if (root.opened) {
                root.problem = "The cleanup backend exited.";
                root.scanning = false;
                root.busy = false;
                if (root.executing)
                    root.page = "result";
            }
            root.executing = false;
        }
    }

    component Label: Spotlight.SpotlightLabel {
        theme: root.theme
    }

    component Message: Label {
        secondary: true
        Layout.fillWidth: true
        Layout.minimumWidth: 0
        wrapMode: Text.Wrap
        elide: Text.ElideNone
    }

    component Check: AbstractButton {
        id: check
        property string description
        implicitWidth: 12
        implicitHeight: 12
        padding: 0
        checkable: true
        hoverEnabled: true
        opacity: enabled ? 1 : 0.4
        Accessible.name: description
        Accessible.role: Accessible.CheckBox
        ToolTip.visible: enabled && (hovered || visualFocus)
        ToolTip.delay: 500
        ToolTip.text: description
        contentItem: Spotlight.SpotlightIcon {
            text: "check"
            font.pixelSize: 10
            color: root.theme.surface ?? "transparent"
            visible: check.checked
        }
        background: Rectangle {
            radius: 3
            color: check.checked ? (root.theme.accent ?? "transparent") : (root.theme.hover ?? "transparent")
            border.width: 1
            border.color: check.visualFocus || check.hovered ? (root.theme.muted ?? "transparent") : (root.theme.hoverBorder ?? "transparent")
            Behavior on border.color { ColorAnimation { duration: Shared.PopupMotion.duration("hover"); easing.type: Easing.OutCubic } }
            Behavior on color { ColorAnimation { duration: Shared.PopupMotion.duration("active") } }
        }
    }

    Spotlight.SpotlightPopup {
        id: popup
        theme: root.theme
        opened: root.opened && (root.sessionTheme ?? popupTheme).ready && root.metrics.itemHeight > 0
        WlrLayershell.namespace: "arch-spotlight-menus"
        onDismissed: root.close()
        onOpenedChanged: if (opened) {
            layout.forceActiveFocus();
            Qt.callLater(root.restoreRow);
        }
        motionKind: "cleanup"
        naturalContentHeight: (root.metrics.headerHeight ?? 44) + root.tabsHeight
            + 2 * (root.metrics.footerHeight ?? 36) + 3 * (root.metrics.separatorThickness ?? 1)
            + 8 * root.rowHeight + 7 * (root.metrics.itemSpacing ?? 1) + 2 * (root.metrics.listPadding ?? 6)
        contentLayout: layout
        polishLayoutOnOpen: false

        ColumnLayout {
            id: layout
            anchors.fill: parent
            spacing: 0
            focus: true
            Keys.onUpPressed: root.navigate(-1)
            Keys.onDownPressed: root.navigate(1)
            Keys.onLeftPressed: if (root.page === "select") root.changeTab(root.activeTab - 1)
            Keys.onRightPressed: if (root.page === "select") root.changeTab(root.activeTab + 1)
            Keys.onSpacePressed: event => {
                event.accepted = true;
                if (!event.isAutoRepeat && root.page === "select" && root.navigable(root.currentRow)) {
                    const id = root.categories[root.activeTab][root.currentRow][0];
                    root.setTarget(id, !root.selected[id]);
                }
            }
            Keys.onReturnPressed: root.enter()
            Keys.onEnterPressed: root.enter()
            Keys.onEscapePressed: root.back()
            Keys.onTabPressed: event => {
                event.accepted = root.page === "select";
                if (event.accepted)
                    root.changeTab(root.activeTab + ((event.modifiers & Qt.ShiftModifier) ? -1 : 1));
            }
            Keys.onBacktabPressed: event => {
                event.accepted = root.page === "select";
                if (event.accepted)
                    root.changeTab(root.activeTab - 1);
            }
            Keys.onPressed: event => {
                if (event.key !== Qt.Key_D || event.modifiers !== Qt.NoModifier
                        || root.page !== "select" || !root.selected.shell
                        || root.categories[root.activeTab][root.currentRow]?.[0] !== "shell")
                    return;
                const checkbox = tabLists.itemAt(root.activeTab).itemAtIndex(root.currentRow)?.duplicateControl;
                if (checkbox?.activeFocus)
                    layout.forceActiveFocus(Qt.BacktabFocusReason);
                else
                    checkbox?.forceActiveFocus(Qt.TabFocusReason);
                event.accepted = true;
            }

            Spotlight.SpotlightHeader {
                theme: root.theme
                searchVisible: false
                Spotlight.SpotlightIcon {
                    text: "trash"
                    color: root.theme.muted ?? "transparent"
                    font.pixelSize: root.metrics.searchIconSize ?? 18
                }
                Label {
                    Layout.fillWidth: true
                    text: "Clean Manager"
                    font.pixelSize: root.metrics.searchFontSize ?? 15
                }
                Label {
                    secondary: true
                    font.features: ({ "tnum": 1 })
                    text: (root.page === "select" ? root.chosen.length : root.reviewIds.length) + " selected"
                }
            }

            Spotlight.SpotlightSeparator { theme: root.theme }

            RowLayout {
                Layout.fillWidth: true
                Layout.preferredHeight: root.tabsHeight
                Layout.leftMargin: root.metrics.headerInset ?? 14
                Layout.rightMargin: Layout.leftMargin
                spacing: 4
                Repeater {
                    model: root.tabs
                    delegate: AbstractButton {
                        id: tab
                        required property int index
                        required property string modelData
                        readonly property bool active: index === root.activeTab
                        Layout.fillWidth: true
                        Layout.preferredWidth: 1
                        implicitHeight: 26
                        enabled: root.page === "select"
                        focusPolicy: Qt.NoFocus
                        hoverEnabled: true
                        Accessible.role: Accessible.PageTab
                        Accessible.name: modelData
                        Accessible.selected: active
                        onClicked: root.changeTab(index)
                        contentItem: Label {
                            text: tab.modelData
                            secondary: !tab.active
                            selected: tab.active
                            horizontalAlignment: Text.AlignHCenter
                            verticalAlignment: Text.AlignVCenter
                        }
                        background: Rectangle {
                            radius: root.metrics.itemRadius ?? 6
                            color: tab.active ? (root.theme.hover ?? "transparent") : "transparent"
                            Behavior on color { ColorAnimation { duration: Shared.PopupMotion.duration("active"); easing.type: Easing.OutCubic } }
                        }
                    }
                }
            }

            Spotlight.SpotlightSeparator { theme: root.theme }

            StackLayout {
                Layout.fillWidth: true
                Layout.fillHeight: true
                Layout.minimumHeight: 0
                visible: root.page === "select"
                currentIndex: root.activeTab

                Repeater {
                    id: tabLists
                    model: root.categories
                    delegate: Item {
                        id: tabPane
                        required property var modelData
                        function positionViewAtBeginning() { list.positionViewAtBeginning(); }
                        function positionViewAtIndex(index, mode) { list.positionViewAtIndex(index, mode); }
                        function itemAtIndex(index) {
                            return list.itemAtIndex(index);
                        }

                        Spotlight.SpotlightList {
                            id: list
                            anchors.fill: parent
                            anchors.margins: root.metrics.listPadding ?? 6
                            theme: root.theme
                            model: tabPane.modelData
                            rowHeight: root.rowHeight
                            delegate: Spotlight.SpotlightListItem {
                                id: category
                                required property int index
                                required property var modelData
                                readonly property string kind: modelData[0]
                                readonly property var record: root.metadata(kind)
                                readonly property bool available: root.canSelect(kind)
                                property alias duplicateControl: duplicate
                                theme: root.theme
                                width: ListView.view.width
                                height: root.rowHeight
                                selected: index === root.currentRow
                                hovered: hover.hovered && root.hoveredRow === index && available
                                feedbackDuration: "cleanupHover"
                                feedbackEasing: Easing.OutCubic

                                Spotlight.SpotlightIcon {
                                    text: category.modelData[2]
                                    source: text === "smile" ? Qt.resolvedUrl("icons/smile.svg")
                                        : iconName ? "file://" + configHome + "/arch/icons/lucide/" + iconName + ".svg" : ""
                                    color: root.theme.muted ?? "transparent"
                                    font.pixelSize: root.metrics.headerActionIconSize ?? 16
                                }
                                ColumnLayout {
                                    Layout.fillWidth: true
                                    Layout.minimumWidth: 0
                                    spacing: 2
                                    Label {
                                        Layout.fillWidth: true
                                        text: category.modelData[1]
                                        font.pixelSize: root.metrics.primaryFontSize ?? 13
                                        secondary: !category.available
                                    }
                                    Label {
                                        Layout.fillWidth: true
                                        text: category.modelData[3]
                                        secondary: true
                                    }
                                }
                                Label {
                                    secondary: true
                                    Layout.preferredWidth: 96
                                    // Reserve the shell checkbox slot across all rows.
                                    Layout.rightMargin: category.kind === "shell" ? 0 : duplicate.implicitWidth + controls.spacing
                                    horizontalAlignment: Text.AlignRight
                                    font.features: ({ "tnum": 1 })
                                    text: category.kind === "shell" && category.record.status === "empty" && category.available
                                        ? "0 items" : root.detail(category.record, false)
                                }
                                RowLayout {
                                    id: controls
                                    spacing: 8
                                    Check {
                                        id: duplicate
                                        visible: category.kind === "shell"
                                        enabled: !!root.selected.shell && root.page === "select"
                                        focusPolicy: Qt.NoFocus
                                        checked: root.duplicates
                                        description: "Duplicate only"
                                        onToggled: root.setDuplicates(checked)
                                        Keys.onUpPressed: { layout.forceActiveFocus(); root.navigate(-1); }
                                        Keys.onDownPressed: { layout.forceActiveFocus(); root.navigate(1); }
                                    }
                                    Spotlight.ToggleSwitch {
                                        Layout.preferredWidth: 32
                                        Layout.preferredHeight: 16
                                        theme: root.theme
                                        focusPolicy: Qt.NoFocus
                                        enabled: category.available
                                        value: category.available && !!root.selected[category.kind]
                                        Accessible.name: category.modelData[1]
                                        Accessible.description: category.modelData[3]
                                        onRequested: value => {
                                            root.currentRow = category.index;
                                            root.setTarget(category.kind, value);
                                            layout.forceActiveFocus();
                                        }
                                    }
                                }
                                HoverHandler {
                                    id: hover
                                    onPointChanged: if (hovered && popup.pointerMoved(point.scenePosition))
                                        root.hoveredRow = category.index
                                }
                            }
                        }
                    }
                }
            }

            Flickable {
                id: information
                visible: root.page !== "select"
                Layout.fillWidth: true
                Layout.fillHeight: true
                Layout.minimumHeight: 0
                clip: true
                boundsBehavior: Flickable.StopAtBounds
                contentWidth: width
                contentHeight: messages.implicitHeight + 20

                ColumnLayout {
                    id: messages
                    x: root.metrics.headerInset ?? 14
                    y: 10
                    width: information.width - 2 * x
                    spacing: 6

                    Message {
                        visible: !!root.problem || root.busy || root.confirmProjects || root.confirmShell
                        text: root.problem || (root.page === "progress" ? root.progress || "Cleaning selected data…"
                            : root.busy ? "Checking cleanup targets…"
                            : root.page !== "review" ? ""
                            : (root.confirmShell ? (root.duplicates ? "Keep only the newest copy of each shell command. " : "Delete all saved shell commands. ") : "")
                                + (root.confirmProjects ? "Remove generated data across the reviewed projects. " : "")
                                + "Press Enter to confirm.")
                    }
                    RowLayout {
                        visible: root.page === "review" && root.reviewIds.includes("clipboard")
                        Check {
                            description: "Clear active clipboard and primary selection"
                            checked: root.clearClipboard
                            enabled: !root.busy
                            onToggled: { root.clearClipboard = checked; root.requestReview(); }
                        }
                        Label { secondary: true; text: "Clear active clipboard and primary selection" }
                    }
                    Repeater {
                        model: root.page === "review" ? root.preview?.rows ?? []
                            : root.page === "result" ? root.result?.rows ?? [] : []
                        delegate: ColumnLayout {
                            id: entry
                            required property var modelData
                            Layout.fillWidth: true
                            spacing: 2
                            RowLayout {
                                Layout.fillWidth: true
                                Label { Layout.fillWidth: true; text: entry.modelData.label }
                                Label {
                                    secondary: true
                                    font.features: ({ "tnum": 1 })
                                    text: root.detail(entry.modelData, root.page === "result")
                                }
                            }
                            Message {
                                visible: !!text
                                text: entry.modelData.error || entry.modelData.note || ""
                            }
                            Message {
                                visible: root.page === "review" && !!text
                                text: (entry.modelData.paths ?? []).join("\n")
                            }
                            Message {
                                visible: root.page === "result" && !!text
                                text: (entry.modelData.targets ?? []).map(target =>
                                    target.path + " · " + (target.status === "done" ? "Removed"
                                    : target.status === "failed" ? "Failed" : "Skipped")
                                    + (target.bytes > 0 ? " · " + root.size(target.bytes) : "")
                                    + (target.error ? " · " + target.error : "")).join("\n")
                            }
                        }
                    }
                }
            }

            Spotlight.SpotlightSeparator { theme: root.theme }
            Spotlight.SpotlightHeader {
                theme: Object.assign({}, root.theme, {
                    spotlight: Object.assign({}, root.metrics, { headerHeight: root.metrics.footerHeight ?? 36 })
                })
                searchVisible: false
                Label { Layout.fillWidth: true; secondary: true; text: root.summary }
                Label {
                    font.features: ({ "tnum": 1 })
                    text: root.page === "progress" ? "—" : root.page === "select" && !root.chosen.length ? "0 B"
                        : !root.summaryValue ? "—"
                        : root.summaryValue.unknown_bytes && !root.summaryValue.known_bytes ? "Unknown"
                        : root.size(root.summaryValue.known_bytes) + (root.summaryValue.unknown_bytes ? " + unknown" : "")
                }
            }
            Spotlight.SpotlightSeparator { theme: root.theme }
            Spotlight.SpotlightFooter {
                theme: root.footerTheme
                shortcuts: root.page === "select" ? [
                    { keys: ["Tab"], label: "Category" },
                    { keys: ["↑↓"], label: "Navigate" },
                    { keys: ["Space"], label: "Toggle" },
                    { keys: ["Esc"], label: "Close" }
                ] : [{ keys: ["Esc"], label: root.executing ? "Cancel" : root.page === "result" ? "Close" : "Back" }]
                RowLayout {
                    spacing: 4
                    enabled: !root.busy && (root.page === "result" || root.page === "select" && root.chosen.length
                        || root.page === "review" && (root.preview?.rows.some(row => row.status === "ready") ?? false))
                    opacity: enabled ? 1 : 0.45
                    Spotlight.SpotlightKeycap { theme: root.footerTheme; label: "↵" }
                    Label {
                        text: root.page === "result" ? "Close" : root.page === "review" ? "Confirm" : "Clean"
                        font.pixelSize: root.metrics.footerFontSize ?? 11
                        color: root.page === "result" ? (root.theme.muted ?? "transparent") : (root.theme.error ?? root.theme.text ?? "transparent")
                    }
                    TapHandler { onTapped: root.enter() }
                }
            }
        }
    }
}
