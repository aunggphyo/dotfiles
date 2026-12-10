import QtQuick

Row {
    id: bar

    required property var greeter
    spacing: 0

    IconButton {
        width: 64
        height: 40
        iconSize: 24
        iconSource: "../assets/power.svg"
        glyph: "power"
        text: qsTr("Shutdown")
        enabled: bar.greeter.canPowerOff
        onClicked: bar.greeter.powerOff()
    }

    Item {
        width: 16
        height: 40

        Rectangle {
            anchors.centerIn: parent
            width: 1
            height: 18
            color: "#60929aa6"
        }
    }

    IconButton {
        width: 64
        height: 40
        iconSize: 24
        iconSource: "../assets/restart.svg"
        glyph: "reboot"
        text: qsTr("Reboot")
        enabled: bar.greeter.canReboot
        onClicked: bar.greeter.reboot()
    }

    Item {
        width: 16
        height: 40

        Rectangle {
            anchors.centerIn: parent
            width: 1
            height: 18
            color: "#60929aa6"
        }
    }

    IconButton {
        width: 64
        height: 40
        iconSize: 24
        iconSource: "../assets/suspend.svg"
        glyph: "suspend"
        text: qsTr("Suspend")
        enabled: bar.greeter.canSuspend
        onClicked: bar.greeter.suspend()
    }
}
