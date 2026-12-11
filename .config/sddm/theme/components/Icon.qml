import QtQuick
import QtQuick.Shapes
import "LucidePaths.js" as Lucide

Item {
    id: icon

    required property string name
    property color color: EclipseColors.muted
    implicitWidth: 18
    implicitHeight: 18


    Shape {
        anchors.centerIn: parent
        width: 24
        height: 24
        scale: Math.min(icon.width, icon.height) / width
        preferredRendererType: Shape.CurveRenderer

        ShapePath {
            fillRule: ShapePath.WindingFill
            fillColor: icon.color
            strokeColor: "transparent"
            strokeWidth: 0
            capStyle: ShapePath.RoundCap
            joinStyle: ShapePath.RoundJoin
            PathSvg { path: Lucide.paths[icon.name] || "" }
        }
    }
}
