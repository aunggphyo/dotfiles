pragma ComponentBehavior: Bound
import QtQuick

Item {
    id: clock

    property string fontFamily
    property real scaleFactor: 1
    property date now: new Date()
    width: 680 * scaleFactor
    height: 188 * scaleFactor

    Timer {
        interval: 1000
        repeat: true
        running: true
        onTriggered: clock.now = new Date()
    }

    Text {
        anchors.horizontalCenter: parent.horizontalCenter
        height: 140 * clock.scaleFactor
        verticalAlignment: Text.AlignVCenter
        text: Qt.formatTime(clock.now, "hh:mm:ss AP")
        color: EclipseColors.text
        font.family: clock.fontFamily
        font.weight: Font.Medium
        font.pixelSize: Math.round(115 * clock.scaleFactor)
    }

    Text {
        id: dateLabel
        anchors.horizontalCenter: parent.horizontalCenter
        y: 160 * clock.scaleFactor
        height: 20 * clock.scaleFactor
        verticalAlignment: Text.AlignVCenter
        text: Qt.formatDate(clock.now, "ddd, dd MMM yyyy").toUpperCase()
        color: EclipseColors.accent
        font.family: clock.fontFamily
        font.weight: Font.DemiBold
        font.pixelSize: Math.round(15 * clock.scaleFactor)
        font.letterSpacing: 2.5 * clock.scaleFactor
    }

    Repeater {
        model: [-185, 185]

        Rectangle {
            required property int modelData
            x: clock.width / 2 + (modelData - 22) * clock.scaleFactor
            y: dateLabel.y + dateLabel.height / 2
            width: 44 * clock.scaleFactor
            height: 1
            color: "#80929aa6"
        }
    }
}
