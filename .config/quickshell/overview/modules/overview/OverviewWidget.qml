import QtQuick
import QtQuick.Layouts
import Quickshell
import Quickshell.Wayland
import Quickshell.Hyprland
import "../../common"
import "../../common/functions"
import "../../common/widgets"
import "../../services"
import "."

Item {
    id: root
    required property var panelWindow
    readonly property HyprlandMonitor monitor: Hyprland.monitorFor(panelWindow.screen)
    readonly property var occupiedWorkspaceIds: HyprlandData.snapshot.occupied
    readonly property int workspaceRows: Math.max(Config.options.overview.rows,
        Math.ceil((occupiedWorkspaceIds.length + 1) / Config.options.overview.columns))
    readonly property var visibleWorkspaceIds: HyprlandData.snapshot.visible[monitor?.id] ?? [monitor?.activeWorkspace?.id ?? 1]
    property bool monitorIsFocused: (Hyprland.focusedMonitor?.name == monitor.name)
    readonly property var windowByAddress: HyprlandData.snapshot.byAddress
    property var monitorData: HyprlandData.monitors.find(m => m.id === root.monitor?.id)
    // Keep additional rows inside the screen while preserving five columns.
    property real scale: Math.min(Config.options.overview.scale,
        Math.max(1, panelWindow.screen.height - 180 - (workspaceRows - 1) * workspaceSpacing)
            / (workspaceRows * ((monitorData?.transform % 2 === 1
                ? monitor.width : monitor.height) / monitor.scale)))
    property color activeBorderColor: Appearance.popup.activeBorder

    property real workspaceImplicitWidth: (monitorData?.transform % 2 === 1) ? 
        ((monitor.height / monitor.scale - (monitorData?.reserved?.[0] ?? 0) - (monitorData?.reserved?.[2] ?? 0)) * root.scale) :
        ((monitor.width / monitor.scale - (monitorData?.reserved?.[0] ?? 0) - (monitorData?.reserved?.[2] ?? 0)) * root.scale)
    property real workspaceImplicitHeight: (monitorData?.transform % 2 === 1) ? 
        ((monitor.width / monitor.scale - (monitorData?.reserved?.[1] ?? 0) - (monitorData?.reserved?.[3] ?? 0)) * root.scale) :
        ((monitor.height / monitor.scale - (monitorData?.reserved?.[1] ?? 0) - (monitorData?.reserved?.[3] ?? 0)) * root.scale)

    property int workspaceZ: 0
    property int windowZ: 1
    property int windowDraggingZ: 99999
    property real workspaceSpacing: 5

    property int draggingFromWorkspace: -1
    property int draggingTargetWorkspace: -1

    implicitWidth: overviewBackground.implicitWidth + Appearance.sizes.elevationMargin * 2
    implicitHeight: overviewBackground.implicitHeight + Appearance.sizes.elevationMargin * 2

    property Component windowComponent: OverviewWindow {}
    property list<OverviewWindow> windowWidgets: []

    StyledRectangularShadow {
        target: overviewBackground
    }
    Rectangle { // Background
        id: overviewBackground
        property real padding: 10
        anchors.fill: parent
        anchors.margins: Appearance.sizes.elevationMargin

        implicitWidth: workspaceColumnLayout.implicitWidth + padding * 2
        implicitHeight: workspaceColumnLayout.implicitHeight + padding * 2
        radius: Appearance.popup.radiusXl
        color: Appearance.colors.colLayer0
        border.width: Appearance.popup.outline ?? 1
        border.color: Appearance.colors.colLayer0Border

        ColumnLayout { // Workspaces
            id: workspaceColumnLayout

            z: root.workspaceZ
            anchors.centerIn: parent
            spacing: workspaceSpacing
            Repeater {
                model: root.workspaceRows
                delegate: RowLayout {
                    id: row
                    property int rowIndex: index
                    spacing: workspaceSpacing

                    Repeater { // Workspace repeater
                        model: Config.options.overview.columns
                        Rectangle { // Workspace
                            id: workspace
                            property int colIndex: index
                            property int workspaceValue: root.visibleWorkspaceIds[rowIndex * Config.options.overview.columns + colIndex] ?? -1
                            property color defaultWorkspaceColor: root.occupiedWorkspaceIds.indexOf(workspaceValue) !== -1 ? Appearance.colors.colLayer1 : Appearance.colors.colEmptyWorkspace
                            property color hoveredWorkspaceColor: Appearance.colors.colLayer1Hover
                            property color hoveredBorderColor: Appearance.popup.activeBorder
                            property bool hoveredWhileDragging: false

                            implicitWidth: root.workspaceImplicitWidth
                            implicitHeight: root.workspaceImplicitHeight
                            color: hoveredWhileDragging || workspaceArea.containsMouse ? hoveredWorkspaceColor : defaultWorkspaceColor
                            radius: Appearance.popup.rowRadius
                            border.width: Appearance.popup.outline ?? 1
                            border.color: hoveredWhileDragging || workspaceArea.containsMouse ? hoveredBorderColor : Appearance.colors.colLayer0Border

                            MouseArea {
                                id: workspaceArea
                                enabled: workspace.workspaceValue > 0
                                hoverEnabled: true
                                anchors.fill: parent
                                acceptedButtons: Qt.LeftButton
                                onClicked: {
                                    if (root.draggingTargetWorkspace === -1) {
                                        const targetId = workspaceValue
                                        GlobalStates.overviewOpen = false
                                        Hyprland.dispatch(Hyprland.usingLua
                                            ? `hl.dsp.focus({ workspace = ${targetId} })`
                                            : `workspace ${targetId}`)
                                    }
                                }
                            }

                            DropArea {
                                enabled: workspace.workspaceValue > 0
                                anchors.fill: parent
                                onEntered: {
                                    root.draggingTargetWorkspace = workspaceValue
                                    if (root.draggingFromWorkspace == root.draggingTargetWorkspace) return;
                                    hoveredWhileDragging = true
                                }
                                onExited: {
                                    hoveredWhileDragging = false
                                    if (root.draggingTargetWorkspace == workspaceValue) root.draggingTargetWorkspace = -1
                                }
                            }

                        }
                    }
                }
            }
        }

        Item { // Windows & focused workspace indicator
            id: windowSpace
            anchors.centerIn: parent
            implicitWidth: workspaceColumnLayout.implicitWidth
            implicitHeight: workspaceColumnLayout.implicitHeight

            // Traversal follows the snapshot order; stacking still uses the
            // compositor's pinned, floating and focus-history rules.
            readonly property var orderedToplevels: {
                const byAddress = new Map(ToplevelManager.toplevels.values.map(toplevel => [
                    `0x${toplevel.HyprlandToplevel.address}`, toplevel
                ]));
                return HyprlandData.snapshot.addresses.map(address => byAddress.get(address)).filter(Boolean);
            }
            readonly property var stackRanks: {
                const priority = HyprlandData.snapshot.stack;
                const stack = ToplevelManager.toplevels.values.filter(toplevel =>
                    priority[`0x${toplevel.HyprlandToplevel.address}`] !== undefined);
                stack.sort((a, b) => priority[`0x${a.HyprlandToplevel.address}`]
                    - priority[`0x${b.HyprlandToplevel.address}`]);
                return new Map(stack.map((toplevel, index) => [
                    `0x${toplevel.HyprlandToplevel.address}`, index
                ]));
            }

            Repeater { // Window repeater
                model: ScriptModel { values: windowSpace.orderedToplevels }
                delegate: OverviewWindow {
                    id: window
                    required property var modelData
                    property int monitorId: windowData?.monitor
                    property var monitor: HyprlandData.monitors.find(m => m.id === monitorId)
                    property var address: `0x${modelData.HyprlandToplevel.address}`
                    windowData: windowByAddress[address]
                    toplevel: modelData
                    monitorData: monitor
                    
                    // Calculate scale relative to window's source monitor
                    property real sourceMonitorWidth: (monitor?.transform % 2 === 1) ? 
                        (monitor?.height ?? 1920) / (monitor?.scale ?? 1) - (monitor?.reserved?.[0] ?? 0) - (monitor?.reserved?.[2] ?? 0) :
                        (monitor?.width ?? 1920) / (monitor?.scale ?? 1) - (monitor?.reserved?.[0] ?? 0) - (monitor?.reserved?.[2] ?? 0)
                    property real sourceMonitorHeight: (monitor?.transform % 2 === 1) ?
                        (monitor?.width ?? 1080) / (monitor?.scale ?? 1) - (monitor?.reserved?.[1] ?? 0) - (monitor?.reserved?.[3] ?? 0) :
                        (monitor?.height ?? 1080) / (monitor?.scale ?? 1) - (monitor?.reserved?.[1] ?? 0) - (monitor?.reserved?.[3] ?? 0)
                    
                    // Scale windows to fit the workspace size, accounting for different monitor sizes
                    scale: Math.min(
                        root.workspaceImplicitWidth / sourceMonitorWidth,
                        root.workspaceImplicitHeight / sourceMonitorHeight
                    )
                    
                    availableWorkspaceWidth: root.workspaceImplicitWidth
                    availableWorkspaceHeight: root.workspaceImplicitHeight
                    widgetMonitorId: root.monitor.id

                    property bool atInitPosition: (initX == x && initY == y)

                    property int workspaceIndex: root.visibleWorkspaceIds.indexOf(windowData?.workspace?.id)
                    property int workspaceColIndex: workspaceIndex % Config.options.overview.columns
                    property int workspaceRowIndex: Math.floor(workspaceIndex / Config.options.overview.columns)
                    xOffset: (root.workspaceImplicitWidth + workspaceSpacing) * workspaceColIndex
                    yOffset: (root.workspaceImplicitHeight + workspaceSpacing) * workspaceRowIndex

                    Timer {
                        id: updateWindowPosition
                        interval: Config.options.hacks.arbitraryRaceConditionDelay
                        repeat: false
                        running: false
                        onTriggered: {
                            window.x = Math.round(Math.max((windowData?.at[0] - (monitor?.x ?? 0) - (monitorData?.reserved?.[0] ?? 0)) * root.scale, 0) + xOffset)
                            window.y = Math.round(Math.max((windowData?.at[1] - (monitor?.y ?? 0) - (monitorData?.reserved?.[1] ?? 0)) * root.scale, 0) + yOffset)
                        }
                    }

                    z: atInitPosition ? (root.windowZ + (windowSpace.stackRanks.get(address) ?? 0)) : root.windowDraggingZ
                    Drag.hotSpot.x: targetWindowWidth / 2
                    Drag.hotSpot.y: targetWindowHeight / 2
                    MouseArea {
                        id: dragArea
                        anchors.fill: parent
                        hoverEnabled: true
                        onEntered: hovered = true
                        onExited: hovered = false
                        acceptedButtons: Qt.LeftButton | Qt.MiddleButton
                        drag.target: parent
                        onPressed: (mouse) => {
                            root.draggingTargetWorkspace = -1
                            root.draggingFromWorkspace = windowData?.workspace.id
                            window.pressed = true
                            window.Drag.active = true
                            window.Drag.source = window
                            window.Drag.hotSpot.x = mouse.x
                            window.Drag.hotSpot.y = mouse.y
                        }
                        onReleased: {
                            const targetWorkspace = root.draggingTargetWorkspace
                            window.pressed = false
                            window.Drag.active = false
                            root.draggingFromWorkspace = -1
                            root.draggingTargetWorkspace = -1
                            if (targetWorkspace !== -1 && targetWorkspace !== windowData?.workspace.id) {
                                const address = windowData?.address ?? window.windowData?.address
                                if (address) {
                                    Hyprland.dispatch(Hyprland.usingLua
                                        ? `hl.dsp.window.move({ workspace = ${targetWorkspace}, follow = false, window = "address:${address}" })`
                                        : `movetoworkspacesilent ${targetWorkspace}, address:${address}`)
                                    updateWindowPosition.restart()
                                }
                            }
                            else {
                                window.x = window.initX
                                window.y = window.initY
                            }
                        }
                        onClicked: (event) => {
                            if (!windowData) return;

                            if (event.button === Qt.LeftButton) {
                                GlobalStates.overviewOpen = false
                                Hyprland.dispatch(Hyprland.usingLua
                                    ? `hl.dsp.focus({ window = "address:${windowData.address}" })`
                                    : `focuswindow address:${windowData.address}`)
                                event.accepted = true
                            } else if (event.button === Qt.MiddleButton) {
                                Hyprland.dispatch(Hyprland.usingLua
                                    ? `hl.dsp.window.close({ window = "address:${windowData.address}" })`
                                    : `closewindow address:${windowData.address}`)
                                event.accepted = true
                            }
                        }

                        StyledToolTip {
                            extraVisibleCondition: false
                            alternativeVisibleCondition: dragArea.containsMouse && !window.Drag.active
                            text: `${windowData?.title ?? "Unknown"}\n[${windowData?.class ?? "unknown"}] ${windowData?.xwayland ? "[XWayland] " : ""}`
                        }
                    }
                }
            }

            Rectangle { // Focused workspace indicator
                id: focusedWorkspaceIndicator
                property int activeWorkspaceIndex: root.visibleWorkspaceIds.indexOf(monitor.activeWorkspace?.id)
                visible: activeWorkspaceIndex !== -1
                property int activeWorkspaceRowIndex: Math.floor(activeWorkspaceIndex / Config.options.overview.columns)
                property int activeWorkspaceColIndex: activeWorkspaceIndex % Config.options.overview.columns
                x: (root.workspaceImplicitWidth + workspaceSpacing) * activeWorkspaceColIndex
                y: (root.workspaceImplicitHeight + workspaceSpacing) * activeWorkspaceRowIndex
                z: root.windowDraggingZ + 1
                width: root.workspaceImplicitWidth
                height: root.workspaceImplicitHeight
                color: "transparent"
                radius: Appearance.popup.rowRadius
                border.width: Appearance.popup.outline ?? 1
                border.color: root.activeBorderColor
                Behavior on x {
                    animation: Appearance.animation.elementMoveFast.numberAnimation.createObject(this)
                }
                Behavior on y {
                    animation: Appearance.animation.elementMoveFast.numberAnimation.createObject(this)
                }
            }
        }
    }
}
