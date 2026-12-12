pragma ComponentBehavior: Bound
import QtQuick
import Quickshell
import Quickshell.Hyprland
import Quickshell.Wayland
import "." as Shared

PanelWindow {
    id: panel
    required property Item card
    required property bool opened
    required property int anchorDistance
    property int anchorLeft: 0
    property bool bottom: false
    property bool centered: false
    readonly property int overscan: Shared.PopupMotion.tokens.popupEnterOffset ?? 0
    readonly property real offset: motion.offset
    readonly property real fade: motion.opacity
    signal dismissed()

    visible: motion.mapped
    anchors.top: !bottom
    anchors.bottom: bottom
    anchors.left: !centered
    margins.top: bottom ? 0 : anchorDistance - overscan
    margins.bottom: bottom ? anchorDistance - overscan : 0
    margins.left: centered ? 0 : anchorLeft
    implicitWidth: card.width
    implicitHeight: card.height + overscan
    exclusionMode: ExclusionMode.Ignore
    color: "transparent"
    WlrLayershell.layer: WlrLayer.Overlay
    WlrLayershell.keyboardFocus: opened && visible ? WlrKeyboardFocus.OnDemand : WlrKeyboardFocus.None

    mask: Region {
        x: Math.floor(panel.card.x)
        y: Math.floor(panel.card.y)
        width: panel.opened ? Math.ceil(panel.card.width) : 0
        height: panel.opened ? Math.ceil(panel.card.height) : 0
    }

    Shared.PopupTransition {
        id: motion
        traceItem: panel.card
        traceName: panel.WlrLayershell.namespace
        opened: panel.opened
        kind: "popup"
        direction: panel.bottom ? 1 : -1
    }

    HyprlandFocusGrab {
        windows: [panel]
        active: panel.opened && panel.visible
        onCleared: if (panel.opened) panel.dismissed()
    }

    onOpenedChanged: if (opened) card.forceActiveFocus()
}
