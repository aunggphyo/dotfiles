pragma ComponentBehavior: Bound

import QtQuick
import "." as Spotlight
import "motion" as Motion
import QtQuick.Layouts
import Quickshell
import Quickshell.Io
import Quickshell.Wayland

ShellRoot {
    id: root
    property var sessionTheme: null

    readonly property string desktopHelper: Quickshell.env("HOME") + "/.local/bin/arch"
    Spotlight.PopupTheme { id: popupTheme; active: !root.sessionTheme }
    readonly property var theme: (sessionTheme ?? popupTheme).values
    readonly property bool themeReady: (sessionTheme ?? popupTheme).ready
    property bool opened: !sessionTheme
    Timer { id: idleUnload; interval: 60000; onTriggered: if (!root.sessionTheme) Qt.quit() }
    function setOpened(value: bool) {
        opened = value;
        if (value) {
            idleUnload.stop(); search.clear();
            Qt.callLater(() => { if (root.opened) search.forceActiveFocus(); });
        } else if (!root.sessionTheme) idleUnload.restart();
    }
    Motion.PopupCommand {
        name: "search"
        receive: args => { root.setOpened(!root.opened); return root.opened; }
    }

    IpcHandler {
        target: "search"
        function toggle(): void { root.setOpened(!root.opened); }
        function close(): void { root.setOpened(false); }
    }


    function submitSearch() {
        const query = search.text.trim();
        if (query)
            Quickshell.execDetached([root.desktopHelper, "rofisearch", "--query", query]);
        root.setOpened(false);
    }

    readonly property Item card: panel.card

    Spotlight.SpotlightPopup {
        id: panel
        theme: root.theme
        opened: root.opened && root.themeReady
        WlrLayershell.namespace: "web-search"
        onDismissed: root.setOpened(false)
        contentLayout: layout
        polishLayoutOnOpen: false
        naturalContentHeight: headerRow.implicitHeight + footerRow.implicitHeight
            + (root.theme.spotlight?.separatorThickness ?? 0)

        ColumnLayout {
            id: layout
            anchors.fill: parent
            spacing: 0

            Spotlight.SpotlightHeader {
                id: headerRow
                theme: root.theme
                Spotlight.SpotlightSearchField {
                    theme: root.theme
                    id: search
                    placeholderText: "Google Search"
                    Keys.onEscapePressed: root.setOpened(false)
                    onAccepted: root.submitSearch()
                }
            }

            Spotlight.SpotlightSeparator { theme: root.theme }

            Spotlight.SpotlightFooter {
                id: footerRow
                theme: root.theme
                shortcuts: [{ keys: ["Esc"], label: "Close" }]
                description: "Search via default browser"
                Spotlight.SpotlightAction {
                    id: searchButton
                    theme: root.theme
                    text: "Search"
                    enabled: search.text.trim().length > 0
                    onClicked: root.submitSearch()
                }
            }
        }
    }
}
