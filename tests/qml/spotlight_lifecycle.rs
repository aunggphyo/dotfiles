use super::*;
const HARNESS: &str = r###"
    property int perfStep: 0
    property bool perfCapturing: false
    property double perfStart: Date.now()
    Timer {
        id: perfDriver
        interval: 2
        running: true
        repeat: true
        onTriggered: {
            if (!root.opened || !panel.visible || !root.themeReady || root.perfCapturing) return;
            root.perfCapturing = true;
            card.grabToImage(result => {
                console.log("SPOTLIGHT_CAPTURE step=" + root.perfStep + " ms=" + (Date.now() - root.perfStart));
                root.perfStep++;
                root.perfCapturing = false;
                root.setOpened(false);
                if (panel.opened) throw new Error("popup did not start closing");
                // A queued focus callback must not remap a closed popup.
                root.setOpened(true);
                root.setOpened(false);
                if (root.perfStep === 5) {
                    console.log("SPOTLIGHT PASS");
                    Qt.quit(); return;
                }
                perfReopen.start();
            });
        }
    }
    Timer {
        id: perfReopen
        interval: 320
        onTriggered: {
            if (root.opened || panel.visible) throw new Error("stale asynchronous callback reopened popup");
            root.perfStart = Date.now();
            root.setOpened(true);
        }
    }
"###;
#[test]
#[ignore = "Wayland and Quickshell"]
fn spotlight_lifecycle() {
    for name in [
        "app_launcher",
        "ssh_manager",
        "workspace_layout",
        "web_search",
    ] {
        let tmp = tempdir().unwrap();
        let dir = tmp.path();
        inject(&dir.join("shell.qml"), &spotlight(dir, name), HARNESS);
        let log = render(
            qs(dir)
                .env("ARCH_SSH_PRELOAD", "0")
                .env("ARCH_LAUNCHER_PRELOAD", "0"),
            "SPOTLIGHT PASS",
        );
        assert_eq!(log.matches("SPOTLIGHT_CAPTURE").count(), 5, "{log}");
    }
}
