pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts

Item {
    id: header
    required property var theme
    property bool searchVisible: true
    default property alias controls: row.data
    readonly property var metrics: theme.spotlight || ({})
    implicitHeight: metrics.headerHeight ?? 0
    Layout.fillWidth: true
    Layout.minimumHeight: implicitHeight
    Layout.maximumHeight: implicitHeight

    RowLayout {
        id: row
        anchors.fill: parent
        anchors.leftMargin: header.metrics.headerInset ?? 0
        anchors.rightMargin: anchors.leftMargin
        spacing: header.metrics.iconGap ?? 0

        data: [ SpotlightIcon {
            objectName: "spotlight-search-icon"
            visible: header.searchVisible
            Layout.preferredWidth: font.pixelSize
            Layout.preferredHeight: font.pixelSize
            text: "search"
            color: header.theme.muted ?? "transparent"
            font.pixelSize: header.metrics.searchIconSize ?? 1
        } ]
    }
}
