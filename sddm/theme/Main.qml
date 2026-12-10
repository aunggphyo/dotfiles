import QtQuick
import QtQuick.Controls.Basic
import "Components"

Item {
    id: root

    // SDDM creates and sizes a separate greeter view for each display.
    property var greeter: sddm
    property var users: userModel
    property var sessions: sessionModel
    property var keyboardState: keyboard
    property string fontFamily: config.FontFamily || "sans-serif"
    property bool authenticating: false
    property bool virtualKeyboardAvailable: false
    property bool virtualKeyboardRequested: false
    readonly property bool showVirtualKeyboard: virtualKeyboardRequested && Qt.inputMethod.visible
    readonly property real loginAreaHeight: showVirtualKeyboard ? height * 0.55 : height
    property bool loginFailed: false
    property string message: ""
    readonly property bool namedUserRequired: accounts.count === 0
    readonly property string username: namedUserRequired ? manualUser.text.trim() : accounts.currentText
    readonly property bool ready: username.length > 0 && session.currentIndex >= 0
        && session.currentIndex < session.count
    readonly property real uiScale: Math.max(0.68, Math.min(1.25, height / 900, width / 680))
    readonly property int margin: Math.round(34 * uiScale)

    function startLogin() {
        if (!ready || authenticating)
            return;

        Qt.inputMethod.hide();
        message = "";
        loginFailed = false;
        authenticating = true;
        greeter.login(username, password.text, session.currentIndex);
        password.reset();
    }

    Connections {
        target: root.greeter

        function onLoginFailed() {
            if (!root.authenticating)
                return;

            root.authenticating = false;
            root.loginFailed = true;
            root.message = qsTr("Sign-in failed. Check your username and password.");
            password.focusInput();
        }

        function onInformationMessage(text) {
            if (root.authenticating)
                root.message = text;
        }
    }

    Connections {
        target: Qt.inputMethod

        function onVisibleChanged() {
            if (Qt.inputMethod.visible) {
                root.virtualKeyboardAvailable = true;
                // The X11 Qt Virtual Keyboard can open automatically on focus.
                if (!root.virtualKeyboardRequested)
                    Qt.inputMethod.hide();
            } else {
                root.virtualKeyboardRequested = false;
            }
        }
    }

    Rectangle {
        anchors.fill: parent
        color: "#080d13"
    }

    Image {
        id: backgroundImage
        anchors.fill: parent
        source: Qt.resolvedUrl(config.Background || "assets/background.png")
        fillMode: Image.PreserveAspectCrop
    }

    Row {
        anchors.top: parent.top
        anchors.left: parent.left
        anchors.margins: root.margin
        spacing: 10

        Image {
            width: Math.round(30 * root.uiScale)
            height: width
            sourceSize.width: 64
            source: "assets/archlinux.svg"
        }

        Text {
            anchors.verticalCenter: parent.verticalCenter
            text: "Arch Linux"
            color: EclipseColors.text
            font.family: root.fontFamily
            font.pixelSize: Math.round(16 * root.uiScale)
            font.weight: Font.Medium
            font.letterSpacing: 0.5
        }
    }

    Clock {
        anchors.top: parent.top
        anchors.right: parent.right
        anchors.margins: root.margin
        fontFamily: root.fontFamily
        scaleFactor: root.uiScale
    }

    Column {
        id: login

        width: Math.min(Math.round(350 * Math.max(0.87, root.uiScale)), root.width - 36)
        x: Math.round((root.width - width) / 2)
        y: Math.round(Math.max(0, Math.min(root.loginAreaHeight - height - 8,
                                        (root.loginAreaHeight - height) / 2 + root.height * 0.015)))
        spacing: Math.round(10 * root.uiScale)

        UserAvatar {
            anchors.horizontalCenter: parent.horizontalCenter
            width: Math.round(88 * root.uiScale)
            height: width
        }

        Selector {
            id: accounts

            width: parent.width
            height: Math.round(42 * Math.max(0.82, root.uiScale))
            visible: !root.namedUserRequired
            enabled: count > 1 && !root.authenticating
            bare: true
            model: root.users
            textRole: "name"
            currentIndex: count ? Math.max(0, Math.min(root.users.lastIndex, count - 1)) : -1
            font.family: root.fontFamily
            font.pixelSize: Math.round(23 * Math.max(0.85, root.uiScale))
            font.weight: Font.Medium
            Accessible.name: qsTr("User account")
            onActivated: {
                password.reset();
                root.message = "";
                root.loginFailed = false;
                password.focusInput();
            }
        }

        TextField {
            id: manualUser
            width: parent.width
            height: Math.round(42 * Math.max(0.82, root.uiScale))
            visible: root.namedUserRequired
            readOnly: root.authenticating
            activeFocusOnTab: true
            horizontalAlignment: Text.AlignHCenter
            placeholderText: qsTr("Username")
            Accessible.name: placeholderText
            color: EclipseColors.text
            placeholderTextColor: EclipseColors.muted
            font.family: root.fontFamily
            font.pixelSize: 16
            background: GlassSurface { highlighted: manualUser.activeFocus }
            onAccepted: password.focusInput()
        }

        PasswordField {
            id: password
            width: parent.width
            height: Math.round(58 * Math.max(0.88, root.uiScale / 1.2))
            wallpaper: backgroundImage
            sampleOrigin: Qt.point(login.x + x, login.y + y)
            fontFamily: root.fontFamily
            canSubmit: root.ready
            busy: root.authenticating
            onSubmitted: root.startLogin()
            onTextChanged: {
                if (!root.authenticating) {
                    root.message = "";
                    root.loginFailed = false;
                }
            }
        }

        SessionSelector {
            id: session
            width: parent.width
            height: Math.round(45 * Math.max(0.88, root.uiScale))
            wallpaper: backgroundImage
            sampleOrigin: Qt.point(login.x + x, login.y + y)
            enabled: count > 1 && !root.authenticating
            model: root.sessions
            currentIndex: count ? Math.max(0, Math.min(root.sessions.lastIndex, count - 1)) : -1
            font.family: root.fontFamily
        }

        Text {
            width: parent.width
            height: Math.max(22, implicitHeight)
            horizontalAlignment: Text.AlignHCenter
            verticalAlignment: Text.AlignVCenter
            wrapMode: Text.Wrap
            textFormat: Text.PlainText
            text: root.message || (root.keyboardState.capsLock ? qsTr("Caps Lock is on") : "")
            color: root.loginFailed ? EclipseColors.danger : EclipseColors.muted
            font.family: root.fontFamily
            font.pixelSize: 12
        }

        PowerControls {
            anchors.horizontalCenter: parent.horizontalCenter
            greeter: root.greeter
        }
    }

    Row {
        anchors.right: parent.right
        y: root.loginAreaHeight - height - root.margin
        anchors.rightMargin: root.margin
        spacing: 8

        IconButton {
            glyph: "keyboard"
            text: root.showVirtualKeyboard ? qsTr("Hide on-screen keyboard")
                : qsTr("Show on-screen keyboard")
            visible: root.virtualKeyboardAvailable
            enabled: !root.authenticating
            focusPolicy: Qt.TabFocus
            onClicked: {
                if (root.showVirtualKeyboard) {
                    Qt.inputMethod.hide();
                    return;
                }
                root.virtualKeyboardRequested = true;
                if (root.namedUserRequired && !root.username)
                    manualUser.forceActiveFocus();
                else
                    password.focusInput();
                Qt.inputMethod.show();
            }
        }

        Selector {
            width: 110
            height: 38
            visible: count > 1
            glyph: "settings"
            bare: true
            textRole: "shortName"
            model: root.keyboardState.layouts
            currentIndex: root.keyboardState.currentLayout
            font.family: root.fontFamily
            Accessible.name: qsTr("Keyboard layout")
            onActivated: index => root.keyboardState.currentLayout = index
        }
    }

    Component.onCompleted: {
        if (namedUserRequired)
            manualUser.forceActiveFocus();
        else
            password.focusInput();
    }
}
