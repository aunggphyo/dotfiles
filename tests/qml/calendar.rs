use super::*;
const HARNESS: &str = r###"
    property int step: 0
    Timer {
        interval: 210; running: true; repeat: true
        onTriggered: {
            if (!root.theme.surface) return;
            const row = {title: "<test>", time: "All day", holiday: true, url: ""};
            const fixture = {connected: true, configured: true, status: "Synced",
                first: "2001-01-01", last: "2100-01-01", account: "Fixture", days: {},
                countries: {mm: "Myanmar"}, prefs: {country: "mm", personal: true, interval: 5},
                calendars: [{id: "fixture", name: "Personal", visible: true}]};
            function check(ok) { if (!ok) throw new Error("calendar step " + root.step); }
            check(card.width === 484 && root.cells.length === 42);
            switch (root.step++) {
            case 0:
                check(card.height === 284);
                agenda.snapshot = {configured: true, status: "Not connected"}; break;
            case 1:
                check(!agenda.connected && card.height === 284);
                agenda.snapshot = {status: "Connecting to Google"}; break;
            case 2:
                check(agenda.connecting && card.height === 294);
                agenda.snapshot = fixture; break;
            case 3:
                check(agenda.covered && !agenda.rows.length && card.height === 352);
                fixture.days[agenda.key] = Array(12).fill(row);
                agenda.snapshot = fixture; break;
            case 4:
                check(agenda.rows.length === 12 && agenda.dots(root.selected).length === 1 && card.height === 520);
                agenda.settings = true; break;
            case 5:
                check(card.height > 400);
                agenda.settings = false;
                agenda.snapshot = Object.assign({}, agenda.snapshot, {status: "Offline"}); break;
            case 6:
                check(agenda.rows.length === 12 && agenda.syncLabel === "Offline");
                agenda.snapshot = {connected: true, status: "Offline"}; break;
            case 7:
                check(!agenda.covered);
                agenda.snapshot = {connected: true, status: "Reconnect"}; break;
            case 8:
                check(agenda.reconnect);
                for (let i=0; i<20; i++) { root.close(); root.toggle(root.popupScreen, root.popupTop, false); }
                break;
            default:
                check(panel.visible && card.height > 0);
                console.log("CALENDAR PASS"); Qt.quit();
            }
        }
    }
"###;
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
    inject(&shell, &source, HARNESS);
    let agenda = dir.join("Agenda.qml");
    fs::write(
        &agenda,
        read(&agenda).replace("running: true", "running: false"),
    )
    .unwrap();
    render(
        qs(&dir).env("CALENDAR_EXECUTABLE", "/usr/bin/true"),
        "CALENDAR PASS",
    );
}

#[test]
#[ignore = "Wayland and Quickshell"]
fn event_dispatch() {
    let tmp = tempdir().unwrap();
    let dir = tmp.path().join("calendar");
    copy(".config/waybar/calendar", &dir);
    let shell = dir.join("shell.qml");
    let source = read(&shell)
        .replace("name: \"calendar\"", "name: \"calendar-event-qa\"")
        .replace("centered: true", "centered: true; focusEnabled: false")
        .replace("target: \"calendar\"", "target: \"calendarEventQA\"");
    let agenda = dir.join("Agenda.qml");
    fs::write(
        &agenda,
        read(&agenda)
            .replace("running: true", "running: false")
            .replace(
                "id: eventButton",
                "id: eventButton; objectName: \"eventRow\"",
            ),
    )
    .unwrap();
    let helper = tmp.path().join("helper");
    fs::write(
        &helper,
        r#"#!/bin/sh
[ "$2" = --open-event ] || exit 0
read -r link
echo "$link" >> "$EVENT_REQUESTS"
case "$link" in
    *failure*) exit 1 ;;
    *) echo '{"dispatched":true,"classes":["calendar-test.invalid"]}' ;;
esac
"#,
    )
    .unwrap();
    fs::set_permissions(&helper, fs::Permissions::from_mode(0o700)).unwrap();
    inject(
        &shell,
        &source,
        r###"
        property int step: 0
        function row(item) {
            if (item.objectName === "eventRow") return item;
            for (const child of item.children) {
                const found = row(child);
                if (found) return found;
            }
            return null;
        }
        Timer {
            running: true; repeat: true; interval: 100
            onTriggered: {
                if (!root.theme.surface) return;
                const event = {title: "Fixture", time: "All day", holiday: true, url: ""};
                function show(id) {
                    event.url = id ? "https://www.google.com/calendar/event?eid=" + id : "";
                    const days = {}; days[agenda.key] = [event];
                    agenda.snapshot = {connected:true,days:days,status:"Synced"};
                }
                switch (root.step) {
                case 0:
                    if (!panel.visible) return;
                    show(""); break;
                case 1:
                    if (!root.row(agenda)) return;
                    root.row(agenda).clicked();
                    if (!agenda.eventError || !root.wanted) throw new Error("Missing link");
                    show("failure"); break;
                case 2:
                    root.row(agenda).clicked(); break;
                case 3:
                    if (root.pendingLink || opener.running) return;
                    if (!agenda.eventError || !root.wanted) throw new Error("Failed dispatch");
                    show("instance"); break;
                case 4:
                    root.row(agenda).clicked();
                    root.row(agenda).clicked(); break;
                default:
                    if (panel.visible || root.wanted) return;
                    console.log("EVENT PASS"); Qt.quit();
                }
                root.step++;
            }
        }
    "###,
    );
    let requests = tmp.path().join("requests");
    render(
        qs(&dir)
            .env("CALENDAR_EXECUTABLE", helper)
            .env("EVENT_REQUESTS", &requests),
        "EVENT PASS",
    );
    assert_eq!(
        read(&requests),
        "\"https://www.google.com/calendar/event?eid=failure\"\n\"https://www.google.com/calendar/event?eid=instance\"\n"
    );
}
