pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts

Item {
    id: footer
    required property var theme
    property var shortcuts: [
        { keys: ["↑", "↓"], label: "Navigate" },
        { keys: ["Esc"], label: "Close" }
    ]
    property string description: ""
    default property alias actions: actionArea.data
    readonly property var metrics: theme.spotlight || ({})
    Layout.fillWidth: true
    Layout.minimumHeight: implicitHeight
    Layout.maximumHeight: implicitHeight
    implicitHeight: metrics.footerHeight ?? 0

    component FooterText: Text {
        color: footer.theme.muted ?? "transparent"
        font.family: footer.theme.fontFamily ?? Qt.application.font.family
        font.weight: Font.Normal
        renderType: Text.NativeRendering
        font.pixelSize: footer.metrics.footerFontSize ?? 1
        elide: Text.ElideRight
    }

    RowLayout {
        anchors.fill: parent
        anchors.leftMargin: footer.metrics.footerInset ?? 0
        anchors.rightMargin: anchors.leftMargin
        spacing: footer.metrics.shortcutSpacing ?? 0

        Repeater {
            model: footer.shortcuts
            delegate: RowLayout {
                id: group
                required property var modelData
                spacing: footer.metrics.keyGroupSpacing ?? 0

                Repeater {
                    model: group.modelData.keys
                    delegate: SpotlightKeycap {
                        required property string modelData
                        theme: footer.theme
                        label: modelData
                    }
                }

                FooterText { text: group.modelData.label }
            }
        }

        FooterText {
            Layout.fillWidth: true
            Layout.minimumWidth: 0
            text: footer.description
        }

        RowLayout {
            id: actionArea
            spacing: footer.metrics.shortcutSpacing ?? 0
        }
    }
}
