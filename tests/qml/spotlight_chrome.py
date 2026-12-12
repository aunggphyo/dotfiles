#!/usr/bin/env python3
"""Render Spotlight on the local Wayland output without submitting real actions."""
from concurrent.futures import ThreadPoolExecutor
import json
import os
from pathlib import Path
import re
import socket
import subprocess
import tempfile

REPO = Path(__file__).resolve().parents[2]
SHARED = REPO / '.config/quickshell/shared'
OUTPUT = Path(os.environ.get('SPOTLIGHT_CAPTURE_DIR') or tempfile.mkdtemp(prefix='spotlight-chrome-captures-'))
OUTPUT.mkdir(parents=True, exist_ok=True)
HARNESS = r'''
    FontInfo { id: resolvedFont; font: SEARCH.font }

    function check(ok, message) { if (!ok) throw new Error(message); }
    function geometry(item) {
        const p = item.mapToItem(card, 0, 0);
        return { x: p.x, y: p.y, width: item.width, height: item.height, baseline: p.y + item.baselineOffset };
    }
    function findChild(item, predicate) {
        if (item.visible && predicate(item)) return item;
        for (const child of item.children) {
            const match = findChild(child, predicate);
            if (match) return match;
        }
        return null;
    }
    Timer {
        interval: 350
        running: true
        onTriggered: { PREPARE; capture.start(); }
    }
    Timer {
        id: capture
        interval: 500
        onTriggered: {
            try {
                const header = geometry(headerRow);
                const footer = geometry(footerRow);
                const field = geometry(SEARCH);
                const m = root.theme.spotlight;
                check(panel.visible, "popup visible");
                check(card.radius === m.popupRadius, "popup radius");
                check(card.width === Math.min(WIDTH, panel.widthLimit), "logical popup width");
                check(card.height + 2 * panel.verticalInset <= panel.screen.height, "fits available logical screen");
                check(header.x === 0 && header.y === 0 && header.height === m.headerHeight, "header geometry");
                check(footer.x === 0 && footer.height === m.footerHeight && footer.y + footer.height === card.height, "footer geometry");
                const separators = headerRow.parent.children.filter(item => item.implicitHeight === m.separatorThickness);
                check(separators.length === DIVIDERS, "separator count");
                for (const line of separators) {
                    check(line.x === 0 && line.width === card.width && line.height === m.separatorThickness, "edge-to-edge separator");
                }
                if (CHECK_SEARCH) {
                    const icon = geometry(findChild(headerRow, item => item.objectName === "spotlight-search-icon"));
                    check(icon.x === m.headerInset && icon.width === m.searchIconSize && icon.height === m.searchIconSize, "search icon geometry");
                    check(icon.y + icon.height / 2 === header.height / 2, "search icon centered");
                    check(field.x === m.headerInset + m.searchIconSize + m.iconGap, "icon/input gap");
                    check(resolvedFont.family === root.theme.fontFamily && resolvedFont.styleName === "Regular"
                        && resolvedFont.weight === Font.Normal && resolvedFont.pixelSize === m.searchFontSize,
                        "regular font actually resolved: " + resolvedFont.family + "/" + resolvedFont.styleName);
                }
                for (const key of ["↑", "↓", "Esc", "↵"]) {
                    const cap = findChild(footerRow, item => item.label === key);
                    if (!cap) continue;
                    check(cap.height === m.keycapHeight && cap.width >= cap.height, "compact keycap " + key);
                    check(geometry(cap).y + cap.height / 2 === footer.y + footer.height / 2, "keycap centered " + key);
                    check(Qt.colorEqual(cap.color, root.theme.hover) && cap.border.width === 1, "keycap theme");
                }
                const esc = findChild(footerRow, item => item.label === "Esc");
                check(esc && geometry(esc).x < card.width / 2, "Escape on left");
                const action = findChild(footerRow, item => item.label === "↵" && geometry(item).x > card.width / 2);
                if (action) check(geometry(action).x + action.width === card.width - m.footerInset, "action on right " + JSON.stringify(geometry(action)) + " expected " + (card.width - m.footerInset));
                CHECK_MENU
                console.log("CHROME_RESULT " + JSON.stringify({
                    header, field, footer, width: card.width, height: card.height,
                    screen: [panel.screen.width, panel.screen.height], dpr: panel.devicePixelRatio,
                    font: [resolvedFont.family, resolvedFont.styleName, resolvedFont.weight]
                }));
                card.grabToImage(result => {
                    if (!result.saveToFile(OUTPUT)) throw new Error("capture failed");
                    console.log("CHROME PASS");
                    FINISH
                });
            } catch (error) { console.error("CHROME FAIL " + error); Qt.quit(); }
        }
    }
'''

