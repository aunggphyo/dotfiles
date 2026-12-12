import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts

TextField {
    required property var theme
    Layout.fillWidth: true
    Layout.minimumWidth: 0
    Layout.alignment: Qt.AlignVCenter
    focus: true
    placeholderTextColor: theme.muted ?? "transparent"
    color: theme.text ?? "transparent"
    selectionColor: theme.accent ?? "transparent"
    selectedTextColor: theme.surface ?? "transparent"
    font.family: theme.fontFamily ?? Qt.application.font.family
    font.weight: Font.Normal
    renderType: TextInput.NativeRendering
    font.pixelSize: theme.spotlight?.searchFontSize ?? 1
    padding: 0
    background: null
    verticalAlignment: TextInput.AlignVCenter
}
