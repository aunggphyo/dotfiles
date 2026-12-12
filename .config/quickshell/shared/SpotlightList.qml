import QtQuick
import QtQuick.Layouts

ListView {
    required property var theme
    property int rowHeight: theme.spotlight?.itemHeight ?? 0
    property int itemCount: count
    readonly property int inset: theme.spotlight?.listPadding ?? 0
    readonly property int visibleRows: Math.min(theme.spotlight?.maxListRows ?? 1, Math.max(1, itemCount))
    readonly property real naturalHeight: implicitHeight + 2 * inset
    Layout.fillWidth: true
    Layout.fillHeight: true
    Layout.minimumHeight: 0
    Layout.preferredHeight: implicitHeight
    implicitHeight: Math.max(0, visibleRows * (rowHeight + spacing) - spacing)
    Layout.margins: inset
    spacing: theme.spotlight?.itemSpacing ?? 0
    clip: true
    reuseItems: true
    currentIndex: -1
    keyNavigationEnabled: false
    boundsBehavior: Flickable.StopAtBounds
}
