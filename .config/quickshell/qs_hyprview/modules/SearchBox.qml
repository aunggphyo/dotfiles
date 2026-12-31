import QtQuick
import Quickshell

Rectangle {
    id: searchBar
    width: Math.min(parent.width * 0.6, 480)
    height: 40
    radius: m3.popup.rowRadius ?? 0
    color: m3.popup.surface ?? "transparent"
    border.width: m3.popup.outline ?? 1
    border.color: m3.popup.border ?? "transparent"
    anchors.horizontalCenter: parent.horizontalCenter

    property var onTextChanged: null

    function reset() {
      searchInput.text = ""
    }

    function focusInput() {
        searchInput.forceActiveFocus(Qt.ActiveWindowFocusReason)
    }

    function releaseInputFocus() {
        searchInput.focus = false
    }

    TextInput {
        id: searchInput
        anchors.fill: parent
        anchors.leftMargin: 16
        anchors.rightMargin: 16
        verticalAlignment: TextInput.AlignVCenter
        color: m3.popup.text ?? "transparent"
        font.pixelSize: 16
        activeFocusOnTab: false
        selectByMouse: true
        focus: false

        onTextChanged: {
            searchBar.onTextChanged(text)
        }

        Text {
            anchors.fill: parent
            verticalAlignment: Text.AlignVCenter
            color: m3.popup.muted ?? "transparent"
            font.pixelSize: 14
            text: "Type to filter windows..."
            visible: !searchInput.text || searchInput.text.length === 0
        }
    }
}
