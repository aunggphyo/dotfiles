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
    property bool virtualKeyboardRequested: false
    readonly property bool showVirtualKeyboard: virtualKeyboardRequested
    readonly property real loginAreaHeight: showVirtualKeyboard ? height - screenKeyboard.height - 2 * margin : height
    property bool loginFailed: false
    property string message: ""
    readonly property bool namedUserRequired: accounts.count === 0
    readonly property string username: namedUserRequired ? manualUser.text.trim() : accounts.currentText
    readonly property bool ready: username.length > 0 && session.currentIndex >= 0
        && session.currentIndex < session.count
    readonly property real uiScale: Math.max(0.5, Math.min(1.5, height / 1080, width / 800))
    readonly property int inputHeight: Math.round(48 * Math.max(0.9, uiScale))
    readonly property int margin: Math.round(34 * uiScale)

    function startLogin() {
        if (!ready || authenticating)
            return;

        virtualKeyboardRequested = false;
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
            // Keep Qt's external panel from covering the compact themed keyboard.
            if (Qt.inputMethod.visible)
                Qt.inputMethod.hide();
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

    Clock {
        visible: !root.showVirtualKeyboard
        anchors.horizontalCenter: parent.horizontalCenter
        y: root.loginAreaHeight / 2 - 345 * root.uiScale
        fontFamily: root.fontFamily
        scaleFactor: root.uiScale
    }

    Column {
        id: login

        width: Math.min(Math.round(420 * Math.max(0.8, root.uiScale)), root.width - 36)
        x: Math.round((root.width - width) / 2)
        y: root.showVirtualKeyboard
            ? Math.max(root.margin, (root.loginAreaHeight - height) / 2 - 24 * root.uiScale)
            : Math.round(root.loginAreaHeight / 2 - 84 * root.uiScale)
        spacing: Math.round((root.showVirtualKeyboard ? 8 : 14) * root.uiScale)

        UserAvatar {
            visible: !root.showVirtualKeyboard
            anchors.horizontalCenter: parent.horizontalCenter
            width: Math.round(88 * root.uiScale)
            height: width
        }

        Selector {
            id: accounts

            width: parent.width
            height: root.inputHeight
            visible: !root.namedUserRequired
            enabled: count > 1 && !root.authenticating
            bare: true
            leftPadding: 30
            rightPadding: 30
            background: null
            model: root.users
            textRole: "name"
            currentIndex: count ? Math.max(0, Math.min(root.users.lastIndex, count - 1)) : -1
            font.family: root.fontFamily
            font.pixelSize: Math.round(18 * Math.max(0.85, root.uiScale))
            font.weight: Font.Light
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
            objectName: "usernameField"
            width: parent.width
            height: root.inputHeight
            visible: root.namedUserRequired
            readOnly: root.authenticating
            activeFocusOnTab: true
            horizontalAlignment: Text.AlignHCenter
            placeholderText: qsTr("Username")
            Accessible.name: placeholderText
            color: EclipseColors.text
            placeholderTextColor: EclipseColors.muted
            font.family: root.fontFamily
            font.pixelSize: 15
            padding: 0
            leftPadding: 14
            rightPadding: 14
            inputMethodHints: Qt.ImhNoPredictiveText | Qt.ImhNoAutoUppercase
            onActiveFocusChanged: if (activeFocus) screenKeyboard.target = manualUser
            background: GlassSurface {
                wallpaper: backgroundImage
                sampleOrigin: Qt.point(login.x + manualUser.x, login.y + manualUser.y)
                highlighted: manualUser.activeFocus
            }
            onAccepted: password.focusInput()
        }

        PasswordField {
            id: password
            objectName: "passwordField"
            width: parent.width
            height: root.inputHeight
            wallpaper: backgroundImage
            sampleOrigin: Qt.point(login.x + x, login.y + y)
            fontFamily: root.fontFamily
            Connections {
                target: password.editor
                function onActiveFocusChanged() {
                    if (password.editor.activeFocus) screenKeyboard.target = password.editor;
                }
            }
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
    }

    PowerControls {
        anchors.horizontalCenter: parent.horizontalCenter
        y: root.loginAreaHeight - (78 + height / 2) * root.uiScale
        scale: root.uiScale
        greeter: root.greeter
    }

    SessionSelector {
        id: session
        objectName: "sessionSelector"
        anchors.left: parent.left
        anchors.leftMargin: root.margin
        y: root.loginAreaHeight - height - root.margin
        width: Math.min(Math.round(240 * root.uiScale), root.width * 0.4)
        height: Math.round(45 * Math.max(0.88, root.uiScale))
        wallpaper: backgroundImage
        sampleOrigin: Qt.point(x, y)
        enabled: count > 1 && !root.authenticating
        model: root.sessions
        currentIndex: count ? Math.max(0, Math.min(root.sessions.lastIndex, count - 1)) : -1
        font.family: root.fontFamily
        popup.y: -popup.height - 8
    }

    Row {
        anchors.right: parent.right
        y: root.loginAreaHeight - height - root.margin
        anchors.rightMargin: root.margin
        spacing: 8

        Selector {
            id: keyboardLayout
            objectName: "keyboardLayoutSelector"
            width: 116
            height: 44
            enabled: count > 0 && !root.authenticating
            glyph: "settings"
            wallpaper: backgroundImage
            sampleOrigin: mapToItem(root, 0, 0)
            textRole: "shortName"
            model: root.keyboardState.layouts
            currentIndex: root.keyboardState.currentLayout
            font.family: root.fontFamily
            Accessible.name: qsTr("Keyboard layout")
            onActivated: index => root.keyboardState.currentLayout = index
            popup.width: 220
            popup.x: width - popup.width
            popup.y: -popup.height - 8
            ToolTip.visible: hovered
            ToolTip.delay: 650
            ToolTip.text: qsTr("Keyboard layout: %1").arg(currentText)
        }

        IconButton {
            objectName: "keyboardToggle"
            width: 48
            height: 44
            glyph: "keyboard"
            text: root.showVirtualKeyboard ? qsTr("Hide on-screen keyboard") : qsTr("Show on-screen keyboard")
            enabled: !root.authenticating
            focusPolicy: Qt.TabFocus
            background: GlassSurface {
                wallpaper: backgroundImage
                sampleOrigin: parent.mapToItem(root, 0, 0)
                highlighted: root.showVirtualKeyboard
            }
            onClicked: {
                root.virtualKeyboardRequested = !root.virtualKeyboardRequested;
                if (root.showVirtualKeyboard) {
                    if (manualUser.activeFocus || (root.namedUserRequired && !root.username)) manualUser.forceActiveFocus();
                    else password.focusInput();
                }
            }
        }
    }

    CompactKeyboard {
        id: screenKeyboard
        objectName: "screenKeyboard"
        target: password.editor
        anchors.horizontalCenter: parent.horizontalCenter
        anchors.bottom: parent.bottom
        anchors.bottomMargin: root.margin
        width: Math.min(720, root.width - 2 * root.margin)
        visible: root.showVirtualKeyboard
        enabled: !root.authenticating
        fontFamily: root.fontFamily
        onDismissed: root.virtualKeyboardRequested = false
        onAccepted: {
            if (target === manualUser) password.focusInput();
            else root.startLogin();
        }
    }

    Component.onCompleted: {
        if (namedUserRequired)
            manualUser.forceActiveFocus();
        else
            password.focusInput();
    }
}
