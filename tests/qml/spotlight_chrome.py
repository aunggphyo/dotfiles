#!/usr/bin/env python3
"""Render Spotlight chrome and compare actual geometry to the Application Launcher.
No applications, connections, settings, or layouts are applied. SSH list state is
an in-memory fixture in the copied QML; the real vault is never unlocked.
"""
import json
import os
from pathlib import Path
import subprocess
import tempfile

REPO = Path(__file__).resolve().parents[2]
OUTPUT = Path(tempfile.mkdtemp(prefix='spotlight-chrome-captures-'))
HARNESS = r'''
    function chromeCheck(ok, message) { if (!ok) throw new Error(message); }
    function chromeGeometry(item) {
        const p = item.mapToItem(card, 0, 0);
        return {x:p.x, y:p.y, width:item.width, height:item.height, baseline:p.y + item.baselineOffset};
    }
    function findText(item, text) {
        if (item.text === text && item.visible) return item;
        for (let i = 0; i < item.children.length; ++i) {
            const found = findText(item.children[i], text);
            if (found) return found;
        }
        return null;
    }
    Timer {
        interval: 600; running: true
        onTriggered: { PREPARE; chromeCapture.start(); }
    }
    Timer {
        id: chromeCapture
        interval: 200
        onTriggered: {
            try {
                const header = chromeGeometry(headerRow);
                const field = chromeGeometry(SEARCH);
                const footer = chromeGeometry(footerRow);
                const icon = chromeGeometry(headerRow.children[0]);
                const m = root.theme.spotlight;
                chromeCheck(panel.visible, "popup is visible");
                chromeCheck(header.x === m.headerInset && header.y === root.theme.searchPaddingY, "header padding");
                if (CHECK_SEARCH) chromeCheck(header.height === m.headerContentHeight, "header natural height");
                if (CHECK_SEARCH) chromeCheck(icon.width === m.searchIconSlotWidth, "icon container width");
                if (CHECK_SEARCH) chromeCheck(field.x === m.headerInset + m.searchIconSlotWidth + root.theme.iconGap, "icon/input gap");
                chromeCheck(footer.x === m.footerInset && footer.height === m.footerContentHeight, "footer padding/height");
                for (const key of ["↑", "↓", "Esc", "↵"]) {
                    const text = findText(footerRow, key);
                    if (!text) continue;
                    const cap = text.parent;
                    chromeCheck(cap.height === m.keycapHeight, "keycap height " + key);
                    chromeCheck(cap.width === (key === "Esc" ? m.escapeKeycapWidth : m.singleKeycapWidth), "keycap width " + key);
                    chromeCheck(Qt.colorEqual(cap.color, root.theme.hover), "keycap background");
                    chromeCheck(cap.border.width === 1, "keycap outline");
                }
                console.log("CHROME_RESULT " + JSON.stringify({header, field, footer, icon, width:card.width}));
                card.grabToImage(result => {
                    result.saveToFile("OUTPUT");
                    console.log("CHROME PASS");
                    Qt.quit();
                });
            } catch (error) { console.error("CHROME FAIL " + error); Qt.quit(); }
        }
    }
'''
reference = None
results = {}
for name, state in [('app_launcher', ''), ('workspace_layout', ''), ('web_search', ''), ('ssh_manager', 'list'), ('ssh_manager', 'locked'), ('ssh_manager', 'form'), ('ssh_manager', 'settings')]:
    tag = name + ('_' + state if state else '')
    with tempfile.TemporaryDirectory(prefix='spotlight-chrome-test-') as temp:
        folder = Path(temp)
        config = folder / 'config'
        (config / 'quickshell').mkdir(parents=True)
        (config / 'quickshell/shared').symlink_to(REPO / '.config/quickshell/shared')
        (config / 'hypr').symlink_to(Path.home() / '.config/hypr')
        (config / 'arch').mkdir()
        (config / 'arch/icons').symlink_to(REPO / 'assets/icons')
        for file in ['PopupTheme.qml', 'Lucide.js', 'LucideIcon.qml']:
            (folder / file).symlink_to(REPO / '.config/quickshell/shared' / file)
        source = (REPO / '.config/quickshell' / name / 'shell.qml').read_text()
        source = source.replace('import "../shared" as Spotlight', 'import "' + (REPO / '.config/quickshell/shared').as_uri() + '" as Spotlight')
        source = source.replace('active: root.opened && panel.visible', 'active: false')
        source = source.replace('root.opened ? WlrKeyboardFocus.OnDemand : WlrKeyboardFocus.None', 'WlrKeyboardFocus.None')
        prepare = ('root.unlocked = false' if state == 'locked' else 'root.unlocked = true; root.view = "' + state + '"; root.hosts = []') if name == 'ssh_manager' else ''
        harness = HARNESS.replace('CHECK_SEARCH', 'true' if state in ['', 'list'] else 'false').replace('PREPARE', prepare).replace('SEARCH', 'searchInput' if name == 'ssh_manager' else 'search').replace('OUTPUT', str(OUTPUT / (tag + '.png')))
        source = source.rstrip()[:-1] + harness + '\n}\n'
        (folder / 'shell.qml').write_text(source)
        result = subprocess.run(['qs', '--no-color', '-p', str(folder)], env={**os.environ, 'XDG_CONFIG_HOME':str(config), 'ARCH_LAUNCHER_PRELOAD':'0', 'ARCH_SSH_PRELOAD':'0'}, capture_output=True, text=True, timeout=10)
        log = result.stdout + result.stderr
        (OUTPUT / (tag + '.log')).write_text(log)
        assert result.returncode == 0 and 'CHROME PASS' in log and 'CHROME FAIL' not in log, log
        data = json.loads(next(line.split('CHROME_RESULT ', 1)[1] for line in log.splitlines() if 'CHROME_RESULT ' in line))
        if reference is None: reference = data
        for field in (['x', 'y', 'height', 'baseline'] if state in ['', 'list'] else []):
            assert abs(data['field'][field] - reference['field'][field]) < .01, (name, field, data, reference)
        results[tag] = data
        print('PASS', tag, 'input', data['field'], 'footer height', data['footer']['height'])
(OUTPUT / 'geometry.json').write_text(json.dumps(results, indent=2) + '\n')
print('Captures:', OUTPUT)
