pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Controls.Basic
import "motion" as Motion

AbstractButton {
    id: control
    required property var theme
    property bool value: false
    property var pendingValue: null
    readonly property bool displayed: pendingValue ?? value
    signal requested(bool enabled)

    hoverEnabled: true
    focusPolicy: Qt.StrongFocus
    implicitWidth: Math.max(32, contentItem.implicitWidth)
    implicitHeight: Math.max(16, contentItem.implicitHeight)
    opacity: enabled ? 1 : 0.4
    Accessible.role: Accessible.CheckBox
    Accessible.name: text
    Accessible.checkable: true
    Accessible.checked: displayed
    // The backend owns checked state. Keep the binding through keyboard and
    // pointer activation, and show the proposed value while a request is in flight.
    onClicked: if (pendingValue === null) requested(!value)
    Keys.onReturnPressed: event => {
        if (enabled && pendingValue === null) requested(!value);
        event.accepted = true;
    }

    contentItem: Item {
        implicitWidth: control.text ? label.implicitWidth + 44 : 32
        implicitHeight: Math.max(16, label.implicitHeight)

        Text {
            id: label
            anchors.left: parent.left
            anchors.right: track.left
            anchors.rightMargin: 12
            anchors.verticalCenter: parent.verticalCenter
            text: control.text
            textFormat: Text.PlainText
            elide: Text.ElideRight
            color: control.theme.text ?? "transparent"
            font.family: control.theme.fontFamily ?? Qt.application.font.family
            font.pixelSize: 13
            font.weight: Font.Medium
        }

        Rectangle {
            id: track
            anchors.right: parent.right
            anchors.verticalCenter: parent.verticalCenter
            width: 32
            height: 16
            radius: 4
            color: control.displayed ? "#8e9bae" : (control.theme.hover ?? "#252527")
            Behavior on color { ColorAnimation { duration: Motion.PopupMotion.duration("active") } }

            Rectangle {
                anchors.fill: parent
                radius: parent.radius
                color: control.theme.hoverBorder ?? "#38383a"
                opacity: control.hovered && !control.displayed ? 1 : 0
                Behavior on opacity { NumberAnimation { duration: Motion.PopupMotion.duration("hover") } }
            }
            Rectangle {
                anchors.centerIn: parent
                width: parent.width + 4
                height: parent.height + 4
                radius: 5
                color: "transparent"
                border.width: control.theme.outline ?? 1
                border.color: control.theme.activeBorder ?? control.theme.border
                visible: control.visualFocus
            }
            Rectangle {
                anchors.verticalCenter: parent.verticalCenter
                x: control.displayed ? parent.width - width - 2 : 2
                width: 12
                height: 12
                radius: 3
                color: control.displayed ? (control.theme.hoverText ?? "#f0f0f2")
                    : (control.theme.muted ?? "#98989d")
                Behavior on x {
                    NumberAnimation { duration: Motion.PopupMotion.duration("active"); easing.type: Motion.PopupMotion.standardEasing }
                }
            }
        }
    }
}
