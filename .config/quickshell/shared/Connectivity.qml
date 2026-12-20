pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import Quickshell
import Quickshell.Io
import Quickshell.Wayland
import Quickshell.Widgets
import "." as Arch
import "motion" as Motion

ShellRoot {
    id: root
    property var sessionTheme: null
    Arch.PopupTheme { id: defaultTheme; active: !root.sessionTheme }
    readonly property var themeSource: sessionTheme ?? defaultTheme
    readonly property var theme: themeSource.values
    readonly property string helper: Quickshell.env("HOME") + "/.local/bin/arch"
    property string kind: "network"
    readonly property bool network: kind === "network"
    property var networkState: null
    property var bluetoothState: null
    property bool networkReady: false
    property bool bluetoothReady: false
    readonly property var state: network ? networkState : bluetoothState
    readonly property var connectedDevices: bluetoothState?.devices.filter(item => item.connected) ?? []
    readonly property var pairedDevices: bluetoothState?.devices.filter(item => item.paired && !item.connected) ?? []
    readonly property var availableDevices: bluetoothState?.devices.filter(item => !item.paired && !item.connected) ?? []
    readonly property bool bluetoothPowered: bluetoothState?.adapters.some(adapter => adapter.powered) ?? false
    property bool opened: false
    property string monitor: ""
    property int distance: 46
    property int left: 8
    property bool bottom: false
    property bool discovering: false
    property string detailKey: ""
    property string forgetKey: ""
    property string infoKey: ""
    property bool vpnOpen: false
    property string error: ""
    property bool backendStarted: false
    property int revision: 0
    property int requestId: 0
    property var pending: ({})
    readonly property bool handingOffFocus: Object.values(pending)
        .some(job => job.revision === revision && job.yieldFocus)

    function send(payload) {
        if (backendStarted)
            backend.write(JSON.stringify(payload) + "\n");
    }

    function close() {
        opened = false;
        send({ kind, action: "visible", enabled: false });
        if (!sessionTheme)
            idle.restart();
    }

    function toggle(menu: string, output: string, top: int, x: int, fromBottom: bool): bool {
        const same = opened && kind === menu;
        close();
        if (same)
            return false;
        idle.stop();
        kind = menu;
        monitor = output;
        distance = top;
        left = x;
        bottom = fromBottom;
        error = "";
        detailKey = "";
        forgetKey = "";
        infoKey = "";
        vpnOpen = false;
        scroll.contentY = 0;
        ++revision;
        if (!backend.running) backend.running = true;
        opened = true;
        send({ kind, action: "visible", enabled: true });
        return true;
    }

    function action(operation: string, key: string, value: var) {
        const slot = kind + ":" + (key || operation);
        if (pending[slot] || !backendStarted)
            return;
        const id = ++requestId;
        const nativeDialog = ["hidden", "create", "information"].includes(operation)
            || (network && operation === "connect" && !!state?.available.find(row => row.key === key)?.secure);
        error = "";
        pending = Object.assign({}, pending, { [slot]: {
            id, value, revision, nativeDialog, yieldFocus: nativeDialog || operation === "pair"
        } });
        send({ kind, action: operation, key, enabled: value === true, id });
    }

    function finish(completed) {
        if (!completed?.length)
            return;
        const jobs = Object.assign({}, pending);
        let handoffComplete = false;
        for (const job of completed)
            for (const slot of Object.keys(jobs))
                if (jobs[slot].id === job.id) {
                    if (jobs[slot].revision === revision) {
                        if (job.error)
                            error = job.error;
                        else if (jobs[slot].nativeDialog)
                            handoffComplete = true;
                    }
                    delete jobs[slot];
                    break;
                }
        if (handoffComplete && opened)
            close();
        pending = jobs;
    }

    function launchSettings(vpn: bool) {
        close();
        Quickshell.execDetached(network
            ? (vpn ? ["nm-connection-editor", "--show", "--type=vpn"] : ["nm-connection-editor"])
            : ["blueman-manager"]);
    }

    Component.onCompleted: {
        const initial = Quickshell.env("ARCH_CONNECTIVITY_OPEN");
        if (!sessionTheme && initial)
            toggle(...JSON.parse(initial));
    }

    Timer { id: idle; interval: 60000; onTriggered: Qt.quit() }

    Motion.PopupCommand {
        name: "connectivity"
        receive: args => root.toggle(...args)
    }

    Motion.TooltipLease {
        executable: root.helper
        module: "custom-network_popup"
        wanted: root.opened && root.network
    }
    Motion.TooltipLease {
        executable: root.helper
        module: "custom-bluetooth_popup"
        wanted: root.opened && !root.network
    }

    Process {
        id: backend
        running: true
        stdinEnabled: true
        command: [root.helper, "__connectivity"]
        onStarted: {
            root.backendStarted = true;
            root.send({ kind: root.kind, action: "visible", enabled: root.opened });
        }
        onExited: {
            root.backendStarted = false;
            root.pending = ({});
            root.discovering = false;
            root.error = "Connectivity service has stopped.";
        }
        stdout: SplitParser {
            onRead: line => {
                const message = JSON.parse(line);
                if (message.kind === "network" && message.data !== undefined) {
                    root.networkState = message.data;
                    root.networkReady = true;
                }
                if (message.kind === "bluetooth" && message.data !== undefined) {
                    root.bluetoothState = message.data;
                    root.bluetoothReady = true;
                }
                if (message.discovering !== undefined)
                    root.discovering = message.discovering;
                root.finish(message.completed);
                if (!message.kind && message.error && !root.network && root.opened)
                    root.error = message.error;
            }
        }
    }

    component Label: Text {
        color: root.theme.text ?? "transparent"
        font.family: root.theme.fontFamily ?? Qt.application.font.family
        font.pixelSize: 13
        font.weight: Font.Normal
        textFormat: Text.PlainText
        elide: Text.ElideRight
        verticalAlignment: Text.AlignVCenter
    }

    component Rule: Rectangle {
        width: parent.width
        height: 1
        color: root.theme.border ?? "transparent"
    }

    component Icon: Arch.LucideIcon {
        color: root.theme.muted ?? "transparent"
        font.pixelSize: 16
    }

    component Action: AbstractButton {
        id: action
        property string iconName: ""
        property string status: ""
        property color statusColor: root.theme.muted ?? "transparent"
        implicitHeight: 34
        hoverEnabled: true
        focusPolicy: Qt.StrongFocus
        Accessible.name: status ? text + ", " + status : text
        Keys.onReturnPressed: event => {
            if (enabled) clicked();
            event.accepted = true;
        }
        background: Rectangle {
            radius: root.theme.rowRadius ?? 8
            color: action.visualFocus ? (root.theme.hoverBorder ?? "transparent")
                  : action.hovered || action.down ? (root.theme.hover ?? "transparent") : "transparent"
            Behavior on color { ColorAnimation { duration: Motion.PopupMotion.duration("hover") } }
        }
        contentItem: RowLayout {
            spacing: 7
            Icon { text: action.iconName; visible: text !== ""; Layout.preferredWidth: 20 }
            Label { text: action.text; font.weight: Font.Medium; Layout.fillWidth: true; Layout.minimumWidth: 0 }
            Label { text: action.status; font.weight: Font.Medium; visible: text !== ""; color: action.statusColor; font.pixelSize: 11 }
        }
        leftPadding: 8
        rightPadding: 8
    }

    component ToggleRow: Arch.ToggleSwitch {
        property string operation
        width: parent.width - 24
        x: 12
        height: 34
        theme: root.theme
        pendingValue: root.pending[root.kind + ":" + operation]?.value ?? null
        onRequested: enabled => root.action(operation, "", enabled)
    }

    component RefreshButton: Action {
        id: refresh
        required property bool spinning
        implicitWidth: 28
        // Keep the button padding and hover surface. Bypass the text row's
        // label spacing and center the square SVG even at odd button heights.
        contentItem: Item {
            Icon {
                id: glyph
                text: "refresh-cw"
                anchors.centerIn: parent
                anchors.alignWhenCentered: false
                width: font.pixelSize
                height: width
                transformOrigin: Item.Center
                NumberAnimation on rotation {
                    running: refresh.spinning
                    from: 0
                    to: 360
                    duration: 800
                    easing.type: Easing.Linear
                    loops: Animation.Infinite
                    onStopped: glyph.rotation = 0
                }
            }
        }
    }

    component Heading: RowLayout {
        id: heading
        property string text
        property string tool: ""
        property bool spinning: false
        readonly property alias refreshButton: button
        signal triggered()
        x: 12
        width: parent.width - 24
        height: 27
        Label { text: parent.text; font.weight: Font.DemiBold; Layout.fillWidth: true; color: root.theme.muted ?? "transparent"; font.pixelSize: 11 }
        RefreshButton {
            id: button
            Accessible.name: heading.tool
            visible: heading.tool !== ""
            spinning: root.opened && visible && heading.spinning
            onClicked: heading.triggered()
        }
    }

    function deviceIcon(value) {
        switch (value) {
        case "audio-headset":
        case "audio-headphones": return "headphones";
        case "audio-speakers":
        case "audio-card": return "speaker";
        case "input-keyboard": return "keyboard";
        case "input-mouse":
        case "input-tablet": return "monitor";
        case "phone": return "monitor";
        case "computer": return "monitor";
        default: return "bluetooth";
        }
    }

    component SignalStrength: Canvas {
        id: signalIcon
        property int strength: 0
        property color tint: root.theme.muted ?? "transparent"
        implicitWidth: 18
        implicitHeight: 18
        onStrengthChanged: requestPaint()
        onTintChanged: requestPaint()
        onPaint: {
            const ctx = getContext("2d");
            ctx.reset();
            ctx.lineCap = "round";
            ctx.lineWidth = 1.5;
            for (let i = 0; i < 3; ++i) {
                ctx.globalAlpha = signalIcon.strength >= i * 25 + 5 ? 1 : 0.22;
                ctx.strokeStyle = signalIcon.tint;
                ctx.beginPath();
                ctx.arc(9, 14, 3.7 + i * 3, -2.38, -0.76);
                ctx.stroke();
            }
            ctx.globalAlpha = 1;
            ctx.fillStyle = signalIcon.tint;
            ctx.beginPath();
            ctx.arc(9, 14, 1, 0, Math.PI * 2);
            ctx.fill();
        }
    }

    component ItemList: ListView {
        id: list
        property var entries: []
        property bool wireless: false
        property bool activeNetwork: false
        property bool vpnList: false
        property string emptyText: ""
        readonly property var byKey: new Map(entries.map(row => [row.key, row]))
        readonly property int rowHeight: 34
        property int limit: 4
        width: parent.width - 16
        x: 8
        height: count ? Math.min(limit, count) * rowHeight : rowHeight
        clip: true
        reuseItems: true
        boundsBehavior: Flickable.StopAtBounds
        currentIndex: -1
        model: rows
        Motion.PopupRows { id: rows }
        HoverHandler { id: mouse }

        onEntriesChanged: synchronize()
        Component.onCompleted: synchronize()

        function moveFocus(index, step) {
            const next = Math.min(count - 1, Math.max(0, index + step));
            if (next < 0) return;
            if (!itemAtIndex(next)) {
                positionViewAtIndex(next, ListView.Contain);
                forceLayout();
            }
            itemAtIndex(next)?.forceActiveFocus();
        }

        function synchronize() {
            const latest = entries.map(row => row.key);
            if (mouse.hovered) {
                const existing = rows.projectedKeys.filter(key => byKey.has(key));
                const keys = new Set(existing);
                rows.reconcile(existing.concat(latest.filter(key => !keys.has(key))));
            } else {
                rows.reconcile(latest);
            }
        }

        Label {
            x: 4
            anchors.verticalCenter: parent.verticalCenter
            width: parent.width - 8
            visible: list.count === 0
            text: list.emptyText
            font.pixelSize: 11
            color: root.theme.muted ?? "transparent"
        }

        delegate: Action {
            id: row
            required property int index
            required property string entryKey
            readonly property var entry: list.byKey.get(entryKey)
            width: list.width
            height: list.rowHeight
            readonly property bool working: !!root.pending[root.kind + ":" + entryKey]
            enabled: !!entry && !working
            text: entry?.name ?? ""
            status: working ? "Working…" : list.vpnList ? (entry?.active ? "Disconnect" : "Connect") : list.wireless
                ? (list.activeNetwork ? "Connected" : entry?.profile ? "Saved" : (entry ? entry.signal + "%" : ""))
                : (entry?.connected ? "Connected" : entry?.paired ? "Paired" : "")
            statusColor: list.activeNetwork || entry?.connected ? (root.theme.success ?? "#8fa88b") : (root.theme.muted ?? "transparent")
            Accessible.name: row.text + (row.status ? ", " + row.status : "") + (entry?.secure ? ", secured" : "")
            onClicked: {
                if (list.vpnList) root.action("vpn", entryKey, null);
                else if (list.wireless && !list.activeNetwork) root.action("connect", entryKey, null);
                else {
                    root.detailKey = root.detailKey === entryKey ? "" : entryKey;
                    root.forgetKey = "";
                }
            }
            Keys.onUpPressed: list.moveFocus(index, -1)
            Keys.onDownPressed: list.moveFocus(index, 1)
            onActiveFocusChanged: if (activeFocus && index >= 0)
                list.positionViewAtIndex(index, ListView.Contain)

            contentItem: RowLayout {
                spacing: 6
                SignalStrength {
                    visible: list.wireless
                    strength: row.entry?.signal ?? 0
                    Layout.preferredWidth: 18
                    Layout.preferredHeight: 18
                }
                Item {
                    visible: !list.wireless
                    Layout.preferredWidth: 18
                    Layout.preferredHeight: 18
                    readonly property string deviceType: row.entry?.icon ?? ""
                    readonly property string systemIcon: ["input-mouse", "input-tablet", "phone"].includes(deviceType)
                        && Quickshell.hasThemeIcon(deviceType) ? deviceType : ""
                    Icon { anchors.centerIn: parent; visible: !parent.systemIcon; text: list.vpnList ? "shield-check" : root.deviceIcon(parent.deviceType) }
                    Image {
                        anchors.fill: parent
                        visible: !!parent.systemIcon
                        source: visible ? Quickshell.iconPath(parent.systemIcon) : ""
                        sourceSize: Qt.size(18, 18)
                        asynchronous: true
                    }
                }
                Label { text: row.text; font.weight: Font.Medium; Layout.fillWidth: true; Layout.minimumWidth: 0 }
                Icon { visible: row.entry?.secure ?? false; text: "lock"; font.pixelSize: 12; Layout.preferredWidth: 13 }
                Label { text: row.status; font.weight: Font.Medium; visible: text !== ""; color: row.statusColor; font.pixelSize: 11 }
                Label {
                    visible: row.entry?.battery != null
                    text: visible ? row.entry.battery + "%" : ""
                    font.weight: Font.Medium
                    color: root.theme.muted ?? "transparent"
                    font.pixelSize: 11
                }
                Icon { visible: list.activeNetwork || (!list.wireless && !list.vpnList); text: "ellipsis"; font.pixelSize: 14; Layout.preferredWidth: 14 }
            }
        }
    }

    Motion.AnchoredPopup {
        id: popup
        screen: Quickshell.screens.find(output => output.name === root.monitor) ?? Quickshell.screens[0]
        opened: root.opened && root.themeSource.ready
        focusEnabled: !root.handingOffFocus
        WlrLayershell.namespace: "arch-connectivity"
        card: cardItem
        anchorDistance: root.distance
        anchorLeft: root.left
        bottom: root.bottom
        dynamicHeight: true
        naturalContentHeight: header.height + 2 + sections.implicitHeight + footer.height
        onDismissed: root.close()

        ClippingRectangle {
            id: cardItem
            width: Math.min(330, (popup.screen?.width ?? 330) - 16)
            height: popup.presentationHeight
            y: popup.cardY
            opacity: popup.fade * (root.theme.opacity ?? 1)
            radius: root.theme.panelRadius ?? 12
            readonly property color baseSurface: root.theme.surface ?? "transparent"
            // ClippingRectangle accepts a single fill. Use the gradient midpoint.
            readonly property color tone: root.theme.hoverText ?? baseSurface
            readonly property color smoke: Qt.tint(baseSurface, Qt.rgba(tone.r, tone.g, tone.b, 0.0125))
            color: Qt.rgba(smoke.r, smoke.g, smoke.b, baseSurface.a * 0.95)
            border.width: 1
            border.color: "transparent"
            contentInsideBorder: false
            clip: true
            focus: true
            Keys.onEscapePressed: root.close()

            ColumnLayout {
                anchors.fill: parent
                spacing: 0

                Item {
                    id: header
                    Layout.fillWidth: true
                    Layout.preferredHeight: 38
                    height: 38
                    Icon {
                        x: 12
                        anchors.verticalCenter: parent.verticalCenter
                        text: root.network ? "wifi" : "bluetooth"
                    }
                    Label {
                        x: 37
                        anchors.verticalCenter: parent.verticalCenter
                        text: root.network ? "Network" : "Bluetooth"
                        font.weight: Font.DemiBold
                    }
                    Action {
                        anchors.right: parent.right
                        anchors.rightMargin: 6
                        anchors.verticalCenter: parent.verticalCenter
                        width: 34
                        iconName: "settings"
                        Accessible.name: root.network ? "Network Settings" : "Bluetooth Settings"
                        onClicked: root.launchSettings(false)
                    }
                }
                Rule { Layout.fillWidth: true; Layout.preferredHeight: 1 }

                Flickable {
                    id: scroll
                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    Layout.minimumHeight: 0
                    contentWidth: width
                    contentHeight: sections.implicitHeight
                    boundsBehavior: Flickable.StopAtBounds
                    clip: true

                    Column {
                        id: sections
                        width: scroll.width

                        Label {
                            visible: !root.state
                            x: 12
                            width: parent.width - 24
                            height: 34
                            text: root.error || (root.network
                                ? root.networkReady ? "NetworkManager unavailable" : "Loading…"
                                : root.bluetoothReady ? "BlueZ unavailable" : "Loading…")
                            color: root.theme.muted ?? "transparent"
                        }

                        Column {
                            visible: root.network && !!root.networkState
                            width: parent.width
                            ToggleRow { text: "Networking"; operation: "networking"; value: root.networkState?.networking ?? false }
                            ToggleRow {
                                text: "Wi-Fi"; operation: "wifi"; value: root.networkState?.wifi ?? false
                                enabled: (root.networkState?.hardware ?? false) && (root.networkState?.networking ?? false)
                            }
                            Rule {}

                            Heading { text: "Connected network" }
                            ItemList {
                                wireless: true; activeNetwork: true; limit: 2
                                entries: root.networkState?.connected ?? []
                                emptyText: "No Wi-Fi connection"
                            }
                            Column {
                                width: parent.width
                                visible: !!root.detailKey && (root.networkState?.connected.some(row => row.key === root.detailKey) ?? false)
                                Action {
                                    x: 8; width: parent.width - 16; text: "Connection Information"; iconName: "info"
                                    onClicked: root.action("information", "", null)
                                }
                                Action {
                                    x: 8; width: parent.width - 16; text: "Disconnect"; iconName: "x"
                                    enabled: !root.pending["network:" + root.detailKey]
                                    onClicked: root.action("disconnect", root.detailKey, null)
                                }
                            }
                            Heading {
                                id: wifiHeading
                                text: "Available networks"
                                tool: root.networkState?.wifi ? "Refresh Wi-Fi networks" : ""
                                spinning: !!root.pending["network:scan"]
                                onTriggered: root.action("scan", "", null)
                            }
                            ItemList {
                                wireless: true
                                entries: root.networkState?.available ?? []
                                emptyText: root.networkState?.wifi ? "No other networks found" : "Wi-Fi is off"
                            }
                            Action {
                                x: 8; width: parent.width - 16; text: "Connect to Hidden Network"; iconName: "wifi"
                                enabled: root.networkState?.wifi ?? false
                                onClicked: root.action("hidden", "", null)
                            }
                            Action {
                                x: 8; width: parent.width - 16; text: "Create Wi-Fi Network"; iconName: "wifi"
                                visible: root.networkState?.canCreate ?? false
                                enabled: root.networkState?.wifi ?? false
                                onClicked: root.action("create", "", null)
                            }
                            Rule {}
                            Action {
                                x: 8; width: parent.width - 16; text: "Ethernet"; iconName: "plug"
                                status: root.networkState?.ethernet.some(iface => iface.connected) ? "Connected"
                                    : root.networkState?.ethernet.length ? "Disconnected" : "Unavailable"
                                enabled: false
                            }
                            Action {
                                x: 8; width: parent.width - 16; text: "VPN Connections"; iconName: "shield-check"
                                status: root.vpnOpen ? "−" : "+"
                                onClicked: root.vpnOpen = !root.vpnOpen
                            }
                            Column {
                                width: parent.width
                                visible: root.vpnOpen
                                ItemList {
                                    vpnList: true
                                    entries: root.networkState?.vpn ?? []
                                    emptyText: "No VPN profiles"
                                }
                                Action {
                                    x: 8; width: parent.width - 16; text: "Configure VPN"; iconName: "settings"
                                    onClicked: root.launchSettings(true)
                                }
                            }
                        }

                        Column {
                            width: parent.width
                            visible: !root.network && !!root.bluetoothState
                            ToggleRow {
                                text: "Bluetooth"; operation: "power"; value: root.bluetoothPowered
                                enabled: (root.bluetoothState?.adapters.length ?? 0) > 0
                            }
                            Rule {}
                            Heading { text: "Connected devices" }
                            ItemList { entries: root.connectedDevices; emptyText: "No connected devices"; limit: 3 }
                            Heading { text: "Paired devices" }
                            ItemList { entries: root.pairedDevices; emptyText: "No paired devices"; limit: 3 }
                            Heading {
                                id: bluetoothHeading
                                text: "Available devices"
                                tool: root.bluetoothPowered ? (root.discovering ? "Stop discovery" : "Discover devices") : ""
                                spinning: root.discovering || !!root.pending["bluetooth:discover"]
                                onTriggered: root.action("discover", "", !root.discovering)
                            }
                            ItemList {
                                entries: root.bluetoothPowered ? root.availableDevices : []
                                emptyText: root.bluetoothPowered ? "No available devices" : "Bluetooth is off"
                            }
                            Column {
                                width: parent.width
                                readonly property var device: root.bluetoothState?.devices.find(item => item.key === root.detailKey)
                                visible: root.bluetoothPowered && !!device
                                Label {
                                    x: 12; width: parent.width - 24; height: 24
                                    text: parent.device?.name ?? ""
                                    font.weight: /[\u1000-\u109f\ua9e0-\ua9ff\uaa60-\uaa7f]/.test(text) ? Font.Medium : Font.DemiBold
                                    color: root.theme.muted ?? "transparent"
                                }
                                Action {
                                    x: 8; width: parent.width - 16
                                    text: parent.device?.connected ? "Disconnect" : parent.device?.paired ? "Connect" : "Pair"
                                    iconName: "bluetooth"
                                    enabled: !root.pending["bluetooth:" + root.detailKey]
                                    onClicked: root.action(parent.device?.connected ? "disconnect" : parent.device?.paired ? "connect" : "pair",
                                                           root.detailKey, null)
                                }
                                Action {
                                    x: 8; width: parent.width - 16
                                    visible: parent.device?.paired ?? false
                                    text: root.forgetKey === root.detailKey ? "Confirm Forget Device" : "Forget Device"
                                    iconName: "trash"
                                    enabled: !root.pending["bluetooth:" + root.detailKey]
                                    onClicked: {
                                        if (root.forgetKey === root.detailKey) root.action("forget", root.detailKey, null);
                                        else root.forgetKey = root.detailKey;
                                    }
                                }
                                Action {
                                    x: 8; width: parent.width - 16; text: "Device Information"; iconName: "info"
                                    onClicked: root.infoKey = root.infoKey === root.detailKey ? "" : root.detailKey
                                }
                                Label {
                                    x: 12; width: parent.width - 24; height: 28
                                    visible: root.infoKey === root.detailKey && !!parent.device
                                    text: [parent.device?.address, parent.device?.connected ? "Connected"
                                        : parent.device?.paired ? "Paired" : "Unpaired"].filter(Boolean).join(" · ")
                                    color: root.theme.muted ?? "transparent"
                                    font.pixelSize: 11
                                }
                            }
                        }

                        Label {
                            x: 12
                            width: parent.width - 24
                            height: 34
                            visible: root.error !== "" && !!root.state
                            text: root.error
                            color: root.theme.error ?? "#b87c7c"
                        }
                    }
                }
                Rule { Layout.fillWidth: true; Layout.preferredHeight: 1 }
                Action {
                    id: footer
                    Layout.fillWidth: true
                    Layout.leftMargin: 4
                    Layout.rightMargin: 4
                    Layout.preferredHeight: 34
                    text: root.network ? "Network Settings" : "Bluetooth Settings"
                    iconName: "settings"
                    onClicked: root.launchSettings(false)
                }
            }
        }
    }
}
