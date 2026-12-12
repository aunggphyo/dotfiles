#!/usr/bin/env python3
"""Exercise real popup QML without stealing focus; optionally profile HEAD as baseline.

Capture completion measures a rendered card, not compositor presentation. Helper
and calendar/battery data remain real; only focus grabs are disabled. Warm cache
and cancellation checks use timers as test drivers, never production delays.
"""
import argparse
import os
from pathlib import Path
import subprocess
import tempfile
import time

REPO = Path(__file__).resolve().parents[2]
parser = argparse.ArgumentParser()
parser.add_argument('--baseline', action='store_true')
args = parser.parse_args()

HARNESS = r'''
    property int perfStep: 0
    property double perfStart: Date.now()
    property bool perfCapturing: false
    function perfCapture() {
        if (perfCapturing) return;
        perfCapturing = true;
        card.grabToImage(result => {
            console.log("PERF_CAPTURE step=" + perfStep + " ms=" + (Date.now() - perfStart)
                + " size=" + card.width + "x" + card.height);
            perfCapturing = false;
            perfStep++;
            PERF_NEXT
        });
    }
    Timer {
        id: perfDriver
        interval: 1
        running: true
        repeat: true
        onTriggered: {
            if (!panel.visible || !root.theme.surface || !PERF_READY) return;
            perfDriver.stop();
            root.perfCapture();
        }
    }
    Timer {
        id: perfIdleCheck
        interval: 700
        onTriggered: {
            if (panel.visible || grab.active || root.tooltipReady) throw new Error("hidden popup retained active state");
            PERF_IDLE
            console.log("CACHE_IDLE_SAMPLE");
            perfIdleEnd.start();
        }
    }
    Timer {
        id: perfIdleEnd
        interval: 1000
        onTriggered: {
            console.log("CACHE_IDLE PASS; exercising idle unload");
            idleUnload.interval = 1;
            idleUnload.restart();
        }
    }
    Timer {
        id: perfReopen
        interval: 320
        onTriggered: {
            if (panel.visible || grab.active) throw new Error("hidden popup retained visibility/grab");
            root.perfStart = Date.now();
            root.toggle(root.popupScreen, root.popupTop, root.popupLeft);
            perfDriver.start();
        }
    }
'''
for component, env in [('waybar/calendar', 'CALENDAR'), ('quickshell/battery_menu', 'BATTERY_MENU')]:
    name = Path(component).name
    with tempfile.TemporaryDirectory(prefix='popup-perf-') as temp:
        folder = Path(temp)
        for file in ['PopupTheme.qml', 'lucide.js', 'LucideIcon.qml']:
            (folder / file).symlink_to(REPO / '.config' / component / file)
        (folder / 'calendar.js').symlink_to(REPO / '.config/waybar/calendar/calendar.js')
        path = f'.config/{component}/shell.qml'
        if args.baseline:
            baseline = path
            if name == 'calendar' and subprocess.run(['git', 'cat-file', '-e', f'HEAD:{path}'], cwd=REPO, capture_output=True).returncode:
                baseline = '.config/quickshell/waybar_calendar/shell.qml'
            source = subprocess.check_output(['git', 'show', f'HEAD:{baseline}'], cwd=REPO, text=True)
        else:
            source = (REPO / path).read_text()
        source = source.replace('WlrLayershell.keyboardFocus: WlrKeyboardFocus.OnDemand', 'WlrLayershell.keyboardFocus: WlrKeyboardFocus.None')
        source = source.replace('WlrLayershell.keyboardFocus: root.wanted && !root.closing ? WlrKeyboardFocus.OnDemand : WlrKeyboardFocus.None', 'WlrLayershell.keyboardFocus: WlrKeyboardFocus.None')
        source = source.replace('onCleared: root.close()', 'onCleared: {}')
        source = source.replace('grab.active = true', 'grab.active = false')
        harness = HARNESS.replace('PERF_READY', 'root.contentReady' if name == 'battery_menu' else 'root.cells.length === 42')
        harness = harness.replace('PERF_IDLE', 'if (statusProc.running || extWatch.running) throw new Error("battery backend active while hidden");' if name == 'battery_menu' else '')
        if args.baseline:
            harness = harness[:harness.index('    Timer {\n        id: perfIdleCheck')]
            harness = harness.replace('PERF_NEXT', 'Qt.quit();')
        else:
            harness = harness.replace('PERF_NEXT', '''if (perfStep >= 9) { root.close(); perfIdleCheck.start(); return; }
            root.close();
            if (perfStep % 2 === 0) {
                // Reopen before the departure animation finishes, then close again.
                root.toggle(root.popupScreen, root.popupTop, root.popupLeft);
                root.close();
            }
            perfReopen.start();''')
        source = source.rstrip()[:-1] + harness + '\n}\n'
        (folder / 'shell.qml').write_text(source)
        envs = {**os.environ, env + '_EXECUTABLE': str(REPO / 'target/debug/arch')}
        start = time.monotonic()
        process = subprocess.Popen(['qs', '--no-color', '-p', str(folder)], cwd=REPO, env=envs, text=True, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        import threading
        timeout = threading.Timer(15, process.kill)
        timeout.start()
        lines = []
        first_capture_ms = None
        idle_sample = None
        for line in process.stdout:
            if 'CACHE_IDLE' in line:
                stat = Path('/proc', str(process.pid), 'stat').read_text().split()
                ticks = int(stat[13]) + int(stat[14])
                rss_kib = int(next(s.split()[1] for s in Path('/proc', str(process.pid), 'status').read_text().splitlines() if s.startswith('VmRSS:')))
                if 'SAMPLE' in line:
                    idle_sample = (time.monotonic(), ticks)
                elif idle_sample:
                    cpu = 100 * (ticks - idle_sample[1]) / os.sysconf('SC_CLK_TCK') / (time.monotonic() - idle_sample[0])
                    child_pids = [int(pid) for pid in Path('/proc', str(process.pid), 'task', str(process.pid), 'children').read_text().split()]
                    pss_kib = 0
                    for pid in [process.pid, *child_pids]:
                        try:
                            pss_kib += int(next(s.split()[1] for s in Path('/proc', str(pid), 'smaps_rollup').read_text().splitlines() if s.startswith('Pss:')))
                        except FileNotFoundError:
                            pass
                    lines.append(f'HIDDEN_RESOURCE rss_kib={rss_kib} pss_with_helper_kib={pss_kib} cpu_percent={cpu:.2f}\n')
            lines.append(line)
            if 'PERF_CAPTURE' in line and first_capture_ms is None:
                first_capture_ms = round((time.monotonic() - start) * 1000)
        returncode = process.wait()
        timeout.cancel()
        log = ''.join(lines)
        print('spawn to first rendered-card capture ms', first_capture_ms)
        print(name, 'baseline' if args.baseline else 'after', 'process lifetime ms', round((time.monotonic() - start) * 1000))
        print(log)
        assert returncode == 0, log
        assert args.baseline or 'CACHE_IDLE PASS' in log, log
        assert log.count('PERF_CAPTURE') == (1 if args.baseline else 9), log
        assert not any(e in log for e in ['Failed to load', 'Binding loop', 'ReferenceError', 'TypeError', 'Cannot assign', 'Error:']), log
