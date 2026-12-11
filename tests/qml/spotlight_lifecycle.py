#!/usr/bin/env python3
"""Exercise actual Spotlight visibility, cached QML state and canceled callbacks.
No applications, SSH connections, layout changes or searches are submitted.
"""
import os
from pathlib import Path
import subprocess
import tempfile

REPO = Path(__file__).resolve().parents[2]
HARNESS = r'''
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
                if (panel.visible) throw new Error("hidden popup is still mapped");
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
        interval: 100
        onTriggered: {
            if (root.opened || panel.visible) throw new Error("stale asynchronous callback reopened popup");
            root.perfStart = Date.now();
            root.setOpened(true);
        }
    }
'''
for name in ['app_launcher', 'ssh_manager', 'workspace_layout', 'web_search']:
    with tempfile.TemporaryDirectory(prefix='spotlight-lifecycle-') as temp:
        folder = Path(temp)
        for file in ['PopupTheme.qml', 'Lucide.js', 'LucideIcon.qml']:
            source = REPO / '.config/quickshell' / name / file
            if source.exists(): (folder / file).symlink_to(source)
        source = (REPO / '.config/quickshell' / name / 'shell.qml').read_text()
        source = source.replace('import "../shared" as Spotlight', 'import "file:' + str(REPO / '.config/quickshell/shared') + '" as Spotlight')
        source = source.replace('active: root.opened && panel.visible', 'active: false')
        source = source.replace('root.opened ? WlrKeyboardFocus.OnDemand : WlrKeyboardFocus.None', 'WlrKeyboardFocus.None')
        source = source.replace('onCleared: root.setOpened(false)', 'onCleared: {}')
        source = source.rstrip()[:-1] + HARNESS + '\n}\n'
        (folder / 'shell.qml').write_text(source)
        result = subprocess.run(['qs', '--no-color', '-p', str(folder)], env={**os.environ, 'ARCH_SSH_PRELOAD': '0', 'ARCH_LAUNCHER_PRELOAD': '0'}, text=True, capture_output=True, timeout=15)
        log = result.stdout + result.stderr
        print(name, log)
        assert result.returncode == 0 and log.count('SPOTLIGHT_CAPTURE') == 5 and 'SPOTLIGHT PASS' in log, log
        assert not any(e in log for e in ['Failed to load', 'Binding loop', 'ReferenceError', 'TypeError', 'Cannot assign', 'Error:']), log
