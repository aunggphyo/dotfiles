pragma ComponentBehavior: Bound
import QtQuick

Item {
    id: diagram
    required property var screens
    required property color ink
    required property int strokeWidth

    readonly property real leftmost: Math.min(...screens.map(screen => screen[0]))
    readonly property real topmost: Math.min(...screens.map(screen => screen[1]))
    readonly property real spanX: Math.max(...screens.map(screen => screen[0] + screen[2])) - leftmost
    readonly property real spanY: Math.max(...screens.map(screen => screen[1] + screen[3])) - topmost
    readonly property real ratio: screens.length ? Math.min(
        (width - 2 * strokeWidth) / spanX, (height - 2 * strokeWidth) / spanY) : 0

    Repeater {
        model: diagram.screens
        Rectangle {
            required property var modelData
            x: (diagram.width - diagram.spanX * diagram.ratio) / 2
                + (modelData[0] - diagram.leftmost) * diagram.ratio
            y: (diagram.height - diagram.spanY * diagram.ratio) / 2
                + (modelData[1] - diagram.topmost) * diagram.ratio
            width: Math.max(2 * diagram.strokeWidth, modelData[2] * diagram.ratio - diagram.strokeWidth)
            height: Math.max(2 * diagram.strokeWidth, modelData[3] * diagram.ratio - diagram.strokeWidth)
            radius: diagram.strokeWidth
            color: "transparent"
            border.width: diagram.strokeWidth
            border.color: diagram.ink
            antialiasing: true
        }
    }
}
