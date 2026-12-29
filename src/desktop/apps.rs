use crate::common::{Result, home};
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::{
    collections::{BTreeSet, HashSet},
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

// GIO supplies XDG visibility, desktop-file precedence, localized names and icons.
#[repr(C)]
struct List {
    data: *mut c_void,
    next: *mut List,
    prev: *mut List,
}

#[link(name = "gio-2.0")]
unsafe extern "C" {
    fn g_app_info_get_all() -> *mut List;
    fn g_app_info_should_show(app: *mut c_void) -> c_int;
    fn g_app_info_get_id(app: *mut c_void) -> *const c_char;
    fn g_app_info_get_display_name(app: *mut c_void) -> *const c_char;
    fn g_app_info_get_icon(app: *mut c_void) -> *mut c_void;
    fn g_icon_to_string(icon: *mut c_void) -> *mut c_char;
    fn g_desktop_app_info_get_type() -> usize;
    fn g_desktop_app_info_get_categories(app: *mut c_void) -> *const c_char;
    fn g_desktop_app_info_get_filename(app: *mut c_void) -> *const c_char;
}

#[link(name = "gobject-2.0")]
unsafe extern "C" {
    fn g_type_check_instance_is_a(instance: *mut c_void, kind: usize) -> c_int;
    fn g_object_unref(object: *mut c_void);
}

#[link(name = "glib-2.0")]
unsafe extern "C" {
    fn g_free(ptr: *mut c_void);
    fn g_list_free(list: *mut List);
    fn g_utf8_normalize(text: *const c_char, len: isize, mode: c_int) -> *mut c_char;
    fn g_utf8_casefold(text: *const c_char, len: isize) -> *mut c_char;
}

#[derive(serde::Serialize)]
struct Application {
    id: String,
    name: String,
    icon: String,
    categories: String,
    #[serde(skip)]
    filename: Option<PathBuf>,
}

unsafe fn read_text(ptr: *const c_char) -> Option<String> {
    // GIO fields are either null or NUL-terminated strings owned by the app.
    (!ptr.is_null()).then(|| unsafe { CStr::from_ptr(ptr).to_string_lossy().into_owned() })
}

fn applications() -> Vec<Application> {
    use std::os::unix::ffi::OsStrExt;
    let mut apps = Vec::new();
    let mut seen = HashSet::new();
    // The list owns one reference to each app. Copy fields before releasing it.
    unsafe {
        let list = g_app_info_get_all();
        let mut node = list;
        while !node.is_null() {
            let app = (*node).data;
            if g_app_info_should_show(app) != 0
                && let Some(id) = read_text(g_app_info_get_id(app))
                && seen.insert(id.clone())
            {
                let name = read_text(g_app_info_get_display_name(app)).unwrap_or_default();
                let icon = g_app_info_get_icon(app);
                let serialized = if icon.is_null() {
                    std::ptr::null_mut()
                } else {
                    g_icon_to_string(icon)
                };
                let icon =
                    read_text(serialized).unwrap_or_else(|| "application-x-executable".into());
                g_free(serialized.cast());
                let mut categories = String::new();
                let mut filename = None;
                if g_type_check_instance_is_a(app, g_desktop_app_info_get_type()) != 0 {
                    categories =
                        read_text(g_desktop_app_info_get_categories(app)).unwrap_or_default();
                    let path = g_desktop_app_info_get_filename(app);
                    if !path.is_null() {
                        filename = Some(PathBuf::from(std::ffi::OsStr::from_bytes(
                            CStr::from_ptr(path).to_bytes(),
                        )));
                    }
                }
                apps.push(Application {
                    id,
                    name,
                    icon,
                    categories,
                    filename,
                });
            }
            g_object_unref(app);
            node = (*node).next;
        }
        g_list_free(list);
    }
    apps
}

fn sort_key(name: &str) -> String {
    let name = CString::new(name).expect("GIO names contain no NUL");
    // GLib normalization mode 2 is NFKD. Both returned strings are owned.
    unsafe {
        let normalized = g_utf8_normalize(name.as_ptr(), -1, 2);
        if normalized.is_null() {
            return name.to_string_lossy().into_owned();
        }
        let folded = g_utf8_casefold(normalized, -1);
        let key = read_text(folded).unwrap_or_default();
        g_free(folded.cast());
        g_free(normalized.cast());
        key
    }
}

fn clean(value: &str) -> String {
    value.replace(['\0', '\x1f', '\r', '\n'], "")
}

fn sorted_applications() -> Vec<Application> {
    let mut apps = applications();
    apps.sort_by_cached_key(|app| (sort_key(&app.name), app.id.clone()));
    apps
}

pub fn launch(id: &str) -> Result<()> {
    use gio::prelude::AppInfoExt;
    if let Some(app) = gio::DesktopAppInfo::new(id).filter(|app| app.should_show()) {
        app.launch_uris_as_manager(
            &[],
            gio::AppLaunchContext::NONE,
            gio::glib::SpawnFlags::SEARCH_PATH
                | gio::glib::SpawnFlags::STDOUT_TO_DEV_NULL
                | gio::glib::SpawnFlags::STDERR_TO_DEV_NULL,
            Some(Box::new(|| {
                let _ = rustix::process::setsid();
            })),
            None,
        )?;
    }
    Ok(())
}

fn launcher_apps() -> Vec<Application> {
    let mut apps = sorted_applications();
    apps.retain(|app| app.filename.is_some());
    apps
}

pub fn launcher_list() -> Result<()> {
    serde_json::to_writer(io::stdout().lock(), &launcher_apps())?;
    Ok(())
}

struct SearchEntry {
    name: String,
    words: Vec<String>,
    categories: String,
}

impl SearchEntry {
    fn new(name: &str, categories: &str) -> Self {
        let name = name.to_lowercase();
        let words = name
            .split(|c: char| c.is_whitespace() || "()._+-/".contains(c))
            .filter(|word| !word.is_empty())
            .map(str::to_owned)
            .collect();
        Self {
            name,
            words,
            categories: categories.to_lowercase(),
        }
    }

    fn rank(&self, term: &str) -> Option<usize> {
        if self.name.starts_with(term) {
            Some(0)
        } else if self.words.iter().any(|word| word.starts_with(term)) {
            Some(1)
        } else if self.name.contains(term) {
            Some(2)
        } else if self.categories.contains(term) {
            Some(3)
        } else {
            None
        }
    }
}

fn search_apps(index: &[SearchEntry], query: &str) -> Vec<usize> {
    let query = query.to_lowercase();
    let terms: Vec<_> = query.split_whitespace().collect();
    let mut matches: Vec<_> = index
        .iter()
        .enumerate()
        .filter_map(|(i, app)| {
            let score = terms
                .iter()
                .map(|word| app.rank(word))
                .sum::<Option<usize>>()?;
            Some((score, i))
        })
        .collect();
    // The original catalog order breaks ties, including localized display names.
    matches.sort_unstable();
    matches.into_iter().map(|(_, i)| i).collect()
}

fn publish(value: &impl serde::Serialize) -> Result<()> {
    let mut out = io::BufWriter::new(io::stdout().lock());
    serde_json::to_writer(&mut out, value)?;
    writeln!(out)?;
    out.flush()?;
    Ok(())
}

pub fn watch_launcher(search: bool) -> Result<()> {
    use gio::{glib, prelude::DataInputStreamExtManual};
    use std::{
        cell::{Cell, RefCell},
        os::fd::AsFd,
        rc::Rc,
    };

    let monitor = gio::AppInfoMonitor::get();
    let event_loop = glib::MainLoop::new(None, false);
    let pending = Rc::new(Cell::new(false));
    let index = Rc::new(RefCell::new(Vec::new()));
    let reload = {
        let index = index.clone();
        Rc::new(move || {
            let apps = launcher_apps();
            if search {
                *index.borrow_mut() = apps
                    .iter()
                    .map(|app| SearchEntry::new(&app.name, &app.categories))
                    .collect();
            }
            publish(&apps)
        })
    };
    reload()?;
    monitor.connect_changed({
        let event_loop = event_loop.clone();
        move |_| {
            if pending.replace(true) {
                return;
            }
            let pending = pending.clone();
            let event_loop = event_loop.clone();
            let reload = reload.clone();
            glib::idle_add_local_once(move || {
                pending.set(false);
                if reload().is_err() {
                    event_loop.quit();
                }
            });
        }
    });
    if search {
        let input = gio::DataInputStream::new(&gio::UnixInputStream::take_fd(
            io::stdin().as_fd().try_clone_to_owned()?,
        ));
        glib::MainContext::default().block_on(async {
            while let Some(line) = input.read_line_future(glib::Priority::DEFAULT).await? {
                let query: String = serde_json::from_slice(&line)?;
                let indices = search_apps(&index.borrow(), &query);
                publish(&serde_json::json!({ "query": query, "indices": indices }))?;
            }
            Ok(())
        })
    } else {
        event_loop.run();
        Ok(())
    }
}

#[cfg(test)]
mod launcher_tests {
    use super::*;

    #[test]
    fn ranking_preserves_catalog_order_for_ties() {
        let apps = [
            SearchEntry::new("Alpha", "Editor;"),
            SearchEntry::new("Credit", ""),
            SearchEntry::new("My.Editor", ""),
            SearchEntry::new("Edit tools", ""),
            SearchEntry::new("Editor", ""),
        ];
        assert_eq!(search_apps(&apps, "EDIT"), [3, 4, 2, 1, 0]);
        assert_eq!(search_apps(&apps, "  "), [0, 1, 2, 3, 4]);
        assert_eq!(search_apps(&apps, "edit alpha"), [0]);
        assert!(search_apps(&apps, "edit unknown").is_empty());
    }

    #[test]
    fn launcher_word_boundaries_and_unicode() {
        for separator in [" ", "(", ")", ".", "_", "+", "-", "/"] {
            let app = SearchEntry::new(&format!("My{separator}CAFÉ"), "Office;");
            assert_eq!(app.rank("café"), Some(1));
            assert_eq!(search_apps(&[app], "CAFÉ  off"), [0]);
        }
    }
}

pub fn rofi() -> Result<()> {
    if env::var("ROFI_RETV").as_deref() == Ok("1") {
        return launch(&env::var("ROFI_INFO").unwrap_or_default());
    }

    let mut out = io::BufWriter::new(io::stdout().lock());
    write!(
        out,
        "\0prompt\x1fApplications\n\0markup-rows\x1ftrue\n\0no-custom\x1ftrue\n"
    )?;
    for app in sorted_applications() {
        let name = crate::common::escape_markup(&clean(&app.name))
            .replace('"', "&quot;")
            .replace('\'', "&#x27;");
        writeln!(
            out,
            "{name}\0icon\x1f{}\x1finfo\x1f{}\x1fmeta\x1f{}\x1factive\x1ftrue",
            clean(&app.icon),
            clean(&app.id),
            clean(&app.categories)
        )?;
    }
    out.flush()?;
    Ok(())
}

pub fn category_commands(category: &str, terminal: &str) -> Result<BTreeSet<String>> {
    let home = home()?;
    let mut dirs = vec![
        home.join(".local/share/applications"),
        PathBuf::from("/usr/local/share/applications"),
        PathBuf::from("/usr/share/applications"),
        PathBuf::from("/var/lib/flatpak/exports/share/applications"),
        home.join(".local/share/flatpak/exports/share/applications"),
    ];
    let mut apps = BTreeSet::new();
    while let Some(dir) = dirs.pop() {
        let Ok(entries) = fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                dirs.push(path);
            } else if path.extension().is_some_and(|ext| ext == "desktop")
                && let Some(name) = desktop_command(&path, category, terminal)
            {
                apps.insert(name);
            }
        }
    }
    Ok(apps)
}

