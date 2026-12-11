pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts

TextField {
    id: input
    required property var theme
    readonly property var metrics: theme.spotlight || ({})
    Layout.fillWidth: true
    Layout.minimumHeight: 0
    Layout.alignment: Qt.AlignVCenter
    focus: true
    placeholderTextColor: theme.muted || "transparent"
    color: theme.text || "transparent"
    selectionColor: theme.accent || "transparent"
    selectedTextColor: theme.surface || "transparent"
    font.family: theme.fontFamily || ""
    font.weight: Font.Normal
    font.pixelSize: metrics.searchFontSize || 0
    padding: 0
    // Keep other menus' font choices while matching the launcher's text baseline.
    topPadding: referenceMetrics.ascent - inputMetrics.ascent
    implicitHeight: Math.ceil(referenceMetrics.height)
    leftInset: 0
    rightInset: 0
    topInset: 0
    bottomInset: 0
    background: null
    verticalAlignment: TextInput.AlignTop
    FontMetrics { id: inputMetrics; font: input.font }
    FontMetrics {
        id: referenceMetrics
        font.family: input.font.family
        font.weight: input.font.weight
        font.pixelSize: input.metrics.searchFontSize || 0
    }
}
