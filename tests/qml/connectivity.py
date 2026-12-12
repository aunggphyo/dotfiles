#!/usr/bin/env python3
"""Render the real connectivity UI against a slow backend without changing radios."""
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

REPO = Path(__file__).resolve().parents[2]
FIXTURE = r'''
import json
import sys
import time

if sys.argv[1] != "__connectivity":
    sys.stdin.read()
    sys.exit()

def emit(kind, data, completed=()):
    print(json.dumps(dict(kind=kind, data=data, completed=completed)), flush=True)

time.sleep(.35)
network = dict(networking=True, wifi=True, hardware=True, connected=[], ethernet=[], vpn=[],
               available=[dict(key=f"net-{i}", name=f"Network {i}", signal=82,
                               secure=i % 2 == 0, profile=None) for i in range(40)])
bluetooth = dict(adapters=[dict(key="/fixture", powered=True)],
                 devices=[dict(key=f"device-{i}", name=f"Device {i}", paired=i < 6,
                               connected=i < 2, battery=73 if i == 0 else None,
                               icon="input-keyboard") for i in range(30)])
cached_networks = network["available"]
wifi_changes = 0
emit("network", network)
emit("bluetooth", bluetooth)
for line in sys.stdin:
    request = json.loads(line)
    if request["action"] == "wifi":
        time.sleep(.20)
        wifi_changes += 1
        error = "Fixture refused the request" if wifi_changes == 1 else None
        if not error:
            network["wifi"] = request["enabled"]
            network["available"] = cached_networks if network["wifi"] else []
        emit("network", network, [dict(id=request["id"], error=error)])
    if request["action"] == "scan":
        network["available"][1]["signal"] = 21
        emit("network", network, [dict(id=request["id"])])
'''

HARNESS = r'''
    property int step: 0
    property int wifiHeight: 0
    property int stableWidth: 0
    property bool sawLoading: false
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
                    root.action("scan", "", null);
                    root.step = 2;
                } else if (root.step === 2 && !root.pending["network:scan"] && cardItem.height === popup.naturalContentHeight) {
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
                    root.toggle("bluetooth", root.monitor, root.distance, root.left, root.bottom);
                    root.step = 5;
                } else if (root.step === 5 && cardItem.height === popup.naturalContentHeight) {
                    root.require(root.connectedDevices.length === 2 && root.pairedDevices.length === 4
                                 && root.availableDevices.length === 24, "Bluetooth groups");
                    root.require(root.connectedDevices[0].battery === 73 && root.connectedDevices[1].battery === null, "Optional battery metadata");
                    root.require(cardItem.width === root.stableWidth, "Shared width");
                    const height = cardItem.height;
                    root.themeSource.values = Object.assign({}, root.theme, { surface: "#282830", muted: "#aaaaae" });
                    root.require(Qt.colorEqual(cardItem.color, "#282830") && cardItem.height === height, "Theme updates preserve dimensions");
                    root.close();
                    root.step = 6;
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
'''

with tempfile.TemporaryDirectory(prefix="arch-connectivity-") as temp:
    config = Path(temp)
    shared = config / "quickshell/shared"
    shutil.copytree(REPO / ".config/quickshell/shared", shared)
    (config / "arch").mkdir()
    (config / "arch/icons").symlink_to(REPO / "assets/icons", target_is_directory=True)
    (config / "waybar").mkdir()
    (config / "waybar/style.css").symlink_to(REPO / ".config/waybar/style.css")
    helper = config / "fixture"
    helper.write_text("#!/usr/bin/python3\n" + FIXTURE)
    helper.chmod(0o755)
    shell = shared / "Connectivity.qml"
    source = shell.read_text().replace('Quickshell.env("HOME") + "/.local/bin/arch"', json.dumps(str(helper)))
    source = source.replace('name: "connectivity"', 'name: "connectivityFixture"')
    shell.write_text(source.rstrip()[:-1] + HARNESS + "\n}\n")
    anchor = shared / "motion/AnchoredPopup.qml"
    anchor.write_text(anchor.read_text().replace("active: panel.opened && panel.visible && panel.focusEnabled", "active: false")
                      .replace("opened && visible && focusEnabled ? WlrKeyboardFocus.OnDemand : WlrKeyboardFocus.None", "WlrKeyboardFocus.None"))
    env = {**os.environ, "XDG_CONFIG_HOME": str(config),
           "ARCH_CONNECTIVITY_OPEN": json.dumps(["network", "", 46, 8, False])}
    result = subprocess.run(["qs", "--no-color", "-p", str(shell)], env=env,
                            capture_output=True, text=True, timeout=10)
    output = result.stdout + result.stderr
    print(output)
    assert result.returncode == 0 and "CONNECTIVITY PASS" in output
    assert not any(error in output for error in ("TypeError", "Binding loop", "Unable to assign"))
