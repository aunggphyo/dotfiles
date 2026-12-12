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
    readonly property color destructive: Qt.tint(theme.error ?? "#a96b6b", "#405c5454")
    readonly property string executable: Quickshell.env("ARCH_CLEAN_EXECUTABLE")
        || Quickshell.env("HOME") + "/.local/bin/arch"
    property bool opened: true
    property bool busy: true
    property bool executing: false
    property bool scanned: false
    property bool clearClipboard: false
    property string page: "select"
    property string problem: ""
    property int currentRow: 0
    property var categories: []
    property var selected: ({})
    property var preview: null
    property var result: null
    readonly property var chosen: categories.filter(row => selected[row.id])
    readonly property bool wantsShell: !!selected.shell
    readonly property bool hasTargets: chosen.length > 0
    readonly property bool canConfirm: preview?.rows.some(row => row.status === "ready") ?? false
    readonly property var ids: [
        "clipboard", "emoji", "launcher", "search", "notifications",
        "wallpaper", "ssh", "shell", "cache"
    ]

    function size(bytes: var): string {
        if (bytes === null || bytes === undefined)
            return "Size unavailable";
        const units = ["B", "KiB", "MiB", "GiB", "TiB"];
        let index = 0;
        while (bytes >= 1024 && index < units.length - 1) {
            bytes /= 1024;
            ++index;
        }
        return bytes.toFixed(index ? 1 : 0) + " " + units[index];
    }

    function detail(record: var, resultPage: bool): string {
        if (record.status === "unavailable")
            return "Unavailable";
        if (record.status === "failed" && !resultPage)
            return "Could not inspect";
        if (record.status === "empty")
            return "Empty";
        if ((record.id === "cache" || record.id === "shell") && record.bytes !== null)
            return size(record.bytes);
        if (record.entries !== null)
            return record.entries + (resultPage ? " removed" : record.entries === 1 ? " item" : " items");
        return record.bytes === null ? "Count unavailable" : size(record.bytes);
    }

    function selectable(row: var): bool {
        return row && (row.status === "ready"
            || (row.id === "clipboard" && row.status === "empty"));
    }

    function toggleRow(index: int) {
        const row = categories[index];
        if (busy || !selectable(row))
            return;
        const next = Object.assign({}, selected);
        next[row.id] = !next[row.id];
        selected = next;
        if (!selected.clipboard)
            clearClipboard = false;
    }

    function selectAll() {
        if (busy || page !== "select")
            return;
        const next = {};
        for (const row of categories)
            if (selectable(row))
                next[row.id] = true;
        selected = next;
    }

    function navigate(step: int) {
        if (page !== "select" || !categories.length)
            return;
        currentRow = (currentRow + step + categories.length) % categories.length;
        categoryList.positionViewAtIndex(currentRow, ListView.Contain);
    }

    function send(action: string, all: bool) {
        busy = true;
        executing = action === "execute";
        problem = "";
        worker.write(JSON.stringify({
            action,
            confirmed: action === "execute",
            options: {
                categories: all ? ids : chosen.map(row => row.id),
                clear_clipboard: !all && clearClipboard && !!selected.clipboard,
                confirm_shell: action === "execute" && wantsShell
            }
        }) + "\n");
    }

    function enter() {
        if (busy)
            return;
        if (page === "select" && hasTargets) {
            page = "review";
            preview = null;
            send("preview", false);
        } else if (page === "review" && canConfirm) {
            if (wantsShell)
                page = "shell";
            else
                send("execute", false);
        } else if (page === "shell") {
            send("execute", false);
        } else if (page === "result") {
            close();
        }
    }

    function back() {
        if (executing) {
            close();
        } else if (page === "shell") {
            page = "review";
        } else if (page === "review" && !busy) {
            page = "select";
            problem = "";
        } else {
            close();
        }
    }

    function close() {
        opened = false;
        if (!executing && !popup.visible)
            Qt.quit();
    }

    Shared.PopupCommand {
        name: "cleanup"
        receive: () => { root.close(); return false; }
    }

    Process {
        id: worker
        command: [root.executable, "__cleanup-ui"]
        running: true
        stdinEnabled: true
        onStarted: root.send("preview", true)
        stdout: SplitParser {
            onRead: line => {
                let message;
                try {
                    message = JSON.parse(line);
                } catch (error) {
                    root.problem = "Cleanup Manager received an invalid response.";
                    root.busy = false;
                    root.executing = false;
                    return;
                }
                const wasExecuting = root.executing;
                root.busy = false;
                root.executing = false;
                if (message.error) {
                    root.problem = message.error;
                    if (wasExecuting)
                        root.page = "result";
                } else if (message.executed) {
                    root.result = message;
                    root.page = "result";
                } else if (!root.scanned) {
                    root.scanned = true;
                    root.categories = message.rows;
                    const defaults = {};
                    for (const row of message.rows)
                        if (row.status === "ready" && row.id !== "shell")
                            defaults[row.id] = true;
                    root.selected = defaults;
                } else {
                    root.preview = message;
                }
                if (!root.opened && !popup.visible)
                    Qt.quit();
            }
        }
        onExited: (code, status) => {
            if (root.opened) {
                root.busy = false;
                root.executing = false;
                root.problem = "The cleanup backend exited.";
            }
        }
    }

    component Message: Spotlight.SpotlightLabel {
        theme: root.theme
        secondary: true
        Layout.fillWidth: true
        Layout.minimumWidth: 0
        wrapMode: Text.WordWrap
        elide: Text.ElideNone
    }

    component Checkbox: Rectangle {
        property bool checked: false
        implicitWidth: 13
        implicitHeight: 13
        radius: 3
        border.width: 1
        border.color: checked ? (root.theme.muted ?? "transparent") : (root.theme.hoverBorder ?? "transparent")
        color: checked ? (root.theme.muted ?? "transparent") : "transparent"
        Spotlight.SpotlightIcon {
            anchors.centerIn: parent
            text: "check"
            font.pixelSize: 11
            color: root.theme.surface ?? "transparent"
            visible: parent.checked
        }
    }

    Spotlight.SpotlightPopup {
        id: popup
        theme: root.theme
        opened: root.opened && popupTheme.ready
        WlrLayershell.namespace: "arch-spotlight-menus"
        onDismissed: root.close()
        onExited: if (!root.opened && !root.executing) Qt.quit()
        contentLayout: layout

        ColumnLayout {
            id: layout
            anchors.fill: parent
            spacing: 0
            focus: true
            Keys.onUpPressed: root.navigate(-1)
            Keys.onDownPressed: root.navigate(1)
            Keys.onSpacePressed: if (root.page === "select") root.toggleRow(root.currentRow)
            Keys.onReturnPressed: root.enter()
            Keys.onEnterPressed: root.enter()
            Keys.onEscapePressed: root.back()
            Keys.onPressed: event => {
                if (event.key === Qt.Key_A && (event.modifiers & Qt.ControlModifier)) {
                    root.selectAll();
                    event.accepted = true;
                }
            }

            Spotlight.SpotlightHeader {
                theme: root.theme
                searchVisible: false
                Spotlight.SpotlightIcon {
                    text: "trash"
                    font.pixelSize: root.metrics.searchIconSize ?? 16
                    color: root.theme.muted ?? "transparent"
                }
                Spotlight.SpotlightLabel {
                    theme: root.theme
                    Layout.fillWidth: true
                    font.pixelSize: root.metrics.searchFontSize ?? 15
                    text: root.page === "select" ? "Clean History"
                        : root.page === "review" ? "Review cleanup"
                        : root.page === "shell" ? "Confirm shell history"
                        : root.problem || root.result?.rows.some(row => row.status === "failed")
                            ? "Cleanup finished with errors" : "Cleanup results"
                }
                Spotlight.SpotlightLabel {
                    theme: root.theme
                    secondary: true
                    visible: root.page === "select" && root.scanned
                    text: root.chosen.length + " selected"
                }
            }

            Spotlight.SpotlightSeparator { theme: root.theme }

            Spotlight.SpotlightList {
                id: categoryList
                theme: root.theme
                visible: root.page === "select" && root.scanned
                model: root.categories
                rowHeight: Math.max(32, (root.metrics.itemHeight ?? 42) - 10)
                implicitHeight: count * (rowHeight + spacing) - spacing

                delegate: Spotlight.SpotlightListItem {
                    id: category
                    required property var modelData
                    required property int index
                    theme: root.theme
                    width: ListView.view.width
                    height: categoryList.rowHeight
                    selected: index === root.currentRow
                    Accessible.role: Accessible.CheckBox
                    Accessible.name: modelData.label
                    Accessible.checked: !!root.selected[modelData.id]

                    Spotlight.SpotlightIcon {
                        text: category.modelData.icon
                        source: text === "smile" ? Qt.resolvedUrl("icons/smile.svg")
                            : iconName ? "file://" + configHome + "/arch/icons/lucide/" + iconName + ".svg" : ""
                        font.pixelSize: root.metrics.headerActionIconSize ?? 16
                        color: root.theme.muted ?? "transparent"
                    }
                    Spotlight.SpotlightLabel {
                        theme: root.theme
                        Layout.fillWidth: true
                        text: category.modelData.label
                        secondary: !root.selectable(category.modelData)
                        font.pixelSize: root.metrics.primaryFontSize ?? 13
                    }
                    Spotlight.SpotlightLabel {
                        theme: root.theme
                        secondary: true
                        text: root.detail(category.modelData, false)
                    }
                    Checkbox { checked: !!root.selected[category.modelData.id] }
                    HoverHandler {
                        id: hover
                        onHoveredChanged: if (hovered) root.currentRow = category.index
                    }
                    TapHandler { onTapped: root.toggleRow(category.index) }
                    ToolTip.visible: hover.hovered && !root.selectable(category.modelData)
                    ToolTip.delay: 500
                    ToolTip.text: category.modelData.error || category.modelData.note
                }
            }

            Flickable {
                id: information
                visible: root.page !== "select" || !root.scanned
                Layout.fillWidth: true
                Layout.fillHeight: true
                Layout.minimumHeight: 0
                Layout.preferredHeight: implicitHeight
                implicitHeight: Math.min(390, informationContent.implicitHeight + 20)
                contentWidth: width
                contentHeight: informationContent.implicitHeight + 20
                boundsBehavior: Flickable.StopAtBounds
                clip: true

                ColumnLayout {
                    id: informationContent
                    x: root.metrics.headerInset ?? 14
                    y: 10
                    width: information.width - 2 * x
                    spacing: 7

                    Message {
                        visible: root.busy || !!root.problem
                        text: root.problem || (root.executing ? "Cleaning selected data…" : "Scanning history and cache…")
                    }

                    Repeater {
                        model: root.page === "review" ? (root.preview?.rows ?? [])
                            : root.page === "result" ? (root.result?.rows ?? []) : []
                        delegate: ColumnLayout {
                            id: entry
                            required property var modelData
                            Layout.fillWidth: true
                            spacing: 2
                            RowLayout {
                                Layout.fillWidth: true
                                Spotlight.SpotlightLabel {
                                    theme: root.theme
                                    Layout.fillWidth: true
                                    text: entry.modelData.label
                                }
                                Spotlight.SpotlightLabel {
                                    theme: root.theme
                                    secondary: true
                                    text: root.detail(entry.modelData, root.page === "result")
                                }
                            }
                            Message {
                                visible: root.page === "review" || !!entry.modelData.error
                                text: entry.modelData.error || "Protected · " + entry.modelData.protected
                            }
                            Message {
                                visible: root.page === "review" && !!entry.modelData.note
                                text: entry.modelData.note
                            }
                        }
                    }

                    RowLayout {
                        visible: root.page === "review" && !!root.selected.clipboard && !root.executing
                        spacing: root.metrics.keyGroupSpacing ?? 6
                        Checkbox { checked: root.clearClipboard }
                        Message { text: "Also clear the active clipboard and primary selection" }
                        TapHandler {
                            onTapped: {
                                if (!root.busy) {
                                    root.clearClipboard = !root.clearClipboard;
                                    root.send("preview", false);
                                }
                            }
                        }
                    }

                    Message {
                        visible: root.page === "shell"
                        text: "This clears the selected shell’s on-disk command history. Open shells can write old commands back. Clear their in-memory history or close those sessions before confirming."
                    }
                }
            }

            Spotlight.SpotlightSeparator { theme: root.theme }

            Spotlight.SpotlightHeader {
                visible: root.scanned
                theme: root.theme
                searchVisible: false
                implicitHeight: root.metrics.footerHeight ?? 36
                Spotlight.SpotlightLabel {
                    theme: root.theme
                    Layout.fillWidth: true
                    secondary: true
                    text: root.page === "result" ? "Total reclaimed" : "Estimated disk space"
                }
                Spotlight.SpotlightLabel {
                    theme: root.theme
                    color: root.theme.accent ?? "transparent"
                    text: {
                        const report = root.page === "result" ? root.result : root.preview;
                        if (root.page === "select") {
                            const rows = root.chosen;
                            const known = rows.reduce((sum, row) => sum + (row.bytes ?? 0), 0);
                            return rows.some(row => row.bytes === null) ? root.size(known) + " known" : root.size(known);
                        }
                        return report ? root.size(report.known_bytes) + (report.unknown_bytes ? " known" : "") : "—";
                    }
                }
            }

            Spotlight.SpotlightSeparator { theme: root.theme; visible: root.scanned }

            Spotlight.SpotlightFooter {
                theme: root.theme
                shortcuts: root.page === "select" ? [
                    { keys: ["↑", "↓"], label: "Navigate" },
                    { keys: ["Space"], label: "Select" },
                    { keys: ["Esc"], label: "Close" }
                ] : [{ keys: ["Esc"], label: root.page === "result" ? "Close" : "Back" }]

                Spotlight.SpotlightAction {
                    theme: Object.assign({}, root.theme, { text: root.destructive, hoverText: root.theme.error ?? root.destructive })
                    enabled: !root.busy && (root.page === "select" ? root.hasTargets
                        : root.page === "review" ? root.canConfirm : true)
                    text: root.page === "select" ? "Clean"
                        : root.page === "review" && root.wantsShell ? "Continue"
                        : root.page === "result" ? "Done" : "Confirm"
                    onClicked: root.enter()
                }
            }
        }
    }
}
