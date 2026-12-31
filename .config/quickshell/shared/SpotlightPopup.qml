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
    property int selectedIndex: 0

    // Only scroll when the target leaves the viewport. Qt's Contain mode
    // positions immediately, including for wrapped and variable-height rows.
    function selectIndex(view: var, index: int) {
        selectedIndex = index;
        if (view.flicking)
            view.cancelFlick();
        const item = view.itemAtIndex(index);
        if (!item || item.y < view.contentY || item.y + item.height > view.contentY + view.height)
            view.positionViewAtIndex(index, ListView.Contain);
    }

    function moveSelection(view: var, count: int, step: int, columns: int) {
        if (!view || !count)
            return;
        const rows = Math.ceil(count / columns);
        if (rows < 2)
            return;
        const row = (Math.floor(selectedIndex / columns) + step + rows) % rows;
        selectIndex(view, Math.min(row * columns + selectedIndex % columns, count - 1));
    }

    // Scrolling and delegate reuse can synthesize hover events at the same
    // scene position. Only real movement may take selection back from keys.
    property point lastPointer: Qt.point(-1, -1)
    function hoverIndex(index: int, position: point) {
        if (!opened || position === lastPointer)
            return;
        lastPointer = position;
        if (selectedIndex !== index)
            selectedIndex = index;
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
            heightTransition.commit();
            preparing = false;
        }
        motion.opened = opened && heightTransition.ready;
    }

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
            frozen: !popup.opened && motion.mapped
            onReadyChanged: if (ready && popup.opened && !popup.preparing) motion.opened = true
            traceName: popup.opened ? popup.WlrLayershell.namespace : ""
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
            readonly property color baseSurface: popup.theme.surface ?? "transparent"
            // ClippingRectangle accepts a single fill. Use the gradient midpoint.
            readonly property color tone: popup.theme.hoverText ?? baseSurface
            readonly property color smoke: Qt.tint(baseSurface, Qt.rgba(tone.r, tone.g, tone.b, 0.0125))
            color: Qt.rgba(smoke.r, smoke.g, smoke.b, baseSurface.a * (popup.theme.glassAlpha ?? 0.95))
            border.width: popup.theme.outline ?? 1
            border.color: popup.theme.border ?? "transparent"
            opacity: motion.opacity * (popup.theme.opacity ?? 1)
        }
    ]
}
