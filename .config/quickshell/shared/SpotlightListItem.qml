pragma ComponentBehavior: Bound
import QtQuick
import "motion" as Shared
import QtQuick.Layouts

Rectangle {
    id: row
    required property var theme
    property bool selected: false
    default property alias columns: line.data
    readonly property var metrics: theme.spotlight || ({})
    implicitHeight: Math.max(metrics.itemHeight ?? 0, line.implicitHeight + 2 * (metrics.itemPaddingY ?? 0))
    radius: metrics.itemRadius ?? 0
    color: selected ? (theme.hover ?? "transparent") : "transparent"
    Behavior on color { ColorAnimation { duration: Shared.PopupMotion.duration("selection") } }

    RowLayout {
        id: line
        anchors.fill: parent
        anchors.leftMargin: row.metrics.itemPaddingX ?? 0
        anchors.rightMargin: anchors.leftMargin
        anchors.topMargin: row.metrics.itemPaddingY ?? 0
        anchors.bottomMargin: anchors.topMargin
        spacing: row.metrics.iconGap ?? 0
    }
}
