//! Shared, offline Lucide registry. Only Arch-owned interface icons pass through here.
use serde_json::Value;
use std::{collections::HashMap, path::PathBuf, sync::OnceLock};

fn manifest() -> &'static Value {
    static REGISTRY: OnceLock<Value> = OnceLock::new();
    REGISTRY.get_or_init(|| {
        serde_json::from_str(include_str!("../../assets/icons/lucide/manifest.json"))
            .expect("valid Lucide manifest")
    })
}
pub fn root() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| crate::common::home().expect("home").join(".config"))
        .join("arch/icons")
}
pub fn resolve(name: &str) -> &str {
    let m = manifest();
    m["semantic"][name]
        .as_str()
        .or_else(|| m["nativeAliases"][name].as_str())
        .unwrap_or(name)
}
pub fn glyph(name: &str) -> &'static str {
    static GLYPHS: OnceLock<HashMap<String, String>> = OnceLock::new();
    let glyphs = GLYPHS.get_or_init(|| {
        manifest()["codepoints"]
            .as_object()
            .unwrap()
            .iter()
            .map(|(name, value)| {
                (
                    name.clone(),
                    char::from_u32(value.as_u64().unwrap() as u32)
                        .unwrap()
                        .to_string(),
                )
            })
            .collect()
    });
    glyphs.get(resolve(name)).expect("known Lucide icon")
}
pub fn symbolic(name: &str) -> &str {
    static NAMES: OnceLock<HashMap<String, String>> = OnceLock::new();
    let names = NAMES.get_or_init(|| {
        manifest()["codepoints"]
            .as_object()
            .unwrap()
            .keys()
            .map(|name| (name.clone(), format!("arch-lucide-{name}-symbolic")))
            .collect()
    });
    names.get(resolve(name)).map(String::as_str).unwrap_or(name)
}
pub fn path(name: &str) -> PathBuf {
    root().join("lucide").join(format!("{}.svg", resolve(name)))
}
pub fn setup(display: &gtk4::gdk::Display) {
    let theme = gtk4::IconTheme::for_display(display);
    let root = root();
    if !theme.search_path().iter().any(|p| p == &root) {
        theme.add_search_path(root);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requires a graphical GTK session"]
    fn gtk_registry_icons_are_symbolic_and_complete() {
        gtk4::init().unwrap();
        let display = gtk4::gdk::Display::default().unwrap();
        setup(&display);
        let theme = gtk4::IconTheme::for_display(&display);
        theme.add_search_path(crate::common::repo().join("assets/icons"));
        for name in manifest()["codepoints"].as_object().unwrap().keys() {
            let resolved = symbolic(name);
            assert!(theme.has_icon(resolved), "Missing {resolved}");
            let image = theme.lookup_icon(
                resolved,
                &[],
                20,
                1,
                gtk4::TextDirection::None,
                gtk4::IconLookupFlags::FORCE_SYMBOLIC,
            );
            assert!(image.is_symbolic(), "Untinted {resolved}");
        }
    }

    #[test]
    fn private_glyphs_and_symbolic_aliases_preserve_app_icons() {
        assert!(glyph("volume-2").chars().next().unwrap() as u32 >= 0x100000);
        assert_eq!(
            symbolic("audio-volume-muted-symbolic"),
            "arch-lucide-volume-x-symbolic"
        );
        assert_eq!(symbolic("firefox"), "firefox");
        assert_eq!(
            symbolic("application-x-executable"),
            "application-x-executable"
        );
        for name in manifest()["codepoints"].as_object().unwrap().keys() {
            let file = crate::common::repo()
                .join("assets/icons/lucide")
                .join(format!("{name}.svg"));
            assert!(file.is_file(), "{}", file.display());
        }
    }
}

#[cfg(feature = "icon-generation")]
mod generate;
pub fn main(args: &[String]) -> crate::common::Result<()> {
    match args
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        ["generate"] => {
            #[cfg(feature = "icon-generation")]
            {
                generate::run()
            }
            #[cfg(not(feature = "icon-generation"))]
            {
                crate::common::fail(
                    "Use cargo run --features icon-generation -- icons generate (development only)",
                )
            }
        }
        [] | ["--help"] => {
            println!(
                "Usage: cargo run --features icon-generation -- icons generate\nGenerate checked-in icon assets offline using Rust. Install with arch install --apply."
            );
            Ok(())
        }
        _ => crate::common::fail("Usage: arch icons generate"),
    }
}