HOSTS = [
    dict(name='Build server', displayUser='deploy', hostname='build.example.test', alias='build', port=22),
    dict(name='Staging', displayUser='alex', hostname='staging.example.test', alias='staging', port=2222),
    dict(name='Home lab', displayUser='admin', hostname='lab.example.test', alias='lab', port=22),
]
CASES = [
    ('app_launcher', ''), ('workspace_layout', ''), ('web_search', ''),
    ('wallpaper_picker', 'few'), ('wallpaper_picker', 'many'),
    ('ssh_manager', 'list'), ('ssh_manager', 'locked'), ('ssh_manager', 'form'), ('ssh_manager', 'settings')
]


def send_wallpapers(listener, items, select):
    listener.settimeout(5)
    connection, _ = listener.accept()
    with connection:
        connection.settimeout(5)
        connection.sendall((json.dumps({'items': items}) + '\n').encode())
        if select:
            with connection.makefile() as requests:
                return json.loads(requests.readline())
        # Keep the session open until the rendered capture is finished.
        assert not connection.recv(1)


reference = None
results = {}
for name, state in CASES:
    tag = '_'.join(filter(None, [name, state]))
    with tempfile.TemporaryDirectory(prefix='spotlight-chrome-test-') as temp:
        folder = Path(temp)
        config = folder / 'config'
        (config / 'quickshell').mkdir(parents=True)
        (config / 'quickshell/shared').symlink_to(SHARED)
        (config / 'hypr').symlink_to(Path.home() / '.config/hypr')
        (config / 'qt6ct').symlink_to(Path.home() / '.config/qt6ct')
        (config / 'arch').mkdir()
        (config / 'arch/icons').symlink_to(REPO / 'assets/icons')
        shell_dir = REPO / '.config/quickshell' / name
        for dependency in shell_dir.iterdir():
            if dependency.is_symlink() and dependency.name != 'SpotlightPopup.qml':
                (folder / dependency.name).symlink_to(dependency.resolve(strict=True))
        popup = (SHARED / 'SpotlightPopup.qml').read_text().replace('active: popup.opened && popup.visible', 'active: false')
        popup = popup.replace('visible ? WlrKeyboardFocus.OnDemand : WlrKeyboardFocus.None', 'WlrKeyboardFocus.None')
        (folder / 'SpotlightPopup.qml').write_text(popup)
        source = re.sub(r'(name: ")(launcher|workspaceLayout|search|wallpaper|ssh)(")',
                        r'\1chrome-\2\3', (shell_dir / 'shell.qml').read_text())
        if name == 'ssh_manager':
            source = source.replace('if (themeReady && opened && !activeBackend) spawnBackend()', '')
        prepare = ''
        check_menu = ''
        if name == 'ssh_manager':
            prepare = 'root.backendReady = true; root.vaultExists = true; '
            if state != 'locked':
                prepare += f'root.unlocked = true; root.view = "{state}"; root.hosts = {json.dumps(HOSTS)}'
            if state == 'list':
                check_menu = 'check(hostList.itemAtIndex(0).children[0].children[0].width === m.hostIconSize, "SSH icon size");'
        if name == 'app_launcher':
            check_menu = 'check(resultList.itemAtIndex(0).children[0].children[0].width === m.applicationIconSize, "app icon size");'
        if name == 'workspace_layout':
            check_menu = 'check(resultList.itemAtIndex(0).children[0].children[0].width === m.layoutIconSize, "layout icon size");'
        if name == 'wallpaper_picker':
            path = REPO / 'assets/wallpapers/graphite-blue-alpine-lake.png'
            fixture = [dict(key=str(i), name=f'Wallpaper {i}', thumbnail=str(path))
                       for i in range(3 if state == 'few' else 30)]
            check_menu = '''
                check(grid.columns === 4, "four wallpaper columns");
                check(grid.count === root.snapshot.items.length, "wallpaper model loaded");
                if (grid.count <= grid.columns) {
                    check(grid.height === grid.cellHeight - m.gridGap, "single row has no empty space");
                } else {
                    check(grid.height < grid.contentHeight, "later rows scroll");
                    root.select(grid.count - 1);
                    check(grid.contentY > 0, "last wallpaper reachable");
                    root.select(0);
                }
            '''
        replacements = {
            'CHECK_SEARCH': 'true' if state in ['', 'list', 'few', 'many'] else 'false',
            'PREPARE': prepare, 'SEARCH': 'searchInput' if name == 'ssh_manager' else 'search',
            'OUTPUT': json.dumps(str(OUTPUT / (tag + '.png'))),
            'WIDTH': 'm.wallpaperWidth' if name == 'wallpaper_picker' else 'm.popupWidth',
            'DIVIDERS': '1' if name == 'web_search' else '2', 'CHECK_MENU': check_menu,
            'FINISH': 'root.applySelection(1); Qt.callLater(Qt.quit);' if tag == 'wallpaper_picker_few' else 'Qt.quit();'
        }
        harness = HARNESS
        for marker, value in replacements.items():
            harness = harness.replace(marker, value)
        (folder / 'shell.qml').write_text(source.rstrip()[:-1] + harness + '\n}\n')
        env = {**os.environ, 'XDG_CONFIG_HOME': str(config), 'ARCH_LAUNCHER_PRELOAD': '0', 'ARCH_SSH_PRELOAD': '0'}
        command = ['qs', '--no-color', '-p', str(folder)]
        if name == 'wallpaper_picker':
            socket_path = str(folder / 'wallpaper')
            env.update(ARCH_WALLPAPER_TITLE='Wallpaper', ARCH_WALLPAPER_SOCKET=socket_path)
            with socket.socket(socket.AF_UNIX) as listener, ThreadPoolExecutor(1) as backend:
                listener.bind(socket_path)
                listener.listen(1)
                selected = backend.submit(send_wallpapers, listener, fixture, state == 'few')
                result = subprocess.run(command, env=env, capture_output=True, text=True, timeout=10)
                expected = {'index': 1, 'preview': False} if state == 'few' else None
                assert selected.result() == expected
        else:
            result = subprocess.run(command, env=env, capture_output=True, text=True, timeout=10)
        log = result.stdout + result.stderr
        (OUTPUT / (tag + '.log')).write_text(log)
        assert result.returncode == 0 and 'CHROME PASS' in log and 'CHROME FAIL' not in log, log
        assert not any(error in log for error in ['Binding loop', 'ReferenceError', 'TypeError', 'Unable to assign']), log
        data = json.loads(next(line.split('CHROME_RESULT ', 1)[1] for line in log.splitlines() if 'CHROME_RESULT ' in line))
        if reference is None:
            reference = data
        if state in ['', 'list', 'few', 'many']:
            for field in ('x', 'y', 'height', 'baseline'):
                assert abs(data['field'][field] - reference['field'][field]) < .01, (name, field, data, reference)
        results[tag] = data
        print('PASS', tag, f"{data['width']}×{data['height']} logical px, DPR {data['dpr']}", data['font'])
(OUTPUT / 'geometry.json').write_text(json.dumps(results, indent=2) + '\n')
print('Captures:', OUTPUT)
