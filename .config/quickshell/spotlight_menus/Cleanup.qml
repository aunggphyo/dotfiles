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
    readonly property color destructive: Qt.tint(theme.error ?? "#a96b6b", "#405c5454")
    readonly property string executable: Quickshell.env("ARCH_CLEAN_EXECUTABLE")
        || Quickshell.env("HOME") + "/.local/bin/arch"
    property bool opened: !sessionTheme
    property bool busy: false
    property bool executing: false
    property bool scanned: false
    property bool clearClipboard: false
    property string shellMode: "duplicates"
    property string page: "select"
    property string problem: ""
    property int currentRow: 0
    property int metadataRevision: 0
    property int scanId: 0
    property int requestId: 0
    property bool workerStarted: false
    property var pendingRequest: null
    property var selected: ({})
    property var reviewIds: []
    property var preview: null
    property var result: null
    readonly property var actionTheme: Object.assign({}, theme, { text: destructive, hoverText: theme.error ?? destructive })
    readonly property bool wantsShell: reviewIds.includes("shell")
    readonly property bool canConfirm: preview?.rows.some(row => row.status === "ready") ?? false
    readonly property var chosen: {
        const revision = metadataRevision;
        const choice = selected;
        const rows = [];
        for (let i = 0; i < categories.count; i++) {
            const row = categories.get(i);
            if (choice[row.kindId] && selectable(row))
                rows.push(row);
        }
        return rows;
    }
    readonly property int rowHeight: Math.max(32, (metrics.itemHeight ?? 42) - 10)
    readonly property int listHeight: categories.count * rowHeight
        + Math.max(0, categories.count - 1) * (metrics.itemSpacing ?? 0)
    readonly property int selectHeight: listHeight + 2 * (metrics.listPadding ?? 0)
    // Reserve review/result space from the selected scope, independent of data.
    readonly property int bodyHeight: page === "select" ? selectHeight
        : page === "review" ? Math.min(390, Math.max(116, reviewIds.length * 74 + 50))
        : page === "shell" ? 120
        : page === "progress" ? 70 : Math.min(390, Math.max(76, reviewIds.length * 38 + 26))

    ListModel {
        id: categories
        ListElement { kindId: "clipboard"; label: "Clipboard history"; icon: "clipboard"; status: "loading"; entries: -1; bytes: -1; note: ""; error: "" }
        ListElement { kindId: "emoji"; label: "Emoji history"; icon: "smile"; status: "loading"; entries: -1; bytes: -1; note: ""; error: "" }
        ListElement { kindId: "launcher"; label: "Application history"; icon: "list-video"; status: "unavailable"; entries: -1; bytes: -1; note: ""; error: "" }
        ListElement { kindId: "search"; label: "Search history"; icon: "search"; status: "unavailable"; entries: -1; bytes: -1; note: ""; error: "" }
        ListElement { kindId: "notifications"; label: "Notification history"; icon: "bell"; status: "loading"; entries: -1; bytes: -1; note: ""; error: "" }
        ListElement { kindId: "wallpaper"; label: "Wallpaper history"; icon: "image"; status: "unavailable"; entries: -1; bytes: -1; note: ""; error: "" }
        ListElement { kindId: "ssh"; label: "SSH history"; icon: "terminal"; status: "unavailable"; entries: -1; bytes: -1; note: ""; error: "" }
        ListElement { kindId: "shell"; label: "Shell history"; icon: "clock"; status: "loading"; entries: -1; bytes: -1; note: ""; error: "" }
        ListElement { kindId: "cache"; label: "Cache"; icon: "server"; status: "loading"; entries: -1; bytes: -1; note: ""; error: "" }
    }

    Timer { id: idle; interval: 60000; onTriggered: if (!root.sessionTheme) Qt.quit() }

    function size(bytes: var): string {
        if (bytes === null || bytes === undefined || bytes < 0)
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
        if (record.status === "loading")
            return "Scanning…";
        if (record.status === "unavailable")
            return "Unavailable";
        if (record.status === "failed" && !resultPage)
            return "Could not inspect";
        if (record.status === "empty")
            return "Empty";
        const bytesKnown = record.bytes !== null && record.bytes >= 0;
        if ((record.id === "cache" || record.kindId === "cache") && bytesKnown)
            return size(record.bytes);
        if (record.entries !== null && record.entries >= 0)
            return record.entries + (resultPage ? " removed" : record.entries === 1 ? " item" : " items");
        return bytesKnown ? size(record.bytes) : "Count unavailable";
    }

    function selectable(row: var): bool {
        return row && (row.status === "loading" || row.status === "ready"
            || ((row.kindId === "clipboard" || row.kindId === "shell") && row.status === "empty"));
    }

    function toggleRow(index: int) {
        const row = categories.get(index);
        if (!selectable(row))
            return;
        const next = Object.assign({}, selected);
        next[row.kindId] = !next[row.kindId];
        selected = next;
        if (!selected.clipboard)
            clearClipboard = false;
    }

    function selectAll() {
        if (page !== "select")
            return;
        const next = Object.assign({}, selected);
        for (let i = 0; i < categories.count; i++) {
            const row = categories.get(i);
            if (selectable(row))
                next[row.kindId] = true;
        }
        selected = next;
    }

    function navigate(step: int) {
        if (page !== "select")
            return;
        currentRow = (currentRow + step + categories.count) % categories.count;
        categoryList.positionViewAtIndex(currentRow, ListView.Contain);
    }

    function scan() {
        const ids = [];
        for (let i = 0; i < categories.count; i++)
            ids.push(categories.get(i).kindId);
        scanWorker.write(JSON.stringify({
            action: "preview", request_id: ++scanId,
            options: { categories: ids, shell_mode: shellMode }
        }) + "\n");
    }

    function scanFailed(message: string) {
        if (!opened || page !== "select")
            return;
        problem = message;
        if (!scanned) {
            for (let i = 0; i < categories.count; i++) {
                if (categories.get(i).status === "loading")
                    categories.set(i, { status: "failed", error: message });
            }
            ++metadataRevision;
        }
    }

    function replaceMetadata(rows: var) {
        const defaults = scanned ? null : Object.assign({}, selected);
        const incoming = new Map(rows.map(row => [row.id, row]));
        for (let i = 0; i < categories.count; i++) {
            const current = categories.get(i);
            const next = incoming.get(current.kindId);
            if (!next)
                continue;
            const fields = {
                status: next.status, entries: next.entries ?? -1, bytes: next.bytes ?? -1,
                note: next.note ?? "", error: next.error ?? ""
            };
            for (const role in fields)
                if (current[role] !== fields[role])
                    categories.setProperty(i, role, fields[role]);
            if (defaults && !(current.kindId in defaults) && current.kindId !== "shell" && next.status === "ready")
                defaults[current.kindId] = true;
        }
        ++metadataRevision;
        if (defaults)
            selected = defaults;
        scanned = true;
    }

    function invalidateScope() {
        ++scanId;
        for (let i = 0; i < categories.count; i++) {
            if (!reviewIds.includes(categories.get(i).kindId))
                continue;
            categories.set(i, { status: "loading", entries: -1, bytes: -1, note: "", error: "" });
        }
        ++metadataRevision;
    }

    function send(action: string) {
        busy = true;
        executing = action === "execute";
        problem = "";
        if (executing) {
            ++scanId;
            page = "progress";
        }
        pendingRequest = {
            action, request_id: ++requestId, confirmed: executing,
            options: {
                categories: reviewIds,
                clear_clipboard: clearClipboard && reviewIds.includes("clipboard"),
                shell_mode: wantsShell ? shellMode : null,
                confirm_shell: executing && wantsShell
            }
        };
        dispatchRequest();
    }

    function dispatchRequest() {
        if (workerStarted && pendingRequest) {
            worker.write(JSON.stringify(pendingRequest) + "\n");
            pendingRequest = null;
        }
    }

    function changeShellMode(mode: string) {
        if (!busy && shellMode !== mode) {
            shellMode = mode;
            preview = null;
            ++scanId;
            send("preview");
        }
    }

    function enter() {
        if (busy)
            return;
        if (page === "select" && chosen.length) {
            reviewIds = chosen.map(row => row.kindId);
            page = "review";
            preview = null;
            send("preview");
        } else if (page === "review" && canConfirm) {
            if (wantsShell)
                page = "shell";
            else
                send("execute");
        } else if (page === "shell" && canConfirm) {
            send("execute");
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

    function toggle(): bool {
        if (opened) {
            close();
            return false;
        }
        idle.stop();
        problem = "";
        page = executing ? "progress" : "select";
        opened = true;
        layout.forceActiveFocus();
        return true;
    }

    function close() {
        ++scanId;
        if (!executing) {
            ++requestId;
            pendingRequest = null;
            busy = false;
            workerStarted = false;
        }
        opened = false;
        if (!executing && !sessionTheme)
            idle.restart();
    }

    Shared.PopupCommand {
        name: "cleanup"
        receive: () => root.toggle()
    }

    Process {
        id: scanWorker
        command: [root.executable, "__cleanup-ui"]
        running: popup.visible && root.opened && root.page !== "progress" && root.page !== "result"
        stdinEnabled: true
        onStarted: root.scan()
        stdout: SplitParser {
            onRead: line => {
                try {
                    const message = JSON.parse(line);
                    if (root.opened && !root.executing && message.request_id === root.scanId) {
                        if (message.rows)
                            root.replaceMetadata(message.rows);
                        else
                            root.scanFailed(message.error ?? "History scan unavailable.");
                    }
                } catch (error) {
                    root.scanFailed("Cleanup Manager received an invalid scan response.");
                }
            }
        }
        onExited: root.scanFailed("The history scan exited.")
    }

    Process {
        id: worker
        command: [root.executable, "__cleanup-ui"]
        running: root.executing || (root.opened && (root.pendingRequest !== null || root.workerStarted))
        stdinEnabled: true
        onStarted: {
            root.workerStarted = true;
            root.dispatchRequest();
        }
        stdout: SplitParser {
            onRead: line => {
                let message;
                try {
                    message = JSON.parse(line);
                } catch (error) {
                    message = { request_id: root.requestId, error: "Cleanup Manager received an invalid response." };
                }
                if (message.request_id !== root.requestId)
                    return;
                const wasExecuting = root.executing;
                root.busy = false;
                root.executing = false;
                if (wasExecuting) {
                    root.invalidateScope();
                    root.result = message.error ? null : message;
                    root.page = "result";
                } else {
                    root.preview = message.error ? null : message;
                    if (root.scanned && root.wantsShell && message.rows) {
                        const shell = message.rows.find(row => row.id === "shell");
                        if (shell)
                            root.replaceMetadata([shell]);
                    }
                }
                root.problem = message.error ?? "";
                if (!root.opened && !root.sessionTheme)
                    idle.restart();
            }
        }
        onExited: (code, status) => {
            root.workerStarted = false;
            if (root.busy) {
                if (root.executing) {
                    root.invalidateScope();
                    root.page = "result";
                }
                root.busy = false;
                root.executing = false;
                root.problem = "The cleanup backend exited.";
            }
            if (!root.opened && !root.sessionTheme)
                idle.restart();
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
        id: checkBox
        property bool checked: false
        Behavior on color { ColorAnimation { duration: Shared.PopupMotion.duration("selection") } }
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
            visible: checkBox.checked
        }
    }

    Spotlight.SpotlightPopup {
        id: popup
        theme: root.theme
        opened: root.opened && (root.sessionTheme ?? popupTheme).ready && root.metrics.itemHeight > 0
        WlrLayershell.namespace: "arch-spotlight-menus"
        onDismissed: root.close()
        motionKind: "cleanup"
        naturalContentHeight: root.metrics.itemHeight > 0
            ? (root.metrics.headerHeight ?? 0) + 2 * (root.metrics.footerHeight ?? 36)
                + 3 * (root.metrics.separatorThickness ?? 0) + root.bodyHeight : 0
        contentLayout: layout
        polishLayoutOnOpen: false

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
                        : root.page === "progress" ? "Cleaning selected data…"
                        : root.problem || root.result?.rows.some(row => row.status === "failed")
                            ? "Cleanup finished with errors" : "Cleanup results"
                }
                Spotlight.SpotlightLabel {
                    theme: root.theme
                    secondary: true
                    visible: root.page === "select"
                    Layout.preferredWidth: 96
                    horizontalAlignment: Text.AlignRight
                    text: root.chosen.length + " selected"
                }
            }

            Spotlight.SpotlightSeparator { theme: root.theme }

            Spotlight.SpotlightList {
                id: categoryList
                theme: root.theme
                visible: root.page === "select"
                model: categories
                rowHeight: root.rowHeight
                implicitHeight: root.listHeight

                delegate: Spotlight.SpotlightListItem {
                    id: category
                    required property int index
                    required property string kindId
                    required property string label
                    required property string icon
                    required property string status
                    required property int entries
                    required property double bytes
                    required property string note
                    required property string error
                    readonly property bool selectable: root.selectable(category)
                    theme: root.theme
                    width: ListView.view.width
                    height: categoryList.rowHeight
                    selected: index === root.currentRow
                    hovered: hover.hovered && selectable
                    feedbackDuration: "cleanupHover"
                    feedbackEasing: Easing.OutCubic
                    Accessible.role: Accessible.CheckBox
                    Accessible.name: label
                    Accessible.checked: !!root.selected[kindId]

                    Spotlight.SpotlightIcon {
                        text: category.icon
                        source: text === "smile" ? Qt.resolvedUrl("icons/smile.svg")
                            : iconName ? "file://" + configHome + "/arch/icons/lucide/" + iconName + ".svg" : ""
                        font.pixelSize: root.metrics.headerActionIconSize ?? 16
                        color: root.theme.muted ?? "transparent"
                    }
                    Spotlight.SpotlightLabel {
                        theme: root.theme
                        Layout.fillWidth: true
                        text: category.label
                        secondary: !category.selectable
                        font.pixelSize: root.metrics.primaryFontSize ?? 13
                    }
                    Spotlight.SpotlightLabel {
                        theme: root.theme
                        secondary: true
                        Layout.preferredWidth: 112
                        Layout.minimumWidth: 112
                        horizontalAlignment: Text.AlignRight
                        text: root.detail(category, false)
                    }
                    Checkbox { checked: !!root.selected[category.kindId] }
                    HoverHandler {
                        id: hover
                    }
                    TapHandler { onTapped: root.toggleRow(category.index) }
                    ToolTip.visible: hover.hovered && !category.selectable
                    ToolTip.delay: 500
                    ToolTip.text: category.error || category.note
                }
            }

            Flickable {
                id: information
                visible: root.page !== "select"
                Layout.fillWidth: true
                Layout.fillHeight: true
                Layout.minimumHeight: 0
                Layout.preferredHeight: implicitHeight
                implicitHeight: root.bodyHeight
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
                                    root.send("preview");
                                }
                            }
                        }
                    }

                    RowLayout {
                        visible: (root.page === "review" || root.page === "shell") && root.wantsShell
                        Message { text: "Shell history" }
                        Repeater {
                            model: ["duplicates", "all"]
                            delegate: Button {
                                id: shellOption
                                required property string modelData
                                readonly property bool chosen: root.shellMode === modelData
                                text: modelData === "duplicates" ? "Duplicates" : "All"
                                enabled: !root.busy
                                focusPolicy: Qt.TabFocus
                                padding: 5
                                Accessible.role: Accessible.RadioButton
                                Accessible.checked: chosen
                                onClicked: root.changeShellMode(modelData)
                                contentItem: Spotlight.SpotlightLabel {
                                    theme: root.theme
                                    secondary: !shellOption.chosen
                                    text: shellOption.text
                                    horizontalAlignment: Text.AlignHCenter
                                }
                                background: Rectangle {
                                    radius: root.metrics.itemRadius ?? 4
                                    color: shellOption.chosen || shellOption.hovered
                                        ? root.theme.hover ?? "transparent" : "transparent"
                                    border.color: root.theme.border ?? "transparent"
                                    border.width: 1
                                }
                            }
                        }
                    }

                    Message {
                        visible: root.page === "shell"
                        text: (root.shellMode === "duplicates"
                            ? "Only duplicates will be removed. The newest copy of each command stays in history."
                            : "All saved commands will be removed.")
                            + " Open shells can write old commands back. Clear their in-memory history or close those sessions before confirming."
                    }
                }
            }

            Spotlight.SpotlightSeparator { theme: root.theme }

            Spotlight.SpotlightHeader {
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
                            const known = rows.reduce((sum, row) => sum + Math.max(0, row.bytes), 0);
                            return rows.some(row => row.bytes < 0) ? root.size(known) + " known" : root.size(known);
                        }
                        return report ? root.size(report.known_bytes) + (report.unknown_bytes ? " known" : "") : "—";
                    }
                }
            }

            Spotlight.SpotlightSeparator { theme: root.theme }

            Spotlight.SpotlightFooter {
                theme: root.theme
                description: root.page === "select" ? root.problem : ""
                shortcuts: root.page === "select" ? [
                    { keys: ["↑", "↓"], label: "Navigate" },
                    { keys: ["Space"], label: "Select" },
                    { keys: ["Esc"], label: "Close" }
                ] : [{ keys: ["Esc"], label: root.page === "result" ? "Close" : "Back" }]

                Spotlight.SpotlightAction {
                    theme: root.actionTheme
                    enabled: !root.busy && (root.page === "select" ? root.chosen.length > 0
                        : root.page === "review" || root.page === "shell" ? root.canConfirm : root.page === "result")
                    text: root.page === "select" ? "Clean"
                        : root.page === "review" && root.wantsShell ? "Continue"
                        : root.page === "result" ? "Done" : "Confirm"
                    onClicked: root.enter()
                }
            }
        }
    }
}
