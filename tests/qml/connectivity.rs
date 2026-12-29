use super::*;
const HARNESS: &str = r###"
    property int step: 0
    property int wifiHeight: 0
    property int stableWidth: 0
    property bool sawLoading: false
    property bool sawSpin: false
    function checkButton(button, busy) {
        const icon = button.contentItem.children[0];
        const center = icon.mapToItem(button, icon.width / 2, icon.height / 2);
        require(Math.abs(center.x - button.width / 2) < 0.01 && Math.abs(center.y - button.height / 2) < 0.01, "Centered refresh");
        require(button.width === 28 && icon.width === 16 && icon.height === 16, "Refresh dimensions " + [root.kind, button.width, button.height, icon.width, icon.height]);
        require(button.rotation === 0 && button.background.rotation === 0 && button.spinning === busy, "Only icon spins");
        require(icon.text === "refresh-cw" && (busy || icon.rotation === 0), "Reset refresh orientation");
        return icon.rotation !== 0;
    }
    function startRefresh(button) {
        const before = requestId;
        button.clicked();
        button.clicked();
        require(requestId === before + 1, "Single refresh request");
        checkButton(button, true);
    }
    function require(ok, reason) { if (!ok) throw new Error(reason); }
    Timer {
        interval: 24
        repeat: true
        running: true
        onTriggered: {
            try {
                if (!popup.visible) return;
                if (!root.state) {
                    root.sawLoading = true;
                    root.require(cardItem.height > 0 && cardItem.height < 200, "Compact loading geometry");
                    return;
                }
                if (root.step === 0 && cardItem.height === popup.naturalContentHeight) {
                    root.require(root.sawLoading && root.state.available.length === 40, "Slow, large network model");
                    root.wifiHeight = cardItem.height;
                    root.stableWidth = cardItem.width;
                    root.action("wifi", "", false);
                    root.require(root.pending["network:wifi"]?.value === false, "Immediate pending state");
                    root.step = 1;
                } else if (root.step === 1 && !root.pending["network:wifi"]) {
                    root.require(root.state.wifi && root.error.includes("refused"), "Refused change restores backend state");
                    root.startRefresh(wifiHeading.refreshButton);
                    root.step = 2;
                } else if (root.step === 2 && root.pending["network:scan"]) {
                    if (!root.sawSpin && root.checkButton(wifiHeading.refreshButton, true)) {
                        root.sawSpin = true;
                        root.send({action: "finishFixtureScan"});
                    }
                } else if (root.step === 2 && cardItem.height === popup.naturalContentHeight) {
                    root.require(root.sawSpin, "Wi-Fi rotation advanced");
                    root.checkButton(wifiHeading.refreshButton, false);
                    root.require(root.state.available[1].signal === 21, "Signal metadata updated");
                    root.require(cardItem.height === root.wifiHeight && cardItem.width === root.stableWidth, "Metadata preserves geometry");
                    root.action("wifi", "", false);
                    root.step = 3;
                } else if (root.step === 3 && !root.pending["network:wifi"]) {
                    root.require(!root.state.wifi && root.state.available.length === 0, "Authoritative Wi-Fi off");
                    root.action("wifi", "", true);
                    root.step = 4;
                } else if (root.step === 4 && !root.pending["network:wifi"]) {
                    root.require(root.state.wifi && root.state.available.length === 40, "Authoritative Wi-Fi on");
                    root.action("hidden", "", null);
                    root.require(root.handingOffFocus, "Release focus before a network dialog");
                    root.toggle("bluetooth", root.monitor, root.distance, root.left, root.bottom);
                    root.require(!root.handingOffFocus, "A previous dialog cannot take Bluetooth focus");
                    root.step = 5;
                } else if (root.step === 5 && !root.pending["network:hidden"] && cardItem.height === popup.naturalContentHeight) {
                    root.require(root.connectedDevices.length === 2 && root.pairedDevices.length === 4
                                 && root.availableDevices.length === 24, "Bluetooth groups");
                    root.require(root.connectedDevices[0].battery === 73 && root.connectedDevices[1].battery === null, "Optional battery metadata");
                    root.require(cardItem.width === root.stableWidth, "Shared width");
                    const height = cardItem.height;
                    root.themeSource.values = Object.assign({}, root.theme, { surface: "#282830", muted: "#aaaaae" });
                    const tint = cardItem.tone;
                    const expected = Qt.tint("#282830", Qt.rgba(tint.r, tint.g, tint.b, 0.0125));
                    root.require(Qt.colorEqual(cardItem.baseSurface, "#282830")
                        && Qt.colorEqual(cardItem.color, Qt.rgba(expected.r, expected.g, expected.b, 0.95))
                        && cardItem.height === height, "Glass theme updates preserve dimensions");
                    root.startRefresh(bluetoothHeading.refreshButton);
                    root.step = 6;
                } else if (root.step === 6 && root.discovering && !root.pending["bluetooth:discover"]) {
                    if (!root.checkButton(bluetoothHeading.refreshButton, true)) return;
                    root.startRefresh(bluetoothHeading.refreshButton);
                    root.step = 7;
                } else if (root.step === 7 && !root.discovering && !root.pending["bluetooth:discover"]) {
                    root.checkButton(bluetoothHeading.refreshButton, false);
                    root.close();
                    root.step = 8;
                    checkHidden.start();
                }
            } catch (error) {
                console.error(error);
                Qt.exit(1);
            }
        }
    }
    Timer {
        id: checkHidden
        interval: 220
        onTriggered: {
            if (popup.visible || root.opened) Qt.exit(1);
            else {
                console.log("CONNECTIVITY PASS");
                Qt.quit();
            }
        }
    }
