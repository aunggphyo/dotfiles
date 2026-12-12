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
    property bool focusEnabled: true
    property bool dynamicHeight: false
    property real naturalContentHeight: card.implicitHeight
    readonly property int overscan: Shared.PopupMotion.tokens.popupEnterOffset ?? 0
    readonly property int heightLimit: Math.max(0, (screen?.height ?? 720) - anchorDistance)
    readonly property int presentationHeight: dynamicHeight ? cardHeight.pixels : card.height
    readonly property real cardY: (bottom ? implicitHeight - overscan - presentationHeight : overscan) + motion.offset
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
    // Keep the layer geometry fixed while the card grows away from the bar.
    implicitHeight: (dynamicHeight ? heightLimit : card.height) + overscan
    exclusionMode: ExclusionMode.Ignore
    color: "transparent"
    WlrLayershell.layer: WlrLayer.Overlay
    WlrLayershell.keyboardFocus: opened && visible && focusEnabled ? WlrKeyboardFocus.OnDemand : WlrKeyboardFocus.None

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
        opened: false
        kind: "popup"
        direction: panel.bottom ? 1 : -1
    }

    HyprlandFocusGrab {
        windows: [panel]
        active: panel.opened && panel.visible && panel.focusEnabled
        onCleared: if (panel.opened) panel.dismissed()
    }

    Shared.PopupHeight {
        id: cardHeight
        measured: panel.naturalContentHeight
        limit: panel.heightLimit
        animate: panel.opened && motion.presented
        frozen: !panel.opened && motion.mapped
        traceName: panel.opened && panel.dynamicHeight ? panel.WlrLayershell.namespace : ""
        traceItem: panel.card
        onPixelsChanged: if (panel.dynamicHeight && panel.opened && !panel.preparing && pixels > 0)
            motion.opened = true
    }

    property bool preparing: false
    function synchronize(): void {
        preparing = true;
        if (opened && dynamicHeight) {
            card.ensurePolished();
            cardHeight.commit(true);
        }
        preparing = false;
        motion.opened = opened && presentationHeight > 0;
        if (opened)
            card.forceActiveFocus();
    }

    onOpenedChanged: synchronize()
    Component.onCompleted: synchronize()
}
