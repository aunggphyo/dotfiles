import QtQuick

Rectangle {
    id: cap
    required property var theme
    required property string label
    readonly property var metrics: theme.spotlight || ({})
    implicitHeight: metrics.keycapHeight ?? 0
    implicitWidth: Math.max(implicitHeight, key.implicitWidth + 2 * (metrics.keycapPaddingX ?? 0))
    radius: metrics.keycapRadius ?? 0
    color: theme.hover ?? "transparent"
    border.width: metrics.separatorThickness ?? 0
    border.color: theme.border ?? "transparent"

    Text {
        id: key
        anchors.centerIn: parent
        text: cap.label
        color: cap.theme.muted ?? "transparent"
        font.family: cap.theme.fontFamily ?? Qt.application.font.family
        font.weight: Font.Normal
        renderType: Text.NativeRendering
        font.pixelSize: cap.metrics.footerFontSize ?? 1
    }
}
