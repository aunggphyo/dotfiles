use super::*;

#[test]
#[ignore = "Wayland and Quickshell"]
fn calendar() {
    let tmp = tempdir().unwrap();
    let dir = tmp.path().join("calendar");
    copy(".config/waybar/calendar", &dir);
    let shell = dir.join("shell.qml");
    let source = read(&shell)
        .replace("name: \"calendar\"", "name: \"calendar-qa\"")
        .replace("centered: true", "centered: true; focusEnabled: false")
        .replace("target: \"calendar\"", "target: \"calendarQA\"");
    inject(
        &shell,
        &source,
        r###"
        Timer {
            interval: 150; running: true; repeat: true
            onTriggered: {
                if (!panel.visible || !root.theme.surface) return;
                if (card.width !== 484 || card.height !== 280 || root.cells.length !== 42)
                    throw new Error("Calendar geometry");
                root.requestMonth(2024, 11);
                root.changeMonth(1);
                if (root.month.getFullYear() !== 2025 || root.month.getMonth() !== 0)
                    throw new Error("Month navigation");
                root.goToday();
                if (root.selected.toDateString() !== root.today.toDateString())
                    throw new Error("Today");
                for (let i = 0; i < 20; i++) {
                    root.close();
                    root.toggle(root.popupScreen, root.popupTop, false);
                }
                if (!root.wanted) throw new Error("Reopen");
                console.log("CALENDAR PASS");
                Qt.quit();
            }
        }
    "###,
    );
    render(
        qs(&dir).env("CALENDAR_EXECUTABLE", "/usr/bin/true"),
        "CALENDAR PASS",
    );
}
