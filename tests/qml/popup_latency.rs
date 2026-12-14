use super::*;
const HARNESS: &str = r###"
    property int perfStep: 0
    property double perfStart: Date.now()
    property bool perfCapturing: false
    property bool perfSeen: false
    Connections {
        target: panel.contentItem.Window.window
        function onFrameSwapped() {
            if (!panel.visible || card.opacity <= 0) return;
            if (panel.opened && !root.perfSeen) {
                root.perfSeen = true;
                console.log("PERF_BUFFER step=" + root.perfStep + " ms=" + (Date.now() - root.perfStart));
            }
            if (card.width <= 0 || card.height <= 0 || (panel.opened && panel.dynamicHeight
                    && card.height !== Math.min(panel.heightLimit, Math.ceil(panel.naturalContentHeight))))
                throw new Error("Intermediate popup geometry " + card.width + "x" + card.height);
        }
    }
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
            if (panel.visible || root.wanted) throw new Error("hidden popup retained active state");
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
            if (panel.visible || root.wanted) throw new Error("hidden popup retained visibility/grab");
            root.perfStart = Date.now();
            root.perfSeen = false;
            root.toggle(root.popupScreen, root.popupTop, root.popupLeft);
            perfDriver.start();
        }
    }
"###;
const NEXT: &str = r###"if (perfStep >= 9) { root.close(); perfIdleCheck.start(); return; }
            root.close();
            if (perfStep % 2 === 0) {
                // Reopen before the departure animation finishes, then close again.
                root.toggle(root.popupScreen, root.popupTop, root.popupLeft);
                root.close();
            }
            perfReopen.start();"###;
#[test]
#[ignore = "Wayland and Quickshell"]
fn popup_latency() {
    let baseline = env::var_os("ARCH_POPUP_BASELINE").is_some();
    for (component, key) in [
        ("waybar/calendar", "CALENDAR_EXECUTABLE"),
        ("quickshell/battery_menu", "BATTERY_MENU_EXECUTABLE"),
    ] {
        let tmp = tempdir().unwrap();
        let dir = tmp.path().join("popup");
        copy(format!(".config/{component}"), &dir);
        let shell = dir.join("shell.qml");
        let source = if baseline {
            run(Command::new("git").args(["show", &format!("HEAD:.config/{component}/shell.qml")]))
        } else {
            read(&shell)
        };
        let source = source
            .replace("id: panel", "id: panel; focusEnabled: false")
            .replace("name: \"calendar\"", "name: \"perf-calendar\"")
            .replace("name: \"batteryMenu\"", "name: \"perf-batteryMenu\"");
        let battery = component.ends_with("battery_menu");
        let mut harness = HARNESS
            .replace(
                "PERF_READY",
                if battery {
                    "(root.statusReady || root.statusUnavailable)"
                } else {
                    "(root.cells.length === 42)"
                },
            )
            .replace("PERF_NEXT", if baseline { "Qt.quit();" } else { NEXT })
            .replace(
                "root.popupTop, root.popupLeft",
                if battery {
                    "root.popupTop, root.popupLeft, root.popupBottom"
                } else {
                    "root.popupTop, root.popupBottom"
                },
            );
        if baseline {
            harness.truncate(
                harness
                    .find("    Timer {\n        id: perfIdleCheck")
                    .unwrap(),
            );
        }
        inject(&shell, &source, &harness);
        let start = Instant::now();
        let log = profile(&dir, key);
        check_log(&log, "PERF_CAPTURE");
        println!("{component} {:?}\n{log}", start.elapsed());
        assert_eq!(
            log.matches("PERF_CAPTURE").count(),
            if baseline { 1 } else { 9 }
        );
        assert!(baseline || log.contains("CACHE_IDLE PASS"));
    }
}

// Sample the actual Quickshell process and its helpers while the popup is hidden.
fn ticks(pid: u32) -> u64 {
    let stat = read(format!("/proc/{pid}/stat"));
    let fields = stat.rsplit_once(") ").unwrap().1.split_whitespace();
    fields
        .skip(11)
        .take(2)
        .map(|n| n.parse::<u64>().unwrap())
        .sum()
}
fn kib(pid: &str, file: &str, key: &str) -> Option<u64> {
    let data = fs::read_to_string(format!("/proc/{pid}/{file}")).ok()?;
    data.lines()
        .find(|line| line.starts_with(key))?
        .split_whitespace()
        .nth(1)?
        .parse()
        .ok()
}
fn profile(dir: &Path, key: &str) -> String {
    let start = Instant::now();
    let log_path = dir.join("perf.log");
    let file = fs::File::create(&log_path).unwrap();
    let mut process = Process(
        Command::new("qs")
            .args(["--no-color", "-p"])
            .arg(dir)
            .env(key, ARCH)
            .stdout(file.try_clone().unwrap())
            .stderr(file)
            .spawn()
            .unwrap(),
    );
    let pid = process.0.id();
    let mut first = false;
    let mut sampled = false;
    let mut idle = None;
    let mut log = String::new();
    let mut stream = fs::File::open(&log_path).unwrap();
    loop {
        stream.read_to_string(&mut log).unwrap();
        if !first && log.contains("PERF_CAPTURE") {
            println!("First rendered card after {:?}", start.elapsed());
            first = true;
        }
        if !sampled && idle.is_none() && log.contains("CACHE_IDLE_SAMPLE") {
            idle = Some((Instant::now(), ticks(pid)));
        }
        if let Some((when, initial)) = idle
            && when.elapsed() >= Duration::from_millis(900)
        {
            let hz = run(Command::new("getconf").arg("CLK_TCK"))
                .trim()
                .parse::<f64>()
                .unwrap();
            let cpu = 100. * (ticks(pid) - initial) as f64 / hz / when.elapsed().as_secs_f64();
            let children = read(format!("/proc/{pid}/task/{pid}/children"));
            let pids = format!("{pid} {children}");
            let pss: u64 = pids
                .split_whitespace()
                .filter_map(|p| kib(p, "smaps_rollup", "Pss:"))
                .sum();
            let rss = kib(&pid.to_string(), "status", "VmRSS:").unwrap();
            println!("Hidden popup RSS {rss} KiB, PSS including helpers {pss} KiB, CPU {cpu:.2}%");
            idle = None;
            sampled = true;
        }
        if let Some(status) = process.0.try_wait().unwrap() {
            stream.read_to_string(&mut log).unwrap();
            assert!(status.success(), "{log}");
            return log;
        }
        assert!(start.elapsed().as_secs() < 15, "{log}");
        sleep(5);
    }
}
