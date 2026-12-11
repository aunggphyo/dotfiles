import QtQuick
import QtQuick.Controls.Basic

Button {
    id: button

    required property string glyph
    property url iconSource
    property int iconSize: 18
    implicitWidth: 36
    implicitHeight: 36
    padding: 0
    hoverEnabled: true
    Accessible.name: text
    activeFocusOnTab: true

    Keys.onReturnPressed: button.click()
    Keys.onEnterPressed: button.click()

    background: Rectangle {
        radius: Radius.sm
        color: button.down ? "#24929aa6"
            : button.hovered || button.visualFocus ? "#14929aa6" : "transparent"
        Behavior on color { ColorAnimation { duration: 120 } }
    }

    contentItem: Item {
        opacity: !button.enabled ? 0.38 : button.down ? 0.65 : 1

        Icon {
            anchors.centerIn: parent
            name: button.glyph
            color: EclipseColors.text
            visible: button.iconSource.toString() === ""
            width: button.iconSize
            height: button.iconSize
        }

        Image {
            anchors.centerIn: parent
            visible: button.iconSource.toString() !== ""
            source: button.iconSource
            sourceSize.width: button.iconSize * 2
            sourceSize.height: button.iconSize * 2
            width: button.iconSize
            height: button.iconSize
        }
    }

    ToolTip.visible: hovered && enabled
    ToolTip.delay: 650
    ToolTip.text: text

    Binding {
        target: button.ToolTip.toolTip?.background ?? null
        property: "radius"
        value: Radius.sm
        when: !!button.ToolTip.toolTip?.background
    }
}
