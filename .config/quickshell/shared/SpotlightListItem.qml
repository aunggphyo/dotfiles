pragma ComponentBehavior: Bound
import QtQuick
import "motion" as Shared
import QtQuick.Layouts

Rectangle {
    id: row
    required property var theme
    property bool selected: false
    property bool hovered: false
    property string feedbackDuration: "selection"
    property int feedbackEasing: Easing.OutCubic
    default property alias columns: line.data
    readonly property var metrics: theme.spotlight || ({})
    implicitHeight: Math.max(metrics.itemHeight ?? 0, line.implicitHeight + 2 * (metrics.itemPaddingY ?? 0))
    radius: metrics.itemRadius ?? 0
    color: selected || hovered ? (theme.hover ?? "transparent") : "transparent"
    Behavior on color {
        ColorAnimation {
            duration: Shared.PopupMotion.duration(row.feedbackDuration)
            easing.type: row.feedbackEasing
        }
    }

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
