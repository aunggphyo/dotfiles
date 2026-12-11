pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts

// Extracted from the Application Launcher; supplied children retain their inputs
// and keyboard handlers. LucideIcon keeps the launcher's original font-metric slot.
RowLayout {
    id: chrome
    required property var theme
    required property string fontFamily
    property int fontWeight: Font.Normal
    property bool searchVisible: true
    readonly property var metrics: theme.spotlight || ({})
    Layout.fillWidth: true
    Layout.minimumHeight: metrics.headerMinimumHeight || 0
    Layout.leftMargin: metrics.headerInset || 0
    Layout.rightMargin: metrics.headerInset || 0
    Layout.topMargin: theme.searchPaddingY || 0
    Layout.bottomMargin: theme.searchPaddingY || 0
    spacing: theme.iconGap || metrics.searchIconGap || 0
    LucideIcon {
        objectName: "spotlight-search-icon"
        implicitWidth: chrome.metrics.searchIconSlotWidth || 0
        visible: chrome.searchVisible
        Layout.alignment: Qt.AlignVCenter
        verticalAlignment: Text.AlignVCenter
        text: "search"
        color: chrome.theme.muted || "transparent"
        font.family: chrome.fontFamily
        font.weight: chrome.fontWeight
        font.pixelSize: chrome.metrics.searchIconSize || 0
    }
}
