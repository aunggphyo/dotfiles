pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic

ComboBox {
    id: control

    property string glyph: ""
    property string emptyLabel: ""
    property bool bare: false
    property Item wallpaper
    property point sampleOrigin

    textRole: "name"
    hoverEnabled: true
    activeFocusOnTab: true
    implicitHeight: 48
    font.pixelSize: 14
    font.weight: Font.Medium
    leftPadding: glyph ? 36 : 14
    rightPadding: count > 1 ? 30 : 14

    popup: Popup {
        y: control.height + 8
        width: control.width
        padding: 6
        margins: 12
        modal: true
        implicitHeight: Math.min(contentItem.implicitHeight + 12, 236)
        background: Rectangle {
            radius: Radius.lg
            color: EclipseColors.popup
            border.width: 1
            border.color: EclipseColors.outline
        }
        contentItem: ListView {
            clip: true
            implicitHeight: contentHeight
            model: control.popup.visible ? control.delegateModel : null
            currentIndex: control.highlightedIndex
            spacing: 3
            boundsBehavior: Flickable.StopAtBounds
            ScrollIndicator.vertical: ScrollIndicator {}
        }
    }

    delegate: ItemDelegate {
        id: option
        required property int index
        width: ListView.view.width
        height: 38
        highlighted: control.highlightedIndex === index
        hoverEnabled: true
        text: control.textAt(index)
        Accessible.name: text
        Accessible.selected: index === control.currentIndex
        leftPadding: 12
        rightPadding: 32

        contentItem: Text {
            text: option.text
            textFormat: Text.PlainText
            elide: Text.ElideRight
            verticalAlignment: Text.AlignVCenter
            font: control.font
            color: EclipseColors.text
        }
        Icon {
            anchors.right: parent.right
            anchors.rightMargin: 13
            anchors.verticalCenter: parent.verticalCenter
            name: "check"
            visible: option.index === control.currentIndex
            color: EclipseColors.accent
            width: 16
            height: 16
        }
        background: Rectangle {
            radius: Radius.md
            color: option.highlighted || option.hovered ? EclipseColors.highlight
                : option.index === control.currentIndex ? "#182e3542" : "transparent"
        }
    }

    background: GlassSurface {
        visible: !control.bare || control.visualFocus || control.hovered
        wallpaper: control.wallpaper
        sampleOrigin: control.sampleOrigin
        highlighted: control.visualFocus || control.popup.visible || control.hovered
    }

    indicator: Icon {
        visible: control.count > 1
        anchors.right: control.right
        anchors.rightMargin: 12
        anchors.verticalCenter: control.verticalCenter
        width: 14
        height: 14
        name: "chevron"
        rotation: control.popup.visible ? 180 : 0
        Behavior on rotation { NumberAnimation { duration: 140 } }
    }

    contentItem: Item {
        Icon {
            visible: control.glyph !== ""
            x: 12 - control.leftPadding
            anchors.verticalCenter: parent.verticalCenter
            name: control.glyph
            color: EclipseColors.accent
        }
        Text {
            anchors.fill: parent
            text: control.currentText || control.emptyLabel
            color: control.currentText ? EclipseColors.text : EclipseColors.muted
            font: control.font
            elide: Text.ElideRight
            verticalAlignment: Text.AlignVCenter
            horizontalAlignment: control.bare ? Text.AlignHCenter : Text.AlignLeft
            textFormat: Text.PlainText
        }
    }
}
