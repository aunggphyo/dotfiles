pragma Singleton
pragma ComponentBehavior: Bound

import ".." as Shared
import QtQuick
import Quickshell
import "functions"

Singleton {
    property Shared.PopupTheme popupTheme: Shared.PopupTheme {}
    readonly property var popup: popupTheme.values
    id: root
    property QtObject m3colors
    property QtObject animation
    property QtObject animationCurves
    property QtObject colors
    property QtObject rounding
    property QtObject font
    property QtObject sizes

    m3colors: QtObject {
        property bool darkmode: true
        property color m3primary: root.popup.accent
        property color m3onPrimary: root.popup.surface
        property color m3primaryContainer: root.popup.hover
        property color m3onPrimaryContainer: root.popup.text
        property color m3secondary: root.popup.accent
        property color m3onSecondary: root.popup.surface
        property color m3secondaryContainer: root.popup.hover
        property color m3onSecondaryContainer: root.popup.text
        property color m3background: root.popup.surface
        property color m3onBackground: root.popup.text
        property color m3surface: root.popup.surface
        property color m3surfaceContainerLow: root.popup.surface
        property color m3surfaceContainer: root.popup.surface
        property color m3surfaceContainerHigh: root.popup.hover
        property color m3surfaceContainerHighest: root.popup.hover
        property color m3onSurface: root.popup.text
        property color m3surfaceVariant: root.popup.border
        property color m3onSurfaceVariant: root.popup.text
        property color m3inverseSurface: root.popup.text
        property color m3inverseOnSurface: root.popup.surface
        property color m3outline: root.popup.muted
        property color m3outlineVariant: root.popup.border
        property color m3shadow: "#000000"
    }

    colors: QtObject {
        property color colSubtext: m3colors.m3outline
        property color colLayer0: m3colors.m3background
        property color colOnLayer0: m3colors.m3onBackground
        property color colLayer0Border: root.popup.border
        property color colEmptyWorkspace: root.popup.surface
        property color colLayer1: root.popup.surface
        property color colOnLayer1: m3colors.m3onSurfaceVariant
        property color colOnLayer1Inactive: ColorUtils.mix(colOnLayer1, colLayer1, 0.45)
        property color colLayer1Hover: root.popup.hover
        property color colLayer1Active: ColorUtils.mix(colLayer1, colOnLayer1, 0.85)
        property color colLayer2: m3colors.m3surfaceContainer
        property color colOnLayer2: m3colors.m3onSurface
        property color colLayer2Hover: ColorUtils.mix(colLayer2, colOnLayer2, 0.90)
        property color colLayer2Active: ColorUtils.mix(colLayer2, colOnLayer2, 0.80)
        property color colPrimary: m3colors.m3primary
        property color colOnPrimary: m3colors.m3onPrimary
        property color colSecondary: m3colors.m3secondary
        property color colSecondaryContainer: m3colors.m3secondaryContainer
        property color colOnSecondaryContainer: m3colors.m3onSecondaryContainer
        property color colTooltip: root.popup.surface
        property color colOnTooltip: root.popup.text
        property color colShadow: ColorUtils.transparentize(m3colors.m3shadow, 0.7)
        property color colOutline: m3colors.m3outline
    }

    rounding: QtObject {
        property int unsharpen: root.popup.radiusXs
        property int verysmall: root.popup.controlRadius
        property int small: root.popup.rowRadius
        property int normal: root.popup.panelRadius
        property int large: root.popup.radiusXl
        property int full: root.popup.radiusFull
        property int screenRounding: large
        property int windowRounding: root.popup.panelRadius
    }

    font: QtObject {
        property QtObject family: QtObject {
            property string main: "JetBrainsMono Nerd Font"
            property string title: "JetBrainsMono Nerd Font"
            property string expressive: "JetBrainsMono Nerd Font"
        }
        property QtObject pixelSize: QtObject {
            property int smaller: 12
            property int small: 15
            property int normal: 16
            property int larger: 19
            property int huge: 22
        }
    }

    animationCurves: QtObject {
        readonly property list<real> expressiveDefaultSpatial: [0.38, 1.21, 0.22, 1.00, 1, 1]
        readonly property list<real> expressiveEffects: [0.34, 0.80, 0.34, 1.00, 1, 1]
        readonly property list<real> emphasizedDecel: [0.05, 0.7, 0.1, 1, 1, 1]
        readonly property real expressiveDefaultSpatialDuration: 500
        readonly property real expressiveEffectsDuration: 200
    }

    animation: QtObject {
        property QtObject elementMove: QtObject {
            property int duration: animationCurves.expressiveDefaultSpatialDuration
            property int type: Easing.BezierSpline
            property list<real> bezierCurve: animationCurves.expressiveDefaultSpatial
            property Component numberAnimation: Component {
                NumberAnimation {
                    duration: root.animation.elementMove.duration
                    easing.type: root.animation.elementMove.type
                    easing.bezierCurve: root.animation.elementMove.bezierCurve
                }
            }
        }

        property QtObject elementMoveEnter: QtObject {
            property int duration: 400
            property int type: Easing.BezierSpline
            property list<real> bezierCurve: animationCurves.emphasizedDecel
            property Component numberAnimation: Component {
                NumberAnimation {
                    duration: root.animation.elementMoveEnter.duration
                    easing.type: root.animation.elementMoveEnter.type
                    easing.bezierCurve: root.animation.elementMoveEnter.bezierCurve
                }
            }
        }

        property QtObject elementMoveFast: QtObject {
            property int duration: animationCurves.expressiveEffectsDuration
            property int type: Easing.BezierSpline
            property list<real> bezierCurve: animationCurves.expressiveEffects
            property Component numberAnimation: Component {
                NumberAnimation {
                    duration: root.animation.elementMoveFast.duration
                    easing.type: root.animation.elementMoveFast.type
                    easing.bezierCurve: root.animation.elementMoveFast.bezierCurve
                }
            }
        }
    }

    sizes: QtObject {
        property real elevationMargin: 10
    }
}
