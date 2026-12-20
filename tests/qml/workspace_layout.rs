use super::*;
const HARNESS: &str = r###"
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
        interval: 350
        running: true
        repeat: true
        onTriggered: {
            if (!root.themeReady || !root.activeLayout) return;
            try {
                const expectedCounts = [4, 2, 1, 0, 4];
                const count = expectedCounts[root.testStep];
                root.check(root.results.length === count, "case-insensitive name filtering");
                root.check(resultList.rowHeight === 46, "Spotlight row height");
                root.check(root.metrics.itemPaddingY === 5, "Spotlight vertical padding");
                root.check(resultList.spacing === 1, "Spotlight row gap");
                const visible = Math.max(1, count);
                if (panel.animatedPopupHeight !== Math.round(panel.naturalContentHeight) || resultList.height !== resultList.implicitHeight) return;
                root.check(resultList.height === visible * 46 + (visible - 1), "dynamic list height " + resultList.height + " expected " + (visible * 46 + visible - 1));
                root.check(panel.height === panel.maximumPopupHeight + 2 * root.metrics.screenInset && card.height === panel.animatedPopupHeight, "stable window and dynamic card height");
                root.check(card.width === root.metrics.popupWidth, "Spotlight popup width");
                root.check(card.radius === root.theme.panelRadius, "shared popup radius");
                root.check(root.activeLayout === "master", "backend active state");
                for (let i = 0; i < count; ++i) {
                    const row = resultList.itemAtIndex(i);
                    root.check(!!row && row.height === 46, "full delegate geometry");
                    const content = row.children[0];
                    const icon = content.children[0];
                    const nameGroup = content.children[1].children[0];
                    const name = nameGroup.children[0];
                    const dot = nameGroup.children[1];
                    const description = content.children[2];
                    root.check(content.x === 10 && content.width === row.width - 20, "horizontal padding");
                    root.check(content.y === 5 && content.height === 36, "vertical padding " + content.y + " " + content.height);
                    root.check(icon.width === 28 && icon.height === 28, "Spotlight icon dimensions");
                    root.check(icon.children[0].status === Image.Ready, "vector icon loaded");
                    root.check(dot.width === 5 && dot.height === 5, "active dot size");
                    root.check(Qt.colorEqual(dot.color, root.theme.success), "theme success color");
                    root.check(dot.opacity === (row.modelData.id === "master" ? 1 : 0), "active indicator");
                    root.check(description.text === row.modelData.description, "right-side description");
                    root.check(Math.abs(icon.y + icon.height / 2 - 18) < 0.1, "icon centered");
                    root.check(Math.abs(description.y + description.height / 2 - 18) < 0.6, "description centered");
                    root.check(Math.abs(nameGroup.parent.y + nameGroup.y + nameGroup.height / 2 - 18) < 0.6, "name/dot centered");
                    const positions = [icon.x, name.x, name.width, dot.x, description.x];
                    root.activeLayout = row.modelData.id === "master" ? "dwindle" : row.modelData.id;
                    root.check(JSON.stringify(positions) === JSON.stringify([icon.x, name.x, name.width, dot.x, description.x]), "no active-state layout shift");
                    root.activeLayout = "master";
                    root.selectedIndex = i;
                    root.check(row.selected && Qt.colorEqual(icon.color, root.theme.hoverText), "Spotlight keyboard selection");
                    root.check(Qt.colorEqual(row.color, root.theme.hover) && Qt.colorEqual(name.color, root.theme.hoverText), "immediate selection colors");
                    if (i > 0)
                        root.check(Qt.colorEqual(resultList.itemAtIndex(i - 1).color, "transparent"), "previous highlight cleared immediately");
                    root.check(root.activeLayout === "master", "selection independent of active layout");
                    root.check(row.contains(Qt.point(1, 1)) && row.contains(Qt.point(row.width - 1, 45)), "full padded mouse area");
                }
                if (count) {
                    root.selectedIndex = 0;
                    root.moveSelection(-1);
                    root.check(root.selectedIndex === count - 1, "keyboard wrap");
                    root.moveSelection(1);
                    root.check(root.selectedIndex === 0, "keyboard wrap back");
                }
                if (count === 4) {
                    const first = resultList.itemAtIndex(0);
                    const results = root.results;
                    const height = card.height;
                    const pointer = Qt.point(42, 80);
                    panel.hoverIndex(2, pointer);
                    root.check(root.selectedIndex === 2 && resultList.itemAtIndex(2).selected, "immediate hover");
                    for (let step = 1; step <= 101; ++step) {
                        root.moveSelection(1);
                        panel.hoverIndex(2, pointer);
                        root.check(root.selectedIndex === (2 + step) % count, "every key handled despite stationary pointer");
                    }
                    panel.hoverIndex(0, Qt.point(43, 80));
                    root.check(first.selected && first === resultList.itemAtIndex(0) && root.results === results, "hover retained delegates and results");
                    root.check(card.height === height && resultList.contentY === resultList.originY, "stable viewport during navigation");
                }
                root.check(openButton.enabled === (count > 0), "empty result apply disabled");
                console.log("SELECTOR PASS query=" + search.text + " results=" + count + " card=" + card.width + "x" + card.height);
                if (root.testStep === 0 || root.testStep === 2) {
                    const file = Quickshell.env("SELECTOR_TEST_OUTPUT") + (count === 4 ? "/all.png" : "/single.png");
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
"###;
const BACKEND: &str = r###"#!/bin/sh
case "$*" in
  'changelayout --current') printf 'master\n';;
  'hyprlayoutmodule --monocle') printf '%s\n' "$*" > "$SELECTOR_TEST_OUTPUT/applied";;
  *) exit 9;;
esac
"###;
#[test]
#[ignore = "Wayland and Quickshell"]
fn workspace_layout() {
    let tmp = tempdir().unwrap();
    let dir = tmp.path();
    let backend = dir.join("arch-fixture");
    script(&backend, BACKEND);
    let source = spotlight(dir, "workspace_layout")
        .replace(
            r#"Quickshell.env("HOME") + "/.local/bin/arch""#,
            &json!(backend).to_string(),
        )
        .replace(
            r#""file://" + root.configHome + "/arch/icons/workspace-layout/""#,
            &format!(r#""file://{ROOT}/assets/icons/workspace-layout/""#),
        )
        .replace(
            "if (code === 0 && status === 0) root.setOpened(false);",
            "if (code === 0 && status === 0) Qt.quit();",
        );
    assert!(source.contains(backend.to_str().unwrap()));
    inject(&dir.join("shell.qml"), &source, HARNESS);
    let log = render(qs(dir).env("SELECTOR_TEST_OUTPUT", dir), "SELECTOR PASS");
    assert_eq!(log.matches("SELECTOR PASS").count(), 5, "{log}");
    assert!(!log.contains("SELECTOR FAIL") && !log.contains("No such file"));
    assert_eq!(
        read(dir.join("applied")).trim(),
        "hyprlayoutmodule --monocle"
    );
    for file in ["all.png", "single.png"] {
        assert!(dir.join(file).is_file());
    }
}
