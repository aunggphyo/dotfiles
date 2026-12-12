pragma ComponentBehavior: Bound
import QtQuick
import "motion" as Shared
import QtQuick.Controls.Basic
import QtQuick.Layouts

Button {
    id: action
    required property var theme
    readonly property var metrics: theme.spotlight || ({})
    property bool showEnter: true
    property string shortcut: "↵"
    focusPolicy: Qt.NoFocus
    padding: 0
    horizontalPadding: 0
    background: null

    contentItem: RowLayout {
        spacing: action.metrics.keyGroupSpacing ?? 0
        Text {
            text: action.text
            font.family: action.theme.fontFamily ?? Qt.application.font.family
            font.weight: Font.Normal
            renderType: Text.NativeRendering
            font.pixelSize: action.metrics.footerFontSize ?? 1
            color: !action.enabled ? (action.theme.muted ?? "transparent")
                : action.hovered ? (action.theme.hoverText ?? "transparent") : (action.theme.text ?? "transparent")
            Behavior on color { enabled: !action.down; ColorAnimation { duration: Shared.PopupMotion.duration("hover") } }
        }
        SpotlightKeycap {
            visible: action.showEnter
            theme: action.theme
            label: action.shortcut
        }
    }
}
