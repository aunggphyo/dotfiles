pragma ComponentBehavior: Bound
import QtQuick
import Quickshell.Widgets

Item {
    id: tile
    required property var theme
    required property url thumbnail
    required property string name
    property bool selected: false
    readonly property var metrics: theme.spotlight || ({})
    readonly property int captionHeight: Math.ceil(caption.implicitHeight)
    readonly property int captionGap: metrics.itemPaddingY ?? 0

    ClippingRectangle {
        id: frame
        width: parent.width
        height: parent.height - tile.captionHeight - tile.captionGap
        radius: tile.metrics.itemRadius ?? 0
        clip: true
        color: "transparent"

        Image {
            anchors.fill: parent
            anchors.margins: tile.metrics.separatorThickness ?? 0
            fillMode: Image.PreserveAspectFit
            asynchronous: true
            source: tile.thumbnail
            sourceSize: Qt.size(width, height)
        }

        Rectangle {
            anchors.fill: parent
            radius: frame.radius
            color: "transparent"
            border.width: tile.selected ? (tile.metrics.separatorThickness ?? 0) : 0
            border.color: tile.theme.accent ?? "transparent"
        }
    }

    SpotlightLabel {
        id: caption
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.bottom: parent.bottom
        theme: tile.theme
        selected: tile.selected
        text: tile.name
        font.pixelSize: tile.metrics.wallpaperFontSize ?? 1
        horizontalAlignment: Text.AlignHCenter
    }
}
