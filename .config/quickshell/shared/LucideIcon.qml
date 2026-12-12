pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Window
import Quickshell
import QtQuick.Controls.impl as NativeIcons
import "lucide.js" as Registry

// A native cached SVG in the existing mono icon slot. Tint is inherited from
// each caller's existing semantic color; text fonts and hit regions are untouched.
Item {
    id: root
    property string text: ""
    property color color: "transparent"
    property font font: Qt.font({ family: "JetBrainsMono Nerd Font", pixelSize: 16 })
    property int horizontalAlignment: Text.AlignHCenter
    property int verticalAlignment: Text.AlignVCenter
    property real rasterScale: Math.max(1, root.Screen.devicePixelRatio)
    readonly property string configHome: Quickshell.env("XDG_CONFIG_HOME") || Quickshell.env("HOME") + "/.config"
    readonly property string iconName: Registry.resolve(text)
    property url source: iconName ? "file://" + configHome + "/arch/icons/lucide/" + iconName + ".svg" : ""
    implicitWidth: Math.ceil(metrics.advanceWidth("M"))
    implicitHeight: Math.ceil(metrics.height)
    FontMetrics { id: metrics; font: root.font }
    NativeIcons.IconImage {
        anchors.centerIn: parent
        width: root.font.pixelSize
        height: width
        source: root.source
        sourceSize: Qt.size(width * root.rasterScale, height * root.rasterScale)
        fillMode: Image.PreserveAspectFit
        cache: true
        color: root.color
    }
}
