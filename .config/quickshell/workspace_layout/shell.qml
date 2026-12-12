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

    readonly property string configHome: Quickshell.env("XDG_CONFIG_HOME") || Quickshell.env("HOME") + "/.config"
    readonly property string desktopHelper: Quickshell.env("HOME") + "/.local/bin/arch"
    Spotlight.PopupTheme { id: popupTheme; active: !root.sessionTheme }
    readonly property var theme: (sessionTheme ?? popupTheme).values
    readonly property bool themeReady: (sessionTheme ?? popupTheme).ready
    property bool opened: !sessionTheme
    readonly property var layouts: [
        { id: "dwindle", name: "Dwindle", description: "Spiral" },
        { id: "master", name: "Master", description: "Stack" },
        { id: "scrolling", name: "Scrolling", description: "Horizontal" },
        { id: "monocle", name: "Monocle", description: "Single window" }
    ]
    property string activeLayout: ""
    readonly property var results: searchLayouts(search.text)
    property int selectedIndex: 0
    property string loadError: ""

    // Keep the existing case-insensitive, name-only layout search and order.
    function searchLayouts(query: string): var {
        const words = query.toLowerCase().trim().split(/\s+/).filter(Boolean);
        return layouts.filter(layout => words.every(word => layout.name.toLowerCase().includes(word)));
    }

    function moveSelection(step: int) {
        if (!results.length)
            return;
        selectedIndex = (selectedIndex + step + results.length) % results.length;
        resultList.positionViewAtIndex(selectedIndex, ListView.Contain);
    }

    function applyLayout(index: int) {
        const layout = results[index];
        if (layout && !applyProcess.running) {
            applyProcess.command = [desktopHelper, "hyprlayoutmodule", "--" + layout.id];
            applyProcess.running = true;
        }
    }

    function setOpened(value: bool) {
        if (value) {
            idleUnload.stop(); search.clear(); selectedIndex = 0;
            if (!currentLayoutProcess.running) currentLayoutProcess.running = true;
            Qt.callLater(() => { if (root.opened) search.forceActiveFocus(); });
        } else if (!root.sessionTheme) idleUnload.restart();
        opened = value;
    }

    Timer { id: idleUnload; interval: 60000; onTriggered: if (!root.sessionTheme) Qt.quit() }
    Motion.PopupCommand {
        name: "workspaceLayout"
        receive: args => { root.setOpened(!root.opened); return root.opened; }
    }

    IpcHandler {
        target: "workspaceLayout"
        function toggle(): void { root.setOpened(!root.opened); }
        function close(): void { root.setOpened(false); }
    }
    onResultsChanged: {
        selectedIndex = 0;
        if (resultList)
            resultList.positionViewAtBeginning();
    }

    Process {
        id: currentLayoutProcess
        running: true
        command: [root.desktopHelper, "changelayout", "--current"]
        stdout: StdioCollector {
            onStreamFinished: root.activeLayout = text.trim()
        }
    }

    Process {
        id: applyProcess
        stderr: StdioCollector {
            onStreamFinished: if (text.trim()) root.loadError = text.trim()
        }
        onExited: (code, status) => {
            if (code === 0 && status === 0) root.setOpened(false);
            else if (!root.loadError) root.loadError = "Could not apply workspace layout.";
        }
    }

    readonly property Item card: panel.card
    readonly property var metrics: theme.spotlight || ({})

    Spotlight.SpotlightPopup {
        id: panel
        theme: root.theme
        opened: root.opened && root.themeReady
        WlrLayershell.namespace: "workspace-layout"
        onDismissed: root.setOpened(false)
        contentLayout: layout
        polishLayoutOnOpen: false
        naturalContentHeight: headerRow.implicitHeight + footerRow.implicitHeight
            + 2 * (root.metrics.separatorThickness ?? 0) + resultList.naturalHeight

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
                    placeholderText: "Search workspace layouts…"
                    Keys.onUpPressed: root.moveSelection(-1)
                    Keys.onDownPressed: root.moveSelection(1)
                    Keys.onEscapePressed: root.setOpened(false)
                    onAccepted: root.applyLayout(root.selectedIndex)
                }
            }

            Spotlight.SpotlightSeparator { theme: root.theme }

            Spotlight.SpotlightList {
                id: resultList
                theme: root.theme
                model: root.results
                itemCount: root.results.length

                Spotlight.SpotlightLabel {
                    anchors.centerIn: parent
                    theme: root.theme
                    secondary: true
                    visible: !!root.loadError || (!root.results.length && !!search.text)
                    text: root.loadError || "No matching layouts"
                }

                delegate: Spotlight.SpotlightListItem {
                    id: row
                    required property int index
                    required property var modelData
                    theme: root.theme
                    selected: index === root.selectedIndex
                    width: ListView.view.width

                    Spotlight.SpotlightIcon {
                        Layout.preferredWidth: font.pixelSize
                        Layout.preferredHeight: font.pixelSize
                        source: "file://" + root.configHome + "/arch/icons/workspace-layout/" + row.modelData.id + ".svg"
                        font.pixelSize: root.metrics.layoutIconSize ?? 1
                        color: row.selected ? (root.theme.hoverText ?? "transparent") : (root.theme.text ?? "transparent")
                    }

                    Item {
                        Layout.fillWidth: true
                        implicitHeight: nameGroup.implicitHeight

                        RowLayout {
                            id: nameGroup
                            anchors.verticalCenter: parent.verticalCenter
                            width: Math.min(implicitWidth, parent.width)
                            spacing: root.metrics.listPadding ?? 0

                            Spotlight.SpotlightLabel {
                                Layout.fillWidth: true
                                theme: root.theme
                                selected: row.selected
                                text: row.modelData.name
                            }
                            Rectangle {
                                implicitWidth: root.metrics.activeIndicatorSize ?? 0
                                implicitHeight: implicitWidth
                                radius: width / 2
                                color: root.theme.success ?? "transparent"
                                opacity: row.modelData.id === root.activeLayout ? 1 : 0
                            }
                        }
                    }

                    Spotlight.SpotlightLabel {
                        theme: root.theme
                        secondary: true
                        text: row.modelData.description
                    }

                    HoverHandler {
                        cursorShape: Qt.PointingHandCursor
                        onPointChanged: if (hovered && panel.pointerMoved(point.scenePosition)) root.selectedIndex = row.index
                    }
                    TapHandler {
                        onTapped: root.applyLayout(row.index)
                    }
                }
            }

            Spotlight.SpotlightSeparator { theme: root.theme }

            Spotlight.SpotlightFooter {
                id: footerRow
                theme: root.theme
                Spotlight.SpotlightAction {
                    id: openButton
                    theme: root.theme
                    text: "Apply"
                    enabled: root.results.length > 0
                    onClicked: root.applyLayout(root.selectedIndex)
                }
            }
        }
    }
}
