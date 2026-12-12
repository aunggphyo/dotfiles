pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Effects
import Quickshell
import Quickshell.Hyprland
import Quickshell.Wayland
import Quickshell.Widgets
import "motion" as Shared

PanelWindow {
    id: popup
    required property var theme
    required property bool opened
    required property Item contentLayout
    property string motionKind: "spotlight"
    property int preferredWidth: metrics.popupWidth ?? 0
    property real naturalContentHeight: contentLayout.implicitHeight
    property bool polishLayoutOnOpen: true
    readonly property int animatedPopupHeight: heightTransition.pixels
    readonly property var metrics: theme.spotlight || ({})
    readonly property alias card: surface
    // Keep the card centered while leaving room for reserved layer surfaces.
    readonly property var reserved: Hyprland.monitorFor(screen)?.lastIpcObject?.reserved ?? [0, 0, 0, 0]
    readonly property int shadowInset: metrics.screenInset ?? 0
    readonly property int horizontalInset: Math.max(shadowInset, reserved[0], reserved[2])
    readonly property int verticalInset: Math.max(shadowInset, reserved[1], reserved[3])
    readonly property int widthLimit: Math.max(0, (screen?.width ?? 800) - 2 * horizontalInset)
    readonly property int maximumPopupHeight: Math.max(0, (screen?.height ?? 720) - 2 * verticalInset)
    default property alias content: surface.data
    // Scrolling and delegate reuse can synthesize hover events at the same
    // scene position. Only real movement may take selection back from keys.
    property point lastPointer: Qt.point(-1, -1)
    function pointerMoved(position: point): bool {
        if (!opened || position === lastPointer)
            return false;
        lastPointer = position;
        return true;
    }

    signal dismissed()
    signal exited()

    property var openingScreen
    screen: openingScreen ?? Quickshell.screens[0]
    implicitWidth: surface.width + 2 * shadowInset
    // Layer-shell can move a resized window before its new buffer arrives.
    // Keep the backing window steady and resize the card and its input mask together.
    implicitHeight: maximumPopupHeight + 2 * shadowInset
    visible: motion.mapped
    exclusionMode: ExclusionMode.Ignore
    color: "transparent"
    WlrLayershell.layer: WlrLayer.Overlay
    WlrLayershell.keyboardFocus: opened && visible ? WlrKeyboardFocus.OnDemand : WlrKeyboardFocus.None
    mask: Region {
        x: Math.floor(surface.x)
        y: Math.floor(surface.y)
        width: popup.opened ? Math.ceil(surface.width) : 0
        height: popup.opened ? Math.ceil(surface.height) : 0
        radius: surface.radius
    }

    property bool preparing: false
    onOpenedChanged: {
        if (opened) {
            preparing = true;
            openingScreen = Quickshell.screens.find(display => display.name === Hyprland.focusedMonitor?.name);
            // Set width and height before the compositor can request the first buffer.
            if (polishLayoutOnOpen)
                contentLayout.ensurePolished();
            heightTransition.commit(true);
            preparing = false;
        }
        motion.opened = opened && animatedPopupHeight > 0;
    }
    onAnimatedPopupHeightChanged: if (opened && !preparing && !motion.mapped && animatedPopupHeight > 0)
        motion.opened = true

    data: [
        Shared.PopupTransition {
            id: motion
            kind: popup.motionKind
            traceItem: surface
            traceName: popup.WlrLayershell.namespace
            opened: false
            onSettled: open => { if (!open) popup.exited(); }
        },
        Shared.PopupHeight {
            id: heightTransition
            measured: popup.naturalContentHeight
            limit: popup.maximumPopupHeight
            animate: popup.opened && motion.presented
            frozen: !popup.opened && motion.mapped
            traceName: popup.opened ? popup.WlrLayershell.namespace : ""
            traceItem: surface
        },
        HyprlandFocusGrab {
            windows: [popup]
            active: popup.opened && popup.visible
            onCleared: if (popup.opened) popup.dismissed()
        },
        RectangularShadow {
            anchors.fill: surface
            opacity: motion.opacity
            radius: surface.radius
            blur: popup.metrics.shadowBlur ?? 0
            offset: Qt.vector2d(0, popup.metrics.shadowOffsetY ?? 0)
            color: popup.metrics.shadowColor ?? "transparent"
        },
        ClippingRectangle {
            id: surface
            anchors.centerIn: parent
            width: Math.min(popup.preferredWidth, popup.widthLimit)
            height: popup.animatedPopupHeight
            contentInsideBorder: false
            clip: true
            radius: popup.metrics.popupRadius ?? 0
            color: popup.theme.surface ?? "transparent"
            border.width: popup.metrics.separatorThickness ?? 0
            border.color: popup.theme.border ?? "transparent"
            opacity: motion.opacity * (popup.theme.opacity ?? 1)
        }
    ]
}