"###;
#[test]
#[ignore = "Wayland and Quickshell"]
fn connectivity() {
    let tmp = tempdir().unwrap();
    let dir = tmp.path();
    icons_at(dir);
    let shared = dir.join("quickshell/shared");
    fs::create_dir_all(dir.join("quickshell")).unwrap();
    copy(".config/quickshell/shared", &shared);
    fs::create_dir(dir.join("waybar")).unwrap();
    symlink(
        Path::new(ROOT).join(".config/waybar/style.css"),
        dir.join("waybar/style.css"),
    )
    .unwrap();
    let helper = dir.join("fixture");
    // Strip libtest's progress lines from the JSON protocol.
    script(
        &helper,
        &format!(
            r#"[ "$1" = __connectivity ] || exec cat >/dev/null
ARCH_FAKE_RADIOS=1 "{}" --ignored --exact qml::backend::backend --nocapture --quiet | sed -un '/^{{/p'"#,
            env::current_exe().unwrap().display()
        ),
    );
    let shell = shared.join("Connectivity.qml");
    let source = read(&shell)
        .replace(
            r#"Quickshell.env("HOME") + "/.local/bin/arch""#,
            &json!(helper).to_string(),
        )
        .replace("name: \"connectivity\"", "name: \"connectivityFixture\"");
    assert!(source.contains(helper.to_str().unwrap()));
    inject(&shell, &source, HARNESS);
    let anchor = shared.join("motion/AnchoredPopup.qml");
    let popup = read(&anchor)
        .replace(
            "active: panel.opened && panel.visible && panel.focusEnabled",
            "active: false",
        )
        .replace(
            "opened && visible && focusEnabled ? WlrKeyboardFocus.OnDemand : WlrKeyboardFocus.None",
            "WlrKeyboardFocus.None",
        );
    fs::write(&anchor, popup).unwrap();
    render(
        qs(&shell)
            .env("XDG_CONFIG_HOME", dir)
            .env("ARCH_CONNECTIVITY_OPEN", r#"["network","",46,8,false]"#),
        "CONNECTIVITY PASS",
    );
}
