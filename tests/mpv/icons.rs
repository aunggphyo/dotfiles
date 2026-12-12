use super::*;
const HEADER: &str = r#"[Script Info]
ScriptType: v4.00+
PlayResX: {width}
PlayResY: {height}
[V4+ Styles]
Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding
Style: Default,Sans,12,&H00FFFFFF,&H00FFFFFF,&H00000000,&H00000000,0,0,0,0,100,100,0,0,1,0,0,7,0,0,0,1
[Events]
Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text
"#;
use gtk4::cairo::{Context, Format, ImageSurface};
const NAMES: [&str; 15] = [
    "volume",
    "volume-1",
    "volume-2",
    "volume-x",
    "rewind",
    "play",
    "pause",
    "fast-forward",
    "captions",
    "list-video",
    "settings",
    "maximize",
    "minimize",
    "ellipsis",
    "check",
];
fn save(path: &Path, w: usize, h: usize, rgb: Vec<u8>) {
    gdk_pixbuf::Pixbuf::from_mut_slice(
        rgb,
        gdk_pixbuf::Colorspace::Rgb,
        false,
        8,
        w as i32,
        h as i32,
        3 * w as i32,
    )
    .savev(path, "png", &[])
    .unwrap();
}
fn sheet(dir: &Path) {
    let mut sheet = ImageSurface::create(Format::Rgb24, 1200, 600).unwrap();
    let ctx = Context::new(&sheet).unwrap();
    ctx.set_source_rgb(0.08, 0.08, 0.09);
    ctx.paint().unwrap();
    ctx.set_source_rgb(0.82, 0.82, 0.84);
    for (column, label) in ["SVG", "ASS"].iter().enumerate() {
        let (_, _, rgb) = pixels(&dir.join(format!("{}-192.png", label.to_lowercase())));
        let bytes: Vec<_> = rgb
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|p| [p[2], p[1], p[0], 0])
            .collect();
        let image = ImageSurface::create_for_data(bytes, Format::Rgb24, 960, 576, 3840).unwrap();
        for (i, name) in NAMES.iter().enumerate() {
            let x = (i % 5 * 240) as f64;
            let y = (i / 5 * 200) as f64;
            if column == 0 {
                ctx.set_font_size(14.);
                ctx.move_to(x + 10., y + 22.);
                ctx.show_text(name).unwrap();
            }
            let left = x + column as f64 * 116.;
            ctx.set_font_size(10.);
            ctx.move_to(left + 12., y + 45.);
            ctx.show_text(label).unwrap();
            ctx.save().unwrap();
            ctx.translate(left + 8., y + 58.);
            ctx.rectangle(0., 0., 108., 108.);
            ctx.clip();
            ctx.scale(108. / 192., 108. / 192.);
            ctx.set_source_surface(&image, -((i % 5 * 192) as f64), -((i / 5 * 192) as f64))
                .unwrap();
            ctx.paint().unwrap();
            ctx.restore().unwrap();
        }
    }
    drop(ctx);
    let rgb = sheet
        .data()
        .unwrap()
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|p| [p[2], p[1], p[0]])
        .collect();
    save(&dir.join("comparison.png"), 1200, 600, rgb);
}
#[test]
#[ignore = "Lua, FFmpeg with libass, and librsvg"]
fn icons() {
    let tmp = tempdir().unwrap();
    let dir = tmp.path();
    let output = env::var_os("ARCH_ICON_VALIDATION_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| dir.to_owned());
    fs::create_dir_all(&output).unwrap();
    for size in [16usize, 18, 20, 24, 192] {
        let cell = size.max(32);
        let (w, h) = (5 * cell, 3 * cell);
        let names = NAMES.map(|n| format!("{n:?}")).join(",");
        let lua = format!(
            r#"local registry=dofile(".config/mpv/arch-icons.lua")
for i,name in ipairs({{{names}}}) do
    local x=((i-1)%5+0.5)*{cell}
    local y=(math.floor((i-1)/5)+0.5)*{cell}
    print(registry.path(name,x,y,{size}))
end"#
        );
        let paths = run(Command::new("lua").args(["-e", &lua]));
        assert_eq!(paths.lines().count(), NAMES.len());
        let mut ass = HEADER
            .replace("{width}", &w.to_string())
            .replace("{height}", &h.to_string());
        for path in paths.lines() {
            ass += r"Dialogue: 0,0:00:00.00,0:00:01.00,Default,,0,0,0,,{\an7\pos(0,0)\p1}";
            ass += path;
            ass.push('\n');
        }
        fs::write(dir.join("icons.ass"), ass).unwrap();
        let image = output.join(format!("ass-{size}.png"));
        run(Command::new("ffmpeg")
            .current_dir(dir)
            .args([
                "-v",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                &format!("color=c=black:s={w}x{h}:d=0.1"),
                "-vf",
                "ass=icons.ass",
                "-frames:v",
                "1",
            ])
            .arg(env::current_dir().unwrap().join(&image)));
        let (_, _, actual) = pixels(&image);
        let mut reference = vec![0; w * h];
        for (i, name) in NAMES.iter().enumerate() {
            let expected = svg(
                &PathBuf::from(format!("assets/icons/lucide/{name}.svg")),
                size,
                dir,
            );
            let margin = (cell - size) / 2;
            let mut tile = Vec::new();
            let mut target = Vec::new();
            for y in 0..cell {
                for x in 0..cell {
                    let idx = (i / 5 * cell + y) * w + i % 5 * cell + x;
                    if (margin..margin + size).contains(&x) && (margin..margin + size).contains(&y)
                    {
                        reference[idx] = expected[(y - margin) * size + x - margin];
                    }
                    tile.push(actual[idx * 3 + 2]);
                    target.push(reference[idx]);
                }
            }
            compare(name, &tile, &target, if size < 32 { 0.20 } else { 0.06 });
        }
        save(
            &output.join(format!("svg-{size}.png")),
            w,
            h,
            reference.into_iter().flat_map(|v| [v; 3]).collect(),
        );
    }
    sheet(&output);
}
