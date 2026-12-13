import QtQuick
import "motion" as Shared

Text {
    required property var theme
    property bool secondary: false
    property bool selected: false
    color: secondary ? (theme.muted ?? "transparent")
        : selected ? (theme.hoverText ?? "transparent") : (theme.text ?? "transparent")
    Behavior on color { ColorAnimation { duration: Shared.PopupMotion.duration("selection"); easing.type: Easing.OutCubic } }
    font.family: theme.fontFamily ?? Qt.application.font.family
    font.weight: selected && !secondary ? Font.Medium : Font.Normal
    renderType: Text.NativeRendering
    font.pixelSize: secondary ? (theme.spotlight?.secondaryFontSize ?? 1) : (theme.spotlight?.primaryFontSize ?? 1)
    textFormat: Text.PlainText
    elide: Text.ElideRight
}
