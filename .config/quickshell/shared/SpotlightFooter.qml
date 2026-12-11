pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts

RowLayout {
    id: footer
    required property var theme
    required property string fontFamily
    property int fontWeight: Font.Normal
    property var shortcuts: [
        { keys: ["↑", "↓"], label: "Navigate", sep: true },
        { keys: ["Esc"], label: "Close", sep: false }
    ]
    property string description: ""
    default property alias actions: actionArea.data
    readonly property var metrics: theme.spotlight || ({})
    Layout.fillWidth: true
    Layout.minimumHeight: metrics.footerContentHeight || metrics.footerMinimumHeight || 0
    Layout.leftMargin: metrics.footerInset || 0
    Layout.rightMargin: metrics.footerInset || 0
    Layout.topMargin: footer.theme.footerPaddingY
    Layout.bottomMargin: footer.theme.footerPaddingY
    spacing: metrics.footerSpacing || 0

    data: [ RowLayout {
        Layout.alignment: Qt.AlignVCenter
        spacing: footer.metrics.shortcutSpacing || 0

        Repeater {
            model: footer.shortcuts
            delegate: RowLayout {
                id: shortcutGroup
                required property var modelData
                spacing: footer.metrics.keyGroupSpacing || 0
                Layout.alignment: Qt.AlignVCenter

                Repeater {
                    model: shortcutGroup.modelData.keys
                    delegate: Rectangle {
                        id: cap
                        required property string modelData
                        implicitWidth: capText.implicitWidth + 2 * footer.metrics.keycapPaddingX
                        implicitHeight: capText.implicitHeight + 2 * footer.metrics.keycapPaddingY
                        radius: footer.theme.badgeRadius
                        color: (footer.theme.hover || "transparent")
                        border.width: 1
                        border.color: (footer.theme.border || "transparent")
                        Layout.alignment: Qt.AlignVCenter

                        Text {
                            id: capText
                            anchors.centerIn: parent
                            text: cap.modelData
                            color: (footer.theme.muted || "transparent")
                            font.family: footer.fontFamily
                            font.weight: footer.fontWeight
                            font.pixelSize: footer.metrics.footerFontSize || 0
                        }
                    }
                }

                Text {
                    text: shortcutGroup.modelData.label
                    color: (footer.theme.muted || "transparent")
                    font.family: footer.fontFamily
                    font.weight: footer.fontWeight
                    font.pixelSize: footer.metrics.footerFontSize || 0
                    Layout.alignment: Qt.AlignVCenter
                }

                Text {
                    visible: shortcutGroup.modelData.sep
                    text: "·"
                    color: (footer.theme.muted || "transparent")
                    font.family: footer.fontFamily
                    font.weight: footer.fontWeight
                    font.pixelSize: footer.metrics.footerFontSize || 0
                    Layout.leftMargin: footer.metrics.separatorMargin || 0
                    Layout.rightMargin: footer.metrics.separatorMargin || 0
                    Layout.alignment: Qt.AlignVCenter
                }
            }
        }

        Text {
            visible: footer.description !== ""
            text: footer.description
            color: footer.theme.muted || "transparent"
            font.family: footer.fontFamily
            font.weight: footer.fontWeight
            font.pixelSize: footer.metrics.footerFontSize || 0
            Layout.alignment: Qt.AlignVCenter
        }
    },
    Item { Layout.fillWidth: true },
    RowLayout {
        id: actionArea
        spacing: footer.metrics.footerSpacing || 0
        Layout.alignment: Qt.AlignVCenter
    } ]
}
