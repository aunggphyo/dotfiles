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
    property bool opened: Quickshell.env("ARCH_SSH_PRELOAD") !== "1"

    readonly property color popupSurface: theme.surface || "#1c1c1e"
    readonly property color foreground: theme.text || "#d1d1d6"
    readonly property color secondary: theme.muted || "#98989d"
    readonly property int borderWidth: 1
    readonly property color borderColor: theme.border || "#2c2c2e"
    readonly property color highlight: theme.hover || "#252527"
    readonly property color highlightText: theme.hoverText || "#f0f0f2"
    readonly property color accent: theme.accent || "#f0f0f2"
    readonly property color hoverBorder: theme.hoverBorder || "#38383a"
    readonly property color dangerColor: "#f38ba8"
    readonly property string fontFamily: theme.fontFamily || "JetBrainsMono Nerd Font"

    // Backend state
    property var hosts: []
    property var keyFiles: []
    property bool vaultExists: false
    property bool unlocked: false
    property string vaultPath: ""
    property var sshSettings: ({
        defaultPort: 22,
        defaultUsername: "",
        autoLockSeconds: 300,
        terminal: "auto",
        lockOnConnect: true
    })

    // UI navigation & selection state
    property string view: "list" // "list" | "form" | "settings"
    property int selectedIndex: 0
    property string errorText: ""
    property var activeBackend: null
    property bool animateHeight: false
    property bool backendReady: false

    // Context menu & modal overlays
    property var contextHost: null
    property int contextIndex: 0
    property string deleteTarget: ""
    property string promptKind: "" // "" | "unlock" | "connect_master" | "connect_passphrase"
    property string promptHostName: ""
    property bool promptCreating: false
    property string promptMessage: ""

    // Single-form state
    property var formSource: null
    property bool formDuplicate: false
    property bool formHadCredential: false
    property string formOldAuth: "key"
    property string formAuth: "key"
    property string formKeyMode: "config"
    property bool formReplaceCredential: false
    property bool formNeedsMaster: false

    // Settings page local state
    property int settingsAutoLock: 300
    property var terminalOptions: []
    property string settingsTerminal: "auto"
    property bool settingsLockOnConnect: true
    property bool settingsShowRekey: false

    readonly property var filteredHosts: filterHosts(searchInput.text)

    function filterHosts(query: string): var {
        const words = query.toLowerCase().trim().split(/\s+/).filter(Boolean);
        if (!words.length)
            return hosts;
        return hosts.filter(h => {
            const hay = (h.name + " " + h.displayUser + "@" + h.hostname + " " + h.alias).toLowerCase();
            return words.every(w => hay.includes(w));
        });
    }

    function sendOp(payload) {
        if (!activeBackend || !activeBackend.running)
            return;
        activeBackend.write(JSON.stringify(payload) + "\n");
    }

    function clearSecrets() {
        lockMasterInput.text = "";
        lockConfirmInput.text = "";
        formPasswordInput.text = "";
        formPassphraseInput.text = "";
        formMasterInput.text = "";
        formConfirmInput.text = "";
        modalSecretInput.text = "";
        modalConfirmInput.text = "";
        rekeyCurrentInput.text = "";
        rekeyNewInput.text = "";
        rekeyConfirmInput.text = "";
    }

    function spawnBackend() {
        if (activeBackend && activeBackend.running) {
            sendOp({ op: "refresh" });
            return;
        }
        const proc = backendComponent.createObject(root);
        activeBackend = proc;
        proc.running = true;
    }

    function closeBackend(connected) {
        if (!activeBackend)
            return;
        if (!connected && activeBackend.running) {
            sendOp({ op: "quit" });
        }
        activeBackend = null;
    }

    function setOpened(value: bool) {
        if (value === opened && (!value || activeBackend))
            return;
        if (value) {
            animateHeight = false;
            backendReady = false;
            unlocked = false;
            hosts = [];
            errorText = "";
            view = "list";
            contextHost = null;
            deleteTarget = "";
            promptKind = "";
            searchInput.text = "";
            selectedIndex = 0;
            clearSecrets();
            spawnBackend();
            opened = true;
        } else {
            animateHeight = false;
            backendReady = false;
            unlocked = false;
            hosts = [];
            clearSecrets();
            contextHost = null;
            deleteTarget = "";
            promptKind = "";
            view = "list";
            opened = false;
            closeBackend(false);
        }
    }

    function moveSelection(step: int) {
        if (!filteredHosts.length)
            return;
        selectedIndex = (selectedIndex + step + filteredHosts.length) % filteredHosts.length;
        hostList.positionViewAtIndex(selectedIndex, ListView.Contain);
    }

    function selectedHost() {
        if (selectedIndex < 0 || selectedIndex >= filteredHosts.length)
            return null;
        return filteredHosts[selectedIndex];
    }

    function openAddForm() {
        errorText = "";
        contextHost = null;
        formSource = null;
        formDuplicate = false;
        formHadCredential = false;
        formOldAuth = "key";
        formNameInput.text = "";
        formHostnameInput.text = "";
        formPortInput.text = String(sshSettings.defaultPort || 22);
        formUserInput.text = sshSettings.defaultUsername || "";
        formAuth = "key";
        formKeyMode = "config";
        formKeyPathInput.text = keyFiles.length > 0 ? keyFiles[0] : "";
        formReplaceCredential = true;
        formNeedsMaster = false;
        clearSecrets();
        view = "form";
        Qt.callLater(() => formNameInput.forceActiveFocus());
    }

    function openEditForm(host, duplicate: bool) {
        if (!host)
            return;
        errorText = "";
        contextHost = null;
        formSource = host.name;
        formDuplicate = duplicate;
        formHadCredential = !!host.hasCredential;
        formOldAuth = host.auth || "key";
        formNameInput.text = duplicate ? (host.name + " copy") : host.name;
        formHostnameInput.text = host.hostname || host.alias || "";
        formPortInput.text = String(host.port || sshSettings.defaultPort || 22);
        formUserInput.text = host.user || "";
        formAuth = host.auth || "key";
        formKeyMode = (host.auth === "key" && host.hasCredential) ? "import" : "config";
        formKeyPathInput.text = keyFiles.length > 0 ? keyFiles[0] : "";
        formReplaceCredential = !host.hasCredential;
        formNeedsMaster = false;
        clearSecrets();
        view = "form";
        Qt.callLater(() => {
            formNameInput.forceActiveFocus();
            formNameInput.selectAll();
        });
    }

    function openSettingsPage() {
        errorText = "";
        contextHost = null;
        settingsDefaultPortInput.text = String(sshSettings.defaultPort || 22);
        settingsDefaultUserInput.text = sshSettings.defaultUsername || "";
        settingsAutoLock = sshSettings.autoLockSeconds ?? 300;
        terminalOptions = [];
        settingsTerminal = sshSettings.terminal || "auto";
        sendOp({ op: "terminal_options" });
        settingsLockOnConnect = sshSettings.lockOnConnect ?? true;
        settingsShowRekey = false;
        clearSecrets();
        view = "settings";
        Qt.callLater(() => settingsDefaultPortInput.forceActiveFocus());
    }

    function submitHostForm() {
        errorText = "";
        const payload = {
            op: "save_host",
            source: formSource,
            duplicate: formDuplicate,
            name: formNameInput.text,
            hostname: formHostnameInput.text,
            port: formPortInput.text,
            user: formUserInput.text,
            auth: formAuth,
            keyMode: formKeyMode,
            keyPath: formKeyPathInput.text,
            passphrase: formPassphraseInput.text,
            password: formPasswordInput.text,
            replaceCredential: !formHadCredential || formAuth !== formOldAuth || formReplaceCredential,
            master: formNeedsMaster && formMasterInput.text ? formMasterInput.text : null,
            confirm: formNeedsMaster && !vaultExists && formConfirmInput.text ? formConfirmInput.text : null
        };
        sendOp(payload);
    }

    function submitSettings() {
        errorText = "";
        sendOp({
            op: "save_settings",
            defaultPort: settingsDefaultPortInput.text,
            defaultUsername: settingsDefaultUserInput.text,
            autoLockSeconds: settingsAutoLock,
            terminal: settingsTerminal,
            lockOnConnect: settingsLockOnConnect
        });
    }

    function submitRekey() {
        errorText = "";
        sendOp({
            op: "change_master",
            current: rekeyCurrentInput.text,
            next: rekeyNewInput.text,
            confirm: rekeyConfirmInput.text
        });
    }

    function connectHost(host) {
        if (!host)
            return;
        errorText = "";
        contextHost = null;
        if (host.hasCredential && !unlocked) {
            promptKind = "connect_master";
            promptHostName = host.name;
            promptCreating = false;
            promptMessage = "Enter master password to connect to " + host.name;
            modalSecretInput.text = "";
            modalConfirmInput.text = "";
            Qt.callLater(() => modalSecretInput.forceActiveFocus());
            return;
        }
        sendOp({ op: "connect", name: host.name });
    }

    function submitLockScreen() {
        errorText = "";
        sendOp({
            op: "unlock",
            master: lockMasterInput.text,
            confirm: !vaultExists ? lockConfirmInput.text : null
        });
    }

    function toggleVault() {
        errorText = "";
        if (unlocked) {
            sendOp({ op: "lock" });
        } else {
            Qt.callLater(() => lockMasterInput.forceActiveFocus());
        }
    }

    function submitModal() {
        errorText = "";
        if (promptKind === "unlock") {
            sendOp({
                op: "unlock",
                master: modalSecretInput.text,
                confirm: promptCreating ? modalConfirmInput.text : null
            });
        } else if (promptKind === "connect_master") {
            sendOp({
                op: "connect",
                name: promptHostName,
                master: modalSecretInput.text
            });
        } else if (promptKind === "connect_passphrase") {
            sendOp({
                op: "connect",
                name: promptHostName,
                passphrase: modalSecretInput.text
            });
        }
    }

    function openContextMenu(host) {
        if (!host)
            return;
        errorText = "";
        contextHost = host;
        contextIndex = 0;
    }

    function activateContextOption(index: int) {
        const host = contextHost;
        contextHost = null;
        if (!host)
            return;
        if (index === 0)
            connectHost(host);
        else if (index === 1)
            openEditForm(host, false);
        else if (index === 2)
            openEditForm(host, true);
        else if (index === 3) {
            deleteTarget = host.name;
        }
    }

    function handleBackendMessage(line: string) {
        if (!line)
            return;
        let msg;
        try {
            msg = JSON.parse(line);
        } catch (e) {
            return;
        }
        if (msg.event === "state") {
            const wasUnlocked = unlocked;
            const firstLoad = !backendReady;
            backendReady = true;
            vaultExists = !!msg.vaultExists;
            unlocked = !!msg.unlocked;
            vaultPath = msg.vaultPath || "";
            keyFiles = msg.keyFiles || [];
            if (msg.settings)
                sshSettings = msg.settings;
            hosts = msg.hosts || [];
            if (selectedIndex >= filteredHosts.length)
                selectedIndex = Math.max(0, filteredHosts.length - 1);
            errorText = "";
            if (!unlocked) {
                view = "list";
                contextHost = null;
                deleteTarget = "";
                promptKind = "";
                clearSecrets();
                Qt.callLater(() => {
                    lockMasterInput.forceActiveFocus();
                    if (firstLoad)
                        root.animateHeight = true;
                });
            } else {
                if (!wasUnlocked) {
                    lockMasterInput.text = "";
                    lockConfirmInput.text = "";
                    Qt.callLater(() => searchInput.forceActiveFocus());
                }
                if (firstLoad)
                    Qt.callLater(() => root.animateHeight = true);
            }
            if (promptKind === "unlock") {
                promptKind = "";
                modalSecretInput.text = "";
                modalConfirmInput.text = "";
                Qt.callLater(() => searchInput.forceActiveFocus());
            }
            if (view === "form") {
                clearSecrets();
                view = "list";
                Qt.callLater(() => searchInput.forceActiveFocus());
            }
            if (view === "settings" && settingsShowRekey && msg.rekeyed) {
                rekeyCurrentInput.text = "";
                rekeyNewInput.text = "";
                rekeyConfirmInput.text = "";
                settingsShowRekey = false;
            }
        } else if (msg.event === "terminal_options") {
            terminalOptions = msg.options;
            settingsTerminal = msg.terminal;
        } else if (msg.event === "locked") {
            unlocked = false;
            hosts = [];
            view = "list";
            contextHost = null;
            deleteTarget = "";
            promptKind = "";
            clearSecrets();
            Qt.callLater(() => lockMasterInput.forceActiveFocus());
        } else if (msg.event === "need_master") {
            if (msg.action === "save_host" && view === "form") {
                formNeedsMaster = true;
                errorText = msg.message || "";
                Qt.callLater(() => formMasterInput.forceActiveFocus());
            } else if (msg.action === "connect") {
                promptKind = "connect_master";
                promptHostName = msg.name || "";
                promptCreating = !!msg.creating;
                promptMessage = msg.message || "Enter master password";
                modalSecretInput.text = "";
                Qt.callLater(() => modalSecretInput.forceActiveFocus());
            }
        } else if (msg.event === "need_passphrase") {
            promptKind = "connect_passphrase";
            promptHostName = msg.name || "";
            promptCreating = false;
            promptMessage = "Enter private key passphrase for " + promptHostName;
            modalSecretInput.text = "";
            Qt.callLater(() => modalSecretInput.forceActiveFocus());
        } else if (msg.event === "connected") {
            clearSecrets();
            promptKind = "";
            contextHost = null;
            deleteTarget = "";
            view = "list";
            opened = false;
            activeBackend = null;
        } else if (msg.event === "error") {
            errorText = msg.message || "Operation failed";
        }
    }

    onFilteredHostsChanged: {
        selectedIndex = 0;
        if (hostList)
            hostList.positionViewAtBeginning();
    }

    Component {
        id: backendComponent
        Process {
            id: proc
            property bool isDetached: false
            command: [root.desktopHelper, "__ssh-ui"]
            stdinEnabled: true
            stdout: SplitParser {
                onRead: data => {
                    if (root.activeBackend === proc)
                        root.handleBackendMessage(data);
                    else {
                        try {
                            const parsed = JSON.parse(data);
                            if (parsed.event === "connected") {
                                root.handleBackendMessage(data);
                            }
                        } catch (e) {}
                    }
                }
            }
            onExited: {
                if (root.activeBackend === proc)
                    root.activeBackend = null;
                proc.destroy();
            }
        }
    }

    Process {
        id: themeProcess
        running: true
        command: [root.desktopHelper, "desktop", "popup-theme", "--style", root.waybarStylePath]
        stdout: StdioCollector { id: themeOutput }
        onExited: (code, status) => {
            if (code === 0 && status === 0 && themeOutput.text) {
                root.theme = JSON.parse(themeOutput.text);
                root.themeReady = true;
                if (root.opened && !root.activeBackend)
                    root.spawnBackend();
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

    IpcHandler {
        target: "ssh"
        function toggle(): void { root.setOpened(!root.opened); }
        function close(): void { root.setOpened(false); }
    }

    component IconButton: Button {
        id: btn
        property string iconGlyph: ""
        property string tip: ""
        property bool active: false
        focusPolicy: Qt.NoFocus
        implicitWidth: 26
        implicitHeight: 26
        padding: 0
        ToolTip.visible: hovered && tip !== ""
        ToolTip.delay: 400
        ToolTip.text: tip
        contentItem: Text {
            text: btn.iconGlyph
            color: btn.active || btn.hovered ? root.highlightText : root.secondary
            font.family: root.fontFamily
            font.pixelSize: 13
            horizontalAlignment: Text.AlignHCenter
            verticalAlignment: Text.AlignVCenter
        }
        background: Rectangle {
            radius: 6
            color: btn.hovered || btn.active ? root.highlight : "transparent"
            border.width: btn.hovered || btn.active ? 1 : 0
            border.color: root.hoverBorder
        }
    }

    component FormField: TextField {
        id: ff
        property string placeholder: ""
        placeholderText: placeholder
        placeholderTextColor: root.secondary
        color: root.foreground
        selectionColor: root.accent
        selectedTextColor: root.popupSurface
        font.family: root.fontFamily
        font.pixelSize: 13
        leftPadding: 10
        rightPadding: 10
        topPadding: 7
        bottomPadding: 7
        background: Rectangle {
            radius: 6
            color: root.highlight
            border.width: 1
            border.color: ff.activeFocus ? root.accent : root.borderColor
        }
    }

    component SegmentButton: Button {
        id: seg
        property bool selected: false
        focusPolicy: Qt.NoFocus
        padding: 0
        leftPadding: 10
        rightPadding: 10
        topPadding: 6
        bottomPadding: 6
        contentItem: Text {
            text: seg.text
            font.family: root.fontFamily
            font.pixelSize: 12
            font.weight: seg.selected ? Font.Medium : Font.Normal
            color: seg.selected ? root.highlightText : root.secondary
            horizontalAlignment: Text.AlignHCenter
            verticalAlignment: Text.AlignVCenter
        }
        background: Rectangle {
            radius: 6
            color: seg.selected ? root.hoverBorder : (seg.hovered ? root.highlight : "transparent")
            border.width: 1
            border.color: seg.selected ? root.accent : root.borderColor
        }
    }

    component ActionPill: Button {
        id: pill
        property bool primary: false
        focusPolicy: Qt.NoFocus
        padding: 0
        leftPadding: 12
        rightPadding: 12
        topPadding: 5
        bottomPadding: 5
        contentItem: Text {
            text: pill.text
            font.family: root.fontFamily
            font.pixelSize: 12
            font.weight: pill.primary ? Font.Medium : Font.Normal
            color: pill.hovered ? root.highlightText : (pill.enabled ? root.foreground : root.secondary)
            horizontalAlignment: Text.AlignHCenter
            verticalAlignment: Text.AlignVCenter
        }
        background: Rectangle {
            radius: 6
            color: pill.hovered ? root.hoverBorder : (pill.primary ? root.highlight : root.popupSurface)
            border.width: 1
            border.color: pill.hovered || pill.primary ? root.hoverBorder : root.borderColor
        }
    }

    PanelWindow {
        id: panel

        screen: Quickshell.screens.find(display => display.name === Hyprland.focusedMonitor?.name) ?? null
        visible: root.themeReady
        // Keep the Wayland surface stable while switching views inside the centered card.
        implicitWidth: 600 + 32
        implicitHeight: 680 + 32
        exclusionMode: ExclusionMode.Ignore
        color: "transparent"
        WlrLayershell.layer: WlrLayer.Overlay
        WlrLayershell.namespace: "ssh-manager"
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
            blur: 14
            offset: Qt.vector2d(0, 4)
            color: "#40000000"
        }

        Rectangle {
            id: card
            visible: root.opened
            anchors.centerIn: parent
            width: 600
            height: Math.min(680, layout.implicitHeight)
            Behavior on height {
                enabled: root.animateHeight && root.opened && panel.visible
                NumberAnimation { duration: 150; easing.type: Easing.OutCubic }
            }
            clip: true
            radius: 16
            color: root.popupSurface
            border.width: root.borderWidth
            border.color: root.borderColor
            opacity: root.theme.opacity ?? 1

            ColumnLayout {
                id: layout
                width: card.width
                spacing: 0

                // ===== HEADER =====
                RowLayout {
                    Layout.fillWidth: true
                    Layout.leftMargin: 20
                    Layout.rightMargin: 20
                    Layout.topMargin: 16
                    Layout.bottomMargin: 16
                    spacing: 10

                    // Locked header
                    Text {
                        visible: !root.unlocked
                        text: ""
                        color: root.secondary
                        font.family: root.fontFamily
                        font.pixelSize: 14
                        Layout.alignment: Qt.AlignVCenter
                    }
                    Text {
                        visible: !root.unlocked
                        Layout.fillWidth: true
                        text: (!root.backendReady || root.vaultExists) ? "Vault Locked" : "Set Master Password"
                        color: root.foreground
                        font.family: root.fontFamily
                        font.pixelSize: 15
                        font.weight: Font.Medium
                        Layout.alignment: Qt.AlignVCenter
                    }

                    // List view header (unlocked)
                    Text {
                        visible: root.unlocked && root.view === "list"
                        text: ""
                        color: root.secondary
                        font.family: root.fontFamily
                        font.pixelSize: 16
                        Layout.alignment: Qt.AlignVCenter
                    }

                    TextField {
                        id: searchInput
                        visible: root.unlocked && root.view === "list"
                        Layout.fillWidth: true
                        placeholderText: "Search SSH hosts..."
                        placeholderTextColor: root.secondary
                        color: root.foreground
                        selectionColor: root.accent
                        selectedTextColor: root.popupSurface
                        font.family: root.fontFamily
                        font.pixelSize: 16
                        padding: 0
                        background: null
                        Layout.alignment: Qt.AlignVCenter
                        enabled: root.unlocked && root.view === "list" && !root.contextHost && !root.deleteTarget && !root.promptKind
                        Keys.onUpPressed: root.moveSelection(-1)
                        Keys.onDownPressed: root.moveSelection(1)
                        Keys.onEscapePressed: root.setOpened(false)
                        onAccepted: root.connectHost(root.selectedHost())
                        Keys.onPressed: event => {
                            if (event.key === Qt.Key_F3 || ((event.modifiers & Qt.ControlModifier) && event.key === Qt.Key_N)) {
                                root.openAddForm();
                            } else if (event.key === Qt.Key_F4 || ((event.modifiers & Qt.ControlModifier) && event.key === Qt.Key_L)) {
                                root.toggleVault();
                            } else if (event.key === Qt.Key_F9 || ((event.modifiers & Qt.ControlModifier) && event.key === Qt.Key_Comma)) {
                                root.openSettingsPage();
                            } else if (event.key === Qt.Key_F2) {
                                root.openEditForm(root.selectedHost(), false);
                            } else if (event.key === Qt.Key_F5 || ((event.modifiers & Qt.ControlModifier) && event.key === Qt.Key_D)) {
                                root.openEditForm(root.selectedHost(), true);
                            } else if (event.key === Qt.Key_F8 || ((event.modifiers & Qt.ControlModifier) && event.key === Qt.Key_Delete)) {
                                const h = root.selectedHost();
                                if (h)
                                    root.deleteTarget = h.name;
                            } else if (event.key === Qt.Key_Menu || ((event.modifiers & Qt.ShiftModifier) && event.key === Qt.Key_F10)) {
                                root.openContextMenu(root.selectedHost());
                            } else {
                                return;
                            }
                            event.accepted = true;
                        }
                    }

                    IconButton {
                        visible: root.unlocked && root.view === "list"
                        iconGlyph: "+"
                        tip: "Add host (F3)"
                        onClicked: root.openAddForm()
                    }
                    IconButton {
                        visible: root.unlocked && root.view === "list"
                        iconGlyph: ""
                        tip: "Lock vault (F4)"
                        active: true
                        onClicked: root.toggleVault()
                    }
                    IconButton {
                        visible: root.unlocked && root.view === "list"
                        iconGlyph: ""
                        tip: "SSH Settings (F9)"
                        onClicked: root.openSettingsPage()
                    }

                    // Form / Settings header
                    IconButton {
                        visible: root.unlocked && root.view !== "list"
                        iconGlyph: ""
                        tip: "Back (Esc)"
                        onClicked: {
                            root.errorText = "";
                            root.clearSecrets();
                            root.view = "list";
                            Qt.callLater(() => searchInput.forceActiveFocus());
                        }
                    }
                    Text {
                        visible: root.unlocked && root.view !== "list"
                        Layout.fillWidth: true
                        text: root.view === "settings"
                            ? "SSH Settings"
                            : (root.formSource === null
                                ? "Add SSH Host"
                                : (root.formDuplicate ? "Duplicate " + root.formSource : "Edit " + root.formSource))
                        elide: Text.ElideRight
                        color: root.foreground
                        font.family: root.fontFamily
                        font.pixelSize: 15
                        font.weight: Font.Medium
                        Layout.alignment: Qt.AlignVCenter
                    }

                    Text {
                        text: "SSH"
                        color: root.secondary
                        font.family: root.fontFamily
                        font.pixelSize: 11
                        Layout.alignment: Qt.AlignVCenter
                    }
                }

                Rectangle {
                    Layout.fillWidth: true
                    Layout.leftMargin: 1
                    Layout.rightMargin: 1
                    Layout.preferredHeight: 1
                    color: root.borderColor
                }

                // ===== LOCKED VIEW =====
                ColumnLayout {
                    visible: !root.unlocked
                    opacity: !root.unlocked ? 1 : 0
                    Behavior on opacity {
                        enabled: root.animateHeight
                        NumberAnimation { duration: 120; easing.type: Easing.OutCubic }
                    }
                    Layout.fillWidth: true
                    Layout.leftMargin: 20
                    Layout.rightMargin: 20
                    Layout.topMargin: 18
                    Layout.bottomMargin: 18
                    spacing: 10

                    Text {
                        text: (!root.backendReady || root.vaultExists)
                            ? "Enter your master password to view SSH hosts"
                            : "Create a master password to protect your SSH hosts"
                        color: root.secondary
                        font.family: root.fontFamily
                        font.pixelSize: 12
                        wrapMode: Text.WordWrap
                        Layout.fillWidth: true
                    }

                    FormField {
                        id: lockMasterInput
                        Layout.fillWidth: true
                        placeholder: "Master password"
                        echoMode: TextInput.Password
                        Keys.onEscapePressed: root.setOpened(false)
                        onAccepted: {
                            if (root.backendReady && !root.vaultExists)
                                lockConfirmInput.forceActiveFocus();
                            else
                                root.submitLockScreen();
                        }
                    }

                    FormField {
                        id: lockConfirmInput
                        visible: root.backendReady && !root.vaultExists
                        Layout.fillWidth: true
                        placeholder: "Confirm master password"
                        echoMode: TextInput.Password
                        Keys.onEscapePressed: root.setOpened(false)
                        onAccepted: root.submitLockScreen()
                    }
                }

                // ===== LIST VIEW =====
                Item {
                    visible: root.unlocked && root.view === "list"
                    opacity: (root.unlocked && root.view === "list") ? 1 : 0
                    Behavior on opacity {
                        enabled: root.animateHeight
                        NumberAnimation { duration: 120; easing.type: Easing.OutCubic }
                    }
                    Layout.fillWidth: true
                    Layout.leftMargin: 8
                    Layout.rightMargin: 8
                    Layout.topMargin: 8
                    Layout.bottomMargin: 8
                    implicitHeight: root.filteredHosts.length > 0
                        ? Math.min(8, root.filteredHosts.length) * 56 + (Math.min(8, root.filteredHosts.length) - 1) * 4
                        : 76

                    ListView {
                        id: hostList
                        anchors.fill: parent
                        clip: true
                        spacing: 4
                        model: root.filteredHosts
                        currentIndex: -1
                        keyNavigationEnabled: false
                        boundsBehavior: Flickable.StopAtBounds

                        delegate: Rectangle {
                            id: hostRow
                            required property int index
                            required property var modelData
                            readonly property bool selected: index === root.selectedIndex
                            width: ListView.view.width
                            height: 56
                            radius: 8
                            color: selected || rowHover.hovered ? root.highlight : "transparent"

                            RowLayout {
                                anchors.fill: parent
                                anchors.leftMargin: 12
                                anchors.rightMargin: 12
                                anchors.topMargin: 8
                                anchors.bottomMargin: 8
                                spacing: 12

                                Item {
                                    Layout.preferredWidth: 26
                                    Layout.preferredHeight: 26
                                    Layout.alignment: Qt.AlignVCenter
                                    Text {
                                        anchors.centerIn: parent
                                        text: ""
                                        font.family: "Symbols Nerd Font Mono"
                                        font.pixelSize: 22
                                        color: hostRow.selected ? root.accent : root.foreground
                                    }
                                }

                                ColumnLayout {
                                    Layout.fillWidth: true
                                    Layout.alignment: Qt.AlignVCenter
                                    spacing: 1

                                    Text {
                                        Layout.fillWidth: true
                                        text: hostRow.modelData.name
                                        textFormat: Text.PlainText
                                        elide: Text.ElideRight
                                        font.family: root.fontFamily
                                        font.pixelSize: 14
                                        font.weight: Font.Medium
                                        color: hostRow.selected ? root.accent : root.foreground
                                    }

                                    Text {
                                        Layout.fillWidth: true
                                        text: {
                                            const addr = hostRow.modelData.hostname || hostRow.modelData.alias;
                                            const base = hostRow.modelData.displayUser ? (hostRow.modelData.displayUser + "@" + addr) : addr;
                                            return (hostRow.modelData.port && hostRow.modelData.port !== 22)
                                                ? (base + ":" + hostRow.modelData.port)
                                                : base;
                                        }
                                        textFormat: Text.PlainText
                                        elide: Text.ElideRight
                                        font.family: root.fontFamily
                                        font.pixelSize: 12
                                        color: hostRow.selected ? root.foreground : root.secondary
                                        opacity: hostRow.selected ? 0.85 : 0.78
                                    }
                                }

                                Text {
                                    Layout.alignment: Qt.AlignVCenter
                                    text: ""
                                    font.family: "Symbols Nerd Font Mono"
                                    font.pixelSize: 15
                                    color: hostRow.selected ? root.accent : root.secondary
                                }
                            }

                            HoverHandler {
                                id: rowHover
                                cursorShape: Qt.PointingHandCursor
                                onHoveredChanged: {
                                    if (hovered && !root.contextHost && !root.deleteTarget && !root.promptKind)
                                        root.selectedIndex = hostRow.index;
                                }
                            }
                            TapHandler {
                                acceptedButtons: Qt.LeftButton
                                onTapped: {
                                    root.selectedIndex = hostRow.index;
                                    root.connectHost(hostRow.modelData);
                                }
                            }
                            TapHandler {
                                acceptedButtons: Qt.RightButton
                                onTapped: {
                                    root.selectedIndex = hostRow.index;
                                    root.openContextMenu(hostRow.modelData);
                                }
                            }
                        }
                    }

                    Text {
                        anchors.centerIn: parent
                        visible: root.filteredHosts.length === 0
                        text: searchInput.text.trim() !== ""
                            ? "No matching SSH hosts"
                            : "No SSH hosts configured · Press + or F3 to add"
                        color: root.secondary
                        font.family: root.fontFamily
                        font.pixelSize: 13
                    }
                }

                // ===== SINGLE-FORM ADD / EDIT VIEW =====
                ColumnLayout {
                    visible: root.unlocked && root.view === "form"
                    opacity: (root.unlocked && root.view === "form") ? 1 : 0
                    Behavior on opacity {
                        enabled: root.animateHeight
                        NumberAnimation { duration: 120; easing.type: Easing.OutCubic }
                    }
                    Layout.fillWidth: true
                    Layout.leftMargin: 20
                    Layout.rightMargin: 20
                    Layout.topMargin: 14
                    Layout.bottomMargin: 14
                    spacing: 10

                    Keys.onEscapePressed: {
                        root.errorText = "";
                        root.clearSecrets();
                        root.view = "list";
                        Qt.callLater(() => searchInput.forceActiveFocus());
                    }
                    Keys.onPressed: event => {
                        if ((event.modifiers & Qt.ControlModifier) && (event.key === Qt.Key_Return || event.key === Qt.Key_Enter)) {
                            root.submitHostForm();
                            event.accepted = true;
                        }
                    }

                    RowLayout {
                        Layout.fillWidth: true
                        spacing: 10

                        ColumnLayout {
                            Layout.fillWidth: true
                            Layout.preferredWidth: 3
                            spacing: 4
                            Text { text: "Host Name"; color: root.secondary; font.family: root.fontFamily; font.pixelSize: 11 }
                            FormField {
                                id: formNameInput
                                Layout.fillWidth: true
                                placeholder: "e.g. prod-vps"
                                KeyNavigation.tab: formPortInput
                                onAccepted: root.submitHostForm()
                            }
                        }

                        ColumnLayout {
                            Layout.fillWidth: true
                            Layout.preferredWidth: 1
                            spacing: 4
                            Text { text: "Port"; color: root.secondary; font.family: root.fontFamily; font.pixelSize: 11 }
                            FormField {
                                id: formPortInput
                                Layout.fillWidth: true
                                placeholder: String(root.sshSettings.defaultPort || 22)
                                KeyNavigation.tab: formHostnameInput
                                onAccepted: root.submitHostForm()
                            }
                        }
                    }

                    RowLayout {
                        Layout.fillWidth: true
                        spacing: 10

                        ColumnLayout {
                            Layout.fillWidth: true
                            Layout.preferredWidth: 3
                            spacing: 4
                            Text { text: "Hostname / IP"; color: root.secondary; font.family: root.fontFamily; font.pixelSize: 11 }
                            FormField {
                                id: formHostnameInput
                                Layout.fillWidth: true
                                placeholder: "example.org or 192.168.1.10"
                                KeyNavigation.tab: formUserInput
                                onAccepted: root.submitHostForm()
                            }
                        }

                        ColumnLayout {
                            Layout.fillWidth: true
                            Layout.preferredWidth: 2
                            spacing: 4
                            Text { text: "Username"; color: root.secondary; font.family: root.fontFamily; font.pixelSize: 11 }
                            FormField {
                                id: formUserInput
                                Layout.fillWidth: true
                                placeholder: "root"
                                onAccepted: root.submitHostForm()
                            }
                        }
                    }

                    ColumnLayout {
                        Layout.fillWidth: true
                        spacing: 4
                        Text { text: "Authentication"; color: root.secondary; font.family: root.fontFamily; font.pixelSize: 11 }
                        RowLayout {
                            spacing: 8
                            SegmentButton {
                                text: "SSH Key"
                                selected: root.formAuth === "key"
                                onClicked: {
                                    root.formAuth = "key";
                                    root.errorText = "";
                                }
                            }
                            SegmentButton {
                                text: "Password"
                                selected: root.formAuth === "password"
                                onClicked: {
                                    root.formAuth = "password";
                                    root.errorText = "";
                                }
                            }
                        }
                    }

                    // Existing credential option when editing/duplicating same auth method
                    CheckBox {
                        id: replaceCredBox
                        visible: root.formHadCredential && root.formAuth === root.formOldAuth
                        checked: root.formReplaceCredential
                        onToggled: root.formReplaceCredential = checked
                        padding: 0
                        spacing: 8
                        indicator: Rectangle {
                            implicitWidth: 16
                            implicitHeight: 16
                            radius: 4
                            y: parent.height / 2 - height / 2
                            color: replaceCredBox.checked ? root.accent : root.highlight
                            border.width: 1
                            border.color: replaceCredBox.checked ? root.accent : root.borderColor
                            Text {
                                anchors.centerIn: parent
                                visible: replaceCredBox.checked
                                text: "✓"
                                color: root.popupSurface
                                font.family: root.fontFamily
                                font.pixelSize: 11
                                font.weight: Font.Bold
                            }
                        }
                        contentItem: Text {
                            leftPadding: replaceCredBox.indicator.width + replaceCredBox.spacing
                            text: "Replace stored credential"
                            color: root.foreground
                            font.family: root.fontFamily
                            font.pixelSize: 12
                            verticalAlignment: Text.AlignVCenter
                        }
                    }

                    // SSH Key fields (shown only when auth === "key" and replacing or new)
                    ColumnLayout {
                        visible: root.formAuth === "key" && (!root.formHadCredential || root.formOldAuth !== "key" || root.formReplaceCredential)
                        Layout.fillWidth: true
                        spacing: 8

                        RowLayout {
                            spacing: 8
                            SegmentButton {
                                text: "Use SSH config"
                                selected: root.formKeyMode === "config"
                                onClicked: root.formKeyMode = "config"
                            }
                            SegmentButton {
                                text: "Import private key"
                                selected: root.formKeyMode === "import"
                                onClicked: root.formKeyMode = "import"
                            }
                        }

                        ColumnLayout {
                            visible: root.formKeyMode === "import"
                            Layout.fillWidth: true
                            spacing: 6

                            Flow {
                                visible: root.keyFiles.length > 0
                                Layout.fillWidth: true
                                spacing: 6
                                Repeater {
                                    model: root.keyFiles
                                    delegate: SegmentButton {
                                        required property string modelData
                                        text: modelData.split("/").pop()
                                        selected: formKeyPathInput.text === modelData
                                        onClicked: formKeyPathInput.text = modelData
                                    }
                                }
                            }

                            Text { text: "Private key path"; color: root.secondary; font.family: root.fontFamily; font.pixelSize: 11 }
                            FormField {
                                id: formKeyPathInput
                                Layout.fillWidth: true
                                placeholder: "~/.ssh/id_ed25519"
                                KeyNavigation.tab: formPassphraseInput
                                onAccepted: root.submitHostForm()
                            }

                            Text { text: "Key passphrase (optional)"; color: root.secondary; font.family: root.fontFamily; font.pixelSize: 11 }
                            FormField {
                                id: formPassphraseInput
                                Layout.fillWidth: true
                                placeholder: "Leave empty if unencrypted or prompt on connect"
                                echoMode: TextInput.Password
                                onAccepted: root.submitHostForm()
                            }
                        }
                    }

                    // Password field (shown only when auth === "password" and replacing or new)
                    ColumnLayout {
                        visible: root.formAuth === "password" && (!root.formHadCredential || root.formOldAuth !== "password" || root.formReplaceCredential)
                        Layout.fillWidth: true
                        spacing: 4
                        Text { text: "Password"; color: root.secondary; font.family: root.fontFamily; font.pixelSize: 11 }
                        FormField {
                            id: formPasswordInput
                            Layout.fillWidth: true
                            placeholder: "SSH password"
                            echoMode: TextInput.Password
                            onAccepted: root.submitHostForm()
                        }
                    }

                    // Inline master password prompt when saving an encrypted credential while locked
                    ColumnLayout {
                        visible: root.formNeedsMaster && !root.unlocked
                        Layout.fillWidth: true
                        spacing: 6

                        Text {
                            text: root.vaultExists ? "Master password (to encrypt credential)" : "Create master password"
                            color: root.accent
                            font.family: root.fontFamily
                            font.pixelSize: 11
                            font.weight: Font.Medium
                        }
                        FormField {
                            id: formMasterInput
                            Layout.fillWidth: true
                            placeholder: "Master password"
                            echoMode: TextInput.Password
                            onAccepted: {
                                if (!root.vaultExists)
                                    formConfirmInput.forceActiveFocus();
                                else
                                    root.submitHostForm();
                            }
                        }
                        FormField {
                            id: formConfirmInput
                            visible: !root.vaultExists
                            Layout.fillWidth: true
                            placeholder: "Confirm master password"
                            echoMode: TextInput.Password
                            onAccepted: root.submitHostForm()
                        }
                    }
                }

                // ===== SSH SETTINGS VIEW =====
                ColumnLayout {
                    visible: root.unlocked && root.view === "settings"
                    opacity: (root.unlocked && root.view === "settings") ? 1 : 0
                    Behavior on opacity {
                        enabled: root.animateHeight
                        NumberAnimation { duration: 120; easing.type: Easing.OutCubic }
                    }
                    Layout.fillWidth: true
                    Layout.leftMargin: 20
                    Layout.rightMargin: 20
                    Layout.topMargin: 14
                    Layout.bottomMargin: 14
                    spacing: 12

                    Keys.onEscapePressed: {
                        root.errorText = "";
                        root.clearSecrets();
                        root.view = "list";
                        Qt.callLater(() => searchInput.forceActiveFocus());
                    }

                    RowLayout {
                        Layout.fillWidth: true
                        spacing: 10
                        ColumnLayout {
                            Layout.fillWidth: true
                            Layout.preferredWidth: 1
                            spacing: 4
                            Text { text: "Default Port"; color: root.secondary; font.family: root.fontFamily; font.pixelSize: 11 }
                            FormField {
                                id: settingsDefaultPortInput
                                Layout.fillWidth: true
                                placeholder: "22"
                                KeyNavigation.tab: settingsDefaultUserInput
                            }
                        }
                        ColumnLayout {
                            Layout.fillWidth: true
                            Layout.preferredWidth: 2
                            spacing: 4
                            Text { text: "Default Username (optional)"; color: root.secondary; font.family: root.fontFamily; font.pixelSize: 11 }
                            FormField {
                                id: settingsDefaultUserInput
                                Layout.fillWidth: true
                                placeholder: "e.g. root or ubuntu"
                            }
                        }
                    }

                    ColumnLayout {
                        Layout.fillWidth: true
                        spacing: 4
                        Text { text: "Preferred Terminal"; color: root.secondary; font.family: root.fontFamily; font.pixelSize: 11 }
                        RowLayout {
                            spacing: 8
                            SegmentButton { text: "Auto"; selected: root.settingsTerminal === "auto"; onClicked: root.settingsTerminal = "auto" }
                            Repeater {
                                model: root.terminalOptions
                                delegate: SegmentButton {
                                    required property var modelData
                                    text: modelData[1]
                                    selected: root.settingsTerminal === modelData[0]
                                    onClicked: root.settingsTerminal = modelData[0]
                                }
                            }
                        }
                    }

                    ColumnLayout {
                        Layout.fillWidth: true
                        spacing: 4
                        Text { text: "Vault Auto-Lock"; color: root.secondary; font.family: root.fontFamily; font.pixelSize: 11 }
                        RowLayout {
                            spacing: 8
                            SegmentButton { text: "1 min"; selected: root.settingsAutoLock === 60; onClicked: root.settingsAutoLock = 60 }
                            SegmentButton { text: "5 min"; selected: root.settingsAutoLock === 300; onClicked: root.settingsAutoLock = 300 }
                            SegmentButton { text: "15 min"; selected: root.settingsAutoLock === 900; onClicked: root.settingsAutoLock = 900 }
                            SegmentButton { text: "On close"; selected: root.settingsAutoLock === 0; onClicked: root.settingsAutoLock = 0 }
                        }
                    }

                    CheckBox {
                        id: lockConnectBox
                        checked: root.settingsLockOnConnect
                        onToggled: root.settingsLockOnConnect = checked
                        padding: 0
                        spacing: 8
                        indicator: Rectangle {
                            implicitWidth: 16
                            implicitHeight: 16
                            radius: 4
                            y: parent.height / 2 - height / 2
                            color: lockConnectBox.checked ? root.accent : root.highlight
                            border.width: 1
                            border.color: lockConnectBox.checked ? root.accent : root.borderColor
                            Text {
                                anchors.centerIn: parent
                                visible: lockConnectBox.checked
                                text: "✓"
                                color: root.popupSurface
                                font.family: root.fontFamily
                                font.pixelSize: 11
                                font.weight: Font.Bold
                            }
                        }
                        contentItem: Text {
                            leftPadding: lockConnectBox.indicator.width + lockConnectBox.spacing
                            text: "Lock vault when a connection starts"
                            color: root.foreground
                            font.family: root.fontFamily
                            font.pixelSize: 12
                            verticalAlignment: Text.AlignVCenter
                        }
                    }

                    Rectangle {
                        Layout.fillWidth: true
                        Layout.preferredHeight: 1
                        color: root.borderColor
                    }

                    RowLayout {
                        Layout.fillWidth: true
                        spacing: 8
                        ColumnLayout {
                            Layout.fillWidth: true
                            spacing: 2
                            Text {
                                text: "Local Vault · " + (root.vaultExists ? (root.unlocked ? "Unlocked" : "Locked") : "Not initialized")
                                color: root.foreground
                                font.family: root.fontFamily
                                font.pixelSize: 12
                                font.weight: Font.Medium
                            }
                            Text {
                                Layout.fillWidth: true
                                text: root.vaultPath
                                elide: Text.ElideMiddle
                                color: root.secondary
                                font.family: root.fontFamily
                                font.pixelSize: 11
                            }
                        }
                        ActionPill {
                            text: root.settingsShowRekey ? "Hide" : (root.vaultExists ? "Change Password" : "Set Password")
                            onClicked: root.settingsShowRekey = !root.settingsShowRekey
                        }
                    }

                    ColumnLayout {
                        visible: root.settingsShowRekey
                        Layout.fillWidth: true
                        spacing: 6
                        FormField {
                            id: rekeyCurrentInput
                            visible: root.vaultExists
                            Layout.fillWidth: true
                            placeholder: "Current master password"
                            echoMode: TextInput.Password
                        }
                        RowLayout {
                            Layout.fillWidth: true
                            spacing: 8
                            FormField {
                                id: rekeyNewInput
                                Layout.fillWidth: true
                                placeholder: "New master password"
                                echoMode: TextInput.Password
                            }
                            FormField {
                                id: rekeyConfirmInput
                                Layout.fillWidth: true
                                placeholder: "Confirm password"
                                echoMode: TextInput.Password
                                onAccepted: root.submitRekey()
                            }
                            ActionPill {
                                text: "Update"
                                primary: true
                                onClicked: root.submitRekey()
                            }
                        }
                    }
                }

                // ===== INLINE ERROR BANNER =====
                Rectangle {
                    visible: root.errorText !== ""
                    Layout.fillWidth: true
                    Layout.leftMargin: 20
                    Layout.rightMargin: 20
                    Layout.bottomMargin: 10
                    implicitHeight: bannerText.implicitHeight + 12
                    radius: 6
                    color: root.highlight
                    border.width: 1
                    border.color: root.dangerColor

                    Text {
                        id: bannerText
                        anchors.fill: parent
                        anchors.margins: 6
                        text: root.errorText
                        wrapMode: Text.WordWrap
                        color: root.dangerColor
                        font.family: root.fontFamily
                        font.pixelSize: 12
                    }
                }

                Rectangle {
                    Layout.fillWidth: true
                    Layout.leftMargin: 1
                    Layout.rightMargin: 1
                    Layout.preferredHeight: 1
                    color: root.borderColor
                }

                // ===== FOOTER =====
                RowLayout {
                    Layout.fillWidth: true
                    Layout.leftMargin: 20
                    Layout.rightMargin: 20
                    Layout.topMargin: 12
                    Layout.bottomMargin: 12
                    spacing: 8

                    Text {
                        Layout.fillWidth: true
                        text: !root.unlocked
                            ? "↵ Unlock · Esc Close"
                            : (root.view === "list"
                                ? "↑ ↓ Navigate · Esc Close"
                                : (root.view === "form" ? "Ctrl+Enter Save · Esc Back" : "Esc Back"))
                        color: root.secondary
                        font.family: root.fontFamily
                        font.pixelSize: 12
                        Layout.alignment: Qt.AlignVCenter
                    }

                    ActionPill {
                        visible: !root.unlocked
                        text: (!root.backendReady || root.vaultExists) ? "Unlock ↵" : "Create & Unlock ↵"
                        primary: true
                        onClicked: root.submitLockScreen()
                    }

                    ActionPill {
                        visible: root.unlocked && root.view === "list"
                        text: "Connect ↵"
                        primary: true
                        enabled: root.filteredHosts.length > 0
                        onClicked: root.connectHost(root.selectedHost())
                    }

                    ActionPill {
                        visible: root.unlocked && root.view !== "list"
                        text: "Cancel"
                        onClicked: {
                            root.errorText = "";
                            root.clearSecrets();
                            root.view = "list";
                            Qt.callLater(() => searchInput.forceActiveFocus());
                        }
                    }

                    ActionPill {
                        visible: root.unlocked && root.view === "form"
                        text: "Save Host"
                        primary: true
                        onClicked: root.submitHostForm()
                    }

                    ActionPill {
                        visible: root.unlocked && root.view === "settings"
                        text: "Save Settings"
                        primary: true
                        onClicked: root.submitSettings()
                    }
                }
            }

            // ===== CONTEXT MENU OVERLAY =====
            Rectangle {
                id: contextBackdrop
                readonly property bool shown: root.contextHost !== null
                anchors.fill: parent
                opacity: shown ? 1 : 0
                visible: shown || opacity > 0
                Behavior on opacity {
                    enabled: root.animateHeight
                    NumberAnimation { duration: 110; easing.type: Easing.OutCubic }
                }
                color: "#80000000"
                radius: card.radius
                focus: shown

                Keys.onUpPressed: root.contextIndex = (root.contextIndex + 3) % 4
                Keys.onDownPressed: root.contextIndex = (root.contextIndex + 1) % 4
                Keys.onReturnPressed: root.activateContextOption(root.contextIndex)
                Keys.onEnterPressed: root.activateContextOption(root.contextIndex)
                Keys.onEscapePressed: {
                    root.contextHost = null;
                    Qt.callLater(() => searchInput.forceActiveFocus());
                }

                onShownChanged: {
                    if (shown)
                        Qt.callLater(() => contextBackdrop.forceActiveFocus());
                }

                TapHandler {
                    onTapped: {
                        root.contextHost = null;
                        Qt.callLater(() => searchInput.forceActiveFocus());
                    }
                }

                Rectangle {
                    anchors.centerIn: parent
                    width: 240
                    height: contextCol.implicitHeight + 16
                    radius: 10
                    color: root.popupSurface
                    border.width: 1
                    border.color: root.hoverBorder

                    TapHandler { onTapped: {} }

                    ColumnLayout {
                        id: contextCol
                        anchors.fill: parent
                        anchors.margins: 8
                        spacing: 4

                        Text {
                            Layout.fillWidth: true
                            Layout.leftMargin: 8
                            Layout.rightMargin: 8
                            Layout.bottomMargin: 2
                            text: root.contextHost ? root.contextHost.name : ""
                            elide: Text.ElideRight
                            color: root.secondary
                            font.family: root.fontFamily
                            font.pixelSize: 11
                            font.weight: Font.Medium
                        }

                        Repeater {
                            model: [
                                { label: "Connect", shortcut: "↵" },
                                { label: "Edit", shortcut: "F2" },
                                { label: "Duplicate", shortcut: "F5" },
                                { label: "Delete", shortcut: "F8" }
                            ]
                            delegate: Rectangle {
                                id: ctxRow
                                required property int index
                                required property var modelData
                                Layout.fillWidth: true
                                height: 32
                                radius: 6
                                color: root.contextIndex === index || ctxHover.hovered ? root.highlight : "transparent"

                                RowLayout {
                                    anchors.fill: parent
                                    anchors.leftMargin: 10
                                    anchors.rightMargin: 10
                                    Text {
                                        Layout.fillWidth: true
                                        text: ctxRow.modelData.label
                                        color: ctxRow.index === 3 ? root.dangerColor : (root.contextIndex === ctxRow.index ? root.highlightText : root.foreground)
                                        font.family: root.fontFamily
                                        font.pixelSize: 13
                                    }
                                    Text {
                                        text: ctxRow.modelData.shortcut
                                        color: root.secondary
                                        font.family: root.fontFamily
                                        font.pixelSize: 11
                                    }
                                }

                                HoverHandler {
                                    id: ctxHover
                                    cursorShape: Qt.PointingHandCursor
                                    onHoveredChanged: if (hovered) root.contextIndex = ctxRow.index
                                }
                                TapHandler {
                                    onTapped: root.activateContextOption(ctxRow.index)
                                }
                            }
                        }
                    }
                }
            }

            // ===== DELETE CONFIRMATION OVERLAY =====
            Rectangle {
                id: deleteOverlay
                readonly property bool shown: root.deleteTarget !== ""
                anchors.fill: parent
                opacity: shown ? 1 : 0
                visible: shown || opacity > 0
                Behavior on opacity {
                    enabled: root.animateHeight
                    NumberAnimation { duration: 110; easing.type: Easing.OutCubic }
                }
                color: "#80000000"
                radius: card.radius
                focus: shown

                Keys.onReturnPressed: {
                    const target = root.deleteTarget;
                    root.deleteTarget = "";
                    root.sendOp({ op: "delete_host", name: target });
                    Qt.callLater(() => searchInput.forceActiveFocus());
                }
                Keys.onEscapePressed: {
                    root.deleteTarget = "";
                    Qt.callLater(() => searchInput.forceActiveFocus());
                }
                onShownChanged: {
                    if (shown)
                        Qt.callLater(() => deleteOverlay.forceActiveFocus());
                }

                Rectangle {
                    anchors.centerIn: parent
                    width: 340
                    height: deleteCol.implicitHeight + 28
                    radius: 12
                    color: root.popupSurface
                    border.width: 1
                    border.color: root.hoverBorder

                    ColumnLayout {
                        id: deleteCol
                        anchors.fill: parent
                        anchors.margins: 14
                        spacing: 12

                        Text {
                            Layout.fillWidth: true
                            text: "Delete host \"" + root.deleteTarget + "\"?"
                            wrapMode: Text.WordWrap
                            color: root.foreground
                            font.family: root.fontFamily
                            font.pixelSize: 13
                            font.weight: Font.Medium
                        }
                        RowLayout {
                            Layout.fillWidth: true
                            Item { Layout.fillWidth: true }
                            ActionPill {
                                text: "Cancel"
                                onClicked: {
                                    root.deleteTarget = "";
                                    Qt.callLater(() => searchInput.forceActiveFocus());
                                }
                            }
                            ActionPill {
                                text: "Delete"
                                primary: true
                                onClicked: {
                                    const target = root.deleteTarget;
                                    root.deleteTarget = "";
                                    root.sendOp({ op: "delete_host", name: target });
                                    Qt.callLater(() => searchInput.forceActiveFocus());
                                }
                            }
                        }
                    }
                }
            }

            // ===== INLINE MASTER PASSWORD / PASSPHRASE MODAL =====
            Rectangle {
                id: secretModal
                readonly property bool shown: root.promptKind !== ""
                anchors.fill: parent
                opacity: shown ? 1 : 0
                visible: shown || opacity > 0
                Behavior on opacity {
                    enabled: root.animateHeight
                    NumberAnimation { duration: 110; easing.type: Easing.OutCubic }
                }
                color: "#80000000"
                radius: card.radius

                TapHandler { onTapped: {} }

                Rectangle {
                    anchors.centerIn: parent
                    width: 380
                    height: modalCol.implicitHeight + 28
                    radius: 12
                    color: root.popupSurface
                    border.width: 1
                    border.color: root.hoverBorder

                    ColumnLayout {
                        id: modalCol
                        anchors.fill: parent
                        anchors.margins: 14
                        spacing: 10

                        Keys.onEscapePressed: {
                            root.promptKind = "";
                            root.errorText = "";
                            modalSecretInput.text = "";
                            modalConfirmInput.text = "";
                            Qt.callLater(() => searchInput.forceActiveFocus());
                        }

                        Text {
                            Layout.fillWidth: true
                            text: root.promptMessage
                            wrapMode: Text.WordWrap
                            color: root.foreground
                            font.family: root.fontFamily
                            font.pixelSize: 13
                            font.weight: Font.Medium
                        }
                        FormField {
                            id: modalSecretInput
                            Layout.fillWidth: true
                            placeholder: root.promptKind === "connect_passphrase" ? "Private key passphrase" : "Master password"
                            echoMode: TextInput.Password
                            onAccepted: {
                                if (root.promptCreating)
                                    modalConfirmInput.forceActiveFocus();
                                else
                                    root.submitModal();
                            }
                        }
                        FormField {
                            id: modalConfirmInput
                            visible: root.promptCreating
                            Layout.fillWidth: true
                            placeholder: "Confirm master password"
                            echoMode: TextInput.Password
                            onAccepted: root.submitModal()
                        }
                        Text {
                            visible: root.errorText !== ""
                            Layout.fillWidth: true
                            text: root.errorText
                            wrapMode: Text.WordWrap
                            color: root.dangerColor
                            font.family: root.fontFamily
                            font.pixelSize: 12
                        }
                        RowLayout {
                            Layout.fillWidth: true
                            Item { Layout.fillWidth: true }
                            ActionPill {
                                text: "Cancel"
                                onClicked: {
                                    root.promptKind = "";
                                    root.errorText = "";
                                    modalSecretInput.text = "";
                                    modalConfirmInput.text = "";
                                    Qt.callLater(() => searchInput.forceActiveFocus());
                                }
                            }
                            ActionPill {
                                text: root.promptKind === "unlock" ? "Unlock" : "Continue"
                                primary: true
                                onClicked: root.submitModal()
                            }
                        }
                    }
                }
            }
        }
    }
}
