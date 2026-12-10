import QtQuick
import QtTest
import "../../.config/sddm/theme" as Theme

Item {
    id: harness
    width: 1920
    height: 1080
    property var config: ({FontFamily: "sans-serif", Background: "assets/background.png"})
    property var keyboard: ({capsLock: false, currentLayout: 0, layouts: [{shortName: "us", name: "English"}, {shortName: "mm", name: "Myanmar"}]})
    property var sddm: mockGreeter
    property var userModel: users
    property var sessionModel: sessions
    QtObject {
        id: mockGreeter
        property bool canPowerOff: false
        property bool canReboot: false
        property bool canSuspend: false
        property string submittedUser: ""
        property string submittedPassword: ""
        signal loginFailed()
        signal informationMessage(string text)
        function login(user, password, session) { submittedUser = user; submittedPassword = password; }
    }
    ListModel {
        id: users
        property int lastIndex: 0
        ListElement { name: "Kyaw Gyi" }
    }
    ListModel {
        id: sessions
        property int lastIndex: 0
        ListElement { name: "Hyprland" }
        ListElement { name: "Plasma" }
    }
    Theme.Main { id: screen; anchors.fill: parent }
    TestCase {
        name: "GreeterLayout"
        when: windowShown
        function init() {
            screen.authenticating = false;
            screen.virtualKeyboardRequested = false;
            screen.loginFailed = false;
            screen.message = "";
            harness.width = 1920;
            harness.height = 1080;
            findChild(screen, "passwordField").reset();
        }
        function test_layoutAndLogin() {
            let session = findChild(screen, "sessionSelector");
            verify(session !== null);
            compare(session.currentText, "Hyprland");
            verify(session.x < 100);
            verify(session.y > screen.height * 0.85);
            session.popup.open();
            tryCompare(session.popup, "visible", true);
            verify(session.popup.y < 0);
            session.popup.close();
            let keyboardButton = findChild(screen, "keyboardLayoutSelector");
            verify(keyboardButton !== null);
            verify(keyboardButton.mapToItem(screen, 0, 0).x > screen.width * 0.85);
            verify(keyboardButton.visible);
            keyboardButton.popup.open();
            tryCompare(keyboardButton.popup, "visible", true);
            keyboardButton.popup.close();
            verify(screen.ready);
            screen.startLogin();
            compare(mockGreeter.submittedUser, "Kyaw Gyi");
            verify(screen.authenticating);
            mockGreeter.loginFailed();
            verify(!screen.authenticating);
            verify(screen.loginFailed);
        }
        function test_keyboardEditsSelectionAndSubmits() {
            const panel = findChild(screen, "screenKeyboard");
            const password = findChild(screen, "passwordField");
            findChild(screen, "keyboardToggle").click();
            verify(panel.visible);
            compare(panel.target, password.editor);
            panel.press("shift");
            panel.press("a");
            mouseClick(findChild(panel, "key-b"));
            verify(password.editor.activeFocus);
            panel.press("space");
            panel.press("symbols");
            panel.press("!");
            compare(password.text, "Ab !");
            password.editor.select(0, 2);
            panel.press("z");
            compare(password.text, "z !");
            panel.press("backspace");
            compare(password.text, " !");
            password.text = "a😀";
            password.editor.cursorPosition = password.text.length;
            panel.press("backspace");
            compare(password.text, "a");
            panel.press("shift");
            panel.press(",");
            compare(password.text, "a<");
            panel.press("backspace");
            panel.press("enter");
            compare(mockGreeter.submittedPassword, "a");
            verify(screen.authenticating);
            verify(!panel.visible);
        }
        function test_keyboardFits_data() {
            return [{tag: "1080p", w: 1920, h: 1080}, {tag: "1440p", w: 2560, h: 1440},
                    {tag: "laptop", w: 1366, h: 768}, {tag: "small", w: 800, h: 600}];
        }
        function test_keyboardFits(data) {
            harness.width = data.w;
            harness.height = data.h;
            screen.virtualKeyboardRequested = true;
            const panel = findChild(screen, "screenKeyboard");
            const password = findChild(screen, "passwordField");
            verify(panel.width <= 720);
            verify(panel.x >= 0);
            verify(panel.y + panel.height <= screen.height);
            verify(password.mapToItem(screen, 0, password.height).y < panel.y);
            const session = findChild(screen, "sessionSelector");
            verify(session.y + session.height < panel.y);
            verify(password.mapToItem(screen, 0, 0).y >= 0);
        }
        function test_manualUsernameKeyboardFocus() {
            screen.users = [];
            const username = findChild(screen, "usernameField");
            const password = findChild(screen, "passwordField");
            const panel = findChild(screen, "screenKeyboard");
            username.forceActiveFocus();
            findChild(screen, "keyboardToggle").click();
            panel.press("a");
            compare(username.text, "a");
            panel.press("enter");
            compare(panel.target, password.editor);
            panel.press("b");
            panel.press("enter");
            compare(mockGreeter.submittedUser, "a");
            compare(mockGreeter.submittedPassword, "b");
            screen.users = users;
        }
    }
}
