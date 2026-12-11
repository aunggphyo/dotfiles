#!/usr/bin/env python3
"""Validate the real selector QML with a fake layout backend in a Wayland session."""
import os
from pathlib import Path
import subprocess
import tempfile

REPO = Path(__file__).resolve().parents[2]
SELECTOR = REPO / '.config/quickshell/workspace_layout'

HARNESS = r'''
    property int testStep: 0
    property var testQueries: ["", "m", "DWIN", "no-such-layout", ""]
    function check(condition, message) {
        if (!condition) throw new Error(message);
    }
    function advance() {
        root.testStep++;
        if (root.testStep === root.testQueries.length) {
            search.text = "Monocle";
            root.applyLayout(0);
            validationTimer.stop();
        } else {
            search.text = root.testQueries[root.testStep];
            validationTimer.restart();
        }
    }
    Timer {
        id: validationTimer
        interval: 500
        running: true
        repeat: true
        onTriggered: {
            if (!root.themeReady || !root.activeLayout) return;
            try {
                const expectedCounts = [4, 2, 1, 0, 4];
                const count = expectedCounts[root.testStep];
                root.check(root.results.length === count, "case-insensitive name filtering");
                root.check(resultList.rowHeight === 52, "Spotlight row height");
                root.check(resultList.rowPaddingY === 6, "Spotlight vertical padding");
                root.check(resultList.spacing === 2, "Spotlight row gap");
                const visible = Math.max(1, count);
                root.check(resultList.height === visible * 52 + (visible - 1) * 2, "dynamic list height");
                root.check(panel.height === card.height + 36, "dynamic popup height");
                root.check(card.width === panel.cardWidth, "Spotlight popup width");
                root.check(card.radius === root.theme.panelRadius, "shared popup radius");
                root.check(root.activeLayout === "master", "backend active state");
                for (let i = 0; i < count; ++i) {
                    const row = resultList.itemAtIndex(i);
                    root.check(!!row && row.height === 52, "full delegate geometry");
                    const content = row.children[0];
                    const icon = content.children[0];
                    const nameGroup = content.children[1].children[0];
                    const name = nameGroup.children[0];
                    const dot = nameGroup.children[1];
                    const description = content.children[2];
                    root.check(content.x === 10 && content.width === row.width - 20, "horizontal padding");
                    root.check(content.y === 6 && content.height === 40, "vertical padding");
                    root.check(icon.width === 40 && icon.height === 40, "Spotlight icon dimensions");
                    root.check(icon.children[0].status === Image.Ready, "vector icon loaded");
                    root.check(dot.width === 5 && dot.height === 5, "active dot size");
                    root.check(Qt.colorEqual(dot.color, root.theme.success), "theme success color");
                    root.check(dot.opacity === (row.modelData.id === "master" ? 1 : 0), "active indicator");
                    root.check(description.text === row.modelData.description, "right-side description");
                    root.check(Math.abs(icon.y + icon.height / 2 - 20) < 0.1, "icon centered");
                    root.check(Math.abs(description.y + description.height / 2 - 20) < 0.6, "description centered");
                    root.check(Math.abs(nameGroup.y + nameGroup.height / 2 - 20) < 0.6, "name/dot centered");
                    const positions = [icon.x, name.x, name.width, dot.x, description.x];
                    root.activeLayout = row.modelData.id === "master" ? "dwindle" : row.modelData.id;
                    root.check(JSON.stringify(positions) === JSON.stringify([icon.x, name.x, name.width, dot.x, description.x]), "no active-state layout shift");
                    root.activeLayout = "master";
                    root.selectedIndex = i;
                    root.check(row.selected && row.border.width === 1 && row.color.toString() === root.highlight.toString(), "Spotlight keyboard selection");
                    root.check(root.activeLayout === "master", "selection independent of active layout");
                    root.check(row.contains(Qt.point(1, 1)) && row.contains(Qt.point(row.width - 1, 51)), "full padded mouse area");
                }
                if (count) {
                    root.selectedIndex = 0;
                    root.moveSelection(-1);
                    root.check(root.selectedIndex === count - 1, "keyboard wrap");
                    root.moveSelection(1);
                    root.check(root.selectedIndex === 0, "keyboard wrap back");
                }
                root.check(openButton.enabled === (count > 0), "empty result apply disabled");
                console.log("SELECTOR PASS query=" + search.text + " results=" + count + " card=" + card.width + "x" + card.height);
                if (root.testStep === 0 || root.testStep === 2) {
                    const file = "file://" + Quickshell.env("SELECTOR_TEST_OUTPUT") + (count === 4 ? "/all.png" : "/single.png");
                    stop();
                    card.grabToImage(result => {
                        result.saveToFile(file);
                        root.advance();
                    });
                    return;
                }
                root.advance();
            } catch (error) {
                console.error("SELECTOR FAIL " + error);
                Qt.quit();
            }
        }
    }
'''

with tempfile.TemporaryDirectory(prefix='workspace-selector-') as temporary:
    folder = Path(temporary)
    output = Path(tempfile.mkdtemp(prefix='workspace-selector-ui-'))
    backend = folder / 'arch-fixture'
    backend.write_text('''#!/bin/sh
case "$*" in
  'changelayout --current') printf 'master\\n';;
  'hyprlayoutmodule --monocle') printf '%s\\n' "$*" > "$SELECTOR_TEST_OUTPUT/applied";;
  *) exit 9;;
esac
''')
    backend.chmod(0o755)
    for name in ['Lucide.js', 'LucideIcon.qml', 'PopupTheme.qml']:
        (folder / name).symlink_to(REPO / '.config/quickshell/shared' / name)
    source = (SELECTOR / 'shell.qml').read_text()
    source = source.replace('Quickshell.env("HOME") + "/.local/bin/arch"', '"' + str(backend) + '"')
    source = source.replace('"file://" + root.configHome + "/arch/icons/workspace-layout/"', '"file://' + str(REPO / 'assets/icons/workspace-layout') + '/"')
    # Keep the validation surface from taking keyboard focus from the user's apps.
    source = source.replace('import "../shared" as Spotlight', 'import "file:' + str(REPO / '.config/quickshell/shared') + '" as Spotlight')
    source = source.replace('active: root.opened && panel.visible', 'active: false')
    source = source.replace('root.opened ? WlrKeyboardFocus.OnDemand : WlrKeyboardFocus.None', 'WlrKeyboardFocus.None')
    source = source.replace('enabled: root.opened && panel.visible && search.activeFocus', 'enabled: false')
    source = source.replace('if (code === 0 && status === 0) root.setOpened(false);', 'if (code === 0 && status === 0) Qt.quit();')
    source = source.rstrip()[:-1] + HARNESS + '\n}\n'
    (folder / 'shell.qml').write_text(source)
    result = subprocess.run(
        ['qs', '--no-color', '-p', str(folder)],
        env={**os.environ, 'SELECTOR_TEST_OUTPUT': str(output)},
        text=True, capture_output=True, timeout=15,
    )
    log = result.stdout + result.stderr
    print(log)
    assert result.returncode == 0, result.returncode
    assert log.count('SELECTOR PASS') == 5 and 'SELECTOR FAIL' not in log, log
    assert not any(error in log for error in ['Failed to load', 'Binding loop', 'Cannot assign', 'No such file']), log
    assert (output / 'applied').read_text().strip() == 'hyprlayoutmodule --monocle'
    assert all((output / name).is_file() for name in ['all.png', 'single.png'])
    print('PASS: geometry, vectors, active state, search, keyboard navigation and apply dispatch')
    print('UI captures:', output)
