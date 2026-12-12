pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import Quickshell
import Quickshell.Io
import "." as Shared
import "motion" as Motion

Item {
    id: agenda
    required property var theme
    required property date selected
    required property date today
    required property bool opened
    signal eventRequested(string url)
    property string eventError: ""
    property var snapshot: ({})
    readonly property var prefs: snapshot.prefs ?? ({})
    readonly property string status: snapshot.status ?? "Loading…"
    readonly property bool connecting: status === "Connecting to Google"
    readonly property bool connected: !!snapshot.connected && !connecting
    readonly property bool reconnect: status === "Reconnect" || status === "Permission denied"
    readonly property string key: dateKey(selected)
    readonly property var rows: snapshot.days?.[key] ?? []
    readonly property bool covered: !!snapshot.first && key >= snapshot.first && key < snapshot.last
    readonly property string syncLabel: ["Synced","Syncing…","Offline"].includes(status) ? status
        : reconnect ? "Reconnect" : status === "Not configured" ? status : "Sync failed"
    property bool settings: false
    property bool confirm: false
    readonly property color muted: theme.muted ?? "transparent"
    readonly property color red: theme.error ?? muted
    readonly property color foreground: theme.text ?? "transparent"
    readonly property int footerHeight: connecting ? 54 : 44
    implicitHeight: footerHeight + (connected ? (settings ? Math.min(options.implicitHeight + 16, 278)
        : 36 + Math.min(200, Math.max(32, rows.length * 40))) : 0)
    onOpenedChanged: if (!opened) confirm = false
    onConnectedChanged: if (!connected) { settings = false; confirm = false; }
    onKeyChanged: { eventError = ""; list.positionViewAtBeginning(); }
    function dateKey(date) { return Qt.formatDate(date, "yyyy-MM-dd"); }
    function eventColor(row) {
        return row.holiday ? red : /^#[0-9a-f]{6}$/i.test(row.color) ? row.color : (theme.accent ?? muted);
    }
    function dots(date) {
        const events = snapshot.days?.[dateKey(date)] ?? [];
        const colors = [];
        for (const row of events) {
            const color = String(eventColor(row));
            if (!colors.includes(color)) {
                if (row.holiday) colors.unshift(color);
                else if (colors.length < 3) colors.push(color);
            }
        }
        return colors.slice(0, 3);
    }
    function send(op, key, value, id) {
        if (service.running) service.write(JSON.stringify({op, key, value, id}) + "\n");
    }
    Process {
        id: service
        command: [Quickshell.env("CALENDAR_EXECUTABLE") || Quickshell.env("HOME") + "/.local/bin/arch", "calendar", "--watch"]
        stdinEnabled: true
        running: true
        stdout: SplitParser {
            onRead: line => {
                try {
                    const update = JSON.parse(line);
                    agenda.snapshot = update.partial ? Object.assign({}, agenda.snapshot, update) : update;
                }
                catch (_) { agenda.snapshot = {status: "Service unavailable"}; }
            }
        }
        onExited: {
            agenda.snapshot = Object.assign({}, agenda.snapshot, {status: "Service unavailable", configured: false});
            restart.restart();
        }
    }
    Timer { id: restart; interval: 5000; onTriggered: service.running = true }
    component Caption: Text {
        font.family: "JetBrainsMono Nerd Font"; font.pixelSize: 11
        color: agenda.foreground
        textFormat: Text.PlainText; elide: Text.ElideRight
        verticalAlignment: Text.AlignVCenter
    }
    component Rule: Rectangle {
        width: agenda.width; height: 1; color: agenda.theme.border ?? "transparent"
    }
    component Action: AbstractButton {
        id: button
        property string glyph: ""
        property bool google: false
        property string hint: ""
        hoverEnabled: true
        implicitHeight: glyph ? 24 : 26
        Layout.maximumWidth: implicitWidth
        implicitWidth: glyph ? 24 : title.implicitWidth + (google ? 38 : 16)
        Accessible.name: hint || text
        ToolTip.visible: !!hint && hovered
        ToolTip.text: hint
        ToolTip.delay: 450
        background: Rectangle {
            radius: agenda.theme.controlRadius ?? 0
            color: button.hovered || button.visualFocus || button.down ? (agenda.theme.hoverBorder ?? "transparent")
                : button.glyph ? "transparent" : (agenda.theme.hover ?? "transparent")
            Behavior on color { ColorAnimation { duration: Motion.PopupMotion.duration("hover") } }
        }
        contentItem: Item {
            Shared.LucideIcon {
                id: actionIcon
                anchors.centerIn: parent; visible: !!button.glyph
                text: button.glyph; color: agenda.foreground; font.pixelSize: 14
                width: 14; height: 14
                RotationAnimation on rotation {
                    running: button.glyph === "refresh-cw" && agenda.status === "Syncing…"
                        && agenda.opened && Motion.PopupMotion.enabled
                    from: 0; to: 360; duration: 1000; loops: Animation.Infinite
                    easing.type: Easing.Linear
                    onStopped: actionIcon.rotation = 0
                }
            }
            Row {
                anchors.centerIn: parent; spacing: 6
                Image { visible: button.google; source: visible ? "google.svg" : ""; width: 14; height: 14; anchors.verticalCenter: parent.verticalCenter }
                Caption { id: title; text: button.text; anchors.verticalCenter: parent.verticalCenter }
            }
        }
    }
    Rule {}
    Item {
        id: body
        visible: agenda.connected && !agenda.settings
        x: 12; width: parent.width - 24; y: 1
        height: Math.max(0, footer.y - 1); clip: true
        Caption {
            height: 33; font.weight: Font.DemiBold
            text: agenda.key === agenda.dateKey(agenda.today) ? "Today's events" : Qt.formatDate(agenda.selected, "dddd, d MMMM")
        }
        Caption {
            anchors.right: parent.right; height: 33; color: agenda.muted
            text: agenda.eventError || (agenda.covered ? agenda.rows.length + (agenda.rows.length === 1 ? " event" : " events") : "")
        }
        Caption {
            visible: !agenda.rows.length
            y: 34; height: 24; width: parent.width; color: agenda.muted
            text: agenda.snapshot.subscribe ? "Subscribe to this country in Google Calendar settings"
                : agenda.status !== "Synced" ? (agenda.covered ? agenda.status + " · No cached events" : agenda.status)
                : agenda.covered ? "No scheduled events" : "Outside cached dates"
        }
        ListView {
            id: list
            y: 33; height: Math.max(0, parent.height - y - 2); width: parent.width
            clip: true; boundsBehavior: Flickable.StopAtBounds
            model: agenda.rows.length
            delegate: AbstractButton {
                id: eventButton
                required property int index
                readonly property var modelData: agenda.rows[index] ?? ({title: "", time: ""})
                width: list.width; height: 40; hoverEnabled: enabled
                Accessible.name: modelData.title + " " + modelData.time
                onClicked: agenda.eventRequested(modelData.url ?? "")
                background: Rectangle {
                    radius: agenda.theme.rowRadius ?? 0
                    color: eventButton.hovered || eventButton.visualFocus ? (agenda.theme.hover ?? "transparent") : "transparent"
                    Behavior on color { ColorAnimation { duration: Motion.PopupMotion.duration("hover") } }
                }
                Rectangle {
                    x: 1; y: 6; width: 3; height: 28; radius: 1
                    color: agenda.eventColor(eventButton.modelData)
                }
                Caption { x: 12; y: 3; width: parent.width - 16; height: 17; text: eventButton.modelData.title }
                Caption {
                    x: 12; y: 20; width: parent.width - 16; height: 16; font.pixelSize: 10
                    color: eventButton.modelData.holiday ? agenda.red : agenda.muted
                    text: eventButton.modelData.time + (eventButton.modelData.holiday ? " · Public holiday"
                        : eventButton.modelData.observance ? " · Observance" : "")
                }
            }
        }
    }
    component Preference: Shared.ToggleSwitch {
        id: pref
        required property string field
        property string calendarId: ""
        theme: agenda.theme
        Layout.fillWidth: true; Layout.preferredHeight: 24
        value: !!agenda.prefs[field]
        onRequested: enabled => agenda.send("set", field, enabled, calendarId)
    }
    component Choice: ComboBox {
        id: choice
        required property string field
        required property var choices
        function label(value) { return field === "interval" ? value + " min" : (agenda.snapshot.countries?.[value] ?? ""); }
        model: choices
        currentIndex: choices.indexOf(agenda.prefs[field])
        onActivated: index => agenda.send("set", field, choices[index])
        Layout.preferredWidth: 215; Layout.preferredHeight: 26
        background: Rectangle { radius: agenda.theme.controlRadius ?? 0; color: agenda.theme.hover ?? "transparent" }
        indicator: Caption { x: choice.width - 18; height: choice.height; text: "⌄" }
        contentItem: Caption { leftPadding: 6; rightPadding: 20; text: choice.label(choice.currentValue) }
        delegate: ItemDelegate {
            id: option
            required property var modelData
            required property int index
            width: choice.width - 2; height: 26; hoverEnabled: true
            contentItem: Caption { text: choice.label(option.modelData) }
            background: Rectangle {
                color: option.hovered || choice.highlightedIndex === option.index ? (agenda.theme.hover ?? "transparent") : "transparent"
                radius: agenda.theme.controlRadius ?? 0
            }
        }
        popup: Popup {
            width: choice.width; y: choice.height + 2; padding: 1
            implicitHeight: Math.min(158, choicesList.contentHeight + 2)
            background: Rectangle {
                radius: agenda.theme.controlRadius ?? 0; color: agenda.theme.surface ?? "transparent"
                border.color: agenda.theme.border ?? "transparent"
            }
            contentItem: ListView { id: choicesList; clip: true; model: choice.delegateModel; currentIndex: choice.highlightedIndex }
        }
    }
    Flickable {
        id: settingsView
        visible: agenda.connected && agenda.settings
        x: 12; y: 8; width: parent.width - 24; height: Math.max(0, footer.y - 16)
        contentHeight: options.implicitHeight; clip: true; boundsBehavior: Flickable.StopAtBounds
        ColumnLayout {
            id: options
            width: settingsView.width; spacing: 5
            Caption { Layout.fillWidth: true; text: agenda.snapshot.account || agenda.status; color: agenda.muted }
            Preference { text: "Personal Events"; field: "personal" }
            Preference { text: "Public Holidays"; field: "holidays" }
            RowLayout {
                Layout.fillWidth: true
                Caption { Layout.fillWidth: true; text: "Holiday country" }
                Choice { field: "country"; choices: Object.keys(agenda.snapshot.countries ?? {}) }
            }
            Action {
                visible: !!agenda.snapshot.subscribe
                text: "Subscribe in Google Calendar → Browse calendars"
                onClicked: Qt.openUrlExternally("https://calendar.google.com/calendar/u/0/r/settings/browsecalendars")
            }
            Repeater {
                model: agenda.snapshot.calendars?.length ?? 0
                Preference {
                    required property int index
                    readonly property var modelData: agenda.snapshot.calendars?.[index] ?? ({id: "", visible: false})
                    field: "visible"; calendarId: modelData.id
                    text: modelData.name || modelData.id; value: modelData.visible
                    enabled: !!agenda.prefs.personal
                }
            }
            Preference { text: "Event reminders"; field: "reminders" }
            RowLayout {
                Layout.fillWidth: true
                Caption { Layout.fillWidth: true; text: "Automatic sync" }
                Choice { field: "interval"; choices: [5, 10, 15, 30, 60] }
            }
            RowLayout {
                Layout.fillWidth: true
                Caption { Layout.fillWidth: true; text: agenda.confirm ? "Remove account and cached events?" : "" }
                Action { visible: agenda.confirm; text: "Cancel"; onClicked: agenda.confirm = false }
                Action {
                    text: agenda.confirm ? "Remove" : "Disconnect"
                    onClicked: {
                        if (agenda.confirm) { agenda.send("logout"); agenda.confirm = false; }
                        else agenda.confirm = true;
                    }
                }
            }
        }
    }
    Item {
        id: footer
        anchors.bottom: parent.bottom; width: parent.width; height: agenda.footerHeight
        Rule { visible: agenda.connected }
        RowLayout {
            anchors.fill: parent; anchors.leftMargin: 12; anchors.rightMargin: 12; spacing: 6
            Shared.LucideIcon { visible: !agenda.connecting; text: "calendar-days"; font.pixelSize: 16; color: agenda.muted }
            BusyIndicator { visible: agenda.connecting; running: visible; Layout.preferredWidth: 18; Layout.preferredHeight: 18 }
            ColumnLayout {
                Layout.alignment: Qt.AlignVCenter; spacing: 1
                Caption { text: agenda.connecting ? agenda.status : "Google Calendar" }
                Caption { visible: agenda.connecting; text: "Complete sign-in in your browser."; color: agenda.muted; font.pixelSize: 10 }
            }
            Item { Layout.fillWidth: true }
            Action { visible: agenda.connecting; text: "Cancel"; onClicked: agenda.send("cancel") }
            Action {
                visible: !!agenda.snapshot.configured && !agenda.connecting && (!agenda.connected || agenda.reconnect)
                google: true; text: "Sign in"; onClicked: agenda.send("login")
            }
            Row {
                Layout.alignment: Qt.AlignRight | Qt.AlignVCenter
                spacing: 8
                Caption {
                    anchors.verticalCenter: parent.verticalCenter
                    visible: !agenda.connecting && agenda.status !== "Not connected"
                    width: agenda.connected ? 128 : implicitWidth
                    horizontalAlignment: Text.AlignRight
                    text: agenda.connected ? (agenda.status === "Synced" && !agenda.covered ? "Outside cached dates" : agenda.syncLabel) : agenda.status
                    color: agenda.muted; font.pixelSize: 10
                    ToolTip.visible: detail.hovered && text !== agenda.status
                    ToolTip.text: agenda.status
                    HoverHandler { id: detail }
                }
                Row {
                    visible: agenda.connected
                    spacing: 4
                    Action {
                        glyph: "refresh-cw"; hint: "Sync now"
                        enabled: agenda.status !== "Syncing…" && agenda.status !== "Disconnecting…"
                        onClicked: agenda.send("sync")
                    }
                    Action {
                        glyph: "settings"; hint: "Calendar settings"
                        onClicked: { agenda.settings = !agenda.settings; agenda.confirm = false; settingsView.contentY = 0; }
                    }
                }
            }
        }
    }
}
