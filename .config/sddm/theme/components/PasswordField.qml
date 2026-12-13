import QtQuick
import QtQuick.Controls.Basic

FocusScope {
    id: field

    property string fontFamily
    property alias text: input.text
    readonly property alias editor: input
    property Item wallpaper
    property point sampleOrigin
    property bool busy: false
    property bool canSubmit: true
    signal submitted()

    implicitHeight: 48

    function reset() {
        input.clear();
        reveal.checked = false;
    }

    function focusInput() {
        input.forceActiveFocus();
    }

    GlassSurface {
        anchors.fill: parent
        wallpaper: field.wallpaper
        sampleOrigin: field.sampleOrigin
        highlighted: input.activeFocus
    }

    Icon {
        anchors.left: parent.left
        anchors.leftMargin: 15
        anchors.verticalCenter: parent.verticalCenter
        name: "lock"
    }

    TextField {
        id: input
        cursorDelegate: Item { width: 1; opacity: 0 }
        anchors.left: parent.left
        anchors.leftMargin: 44
        anchors.right: reveal.left
        anchors.rightMargin: 4
        horizontalAlignment: Text.AlignHCenter
        anchors.verticalCenter: parent.verticalCenter
        height: parent.height - 2
        focus: true
        activeFocusOnTab: true
        readOnly: field.busy
        echoMode: reveal.checked ? TextInput.Normal : TextInput.Password
        inputMethodHints: Qt.ImhSensitiveData | Qt.ImhHiddenText
            | Qt.ImhNoPredictiveText | Qt.ImhNoAutoUppercase
        placeholderText: field.busy ? qsTr("Signing in…") : qsTr("Password")
        Accessible.name: qsTr("Password")
        color: EclipseColors.text
        placeholderTextColor: EclipseColors.muted
        selectionColor: EclipseColors.accent
        selectedTextColor: "#101b28"
        font.family: field.fontFamily
        font.pixelSize: 15
        font.weight: Font.Normal
        padding: 0
        background: null
        onAccepted: field.submitted()
    }

    IconButton {
        id: reveal
        width: 30
        height: 30
        iconSize: 16
        anchors.right: submit.left
        anchors.rightMargin: 0
        anchors.verticalCenter: parent.verticalCenter
        checkable: true
        enabled: !field.busy
        glyph: checked ? "eyeOff" : "eye"
        text: checked ? qsTr("Hide password") : qsTr("Show password")
    }

    IconButton {
        id: submit
        width: 30
        height: 30
        iconSize: 16
        anchors.right: parent.right
        anchors.rightMargin: 8
        anchors.verticalCenter: parent.verticalCenter
        enabled: field.canSubmit && !field.busy
        glyph: "arrow"
        text: qsTr("Sign in")
        onClicked: field.submitted()
    }
}
