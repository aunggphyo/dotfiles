import QtQuick

Column {
    id: clock

    property string fontFamily
    property real scaleFactor: 1
    property date now: new Date()
    spacing: 4

    Timer {
        interval: 1000
        repeat: true
        running: true
        onTriggered: clock.now = new Date()
    }

    Text {
        anchors.right: parent.right
        text: Qt.formatTime(clock.now, "HH:mm")
        color: EclipseColors.text
        font.family: clock.fontFamily
        font.weight: Font.Light
        font.pixelSize: Math.round(62 * clock.scaleFactor)
        font.letterSpacing: -2
    }

    Text {
        anchors.right: parent.right
        text: Qt.formatDate(clock.now, qsTr("dddd, MMMM d"))
        color: EclipseColors.muted
        font.family: clock.fontFamily
        font.pixelSize: Math.round(14 * clock.scaleFactor)
        font.letterSpacing: 0.4
    }
}
