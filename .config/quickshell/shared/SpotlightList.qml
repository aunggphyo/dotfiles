import QtQuick
import QtQuick.Layouts

ListView {
    required property var theme
    required property int heightLimit
    property int rowHeight: theme.spotlight?.itemHeight ?? 0
    readonly property int inset: theme.spotlight?.listPadding ?? 0
    readonly property int visibleRows: Math.min(theme.spotlight?.maxListRows ?? 1, Math.max(1, count))
    Layout.fillWidth: true
    Layout.preferredHeight: Math.max(0, Math.min(heightLimit - 2 * inset, visibleRows * (rowHeight + spacing) - spacing))
    Layout.margins: inset
    spacing: theme.spotlight?.itemSpacing ?? 0
    clip: true
    reuseItems: true
    currentIndex: -1
    keyNavigationEnabled: false
    boundsBehavior: Flickable.StopAtBounds
}
