pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Effects

Rectangle {
    id: surface

    property Item wallpaper
    property point sampleOrigin
    property bool highlighted: false
    readonly property bool canBlur: wallpaper !== null
        && GraphicsInfo.api !== GraphicsInfo.Software
        && GraphicsInfo.api !== GraphicsInfo.Unknown

    radius: height / 2
    color: "transparent"

    Loader {
        anchors.fill: parent
        active: surface.canBlur
        sourceComponent: Item {
            ShaderEffectSource {
                id: sample
                sourceItem: surface.wallpaper
                sourceRect: Qt.rect(surface.sampleOrigin.x, surface.sampleOrigin.y,
                                    surface.width, surface.height)
                visible: false
            }

            Rectangle {
                id: silhouette
                anchors.fill: parent
                radius: surface.radius
                visible: false
                layer.enabled: true
            }

            MultiEffect {
                anchors.fill: parent
                source: sample
                blurEnabled: true
                blur: 0.55
                blurMax: 24
                autoPaddingEnabled: false
                maskEnabled: true
                maskSource: silhouette
            }
        }
    }

    Rectangle {
        anchors.fill: parent
        radius: parent.radius
        color: surface.highlighted ? "#a0272935" : EclipseColors.glass
        border.width: 1
        border.color: EclipseColors.outline
        Behavior on color { ColorAnimation { duration: 120 } }
    }
}
