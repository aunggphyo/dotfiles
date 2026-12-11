import QtQuick
import QtQuick.Shapes

Item {
    id: icon

    required property string name
    property color color: EclipseColors.muted
    implicitWidth: 18
    implicitHeight: 18

    readonly property var paths: ({
        check: "M5 12l4 4 10 -10",
        lock: "M7 10h10a2 2 0 0 1 2 2v7a2 2 0 0 1 -2 2H7a2 2 0 0 1 -2 -2v-7a2 2 0 0 1 2 -2Z M8 10V7a4 4 0 0 1 8 0v3 M12 14v3",
        eye: "M2 12s3.6 -6 10 -6 10 6 10 6 -3.6 6 -10 6 -10 -6 -10 -6Z M15 12a3 3 0 1 1 -6 0 3 3 0 1 1 6 0",
        eyeOff: "M3 3l18 18 M10 6.2c.6 -.1 1.3 -.2 2 -.2 6.4 0 10 6 10 6s-1 1.7 -3 3.3 M6.2 7.9C3.5 9.6 2 12 2 12s3.6 6 10 6c1.4 0 2.7 -.3 3.8 -.8",
        arrow: "M4 12h15 M13 6l6 6 -6 6",
        chevron: "M6 9l6 6 6 -6",
        display: "M4 4h16a1 1 0 0 1 1 1v11a1 1 0 0 1 -1 1H4a1 1 0 0 1 -1 -1V5a1 1 0 0 1 1 -1Z M12 17v4 M8 21h8",
        power: "M12 3v9 M6 5.8a8.5 8.5 0 1 0 12 0",
        reboot: "M20.5 5v5.5H15 M20.5 10.5A8.5 8.5 0 1 0 20 16",
        suspend: "M20.5 15.6A8.7 8.7 0 0 1 8.4 3.5a9 9 0 1 0 12.1 12.1Z",
        settings: "M4 7h16 M4 17h16 M9 4v6 M15 14v6",
        keyboard: "M4 6h16a1 1 0 0 1 1 1v10a1 1 0 0 1 -1 1H4a1 1 0 0 1 -1 -1V7a1 1 0 0 1 1 -1Z M7 10h.1 M12 10h.1 M17 10h.1 M7 14h.1 M11 14h6",
        user: "M16 8a4 4 0 1 1 -8 0 4 4 0 1 1 8 0Z M5 21v-2a7 7 0 0 1 14 0v2"
    })

    Shape {
        anchors.centerIn: parent
        width: 24
        height: 24
        scale: Math.min(icon.width, icon.height) / width
        preferredRendererType: Shape.CurveRenderer

        ShapePath {
            fillColor: "transparent"
            strokeColor: icon.color
            strokeWidth: 1.5
            capStyle: ShapePath.RoundCap
            joinStyle: ShapePath.RoundJoin
            PathSvg { path: icon.paths[icon.name] || "" }
        }
    }
}
