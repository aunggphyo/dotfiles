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
    implicitHeight: 46
    font.pixelSize: 14
    leftPadding: glyph ? 38 : rightPadding
    rightPadding: count > 1 ? 31 : 12
    popup.modal: true
    popup.padding: 4
    popup.margins: 10
    popup.implicitHeight: Math.min(count * 40 + 8, 208)
    popup.background: Rectangle {
        radius: 11
        color: EclipseColors.popup
        border.width: 1
        border.color: EclipseColors.outline
    }

    delegate: ItemDelegate {
        id: option

        required property int index
        width: ListView.view.width
        height: 40
        highlighted: control.highlightedIndex === index
        hoverEnabled: true
        text: control.textAt(index)
        Accessible.name: text

        contentItem: Text {
            text: option.text
            textFormat: Text.PlainText
            elide: Text.ElideRight
            verticalAlignment: Text.AlignVCenter
            font: control.font
            color: EclipseColors.text
        }

        background: Rectangle {
            radius: 7
            color: option.highlighted || option.hovered ? EclipseColors.highlight : "transparent"
        }
    }

    background: GlassSurface {
        visible: !control.bare || control.visualFocus || control.hovered
        wallpaper: control.wallpaper
        sampleOrigin: control.sampleOrigin
        highlighted: control.visualFocus || control.popup.visible
    }

    indicator: Icon {
        visible: control.count > 1
        anchors.right: control.right
        anchors.rightMargin: 12
        anchors.verticalCenter: control.verticalCenter
        width: 14
        height: 14
        name: "chevron"
    }

    contentItem: Item {
        Icon {
            visible: control.glyph !== ""
            x: 13 - control.leftPadding
            anchors.verticalCenter: parent.verticalCenter
            name: control.glyph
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
