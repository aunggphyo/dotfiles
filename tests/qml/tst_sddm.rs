use super::*;
const GREETER: &str = r###"import QtQuick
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
        function test_probe() {
            const session = findChild(screen, "sessionSelector");
            const toggle = findChild(screen, "keyboardToggle");
            const panel = findChild(screen, "screenKeyboard");
            const password = findChild(screen, "passwordField");
            const result = {};
            PROBE
            console.log("GREETER_RESULT " + JSON.stringify(result));
        }
    }
}
"###;

// Qt Test supplies the event loop and synthesizes input. Return observations
// to Rust so a missing property or incomplete scenario also fails the check.
fn probe(actions: &str) -> Value {
    let tmp = tempdir().unwrap();
    fs::write(
        tmp.path().join("tst_sddm.qml"),
        GREETER
            .replace("../../.config", &format!("file:{ROOT}/.config"))
            .replace("PROBE", actions),
    )
    .unwrap();
    let log = run(Command::new("timeout")
        .args(["30", "/usr/lib/qt6/bin/qmltestrunner", "-input"])
        .arg(tmp.path())
        .env("QT_QPA_PLATFORM", "offscreen")
        .env("QT_QUICK_BACKEND", "software"));
    parse(
        log.split_once("GREETER_RESULT ")
            .unwrap_or_else(|| panic!("{log}"))
            .1
            .lines()
            .next()
            .unwrap(),
    )
}
#[test]
#[ignore = "Qt Quick Test"]
fn layout_and_login() {
    let data = probe(
        r#"
        result.session = session.currentText;
        result.x = session.x;
        result.y = session.y / screen.height;
        session.popup.open();
        tryCompare(session.popup, "visible", true);
        result.popupY = session.popup.y;
        session.popup.close();
        result.keyboardX = toggle.mapToItem(screen, 0, 0).x / screen.width;
        result.visible = toggle.visible;
        result.ready = screen.ready;
        screen.startLogin();
        result.user = mockGreeter.submittedUser;
        result.authenticating = screen.authenticating;
        mockGreeter.loginFailed();
        result.afterFailure = [screen.authenticating, screen.loginFailed];
    "#,
    );
    assert_eq!(data["session"], "Hyprland");
    assert!(data["x"].as_f64().unwrap() < 100. && data["y"].as_f64().unwrap() > 0.85);
    assert!(data["popupY"].as_f64().unwrap() < 0.);
    assert!(data["keyboardX"].as_f64().unwrap() > 0.9);
    for key in ["visible", "ready", "authenticating"] {
        assert_eq!(data[key], true, "{key}");
    }
    assert_eq!(data["user"], "Kyaw Gyi");
    assert_eq!(data["afterFailure"], json!([false, true]));
}
#[test]
#[ignore = "Qt Quick Test"]
fn keyboard_edits_and_submits() {
    let data = probe(
        r#"
        toggle.click();
        result.open = [panel.visible, panel.target === password.editor];
        panel.press("shift");
        panel.press("a");
        mouseClick(findChild(panel, "key-b"));
        result.focus = password.editor.activeFocus;
        panel.press("space");
        panel.press("symbols");
        panel.press("!");
        result.edits = [password.text];
        password.editor.select(0, 2);
        panel.press("z");
        result.edits.push(password.text);
        panel.press("backspace");
        result.edits.push(password.text);
        password.text = "a😀";
        password.editor.cursorPosition = password.text.length;
        panel.press("backspace");
        result.edits.push(password.text);
        panel.press("shift");
        panel.press(",");
        result.edits.push(password.text);
        panel.press("backspace");
        panel.press("enter");
        result.submit = [mockGreeter.submittedPassword, screen.authenticating, panel.visible];
    "#,
    );
    assert_eq!(data["open"], json!([true, true]));
    assert_eq!(data["focus"], true);
    assert_eq!(data["edits"], json!(["Ab !", "z !", " !", "a", "a<"]));
    assert_eq!(data["submit"], json!(["a", true, false]));
}
#[test]
#[ignore = "Qt Quick Test"]
fn keyboard_fits() {
    for (width, height) in [(1920, 1080), (2560, 1440), (1366, 768), (800, 600)] {
        let data = probe(&format!(
            r#"
            harness.width = {width};
            harness.height = {height};
            screen.virtualKeyboardRequested = true;
            result.width = panel.width;
            result.x = panel.x;
            result.y = panel.y;
            result.bottom = panel.y + panel.height;
            result.passwordTop = password.mapToItem(screen, 0, 0).y;
            result.passwordBottom = password.mapToItem(screen, 0, password.height).y;
            result.sessionBottom = session.y + session.height;
        "#
        ));
        let pos = |key: &str| data[key].as_f64().unwrap();
        assert!(
            pos("width") <= 720. && pos("x") >= 0. && pos("bottom") <= height as f64,
            "{width}x{height}: {data}"
        );
        assert!(
            pos("passwordTop") >= 0.
                && pos("passwordBottom") < pos("y")
                && pos("sessionBottom") < pos("y"),
            "{width}x{height}: {data}"
        );
    }
}
#[test]
#[ignore = "Qt Quick Test"]
fn manual_username_focus() {
    let data = probe(
        r#"
        screen.users = [];
        const username = findChild(screen, "usernameField");
        username.forceActiveFocus();
        toggle.click();
        panel.press("a");
        result.username = username.text;
        panel.press("enter");
        result.passwordFocus = panel.target === password.editor;
        panel.press("b");
        panel.press("enter");
        result.submit = [mockGreeter.submittedUser, mockGreeter.submittedPassword];
    "#,
    );
    assert_eq!(data["username"], "a");
    assert_eq!(data["passwordFocus"], true);
    assert_eq!(data["submit"], json!(["a", "b"]));
}