pub fn by_category(category: &str, terminal: &str) -> Result<()> {
    let mut out = io::BufWriter::new(io::stdout().lock());
    for app in category_commands(category, terminal)? {
        writeln!(out, "{app}")?;
    }
    out.flush()?;
    Ok(())
}

fn desktop_command(path: &Path, category: &str, terminal: &str) -> Option<String> {
    let bytes = fs::read(path).ok()?;
    let content = String::from_utf8_lossy(&bytes);
    let entry: std::collections::HashMap<_, _> = content
        .lines()
        .map(str::trim)
        .skip_while(|line| *line != "[Desktop Entry]")
        .skip(1)
        .take_while(|line| !line.starts_with('['))
        .filter_map(|line| line.split_once('='))
        .collect();
    let categories = entry.get("Categories")?;
    let is_terminal = entry
        .get("Terminal")
        .is_some_and(|v| v.eq_ignore_ascii_case("true"));
    if entry
        .get("NoDisplay")
        .is_some_and(|v| v.eq_ignore_ascii_case("true"))
        || !(categories.contains(category)
            || (category == "TextEditor" && categories.contains("IDE")))
        || (terminal == "true" && !is_terminal)
        || (terminal == "false" && is_terminal)
    {
        return None;
    }
    let command = entry.get("Exec")?.trim_start();
    let executable = if let Some(quoted) = command.strip_prefix('"') {
        quoted.split_once('"')?.0
    } else {
        command.split_whitespace().next()?
    };
    Path::new(executable.trim_matches(['"', '\'']))
        .file_name()?
        .to_str()
        .map(str::to_owned)
}
