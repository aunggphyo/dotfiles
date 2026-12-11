pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts

Button {
    id: action
    required property var theme
    required property string fontFamily
    property int fontWeight: Font.Normal
    readonly property var metrics: theme.spotlight || ({})
    property bool showEnter: true
    property string shortcut: "↵"
    text: "Open"
    focusPolicy: Qt.NoFocus
    padding: 0
    leftPadding: metrics.actionPaddingLeft || 0
    rightPadding: metrics.actionPaddingRight || 0
    topPadding: metrics.actionPaddingY || 0
    bottomPadding: metrics.actionPaddingY || 0
    topInset: 0
    bottomInset: 0
    leftInset: 0
    rightInset: 0
    Layout.minimumHeight: 0
    Layout.alignment: Qt.AlignVCenter
    contentItem: RowLayout {
        spacing: action.metrics.shortcutSpacing || 0
        Text {
            text: action.text
            font.family: action.fontFamily
            font.weight: action.fontWeight
            font.pixelSize: action.metrics.footerFontSize || 0
            color: action.hovered ? (action.theme.hoverText || "transparent") : (action.enabled ? (action.theme.text || "transparent") : (action.theme.muted || "transparent"))
            verticalAlignment: Text.AlignVCenter
        }
        Rectangle {
            visible: action.showEnter
            implicitWidth: enterCapText.implicitWidth + 2 * action.metrics.keycapPaddingX
            implicitHeight: enterCapText.implicitHeight + 2 * action.metrics.keycapPaddingY
            radius: action.theme.badgeRadius
            color: (action.theme.hover || "transparent")
            border.width: 1
            border.color: action.hovered || action.enabled ? (action.theme.hoverBorder || "transparent") : (action.theme.border || "transparent")
            Text {
                id: enterCapText
                anchors.centerIn: parent
                text: action.shortcut
                color: action.hovered ? (action.theme.hoverText || "transparent") : (action.enabled ? (action.theme.text || "transparent") : (action.theme.muted || "transparent"))
                font.family: action.fontFamily
                font.weight: action.fontWeight
                font.pixelSize: action.metrics.footerFontSize || 0
            }
        }
    }
    background: Rectangle {
        color: action.hovered ? (action.theme.hover || "transparent") : "transparent"
        implicitWidth: 0
        implicitHeight: 0
        radius: action.theme.controlRadius
        border.width: action.hovered ? 1 : 0
        border.color: (action.theme.hoverBorder || "transparent")
    }
}
