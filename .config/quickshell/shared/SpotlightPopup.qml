pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Effects
import Quickshell
import Quickshell.Hyprland
import Quickshell.Io
import Quickshell.Wayland
import Quickshell.Widgets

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

    screen: Quickshell.screens.find(display => display.name === Hyprland.focusedMonitor?.name) ?? Quickshell.screens[0]
    implicitWidth: surface.width + 2 * shadowInset
    // Layer-shell can move a resized window before its new buffer arrives.
    // Keep the backing window steady and resize the card and its input mask together.
    implicitHeight: maximumPopupHeight + 2 * shadowInset
    visible: heightTransition.ready
    exclusionMode: ExclusionMode.Ignore
    color: "transparent"
    WlrLayershell.layer: WlrLayer.Overlay
    WlrLayershell.keyboardFocus: visible ? WlrKeyboardFocus.OnDemand : WlrKeyboardFocus.None
    mask: Region { item: surface }

    onTargetPopupHeightChanged: {
        heightTransition.update();
        if (opened && !heightTransition.ready)
            Qt.callLater(heightTransition.show);
    }
    onOpenedChanged: {
        if (opened) {
            motionPreference.running = true;
            Qt.callLater(heightTransition.show);
        } else {
            heightTransition.hide();
        }
    }
    Component.onCompleted: {
        if (opened) {
            motionPreference.running = true;
            Qt.callLater(heightTransition.show);
        }
    }

    data: [
        QtObject {
            id: heightTransition
            property bool ready: false
            property bool motionEnabled: true
            onMotionEnabledChanged: if (!motionEnabled) update()
            property real value: 0

            function show() {
                // Let pending model and layout changes settle before mapping the window.
                if (!popup.opened || ready)
                    return;

                popup.contentLayout.ensurePolished();
                if (popup.targetPopupHeight > 0) {
                    value = popup.targetPopupHeight;
                    ready = true;
                }
            }

            function hide() {
                ready = false;
                resize.stop();
                value = popup.targetPopupHeight;
            }

            function update() {
                resize.stop();
                if (ready && motionEnabled && Math.round(value) !== popup.targetPopupHeight) {
                    resize.to = popup.targetPopupHeight;
                    resize.start();
                } else {
                    value = popup.targetPopupHeight;
                }
            }

            property NumberAnimation resize: NumberAnimation {
                target: heightTransition
                property: "value"
                duration: 160
                easing.type: Easing.OutCubic
            }
        },
        Process {
            id: motionPreference
            command: ["hyprctl", "-j", "getoption", "animations:enabled"]
            stdout: StdioCollector {
                onStreamFinished: {
                    try {
                        const enabled = JSON.parse(text).bool;
                        if (typeof enabled === "boolean")
                            heightTransition.motionEnabled = enabled;
                    } catch (error) {
                        // Keep the last known preference if Hyprland is unavailable.
                    }
                }
            }
        },
        Connections {
            target: Hyprland
            enabled: popup.opened
            function onRawEvent(event) {
                if (event.name === "configreloaded")
                    motionPreference.running = true;
            }
        },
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
            height: popup.animatedPopupHeight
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
