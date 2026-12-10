import QtQuick

Item {
    id: avatar

    readonly property url source: Qt.resolvedUrl("../assets/avatar.png")

    Canvas {
        id: portrait

        anchors.fill: parent
        anchors.margins: 4
        onWidthChanged: requestPaint()
        onHeightChanged: requestPaint()
        onImageLoaded: requestPaint()
        Component.onCompleted: loadImage(avatar.source)

        onPaint: {
            const context = getContext("2d");
            context.clearRect(0, 0, width, height);
            if (!isImageLoaded(avatar.source))
                return;

            context.save();
            context.beginPath();
            context.arc(width / 2, height / 2, Math.min(width, height) / 2, 0, Math.PI * 2);
            context.clip();
            context.drawImage(avatar.source, 0, 0, width, height);
            context.restore();
        }
    }

    Rectangle {
        anchors.fill: parent
        radius: width / 2
        color: "transparent"
        border.color: "#b581b4ee"
        border.width: 1
    }
}
