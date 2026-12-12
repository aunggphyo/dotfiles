use super::*;
fn media(dir: &Path) {
    for (lang, line) in [("en", "Arch subtitle fixture"), ("fr", "Sous-titre Arch")] {
        fs::write(
            dir.join(format!("{lang}.srt")),
            format!("1\n00:00:00,000 --> 00:00:19,000\n{line}\n"),
        )
        .unwrap();
    }
    fs::write(
        dir.join("chapters.txt"),
        r#";FFMETADATA1
[CHAPTER]
TIMEBASE=1/1000
START=0
END=8000
title=Opening
[CHAPTER]
TIMEBASE=1/1000
START=8000
END=16000
title=Middle
[CHAPTER]
TIMEBASE=1/1000
START=16000
END=20000
title=Credits
"#,
    )
    .unwrap();
    run(Command::new("ffmpeg")
        .current_dir(dir)
        .args(["-v", "error", "-y"])
        .args([
            "-f",
            "lavfi",
            "-i",
            "color=c=0x344555:s=960x540:r=10:d=20",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=20",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=660:duration=20",
            "-i",
            "en.srt",
            "-i",
            "fr.srt",
            "-i",
            "chapters.txt",
            "-map_chapters",
            "5",
            "-map",
            "0:v",
            "-map",
            "1:a",
            "-map",
            "2:a",
            "-map",
            "3:s",
            "-map",
            "4:s",
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-c:a",
            "aac",
            "-c:s",
            "srt",
            "short.mkv",
        ]));
    run(Command::new("ffmpeg")
        .current_dir(dir)
        .args(["-v", "error", "-y"])
        .args([
            "-f",
            "lavfi",
            "-i",
            "color=c=0x344555:s=32x32:r=1:d=7201",
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "long.mkv",
        ]));
    run(Command::new("ffmpeg")
        .current_dir(dir)
        .args(["-v", "error", "-y"])
        .args([
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=10",
            "audio.wav",
        ]));
}
struct Player<'a> {
    socket: BufReader<UnixStream>,
    serial: u32,
    dir: &'a Path,
}
type Frame = (usize, usize, Vec<u8>);
#[derive(Clone, Copy)]
struct Layout {
    scale: f64,
    w: f64,
    h: f64,
    x: f64,
    y: f64,
    pw: f64,
}
impl Player<'_> {
    fn command(&mut self, cmd: Value) -> Value {
        self.serial += 1;
        writeln!(
            self.socket.get_mut(),
            "{}",
            json!({"command":cmd,"request_id":self.serial})
        )
        .unwrap();
        loop {
            let mut line = String::new();
            assert!(
                self.socket.read_line(&mut line).unwrap() > 0,
                "mpv disconnected during {cmd}"
            );
            let reply = parse(&line);
            if reply["request_id"] != self.serial {
                continue;
            }
            if reply["error"] == "property unavailable" {
                match cmd[1].as_str() {
                    Some("display-hidpi-scale") => return json!(1),
                    Some("osd-dimensions") => return json!({"w":0,"h":0}),
                    _ => {}
                }
            }
            if reply["error"] != "success" {
                eprintln!(
                    "{}",
                    read(self.dir.join("mpv.log"))
                        .lines()
                        .filter(|s| s.contains("][e]") || s.contains("short.mkv"))
                        .collect::<Vec<_>>()
                        .join("\n")
                );
            }
            assert_eq!(reply["error"], "success", "{cmd}: {reply}");
            return reply["data"].clone();
        }
    }
    fn get(&mut self, p: &str) -> Value {
        self.command(json!(["get_property", p]))
    }
    fn num(&mut self, p: &str) -> f64 {
        self.get(p).as_f64().unwrap()
    }
    fn set(&mut self, p: &str, v: impl Into<Value>) {
        self.command(json!(["set_property", p, v.into()]));
        sleep(60);
    }
    fn key(&mut self, k: &str) {
        self.command(json!(["keypress", k]));
        sleep(120);
    }
    fn layout(&mut self) -> Layout {
        let mut last = None;
        let mut stable = 0;
        for _ in 0..40 {
            let d = self.get("osd-dimensions");
            let (w, h, scale) = (
                d["w"].as_f64().unwrap(),
                d["h"].as_f64().unwrap(),
                self.num("display-hidpi-scale"),
            );
            let current = Some((w, h, scale));
            if last == current && w > 0. && h > 0. {
                stable += 1;
            } else {
                stable = 0;
            }
            if stable >= 4 {
                let scale = (scale
                    * (w / (1920. * scale))
                        .min(h / (1080. * scale))
                        .powf(0.75)
                        .clamp(0.85, 1.6))
                .min(w / 272.)
                .min(h / 240.);
                let (w, h) = (w / scale, h / scale);
                let pw = (w - 16.).min(256.).max((w * 0.78).min(520.));
                return Layout {
                    scale,
                    w,
                    h,
                    x: (w - pw) / 2.,
                    y: h - 86.,
                    pw,
                };
            }
            last = current;
            sleep(100);
        }
        panic!("viewport did not settle")
    }
    fn point(&mut self, l: Layout, x: f64, y: f64) {
        self.command(json!([
            "mouse",
            (x * l.scale).round() as i32,
            (y * l.scale).round() as i32
        ]));
        sleep(60);
    }
    fn click(&mut self, l: Layout, x: f64, y: f64) {
        self.point(l, x, y);
        self.command(json!(["keypress", "MBTN_LEFT"]));
        sleep(320);
    }
    fn frame(&mut self, label: &str) -> Frame {
        let file = self.dir.join(format!("{label}.png"));
        self.command(json!(["screenshot-to-file", file, "window"]));
        pixels(&file)
    }
    fn volume_card(&mut self, l: Layout, initial: &Frame) {
        self.key("0");
        let (w, h, rgb) = self.frame("feedback");
        assert_eq!((w, h), (initial.0, initial.1));
        let mut changed = 0;
        for (i, (a, b)) in rgb
            .as_chunks::<3>()
            .0
            .iter()
            .zip(initial.2.as_chunks::<3>().0)
            .take(w * (h / 2))
            .enumerate()
        {
            if a == b {
                continue;
            }
            changed += 1;
            let x = (i % w) as f64 * l.w / w as f64;
            let y = (i / w) as f64 * l.h / h as f64;
            assert!(
                (x - l.w / 2.).abs() <= 131. && (22.0..=66.0).contains(&y),
                "misplaced volume OSD at {x},{y}"
            );
        }
        assert!(changed > 0);
    }
    fn feedback(&mut self, l: Layout) {
        let initial = self.frame("startup");
        let (w, h, rgb) = &initial;
        let offset = 3 * (w * (h / 8) + w / 4);
        for y in h / 40..h / 8 {
            for x in w / 4..3 * w / 4 {
                for k in 0..3 {
                    assert!(
                        rgb[3 * (y * w + x) + k].abs_diff(rgb[offset + k]) <= 8,
                        "unexpected startup OSD at {x},{y} in {w}x{h}"
                    );
                }
            }
        }
        self.volume_card(l, &initial);
        assert_eq!(self.num("volume"), 102.);
        if let Some(path) = env::var_os("ARCH_MPV_FEEDBACK_SCREENSHOT") {
            fs::copy(self.dir.join("feedback.png"), path).unwrap();
        }
        self.point(l, 10., 10.);
        self.key("WHEEL_UP");
        assert_eq!(self.num("volume"), 104.);
        for mute in [true, false] {
            self.key("m");
            assert_eq!(self.get("mute"), mute);
            assert_eq!(self.num("volume"), 104.);
        }
        for _ in 0..8 {
            self.command(json!(["keypress", "0"]));
        }
        sleep(120);
        assert_eq!(self.num("volume"), 120.);
        sleep(1550);
        let n = w * (h / 2) * 3;
        assert!(
            self.frame("hidden").2[..n] == rgb[..n],
            "OSD stayed visible"
        );
        for (key, prop, expected) in [
            ("Shift+RIGHT", "time-pos", 1.),
            ("Shift+LEFT", "time-pos", 0.),
            ("PGUP", "chapter", 1.),
            ("PGDWN", "chapter", 0.),
            ("]", "speed", 1.1),
            ("BS", "speed", 1.),
        ] {
            self.key(key);
            assert!(
                (self.num(prop) - expected).abs() < if prop == "time-pos" { 0.15 } else { 0.001 },
                "{key} {prop}"
            );
        }
        for (key, prop) in [
            ("2", "contrast"),
            ("4", "brightness"),
            ("6", "gamma"),
            ("8", "saturation"),
            ("Ctrl++", "audio-delay"),
            ("x", "sub-delay"),
        ] {
            self.key(key);
            assert!(self.num(prop) > 0., "{prop}");
            self.set(prop, 0);
        }
        self.set("hue", 17);
        assert_eq!(self.num("hue"), 17.);
        self.set("hue", 0);
        for (key, prop) in [("SHARP", "aid"), ("j", "sid")] {
            self.key(key);
            assert_eq!(self.num(prop), 2.);
        }
        self.set("aid", 1);
        self.set("sid", 1);
        self.key("SPACE");
        assert_eq!(self.get("pause"), false);
        self.key("p");
        assert_eq!(self.get("pause"), true);
    }
    fn pause_buttons(&mut self, l: Layout) {
        for vol in [0, 99, 100] {
            self.set("volume", vol);
            for paused in [false, true] {
                self.click(l, l.w / 2., l.y + 23.);
                assert_eq!(self.get("pause"), paused);
            }
        }
    }
    fn controls(&mut self, l: Layout) {
        let Layout { x, y, pw, .. } = l;
        self.pause_buttons(l);
        self.set("volume", 65);
        for muted in [true, false] {
            self.click(l, x + 26., y + 23.);
            assert_eq!(self.get("mute"), muted);
            assert_eq!(self.num("volume"), 65.);
        }
        self.point(l, x + 26., y + 23.);
        self.key("WHEEL_UP");
        assert_eq!(self.num("volume"), 70.);
        let timeline = |fraction: f64| x + 77.6 + (pw - 155.2) * fraction;
        self.click(l, timeline(0.371), y + 53.);
        assert!((self.num("time-pos") - self.num("duration") * 0.371).abs() < 0.15);
        self.point(l, timeline(0.123), y + 53.);
        self.command(json!(["keydown", "MBTN_LEFT"]));
        self.point(l, timeline(0.789), y + 53.);
        self.command(json!(["keyup", "MBTN_LEFT"]));
        sleep(200);
        assert!((self.num("time-pos") - self.num("duration") * 0.789).abs() < 0.15);
        self.set("pause", true);
        self.set("sub-visibility", false);
        let file = env::var_os("ARCH_MPV_TEST_SCREENSHOT")
            .map(PathBuf::from)
            .unwrap_or_else(|| self.dir.join("window.png"));
        self.command(json!(["screenshot-to-file", file, "window"]));
        self.click(l, x + pw - 23., y + 23.);
        assert_eq!(self.get("fullscreen"), true);
    }
    fn fullscreen(&mut self) {
        let l = self.layout();
        let Layout { x, y, pw, w, .. } = l;
        assert_eq!(pw, 520.);
        let baseline = self.frame("fullscreen");
        self.volume_card(l, &baseline);
        let menu = |offset: f64| (x + pw - offset - 320. + 22.).clamp(8., w - 328.) + 30.;
        self.click(l, x + pw - 89., y + 23.);
        self.click(l, menu(89.), y - 138. + 105.);
        assert_eq!(self.num("sid"), 2.);
        self.click(l, x + pw - 45., y + 23.);
        self.click(l, menu(45.), y - 194. + 77.);
        self.click(l, menu(45.), y - 138. + 105.);
        assert_eq!(self.num("aid"), 2.);
        for _ in 0..79 {
            self.command(json!(["loadfile", self.dir.join("short.mkv"), "append"]));
        }
        self.click(l, x + pw - 67., y + 23.);
        self.point(l, x + pw - 190., y - 80.);
        for _ in 0..10 {
            self.command(json!(["keypress", "WHEEL_DOWN"]));
        }
        sleep(100);
        let rows = ((y - 64.) / 28.).floor().min(80.);
        self.click(l, menu(67.), (y - 54. - rows * 28.).max(8.) + 49.);
        assert_eq!(self.num("playlist-pos"), 10.);
        self.load("long.mkv");
        self.set("pause", true);
        self.command(json!(["seek", 4567.123, "absolute+exact"]));
        sleep(250);
        assert!(self.num("duration") >= 7200. && (self.num("time-pos") - 4567.123).abs() < 1.);
        self.load("audio.wav");
        assert!(
            self.get("track-list")
                .as_array()
                .unwrap()
                .iter()
                .all(|t| t["type"] != "video")
        );
        self.click(l, x + pw - 23., y + 23.);
        assert_eq!(self.get("fullscreen"), false);
    }
    fn load(&mut self, file: &str) {
        self.command(json!(["loadfile", self.dir.join(file), "replace"]));
        sleep(400);
    }
    fn binding(&mut self, section: &str) -> bool {
        self.get("input-bindings")
            .as_array()
            .unwrap()
            .iter()
            .any(|b| b["section"] == section && b["priority"].as_i64().unwrap() >= 0)
    }
    fn resize(&mut self, pid: u32) {
        if env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some()
            && Path::new("/usr/bin/hyprctl").exists()
        {
            self.load("short.mkv");
            let clients = parse(&run(Command::new("hyprctl").args(["-j", "clients"])));
            let client = clients
                .as_array()
                .unwrap()
                .iter()
                .find(|c| c["pid"] == pid)
                .unwrap();
            let addr = client["address"].as_str().unwrap();
            assert!(
                addr.strip_prefix("0x")
                    .is_some_and(|s| s.chars().all(|c| c.is_ascii_hexdigit()))
            );
            for (width, height) in [(320, 400), (640, 360), (1000, 600), (1440, 900)] {
                run(Command::new("hyprctl").args(["eval",&format!("hl.dispatch(hl.dsp.window.resize({{window='address:{addr}', x={width}, y={height}, exact=true}}))")]));
                sleep(250);
                let l = self.layout();
                assert!((l.x + l.pw / 2. - l.w / 2.).abs() < 0.001);
                assert!(
                    if width == 320 {
                        l.pw < 320.
                    } else {
                        l.pw == 520.
                    },
                    "{width}: {}",
                    l.pw
                );
                self.pause_buttons(l);
                if l.pw < 320. {
                    self.click(l, l.x + l.pw - 23., l.y + 23.);
                    assert!(self.binding("arch-menu-keys"));
                    self.key("ESC");
                }
                sleep(1550);
                let baseline = self.frame("resize");
                self.volume_card(l, &baseline);
            }
        }
        let l = self.layout();
        self.command(json!(["seek", 0, "absolute+exact"]));
        self.set("pause", false);
        self.point(l, 0., 0.);
        sleep(2300);
        assert!(!self.binding("arch-input"));
        self.point(l, 10., 10.);
        sleep(200);
        assert!(self.binding("arch-input"));
        self.set("pause", true);
    }
}
#[test]
#[ignore = "opens a temporary fullscreen mpv player, requires FFmpeg"]
fn live() {
    let tmp = tempdir().unwrap();
    let dir = tmp.path();
    media(dir);
    let config =
        env::var("ARCH_MPV_TEST_CONFIG_DIR").unwrap_or_else(|_| format!("{ROOT}/.config/mpv"));
    let mut process = Process(
        Command::new("mpv")
            .current_dir(dir)
            .args([
                &format!("--config-dir={config}"),
                "--idle=yes",
                "--pause=yes",
                "--input-terminal=no",
                "--input-cursor=no",
                "--geometry=1280x720",
                // Keep the synthetic solid background uniform if the compositor
                // assigns a different aspect ratio during the startup OSD check.
                "--panscan=1",
                "--input-ipc-server=ipc.sock",
                "--log-file=mpv.log",
                "--title=Arch-OSC-Validation",
                "--ao=null",
                "--keep-open=yes",
                dir.join("short.mkv").to_str().unwrap(),
            ])
            .stdout(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let start = Instant::now();
    let socket = loop {
        if let Ok(s) = UnixStream::connect(dir.join("ipc.sock")) {
            break s;
        }
        assert!(start.elapsed().as_secs() < 5);
        sleep(50);
    };
    socket
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut player = Player {
        socket: BufReader::new(socket),
        serial: 0,
        dir,
    };
    // force-window may report a stable viewport before video is available.
    while player.get("idle-active") == true || player.get("vo-configured") != true {
        assert!(
            start.elapsed().as_secs() < 8,
            "mpv did not load the fixture"
        );
        sleep(50);
    }
    let l = player.layout();
    assert_eq!(player.get("osc"), false);
    player.feedback(l);
    player.controls(l);
    player.fullscreen();
    player.resize(process.0.id());
    player.command(json!(["quit"]));
    let start = Instant::now();
    while process.0.try_wait().unwrap().is_none() {
        assert!(start.elapsed().as_secs() < 5);
        sleep(50);
    }
    let log = read(dir.join("mpv.log"));
    assert!(!log.contains("Lua error") && !log.contains("stack traceback"));
}
