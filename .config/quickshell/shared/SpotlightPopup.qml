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
    property int preferredWidth: metrics.popupWidth ?? 0
    property real naturalContentHeight: contentLayout.implicitHeight
    readonly property int targetPopupHeight: Math.min(maximumPopupHeight, Math.ceil(naturalContentHeight))
    readonly property int animatedPopupHeight: Math.min(maximumPopupHeight, Math.round(heightTransition.value))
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
        x: Math.floor(surface.x + surface.width * (1 - motion.scale) / 2)
        y: Math.floor(surface.y + surface.height * (1 - motion.scale) / 2)
        width: popup.opened ? Math.ceil(surface.width * motion.scale) : 0
        height: popup.opened ? Math.ceil(surface.height * motion.scale) : 0
        radius: Math.round(surface.radius * motion.scale)
    }

    // Layout can emit several size changes while evaluating implicitHeight.
    // Coalesce these before writing back to the card's allocated height.
    onTargetPopupHeightChanged: Qt.callLater(heightTransition.synchronize)
    onOpenedChanged: {
        if (opened) {
            openingScreen = Quickshell.screens.find(display => display.name === Hyprland.focusedMonitor?.name);
            if (!motion.mapped)
                contentLayout.ensurePolished();
        }
        heightTransition.synchronize();
    }
    Component.onCompleted: {
        heightTransition.ready = true;
        heightTransition.synchronize();
    }

    data: [
        Shared.PopupTransition {
            id: motion
            traceItem: surface
            traceName: popup.WlrLayershell.namespace
            opened: false
            onSettled: open => { if (!open) popup.exited(); }
        },
        QtObject {
            id: heightTransition
            property real value: 0
            property bool ready: false

            function synchronize() {
                if (!ready)
                    return;
                update();
                // Mapping can synchronously change the layout. Keep that side
                // effect outside the binding that computes the target height.
                motion.opened = popup.opened && (motion.mapped || popup.targetPopupHeight > 0);
            }

            function update() {
                const target = popup.targetPopupHeight;
                if (resize.running && resize.to === target)
                    return;
                resize.stop();
                if (popup.opened && motion.mapped && value > 0 && Math.round(value) !== target
                    && Shared.PopupMotion.duration("height") > 0) {
                    resize.to = target;
                    resize.start();
                } else if (popup.opened || !motion.mapped) {
                    value = target;
                }
            }

            property NumberAnimation resize: NumberAnimation {
                target: heightTransition
                property: "value"
                duration: Shared.PopupMotion.duration("height")
                easing.type: Easing.OutCubic
            }
        },
        HyprlandFocusGrab {
            windows: [popup]
            active: popup.opened && popup.visible
            onCleared: if (popup.opened) popup.dismissed()
        },
        RectangularShadow {
            anchors.fill: surface
            scale: motion.scale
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
            scale: motion.scale
            transformOrigin: Item.Center
            opacity: motion.opacity * (popup.theme.opacity ?? 1)
        }
    ]
}
