import QtQuick
import QtQuick.Layouts

Rectangle {
    required property var theme
    Layout.fillWidth: true
    implicitHeight: theme.spotlight?.separatorThickness ?? 0
    color: theme.border ?? "transparent"
}
