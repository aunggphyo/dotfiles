import QtQuick
import Quickshell
import "."
import "../"

Item {
    id: root
    required property string text
    property bool shown: false
    property real horizontalPadding: 10
    property real verticalPadding: 5
    implicitWidth: tooltipTextObject.implicitWidth + 2 * root.horizontalPadding
    implicitHeight: tooltipTextObject.implicitHeight + 2 * root.verticalPadding

    property bool isVisible: backgroundRectangle.opacity > 0

    Rectangle {
        id: backgroundRectangle
        anchors {
            bottom: root.bottom
            horizontalCenter: root.horizontalCenter
        }
        readonly property color baseSurface: Appearance?.colors.colTooltip ?? "#3C4043"
        readonly property color tone: tooltipTextObject.color
        readonly property color topFill: Qt.tint(baseSurface, Qt.rgba(tone.r, tone.g, tone.b, 0.025))
        gradient: Gradient {
            GradientStop { position: 0; color: backgroundRectangle.topFill.alpha(Appearance.popup.glassAlpha ?? 0.95) }
            GradientStop { position: 1; color: backgroundRectangle.baseSurface.alpha(Appearance.popup.glassAlpha ?? 0.95) }
        }
        radius: Appearance.popup.controlRadius
        opacity: shown ? 1 : 0
        implicitWidth: root.implicitWidth
        implicitHeight: root.implicitHeight
        clip: true

        Behavior on opacity {
            enabled: Quickshell.env("ARCH_REDUCED_MOTION") !== "1"
            NumberAnimation { duration: root.shown ? 120 : 0; easing.type: Easing.OutCubic }
        }

        StyledText {
            id: tooltipTextObject
            anchors.centerIn: parent
            text: root.text
            font.pixelSize: Appearance?.font.pixelSize.smaller ?? 14
            font.hintingPreference: Font.PreferNoHinting
            color: Appearance?.colors.colOnTooltip ?? "#FFFFFF"
            wrapMode: Text.Wrap
        }
    }   
}
