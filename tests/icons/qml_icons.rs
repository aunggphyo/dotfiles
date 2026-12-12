use super::*;
const GALLERY: &str = r###"import QtQuick
import QtQuick.Window
import Quickshell
import "file:SHARED" as Icons
ShellRoot {
 Window {
  visible: true; width: 1200; height: HEIGHT
  flags: Qt.Tool | Qt.WindowDoesNotAcceptFocus
  Rectangle {
   id: gallery; anchors.fill: parent; color: "SURFACE"
   Repeater {
    model: NAMES
    Item {
     required property string modelData; required property int index
     x: index%12*100; y: Math.floor(index/12)*80; width: 100; height: 80
     Icons.LucideIcon { width: 100; height: 52; text: modelData; font.pixelSize: 20; color: COLORS[index%8] }
     Text { y: 55; width: 100; text: modelData; horizontalAlignment: Text.AlignHCenter; color: "TEXT"; font.pixelSize: 9; elide: Text.ElideRight }
    }
   }
  }
  Timer { interval: 700; running: true; onTriggered: gallery.grabToImage(function(result) { result.saveToFile("OUTPUT"); Qt.quit(); }) }
 }
}
"###;
#[test]
#[ignore = "Quickshell offscreen rendering"]
fn qml_icons() {
    let registry = manifest();
    let mut names: Vec<_> = registry["codepoints"].as_object().unwrap().keys().collect();
    names.sort();
    let theme = parse(&read(".config/mpv/script-opts/arch-theme.json"));
    let colors = [
        "text",
        "muted",
        "hoverText",
        "success",
        "error",
        "volume_amber",
        "volume_green",
        "volume_red",
    ]
    .map(|k| &theme[k]);
    for scale in [1, 2] {
        let tmp = tempdir().unwrap();
        let dir = tmp.path();
        icons_at(dir);
        let output = dir.join("gallery.png");
        let shell = dir.join("shell.qml");
        let source = GALLERY
            .replace("SHARED", &format!("{ROOT}/.config/quickshell/shared"))
            .replace("HEIGHT", &(names.len().div_ceil(12) * 80).to_string())
            .replace("SURFACE", theme["surface"].as_str().unwrap())
            .replace("NAMES", &json!(names).to_string())
            .replace("COLORS", &json!(colors).to_string())
            .replace("TEXT", theme["text"].as_str().unwrap())
            .replace("OUTPUT", output.to_str().unwrap());
        fs::write(&shell, source).unwrap();
        qml::render(
            qml::qs(&shell)
                .env("QT_QPA_PLATFORM", "offscreen")
                .env("QT_SCALE_FACTOR", scale.to_string())
                .env("XDG_CONFIG_HOME", dir),
            "Configuration Loaded",
        );
        let (width, _, rgb) = pixels(&output);
        let px = |n: usize| (n * width + 600) / 1200;
        for (i, name) in names.iter().enumerate() {
            let (x, y) = (i % 12 * 100, i / 12 * 80);
            let mut seen = std::collections::HashSet::new();
            for row in px(y + 14)..px(y + 38) {
                for col in px(x + 38)..px(x + 62) {
                    let off = (row * width + col) * 3;
                    seen.insert(&rgb[off..off + 3]);
                }
            }
            assert!(seen.len() > 2, "{name} at {scale}x");
        }
    }
}
