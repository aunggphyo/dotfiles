#!/usr/bin/env python3
"""Check that a single Quickshell session serves all of its hidden menus."""
import json
import os
from pathlib import Path
import shutil
import socket
import subprocess
import tempfile
import time

REPO = Path(__file__).resolve().parents[2]
MENUS = ("spotlightMenus", "search", "workspaceLayout", "batteryMenu",
         "calendar", "cleanup", "wallpaper", "connectivity")


def wait_for_endpoints(runtime, display, process):
    pending = set(MENUS)
    deadline = time.monotonic() + 5
    while pending and process.poll() is None and time.monotonic() < deadline:
        for menu in tuple(pending):
            with socket.socket(socket.AF_UNIX) as client:
                try:
                    client.connect(str(runtime / f"arch-popup-{display}-{menu}"))
                except (FileNotFoundError, ConnectionRefusedError):
                    continue
                client.settimeout(1)
                # An unmatched config is acknowledged without opening a layer.
                client.sendall(json.dumps({"configHome": "", "args": []}).encode() + b"\n")
                assert client.makefile("rb").readline() == b"unavailable\n", menu
                pending.remove(menu)
        if pending:
            time.sleep(0.01)
    assert not pending, sorted(pending)


runtime = Path(os.environ["XDG_RUNTIME_DIR"])
wayland = Path(os.environ["WAYLAND_DISPLAY"])
if not wayland.is_absolute():
    wayland = runtime / wayland

with tempfile.TemporaryDirectory(prefix="popup session ") as temporary:
    config = Path(temporary)
    shutil.copytree(REPO / ".config/quickshell", config / "quickshell", symlinks=True)
    shutil.copytree(REPO / ".config/waybar/calendar", config / "waybar/calendar", symlinks=True)
    (config / "arch").mkdir()
    (config / "arch/icons").symlink_to(REPO / "assets/icons", target_is_directory=True)
    (config / "waybar/style.css").symlink_to(REPO / ".config/waybar/style.css")
    display = "arch-popup-qa-" + str(os.getpid())
    (runtime / display).symlink_to(wayland)
    env = {**os.environ, "XDG_CONFIG_HOME": str(config), "WAYLAND_DISPLAY": display,
           "ARCH_MENUS_PRELOAD": "1"}
    env.pop("ARCH_SPOTLIGHT_SOCKET", None)
    env.pop("ARCH_WALLPAPER_SOCKET", None)
    shell = config / "quickshell/spotlight_menus/shell.qml"
    process = subprocess.Popen(["qs", "--no-color", "-p", str(shell)], env=env,
                               stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    try:
        wait_for_endpoints(runtime, display, process)
    finally:
        process.terminate()
        output, _ = process.communicate(timeout=5)
        print(output)
        (runtime / display).unlink()
        for menu in MENUS:
            (runtime / f"arch-popup-{display}-{menu}").unlink(missing_ok=True)
    assert not any(error in output for error in
                   ("Failed to load", "Binding loop", "Unable to assign", "TypeError"))
    print("PASS: all eight menu endpoints initialized in one hidden Quickshell process")
