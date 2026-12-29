import QtQuick
import QtQuick.Effects
import Quickshell
import Quickshell.Io
import Quickshell.Widgets
import Quickshell.Wayland
import Quickshell.Hyprland
import Qt5Compat.GraphicalEffects
import "."

PanelWindow {
    id: root

    // --- SETTINGS ---
    property string layoutAlgorithm: ""
    property string lastLayoutAlgorithm: ""
    property bool liveCapture: false
    property bool moveCursorToActiveWindow: false

    // --- INTERNAL STATE ---
    property bool isActive: false
    property bool specialActive: false
    property bool animateWindows: false
    property var lastPositions: {}
    property real backdropOpacity: 0.2

    anchors { top: true; bottom: true; left: true; right: true }
    color: "transparent"
    visible: isActive

    // LayerShell Configs
    WlrLayershell.layer: WlrLayer.Top
    WlrLayershell.exclusiveZone: -1
    WlrLayershell.keyboardFocus: isActive ? WlrKeyboardFocus.Exclusive : WlrKeyboardFocus.None
    WlrLayershell.namespace: "quickshell:expose"

    // --- IPC & EVENTS ---
    IpcHandler {
        target: "expose"
        function toggle(layout: string) {
            root.layoutAlgorithm = layout
            root.toggleExpose()
        }

        function open(layout: string) {
            root.layoutAlgorithm = layout
            if (root.isActive) return
            root.toggleExpose()
        }

        function close() {
            if (!root.isActive) return
            root.toggleExpose()
        }
    }

    Connections {
        target: Hyprland
        function onRawEvent(ev) {
            if (!root.isActive && ev.name !== "activespecial") return

            switch (ev.name) {
                case "openwindow":
                case "closewindow":
                case "changefloatingmode":
                case "movewindow":
                Hyprland.refreshToplevels()
                refreshThumbs()
                return

                case "activespecial":
                var dataStr = String(ev.data)
                var namePart = dataStr.split(",")[0]
                root.specialActive = (namePart.length > 0)
                return

                default:
                return
            }
        }
    }

    // Update thumbs every 125ms if liveCapture = false
    Timer {
        id: screencopyTimer
        interval: 125
        repeat: true
        running: !root.liveCapture && root.isActive
        onTriggered: root.refreshThumbs()
    }


    function toggleExpose() {
        root.isActive = !root.isActive
        if (root.isActive) {
            if (root.layoutAlgorithm === 'random') {
                var layouts = [
                    'smartgrid',
                    'justified',
                    'bands',
                    'masonry',
                    'hero',
                    'spiral',
                    'satellite',
                    'staggered',
                    'columnar',
                    'vortex',
                ].filter((l) => l !== root.lastLayoutAlgorithm)
                var randomLayout = layouts[Math.floor(Math.random() * layouts.length)]
                root.lastLayoutAlgorithm = randomLayout
            } else {
                root.lastLayoutAlgorithm = root.layoutAlgorithm
            }

            exposeArea.currentIndex = -1
            searchBox.reset()
            Hyprland.refreshToplevels()
            refreshThumbs()
            searchBox.focusInput()
        } else {
            root.animateWindows = false
            root.lastPositions = {}
            searchBox.releaseInputFocus()
        }
    }

    function refreshThumbs() {
        if (!root.isActive) return
        for (var i = 0; i < winRepeater.count; ++i) {
            var it = winRepeater.itemAt(i)
            if (it && it.visible && it.refreshThumb) {
                it.refreshThumb()
            }
        }
    }

    // A worker belongs to one open switcher. Keep Wayland handles in Qt.
    Timer {
        id: restartDelay
        interval: 500
    }

    Process {
        id: layoutWorker
        command: [Quickshell.env("HOME") + "/.local/bin/arch", "desktop", "hyprview-layout"]
        stdinEnabled: true
        running: root.isActive && !restartDelay.running
        property bool ready: false
        onStarted: {
            ready = true
            windowLayoutModel.submitted = -1
            Qt.callLater(windowLayoutModel.submit)
        }
        onExited: {
            ready = false
            if (root.isActive) restartDelay.restart()
        }
        stdout: SplitParser {
            onRead: line => windowLayoutModel.accept(JSON.parse(line))
        }
    }

    // --- USER INTERFACE ---
    FocusScope {
        id: mainScope
        anchors.fill: parent
        focus: true

        Rectangle {
            anchors.fill: parent
            color: "#000000"
            opacity: root.isActive ? root.backdropOpacity : 0
            visible: root.isActive && root.backdropOpacity > 0
            z: -2
        }

        Keys.onPressed: event => {
            const navigation = event.modifiers & Qt.ControlModifier
                ? [Qt.Key_H, Qt.Key_J, Qt.Key_K, Qt.Key_L]
                : [Qt.Key_Right, Qt.Key_Left, Qt.Key_Tab, Qt.Key_Backtab, Qt.Key_Up, Qt.Key_Down,
                   Qt.Key_Return, Qt.Key_Enter]
            if (windowLayoutModel.pending && navigation.includes(event.key)) {
                windowLayoutModel.queuedKeys.push({ key: event.key, modifiers: event.modifiers })
                event.accepted = true
                return
            }
            handleKey(event)
        }

        function handleKey(event) {
            if (!root.isActive) return

            if (event.key === Qt.Key_Escape) {
                root.toggleExpose()
                event.accepted = true
                return
            }

            const total = winRepeater.count
            if (total <= 0) return

            // Helper for horizontal navigation
            function moveSelectionHorizontal(delta) {
                var start = exposeArea.currentIndex
                for (var step = 1; step <= total; ++step) {
                    var candidate = (start + delta * step + total) % total
                    var it = winRepeater.itemAt(candidate)
                    if (it && it.visible) {
                        exposeArea.currentIndex = candidate
                        return
                    }
                }
            }

            // Helper for vertical navigation
            function moveSelectionVertical(dir) {
                var startIndex = exposeArea.currentIndex
                var currentItem = winRepeater.itemAt(startIndex)

                if (!currentItem || !currentItem.visible) {
                    moveSelectionHorizontal(dir > 0 ? 1 : -1)
                    return
                }

                var curCx = currentItem.x + currentItem.width  / 2
                var curCy = currentItem.y + currentItem.height / 2

                var bestIndex = -1
                var bestDy = 99999999
                var bestDx = 99999999

                for (var i = 0; i < total; ++i) {
                    var it = winRepeater.itemAt(i)
                    if (!it || !it.visible || i === startIndex) continue

                    var cx = it.x + it.width  / 2
                    var cy = it.y + it.height / 2
                    var dy = cy - curCy

                    // Direction filtering
                    if (dir > 0 && dy <= 0) continue
                    if (dir < 0 && dy >= 0) continue

                    var absDy = Math.abs(dy)
                    var absDx = Math.abs(cx - curCx)

                    // Search for nearest thumb (first in vertical, then horizontal distance)
                    if (absDy < bestDy || (absDy === bestDy && absDx < bestDx)) {
                        bestDy = absDy
                        bestDx = absDx
                        bestIndex = i
                    }
                }

                if (bestIndex >= 0) {
                    exposeArea.currentIndex = bestIndex
                }
            }

            // --- NVIM-style navigation with Ctrl ---
            const ctrl = event.modifiers & Qt.ControlModifier

            if (ctrl) {
                if (event.key === Qt.Key_L) {
                    moveSelectionHorizontal(1)
                    event.accepted = true
                } else if (event.key === Qt.Key_H) {
                    moveSelectionHorizontal(-1)
                    event.accepted = true
                } else if (event.key === Qt.Key_J) {
                    moveSelectionVertical(1)
                    event.accepted = true
                } else if (event.key === Qt.Key_K) {
                    moveSelectionVertical(-1)
                    event.accepted = true
                }
                return
            }

            if (event.key === Qt.Key_Right || event.key === Qt.Key_Tab) {
                moveSelectionHorizontal(1)
                event.accepted = true
            } else if (event.key === Qt.Key_Left || event.key === Qt.Key_Backtab) {
                moveSelectionHorizontal(-1)
                event.accepted = true
            } else if (event.key === Qt.Key_Down) {
                moveSelectionVertical(1)
                event.accepted = true
            } else if (event.key === Qt.Key_Up) {
                moveSelectionVertical(-1)
                event.accepted = true
            } else if (event.key === Qt.Key_Return || event.key === Qt.Key_Enter) {
                var item = winRepeater.itemAt(exposeArea.currentIndex)
                if (item && item.activateWindow) {
                    item.activateWindow()
                    event.accepted = true
                }
            }
        }

        MouseArea {
            anchors.fill: parent
            hoverEnabled: false
            z: -1
            onClicked: root.toggleExpose()
        }

        Item {
            id: layoutContainer
            anchors.fill: parent
            anchors.margins: 32

            Column {
                id: layoutRoot
                anchors.fill: parent
                anchors.margins: 48
                spacing: 20

                // thumbs area
                Item {
                    id: exposeArea
                    width: layoutRoot.width
                    height: layoutRoot.height - searchBox.implicitHeight - layoutRoot.spacing

                    property int currentIndex: 0
                    property string searchText: ""

                    onSearchTextChanged: {
                        currentIndex = 0
                        windowLayoutModel.queuedKeys = []
                    }

                    ScriptModel {
                        id: windowLayoutModel

                        property int areaW: exposeArea.width
                        property int areaH: exposeArea.height
                        property int revision: 0
                        property int submitted: -1
                        property bool pending: false
                        property var queuedKeys: []
                        property var handles: Hyprland.toplevels.values
                        readonly property var request: {
                            if (!root.isActive || areaW <= 0 || areaH <= 0) return null
                            const layout = root.lastLayoutAlgorithm
                            const active = ["hero", "spiral", "satellite"].includes(layout)
                                ? Hyprland.activeToplevel?.lastIpcObject?.address : null
                            const windows = handles.map((win, index) => {
                                const info = win.lastIpcObject ?? {}
                                return {
                                    index, workspace: info.workspace?.id ?? null,
                                    y: info.at?.[1] ?? -1000,
                                    width: info.size?.[0] ?? 0,
                                    height: info.size?.[1] ?? 0,
                                    active: !!active && info.address === active,
                                    fields: [win.title || info.title || "", info["class"] || "",
                                             info.initialClass || "", win.appId || ""]
                                }
                            })
                            return { layout, width: areaW, height: areaH, query: exposeArea.searchText, windows }
                        }

                        onRequestChanged: {
                            ++revision
                            pending = !!request
                            if (pending) {
                                Qt.callLater(submit)
                            } else {
                                queuedKeys = []
                                // Activation still uses the delegate after closing the panel.
                                Qt.callLater(() => { if (!request) values = [] })
                            }
                        }

                        function submit() {
                            if (!layoutWorker.ready || !request || submitted === revision) return
                            submitted = revision
                            layoutWorker.write(JSON.stringify(Object.assign({ revision }, request)) + "\n")
                        }

                        function accept(reply) {
                            if (!request || reply.revision !== revision) return
                            values = reply.tiles.map(tile => Object.assign(tile, { win: handles[tile.index] }))
                            pending = false
                            const keys = queuedKeys
                            queuedKeys = []
                            for (const key of keys) mainScope.handleKey(key)
                        }
                    }

                    Repeater {
                        id: winRepeater
                        model: windowLayoutModel

                        delegate: WindowThumbnail {
                            // Model data
                            hWin: modelData.win
                            wHandle: hWin.wayland
                            winKey: String(hWin.address)
                            thumbW: modelData.width
                            thumbH: modelData.height
                            clientInfo: hWin.lastIpcObject

                            // Layout-generated coordinates
                            targetX: modelData.x
                            targetY: modelData.y
                            targetZ: (visible && (exposeArea.currentIndex === index)) ? 1000: modelData?.zIndex || 0
                            targetRotation: modelData.rotation || 0

                            hovered: visible && (exposeArea.currentIndex === index)
                            moveCursorToActiveWindow: root.moveCursorToActiveWindow
                        }
                    }
                }

                SearchBox {
                    id: searchBox
                    onTextChanged: function(text) {
                        root.animateWindows = true
                        exposeArea.searchText = text
                    }
                }
            }
        }
    }
}
