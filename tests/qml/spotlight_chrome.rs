use super::*;
const HARNESS: &str = r###"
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
"###;
const WALL: &str = r###"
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
            "###;
fn wallpapers(path: &Path, few: bool) -> thread::JoinHandle<()> {
    let listener = UnixListener::bind(path).unwrap();
    listener.set_nonblocking(true).unwrap();
    thread::spawn(move || {
        let start = Instant::now();
        let mut stream = loop {
            if let Ok((s, _)) = listener.accept() {
                break s;
            }
            assert!(start.elapsed().as_secs() < 5);
            sleep(20);
        };
        stream
            .set_read_timeout(Some(Duration::from_secs(6)))
            .unwrap();
        let count = if few { 3 } else { 30 };
        let items: Vec<_> = (0..count)
            .map(|i| {
                json!({
                    "key":i.to_string(), "name":format!("Wallpaper {i}"),
                    "thumbnail":format!("{ROOT}/assets/wallpapers/graphite-blue-alpine-lake.png")
                })
            })
            .collect();
        writeln!(stream, "{}", json!({"items":items})).unwrap();
        let response = BufReader::new(stream).lines().next().transpose().unwrap();
        assert_eq!(
            response.map(|s| parse(&s)),
            few.then(|| json!({"index":1,"preview":false}))
        );
    })
}
#[test]
#[ignore = "Wayland and Quickshell"]
fn spotlight_chrome() {
    let tmp = tempdir().unwrap();
    let output = env::var_os("SPOTLIGHT_CAPTURE_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| tmp.path().to_owned());
    fs::create_dir_all(&output).unwrap();
    let mut results = json!({});
    for (name, state) in [
        ("app_launcher", ""),
        ("workspace_layout", ""),
        ("web_search", ""),
        ("wallpaper_picker", "few"),
        ("wallpaper_picker", "many"),
        ("ssh_manager", "list"),
        ("ssh_manager", "locked"),
        ("ssh_manager", "form"),
        ("ssh_manager", "settings"),
    ] {
        let tag = if state.is_empty() {
            name.to_owned()
        } else {
            format!("{name}_{state}")
        };
        let folder = tempdir().unwrap();
        let dir = folder.path();
        let config = dir.join("config");
        icons_at(&config);
        fs::create_dir(config.join("quickshell")).unwrap();
        symlink(
            format!("{ROOT}/.config/quickshell/shared"),
            config.join("quickshell/shared"),
        )
        .unwrap();
        for item in ["hypr", "qt6ct"] {
            symlink(
                PathBuf::from(env::var_os("HOME").unwrap())
                    .join(".config")
                    .join(item),
                config.join(item),
            )
            .unwrap();
        }
        let mut source = spotlight(dir, name);
        let mut prepare = String::new();
        let ssh = name == "ssh_manager";
        let wall = name == "wallpaper_picker";
        let few = state == "few";
        if ssh {
            source = source.replace(
                "if (themeReady && opened && !activeBackend) spawnBackend()",
                "",
            );
            prepare.push_str("root.backendReady = true; root.vaultExists = true; ");
            if state != "locked" {
                let hosts = [
                    ("Build server", "deploy", "build", 22),
                    ("Staging", "alex", "staging", 2222),
                    ("Home lab", "admin", "lab", 22),
                ]
                .map(|(name, user, alias, port)| {
                    json!({
                        "name":name, "displayUser":user, "hostname":format!("{alias}.example.test"),
                        "alias":alias, "port":port
                    })
                });
                prepare += &format!(
                    "root.unlocked = true; root.view = {state:?}; root.hosts = {}",
                    json!(hosts)
                );
            }
        }
        let check = match name {
            "app_launcher" => {
                r#"check(resultList.itemAtIndex(0).children[0].children[0].width === m.applicationIconSize, "app icon size");"#
            }
            "workspace_layout" => {
                r#"check(resultList.itemAtIndex(0).children[0].children[0].width === m.layoutIconSize, "layout icon size");"#
            }
            "ssh_manager" if state == "list" => {
                r#"check(hostList.itemAtIndex(0).children[0].children[0].width === m.hostIconSize, "SSH icon size");"#
            }
            "wallpaper_picker" => WALL,
            _ => "",
        };
        let search = !ssh || state == "list";
        let harness = HARNESS
            .replace("CHECK_SEARCH", &search.to_string())
            .replace("PREPARE", &prepare)
            .replace("SEARCH", if ssh { "searchInput" } else { "search" })
            .replace(
                "OUTPUT",
                &json!(output.join(format!("{tag}.png"))).to_string(),
            )
            .replace(
                "WIDTH",
                if wall {
                    "m.wallpaperWidth"
                } else {
                    "m.popupWidth"
                },
            )
            .replace("DIVIDERS", if name == "web_search" { "1" } else { "2" })
            .replace("CHECK_MENU", check)
            .replace(
                "FINISH",
                if few {
                    "root.applySelection(1); Qt.callLater(Qt.quit);"
                } else {
                    "Qt.quit();"
                },
            );
        inject(&dir.join("shell.qml"), &source, &harness);
        let mut cmd = qs(dir);
        cmd.env("XDG_CONFIG_HOME", config)
            .env("ARCH_LAUNCHER_PRELOAD", "0")
            .env("ARCH_SSH_PRELOAD", "0");
        let backend = wall.then(|| {
            let socket = dir.join("wallpaper");
            cmd.env("ARCH_WALLPAPER_TITLE", "Wallpaper")
                .env("ARCH_WALLPAPER_SOCKET", &socket);
            wallpapers(&socket, few)
        });
        let log = render(&mut cmd, "CHROME PASS");
        if let Some(t) = backend {
            t.join().unwrap();
        }
        fs::write(output.join(format!("{tag}.log")), &log).unwrap();
        assert!(!log.contains("CHROME FAIL"));
        let data = parse(
            log.split_once("CHROME_RESULT ")
                .unwrap()
                .1
                .lines()
                .next()
                .unwrap(),
        );
        if search && name != "app_launcher" {
            for key in ["x", "y", "height", "baseline"] {
                assert!(
                    (data["field"][key].as_f64().unwrap()
                        - results["app_launcher"]["field"][key].as_f64().unwrap())
                    .abs()
                        < 0.01,
                    "{tag} {key}"
                );
            }
        }
        results[tag] = data;
    }
    fs::write(
        output.join("geometry.json"),
        serde_json::to_vec_pretty(&results).unwrap(),
    )
    .unwrap();
}
