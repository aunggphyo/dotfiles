pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Effects
import Quickshell
import Quickshell.Hyprland
import Quickshell.Wayland
import Quickshell.Widgets

PanelWindow {
    id: popup
    required property var theme
    property int preferredWidth: metrics.popupWidth ?? 0
    property int headerSeparatorCount: 1
    readonly property var metrics: theme.spotlight || ({})
    readonly property alias card: surface
    // Keep the card centered while leaving room for reserved layer surfaces.
    readonly property var reserved: Hyprland.monitorFor(screen)?.lastIpcObject?.reserved ?? [0, 0, 0, 0]
    readonly property int horizontalInset: Math.max(metrics.screenInset ?? 0, reserved[0], reserved[2])
    readonly property int verticalInset: Math.max(metrics.screenInset ?? 0, reserved[1], reserved[3])
    readonly property int widthLimit: Math.max(0, (screen?.width ?? 800) - 2 * horizontalInset)
    readonly property int contentLimit: Math.max(0,
        (screen?.height ?? 720) - 2 * verticalInset
        - (metrics.headerHeight ?? 0) - (metrics.footerHeight ?? 0)
        - (1 + headerSeparatorCount) * (metrics.separatorThickness ?? 0))
    default property alias content: surface.data
    signal dismissed()

    screen: Quickshell.screens.find(display => display.name === Hyprland.focusedMonitor?.name) ?? Quickshell.screens[0]
    implicitWidth: surface.width + 2 * (metrics.screenInset ?? 0)
    implicitHeight: surface.height + 2 * (metrics.screenInset ?? 0)
    exclusionMode: ExclusionMode.Ignore
    color: "transparent"
    WlrLayershell.layer: WlrLayer.Overlay
    WlrLayershell.keyboardFocus: visible ? WlrKeyboardFocus.OnDemand : WlrKeyboardFocus.None
    mask: Region { item: surface }

    data: [
        HyprlandFocusGrab {
            windows: [popup]
            active: popup.visible
            onCleared: popup.dismissed()
        },
        RectangularShadow {
            anchors.fill: surface
            radius: surface.radius
            blur: popup.metrics.shadowBlur ?? 0
            offset: Qt.vector2d(0, popup.metrics.shadowOffsetY ?? 0)
            color: popup.metrics.shadowColor ?? "transparent"
        },
        ClippingRectangle {
            id: surface
            anchors.centerIn: parent
            width: Math.min(popup.preferredWidth, popup.widthLimit)
            height: implicitHeight
            contentInsideBorder: false
            clip: true
            radius: popup.metrics.popupRadius ?? 0
            color: popup.theme.surface ?? "transparent"
            border.width: popup.metrics.separatorThickness ?? 0
            border.color: popup.theme.border ?? "transparent"
            opacity: popup.theme.opacity ?? 1
        }
    ]
}
