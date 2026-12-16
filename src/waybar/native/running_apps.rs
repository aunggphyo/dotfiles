//! Running Applications lives in the existing Waybar GTK module.
//! The IPC thread publishes snapshots. Only the GTK thread touches widgets.
#![allow(unsafe_op_in_unsafe_fn)]
#[path = "../../desktop/window_order.rs"]
mod window_order;
use super::{callback, cancel_tooltip, gtk3::*, surface_class};
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    ffi::{CStr, CString, c_char, c_int, c_uint},
    io::{self, BufRead, BufReader, Read, Write},
    os::unix::{io::AsRawFd, net::UnixStream},
    path::{Path, PathBuf},
    ptr::null_mut,
    sync::{Arc, Mutex},
    time::Duration,
};

const ICON: i32 = 20; // Fits the existing 21px content height without changing the bar.
const ICON_SOURCE: i32 = 48;
const ICON_CACHE: &CStr = c"arch-running-app-icon-cache";
const ICON_METADATA: &CStr = c"arch-running-app-icon-metadata";
const FORCE_REGULAR_ICON: c_uint = 1 << 5;
const BILINEAR: c_int = 2;
const ITEM: i32 = 32; // 20px icon + the existing module padding, border and margins.
const LABEL: i32 = 112;
const LABEL_GAP: i32 = 4;
const SLIDE_US: i64 = 260_000;
const FADE_US: i64 = 140_000;
const BACKGROUND_US: i64 = 180_000;
const GROUP: &CStr = c"running-applications";

#[derive(Clone)]
struct Window {
    address: String,
    class: String,
    pid: i64,
    title: String,
    recent: i64,
    order: window_order::WindowOrder,
}

#[derive(Default)]
struct Snapshot {
    windows: Vec<Window>,
    active: String,
}

fn sockets() -> Option<(PathBuf, PathBuf)> {
    let dir = PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR")?)
        .join("hypr")
        .join(std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE")?);
    Some((dir.join(".socket.sock"), dir.join(".socket2.sock")))
}

fn request(path: &Path, command: &str) -> io::Result<String> {
    let mut socket = UnixStream::connect(path)?;
    socket.set_read_timeout(Some(Duration::from_secs(2)))?;
    socket.set_write_timeout(Some(Duration::from_secs(2)))?;
    socket.write_all(command.as_bytes())?;
    socket.shutdown(std::net::Shutdown::Write)?;
    let mut result = String::new();
    socket.read_to_string(&mut result)?;
    Ok(result)
}

fn address(value: &str) -> Option<String> {
    let value = value.strip_prefix("0x").unwrap_or(value);
    (!value.is_empty() && value.len() <= 16 && value.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| format!("0x{value}"))
}

fn read_windows(data: &str) -> Option<Vec<Window>> {
    unsafe {
        // Waybar already loads json-glib through its GTK tray dependencies.
        let data = CString::new(data).ok()?;
        let parser = json_parser_new();
        let result = if json_parser_load_from_data(parser, data.as_ptr(), -1, null_mut()) != 0 {
            let array = json_node_get_array(json_parser_get_root(parser));
            if array.is_null() {
                None
            } else {
                Some(
                    (0..json_array_get_length(array))
                        .filter_map(|i| {
                            let window = json_array_get_object_element(array, i);
                            if json_object_get_boolean_member(window, c"mapped".as_ptr()) == 0
                                || json_object_get_boolean_member(window, c"hidden".as_ptr()) != 0
                            {
                                return None;
                            }
                            let class = string(json_object_get_string_member(
                                window,
                                c"initialClass".as_ptr(),
                            ));
                            let class = if class.is_empty() {
                                string(json_object_get_string_member(window, c"class".as_ptr()))
                            } else {
                                class
                            };
                            let address = address(&string(json_object_get_string_member(
                                window,
                                c"address".as_ptr(),
                            )))?;
                            let workspace =
                                json_object_get_object_member(window, c"workspace".as_ptr());
                            let position = json_object_get_array_member(window, c"at".as_ptr());
                            let (x, y) =
                                if !position.is_null() && json_array_get_length(position) >= 2 {
                                    (
                                        json_array_get_int_element(position, 0),
                                        json_array_get_int_element(position, 1),
                                    )
                                } else {
                                    (0, 0)
                                };
                            let id = if workspace.is_null()
                                || json_object_has_member(workspace, c"id".as_ptr()) == 0
                            {
                                0
                            } else {
                                json_object_get_int_member(workspace, c"id".as_ptr())
                            };
                            let stable_id = if json_object_has_member(window, c"stableId".as_ptr())
                                != 0
                            {
                                string(json_object_get_string_member(window, c"stableId".as_ptr()))
                            } else {
                                String::new()
                            };
                            let order =
                                window_order::WindowOrder::new(id, x, y, &stable_id, &address);
                            Some(Window {
                                address,
                                class,
                                pid: json_object_get_int_member(window, c"pid".as_ptr()),
                                title: string(json_object_get_string_member(
                                    window,
                                    c"title".as_ptr(),
                                )),
                                recent: json_object_get_int_member(
                                    window,
                                    c"focusHistoryID".as_ptr(),
                                ),
                                order,
                            })
                        })
                        .collect(),
                )
            }
        } else {
            None
        };
        g_object_unref(parser);
        result
    }
}

#[derive(Default)]
struct Update {
    windows: Option<Vec<Window>>,
    active: String,
}

type Mailbox = Arc<Mutex<Option<Update>>>;

fn watch(path: PathBuf, events: UnixStream, mut wake: UnixStream, latest: Mailbox) {
    let mut snapshot = Snapshot::default();
    let refresh = |state: &mut Snapshot| {
        if let Ok(reply) = request(&path, "j/clients")
            && let Some(mut windows) = read_windows(&reply)
        {
            windows.sort_by(|a, b| a.order.cmp(&b.order));
            let order_changed = state
                .windows
                .iter()
                .map(|w| &w.address)
                .ne(windows.iter().map(|w| &w.address));
            state.windows = windows;
            return order_changed;
        }
        false
    };
    let publish = |state: &Snapshot, windows: bool, wake: &mut UnixStream| {
        let windows = windows.then(|| state.windows.clone());
        let mut latest = latest.lock().unwrap();
        let notify = latest.is_none();
        let update = latest.get_or_insert_with(Update::default);
        update.active.clone_from(&state.active);
        if windows.is_some() {
            update.windows = windows;
        }
        drop(latest);
        !notify || wake.write_all(&[1]).is_ok()
    };
    refresh(&mut snapshot);
    if let Ok(reply) = request(&path, "j/activewindow") {
        snapshot.active = active_address(&reply).unwrap_or_default();
    }
    if !publish(&snapshot, true, &mut wake) {
        return;
    }
    let mut events = BufReader::new(events);
    let mut line = String::new();
    let mut last_geometry = std::time::Instant::now();
    loop {
        // Hyprland emits workspace moves on socket2, but same-workspace
        // position changes are silent. Sample only where they can affect order.
        let check_geometry = snapshot.windows.windows(2).any(|pair| {
            pair[0].order.workspace == pair[1].order.workspace && pair[0].class != pair[1].class
        });
        let interval = Duration::from_millis(750);
        if check_geometry && last_geometry.elapsed() >= interval {
            last_geometry = std::time::Instant::now();
            if refresh(&mut snapshot) {
                if !publish(&snapshot, true, &mut wake) {
                    break;
                }
                let _ = request(&path, "dispatch hl.dsp.event(\"arch-window-order\")");
            }
        }
        let timeout = check_geometry.then(|| {
            interval
                .saturating_sub(last_geometry.elapsed())
                .max(Duration::from_millis(1))
        });
        if events.get_ref().set_read_timeout(timeout).is_err() {
            break;
        }
        match events.read_line(&mut line) {
            Ok(0) => break,
            Ok(_) => {}
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock
                        | io::ErrorKind::TimedOut
                        | io::ErrorKind::Interrupted
                ) =>
            {
                continue;
            }
            Err(_) => break,
        }
        let Some((event, data)) = line.split_once(">>") else {
            line.clear();
            continue;
        };
        let windows = match event {
            "activewindowv2" => {
                snapshot.active = address(data.trim_end()).unwrap_or_default();
                false
            }
            // A workspace switch only changes focus. Window/workspace moves
            // still refresh the shared ordering when client geometry changes.
            "openwindow" | "closewindow" | "windowtitlev2" | "movewindowv2"
            | "changefloatingmode" | "fullscreen" | "moveworkspacev2" | "configreloaded" => {
                refresh(&mut snapshot);
                last_geometry = std::time::Instant::now();
                true
            }
            _ => {
                line.clear();
                continue;
            }
        };
        line.clear();
        if !publish(&snapshot, windows, &mut wake) {
            break;
        }
    }
}

fn active_address(data: &str) -> Option<String> {
    unsafe {
        let data = CString::new(data).ok()?;
        let parser = json_parser_new();
        let result = if json_parser_load_from_data(parser, data.as_ptr(), -1, null_mut()) != 0 {
            let object = json_node_get_object(json_parser_get_root(parser));
            if !object.is_null() && json_object_has_member(object, c"address".as_ptr()) != 0 {
                address(&string(json_object_get_string_member(
                    object,
                    c"address".as_ptr(),
                )))
            } else {
                None
            }
        } else {
            None
        };
        g_object_unref(parser);
        result
    }
}

struct Metadata {
    key: String,
    name: String,
    icon: Ptr,
}
impl Drop for Metadata {
    fn drop(&mut self) {
        if !self.icon.is_null() {
            unsafe { g_object_unref(self.icon) };
        }
    }
}

struct Catalog {
    entries: Vec<std::rc::Rc<Metadata>>,
    identities: HashMap<String, usize>,
    executables: HashMap<String, Option<usize>>,
    resolved: HashMap<(String, String), std::rc::Rc<Metadata>>,
    processes: HashMap<i64, String>,
}

impl Catalog {
    unsafe fn load() -> Self {
        let mut catalog = Self {
            entries: Vec::new(),
            identities: HashMap::new(),
            executables: HashMap::new(),
            resolved: HashMap::new(),
            processes: HashMap::new(),
        };
        let list = g_app_info_get_all();
        let mut node = list;
        while !node.is_null() {
            let app = (*node).data;
            let id = string(g_app_info_get_id(app));
            if !id.is_empty() && g_type_check_instance_is_a(app, g_desktop_app_info_get_type()) != 0
            {
                let key = id.trim_end_matches(".desktop").to_lowercase();
                let name = string(g_app_info_get_display_name(app));
                let startup = string(g_desktop_app_info_get_startup_wm_class(app)).to_lowercase();
                let executable = string(g_app_info_get_executable(app));
                let icon = g_app_info_get_icon(app);
                if !icon.is_null() {
                    g_object_ref(icon);
                }
                let index = catalog.entries.len();
                catalog.entries.push(std::rc::Rc::new(Metadata {
                    key: key.clone(),
                    name,
                    icon,
                }));
                catalog.identities.insert(key, index);
                if !startup.is_empty() {
                    catalog.identities.entry(startup).or_insert(index);
                }
                if let Some(name) = Path::new(&executable).file_name().and_then(|n| n.to_str()) {
                    catalog
                        .executables
                        .entry(name.to_owned())
                        .and_modify(|i| *i = None)
                        .or_insert(Some(index));
                }
            }
            g_object_unref(app);
            node = (*node).next;
        }
        g_list_free(list.cast());
        catalog
    }

    fn resolve(&mut self, window: &Window) -> std::rc::Rc<Metadata> {
        let class = window.class.trim_end_matches(".desktop").to_lowercase();
        // App IDs and StartupWMClass are authoritative. The running binary is
        // only a fallback when an app sets a custom class for one of its windows.
        let executable = if self.identities.contains_key(&class) {
            String::new()
        } else {
            self.processes
                .entry(window.pid)
                .or_insert_with(|| {
                    std::fs::read_link(format!("/proc/{}/exe", window.pid))
                        .ok()
                        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
                        .unwrap_or_default()
                })
                .clone()
        };
        self.resolved
            .entry((class.clone(), executable.clone()))
            .or_insert_with(|| {
                let index = self
                    .identities
                    .get(&class)
                    .copied()
                    .or_else(|| self.executables.get(&executable).copied().flatten());
                index.map(|i| self.entries[i].clone()).unwrap_or_else(|| {
                    std::rc::Rc::new(Metadata {
                        key: if class.is_empty() {
                            format!("pid:{}", window.pid)
                        } else {
                            class
                        },
                        name: if window.class.is_empty() {
                            "Application".into()
                        } else {
                            window.class.clone()
                        },
                        icon: null_mut(),
                    })
                })
            })
            .clone()
    }
}

struct App {
    meta: std::rc::Rc<Metadata>,
    windows: Vec<Window>,
}
struct Item {
    button: Ptr,
    label: Ptr,
    frame: Visual,
    from: Visual,
    target: Visual,
    background: *mut Background,
    tooltip: String,
    active: bool,
    visible: bool,
    position: usize,
}
struct Bar {
    row: Ptr,
    items: HashMap<String, Item>,
    overflow: Ptr,
    hidden: Vec<String>,
    toplevel: Ptr,
    available: i32,
    idle: c_uint,
    timeline: Option<i64>,
    moving: Vec<String>,
    allocation_width: i32,
    menu: Ptr,
}

#[derive(Clone, Copy, Default, PartialEq)]
struct Visual {
    width: i32,
    opacity: f64,
    background: f64,
}

impl Visual {
    fn target(active: bool, label: bool) -> Self {
        Self {
            width: if label { LABEL + LABEL_GAP } else { 0 },
            opacity: if label { 1.0 } else { 0.0 },
            background: if active { 1.0 } else { 0.0 },
        }
    }
}

fn switch_ease(elapsed: i64, duration: i64) -> f64 {
    if elapsed >= duration {
        return 1.0;
    }
    let progress = elapsed.max(0) as f64 / duration as f64;
    if progress == 0.0 {
        return 0.0;
    }
    // Solve x(t) and evaluate y(t) for cubic-bezier(0.25, 0.1, 0.25, 1).
    let (mut low, mut high) = (0.0, 1.0);
    for _ in 0..16 {
        let t = (low + high) * 0.5;
        let x = ((t - 0.75) * t + 0.75) * t;
        if x < progress {
            low = t;
        } else {
            high = t;
        }
    }
    let t = (low + high) * 0.5;
    ((-1.7 * t + 2.4) * t + 0.3) * t
}

fn interpolate(from: f64, to: f64, progress: f64) -> f64 {
    from + (to - from) * progress
}

impl Item {
    unsafe fn select(&mut self, active: bool, label: bool) {
        if self.active != active {
            surface_class(self.button, c"selected", active);
            self.active = active;
        }
        self.target = Visual::target(active, label);
    }

    unsafe fn render(&mut self, visual: Visual) {
        if self.frame.width != visual.width {
            if visual.width > 0 {
                gtk_widget_set_size_request(self.label, visual.width, -1);
            }
            if (self.frame.width > 0) != (visual.width > 0) {
                gtk_widget_set_visible(self.label, (visual.width > 0).into());
            }
        }
        if self.frame.opacity != visual.opacity {
            gtk_widget_set_opacity(self.label, visual.opacity);
        }
        if self.frame.background != visual.background {
            (*self.background).alpha = visual.background;
            gtk_widget_queue_draw(self.button);
        }
        self.frame = visual;
    }
}

impl Bar {
    unsafe fn retarget(&mut self) {
        let mut animate = 0;
        g_object_get(
            gtk_widget_get_settings(self.row),
            c"gtk-enable-animations".as_ptr(),
            &mut animate,
            std::ptr::null::<c_char>(),
        );
        let animate = animate != 0 && gtk_widget_get_mapped(self.row) != 0;
        self.moving.clear();
        for (key, item) in &mut self.items {
            if item.frame == item.target {
                continue;
            }
            if animate && item.visible {
                // Start from the geometry and alpha actually drawn last frame.
                item.from = item.frame;
                self.moving.push(key.clone());
            } else {
                item.render(item.target);
            }
        }
        self.moving.sort_by_key(|key| self.items[key].position);
        if !self.moving.is_empty() {
            if self.timeline.is_none() {
                gtk_widget_add_tick_callback(self.row, animate_labels, null_mut(), None);
            }
            self.timeline = Some(g_get_monotonic_time());
        }
    }
}

unsafe extern "C" fn animate_labels(row: Ptr, clock: Ptr, _: Ptr) -> c_int {
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        let Some(bar) = state.bars.iter_mut().find(|bar| bar.row == row) else {
            return 0;
        };
        let Some(start) = bar.timeline else { return 0 };
        let elapsed = gdk_frame_clock_get_frame_time(clock) - start;
        let slide = switch_ease(elapsed, SLIDE_US);
        let fade = switch_ease(elapsed, FADE_US);
        let background = switch_ease(elapsed, BACKGROUND_US);
        let mut edge: f64 = 0.0;
        for key in &bar.moving {
            let item = bar.items.get_mut(key).unwrap();
            let left = edge.round() as i32;
            edge += interpolate(
                f64::from(item.from.width),
                f64::from(item.target.width),
                slide,
            );
            // Round cumulative edges so the total width stays fixed even when
            // a rapid retarget leaves more than two labels partly expanded.
            item.render(Visual {
                width: edge.round() as i32 - left,
                opacity: interpolate(item.from.opacity, item.target.opacity, fade),
                background: interpolate(item.from.background, item.target.background, background),
            });
        }
        if elapsed >= SLIDE_US || bar.moving.is_empty() {
            bar.timeline = None;
            if bar.idle == 0 {
                bar.idle = g_idle_add(layout, row);
            }
            return 0;
        }
        1
    })
}

#[derive(Default)]
struct State {
    bars: Vec<Bar>,
    catalog: Option<Catalog>,
    order: Vec<String>,
    apps: HashMap<String, App>,
    active: Option<String>,
    addresses: HashMap<String, String>,
    watching: bool,
}
thread_local! { static STATE: RefCell<State> = RefCell::new(State::default()); }

unsafe fn string(ptr: *const c_char) -> String {
    if ptr.is_null() {
        String::new()
    } else {
        CStr::from_ptr(ptr).to_string_lossy().into_owned()
    }
}
fn cstring(value: &str) -> CString {
    CString::new(value.replace('\0', "")).unwrap()
}

struct IconSurface(Ptr);

impl Drop for IconSurface {
    fn drop(&mut self) {
        unsafe { cairo_surface_destroy(self.0) };
    }
}

type IconCache = RefCell<HashMap<(String, i32), IconSurface>>;

unsafe extern "C" fn release_icon_cache(data: Ptr) {
    drop(Box::from_raw(data.cast::<IconCache>()));
}

unsafe extern "C" fn clear_icon_cache(_: Ptr, data: Ptr) {
    (*data.cast::<IconCache>()).borrow_mut().clear();
}

unsafe extern "C" fn release_icon_metadata(data: Ptr) {
    drop(Box::from_raw(data.cast::<std::rc::Rc<Metadata>>()));
}

unsafe fn visible_icon_bounds(pixbuf: Ptr) -> Option<(i32, i32, i32, i32)> {
    let width = gdk_pixbuf_get_width(pixbuf);
    let height = gdk_pixbuf_get_height(pixbuf);
    if gdk_pixbuf_get_has_alpha(pixbuf) == 0 {
        return Some((0, 0, width, height));
    }
    let stride = gdk_pixbuf_get_rowstride(pixbuf) as usize;
    let pixels = gdk_pixbuf_read_pixels(pixbuf);
    let (mut left, mut top, mut right, mut bottom) = (width, height, 0, 0);
    for y in 0..height {
        let row = pixels.add(y as usize * stride);
        for x in 0..width {
            // Ignore essentially invisible fringes when measuring optical size.
            if *row.add(x as usize * 4 + 3) >= 8 {
                left = left.min(x);
                top = top.min(y);
                right = right.max(x + 1);
                bottom = bottom.max(y + 1);
            }
        }
    }
    (right > left && bottom > top).then(|| (left, top, right - left, bottom - top))
}

unsafe fn normalize_icon(pixbuf: Ptr, scale: i32) -> Option<IconSurface> {
    let (x, y, width, height) = visible_icon_bounds(pixbuf)?;
    let size = ICON * scale;
    let ratio = f64::from(size) / f64::from(width.max(height));
    let fit = |edge| (f64::from(edge) * ratio).round().max(1.0) as i32;
    let (fit_width, fit_height) = (fit(width), fit(height));

    // Crop in source pixels, then resample once into an aligned device-pixel
    // canvas. The surface's logical size stays fixed across output scales.
    let crop = gdk_pixbuf_new_subpixbuf(pixbuf, x, y, width, height);
    let icon = gdk_pixbuf_scale_simple(crop, fit_width, fit_height, BILINEAR);
    g_object_unref(crop);
    if icon.is_null() {
        return None;
    }
    let canvas = gdk_pixbuf_new(0, 1, 8, size, size);
    gdk_pixbuf_fill(canvas, 0);
    gdk_pixbuf_copy_area(
        icon,
        0,
        0,
        fit_width,
        fit_height,
        canvas,
        (size - fit_width) / 2,
        (size - fit_height) / 2,
    );
    g_object_unref(icon);
    let surface = gdk_cairo_surface_create_from_pixbuf(canvas, scale, null_mut());
    g_object_unref(canvas);
    Some(IconSurface(surface))
}

unsafe fn load_icon(theme: Ptr, icon: Ptr, scale: i32) -> Option<IconSurface> {
    let pixbuf = if icon.is_null() {
        gtk_icon_theme_load_icon_for_scale(
            theme,
            c"application-x-executable".as_ptr(),
            ICON_SOURCE,
            scale,
            FORCE_REGULAR_ICON,
            null_mut(),
        )
    } else {
        let info = gtk_icon_theme_lookup_by_gicon_for_scale(
            theme,
            icon,
            ICON_SOURCE,
            scale,
            FORCE_REGULAR_ICON,
        );
        if info.is_null() {
            return None;
        }
        let pixbuf = gtk_icon_info_load_icon(info, null_mut());
        g_object_unref(info);
        pixbuf
    };
    if pixbuf.is_null() {
        return None;
    }
    let surface = normalize_icon(pixbuf, scale);
    g_object_unref(pixbuf);
    surface
}

unsafe fn refresh_icon(widget: Ptr, theme: Ptr) {
    let metadata =
        &*g_object_get_data(widget, ICON_METADATA.as_ptr()).cast::<std::rc::Rc<Metadata>>();
    let cache = &*g_object_get_data(theme, ICON_CACHE.as_ptr()).cast::<IconCache>();
    let scale = gtk_widget_get_scale_factor(widget).max(1);
    let key = (
        if metadata.icon.is_null() {
            String::new()
        } else {
            metadata.key.clone()
        },
        scale,
    );
    let cached = cache.borrow().get(&key).map(|surface| surface.0);
    let surface = cached.or_else(|| {
        let surface = load_icon(theme, metadata.icon, scale).or_else(|| {
            if metadata.icon.is_null() {
                None
            } else {
                load_icon(theme, null_mut(), scale)
            }
        })?;
        let ptr = surface.0;
        cache.borrow_mut().insert(key, surface);
        Some(ptr)
    });
    if let Some(surface) = surface {
        gtk_image_set_from_surface(widget, surface);
    } else {
        gtk_image_set_from_icon_name(widget, c"application-x-executable".as_ptr(), 1);
        gtk_image_set_pixel_size(widget, ICON);
    }
}

unsafe extern "C" fn icon_scale_changed(widget: Ptr, _: Ptr, theme: Ptr) {
    refresh_icon(widget, theme);
}

unsafe extern "C" fn icon_realized(widget: Ptr, theme: Ptr) {
    refresh_icon(widget, theme);
}

unsafe extern "C" fn icon_theme_changed(theme: Ptr, widget: Ptr) {
    refresh_icon(widget, theme);
}

unsafe fn image(meta: &std::rc::Rc<Metadata>) -> Ptr {
    let theme = gtk_icon_theme_get_default();
    if theme.is_null() {
        let widget = gtk_image_new_from_icon_name(c"application-x-executable".as_ptr(), 1);
        gtk_image_set_pixel_size(widget, ICON);
        gtk_widget_set_size_request(widget, ICON, ICON);
        return widget;
    }
    if g_object_get_data(theme, ICON_CACHE.as_ptr()).is_null() {
        let cache = Box::into_raw(Box::new(IconCache::default())).cast();
        g_object_set_data_full(theme, ICON_CACHE.as_ptr(), cache, release_icon_cache);
        g_signal_connect_data(
            theme,
            c"changed".as_ptr(),
            callback(clear_icon_cache as *const ()),
            cache,
            None,
            0,
        );
    }
    let widget = gtk_image_new();
    gtk_widget_set_size_request(widget, ICON, ICON);
    g_object_set_data_full(
        widget,
        ICON_METADATA.as_ptr(),
        Box::into_raw(Box::new(meta.clone())).cast(),
        release_icon_metadata,
    );
    g_signal_connect_data(
        widget,
        c"realize".as_ptr(),
        callback(icon_realized as *const ()),
        theme,
        None,
        0,
    );
    g_signal_connect_data(
        widget,
        c"notify::scale-factor".as_ptr(),
        callback(icon_scale_changed as *const ()),
        theme,
        None,
        0,
    );
    g_signal_connect_object(
        theme,
        c"changed".as_ptr(),
        callback(icon_theme_changed as *const ()),
        widget,
        0,
    );
    widget
}

unsafe fn button(id: &str, icon: Ptr) -> Ptr {
    let button = gtk_button_new();
    gtk_widget_set_name(button, c"running-app-item".as_ptr());
    gtk_container_add(button, icon);
    gtk_widget_show_all(icon);
    g_signal_connect_data(
        button,
        c"clicked".as_ptr(),
        callback(clicked as *const ()),
        Box::into_raw(Box::new(id.to_owned())).cast(),
        callback(drop_string as *const ()),
        0,
    );
    button
}

#[repr(C)]
#[derive(Default)]
struct GtkBorder {
    left: i16,
    right: i16,
    top: i16,
    bottom: i16,
}

struct Background {
    alpha: f64,
    style: Ptr,
}

unsafe extern "C" fn drop_background(data: Ptr, _: Ptr) {
    let paint = Box::from_raw(data.cast::<Background>());
    if !paint.style.is_null() {
        g_object_unref(paint.style);
    }
}

unsafe extern "C" fn draw_background(widget: Ptr, cr: Ptr, data: Ptr) -> c_int {
    let paint = &mut *data.cast::<Background>();
    if paint.alpha <= 0.0 {
        return 0;
    }
    if paint.style.is_null() {
        paint.style = gtk_style_context_new();
        gtk_style_context_set_screen(paint.style, gtk_widget_get_screen(widget));
        gtk_style_context_set_path(paint.style, gtk_widget_get_path(widget));
        gtk_style_context_add_class(paint.style, c"running-app-active-paint".as_ptr());
    }
    let mut margin = GtkBorder::default();
    gtk_style_context_get_margin(paint.style, 0, &mut margin);
    let x = f64::from(margin.left);
    let y = f64::from(margin.top);
    let width = f64::from(gtk_widget_get_allocated_width(widget)) - x - f64::from(margin.right);
    let height = f64::from(gtk_widget_get_allocated_height(widget)) - y - f64::from(margin.bottom);
    if paint.alpha < 1.0 {
        cairo_save(cr);
        cairo_rectangle(cr, x, y, width, height);
        cairo_clip(cr);
        cairo_push_group(cr);
    }
    gtk_render_background(paint.style, cr, x, y, width, height);
    if paint.alpha < 1.0 {
        cairo_pop_group_to_source(cr);
        cairo_paint_with_alpha(cr, paint.alpha);
        cairo_restore(cr);
    }
    0
}

unsafe extern "C" fn draw_label(widget: Ptr, cr: Ptr, layout: Ptr) -> c_int {
    let mut height = 0;
    pango_layout_get_pixel_size(layout, null_mut(), &mut height);
    let width = gtk_widget_get_allocated_width(widget);
    let allocated_height = gtk_widget_get_allocated_height(widget);
    cairo_save(cr);
    cairo_rectangle(cr, 0.0, 0.0, f64::from(width), f64::from(allocated_height));
    cairo_clip(cr);
    gtk_render_layout(
        gtk_widget_get_style_context(widget),
        cr,
        f64::from(LABEL_GAP),
        f64::from((allocated_height - height) / 2),
        layout,
    );
    cairo_restore(cr);
    0
}

unsafe extern "C" fn drop_layout(data: Ptr, _: Ptr) {
    g_object_unref(data);
}

unsafe fn app_button(key: &str, meta: &std::rc::Rc<Metadata>) -> (Ptr, Ptr, *mut Background) {
    let content = gtk_box_new(0, 0);
    let label = gtk_drawing_area_new();
    gtk_widget_set_name(label, c"running-app-label".as_ptr());
    gtk_widget_set_has_window(label, 0);
    gtk_widget_set_opacity(label, 0.0);
    gtk_box_pack_start(content, image(meta), 0, 0, 0);
    gtk_box_pack_start(content, label, 0, 0, 0);
    let item = button(key, content);
    gtk_widget_hide(label);

    // The text is shaped at its final ellipsis width and clipped during the
    // animation. Changing allocation never reshapes text or updates scrollbars.
    let layout = gtk_widget_create_pango_layout(label, cstring(&meta.name).as_ptr());
    pango_layout_set_width(layout, LABEL * 1024);
    pango_layout_set_ellipsize(layout, 3);
    pango_layout_set_single_paragraph_mode(layout, 1);
    g_signal_connect_data(
        label,
        c"draw".as_ptr(),
        callback(draw_label as *const ()),
        layout,
        callback(drop_layout as *const ()),
        0,
    );
    let paint = Box::into_raw(Box::new(Background {
        alpha: 0.0,
        style: null_mut(),
    }));
    g_signal_connect_data(
        item,
        c"draw".as_ptr(),
        callback(draw_background as *const ()),
        paint.cast(),
        callback(drop_background as *const ()),
        0,
    );
    (item, label, paint)
}

unsafe extern "C" fn drop_string(data: Ptr, _: Ptr) {
    drop(Box::from_raw(data.cast::<String>()));
}
unsafe extern "C" fn activated(_: Ptr, data: Ptr) {
    let addr = &*data.cast::<String>();
    focus(addr);
}
fn focus(addr: &str) {
    let Some(addr) = address(addr) else { return };
    let Some((path, _)) = sockets() else { return };
    std::thread::spawn(move || {
        let _ = request(
            &path,
            &format!("dispatch hl.dsp.focus({{window = \"address:{addr}\"}})"),
        );
    });
}

unsafe fn selector(menu: Ptr, app: &App) {
    for window in &app.windows {
        let row = gtk_menu_item_new_with_label(
            cstring(if window.title.is_empty() {
                &app.meta.name
            } else {
                &window.title
            })
            .as_ptr(),
        );
        let label = gtk_bin_get_child(row);
        gtk_label_set_ellipsize(label, 3);
        gtk_label_set_max_width_chars(label, 44);
        g_signal_connect_data(
            row,
            c"activate".as_ptr(),
            callback(activated as *const ()),
            Box::into_raw(Box::new(window.address.clone())).cast(),
            callback(drop_string as *const ()),
            0,
        );
        gtk_menu_shell_append(menu, row);
    }
}
unsafe extern "C" fn menu_done(menu: Ptr, button: Ptr) {
    STATE.with(|state| {
        if let Ok(mut state) = state.try_borrow_mut() {
            for bar in &mut state.bars {
                if bar.menu == menu {
                    bar.menu = null_mut();
                }
            }
        }
    });
    gtk_widget_set_has_tooltip(button, 1);
    g_idle_add_full(0, destroy_menu, g_object_ref(menu), g_object_unref);
}
unsafe extern "C" fn destroy_menu(menu: Ptr) -> c_int {
    gtk_widget_destroy(menu);
    0
}
unsafe extern "C" fn clicked(button: Ptr, data: Ptr) {
    let id = &*data.cast::<String>();
    let menu = STATE.with(|state| {
        let mut state = state.borrow_mut();
        let State {
            bars, apps, active, ..
        } = &mut *state;
        let Some(bar) = bars.iter_mut().find(|bar| {
            bar.overflow == button || bar.items.get(id).is_some_and(|item| item.button == button)
        }) else {
            return null_mut();
        };
        if !bar.menu.is_null() {
            return null_mut();
        }
        let app = apps.get(id);
        if let Some(app) = app
            && app.windows.len() == 1
        {
            if active.as_deref() != Some(id) {
                focus(&app.windows[0].address);
            }
            return null_mut();
        }
        let menu = gtk_menu_new();
        if let Some(app) = app {
            selector(menu, app);
        } else {
            for key in &bar.hidden {
                let app = &apps[key];
                let row = gtk_menu_item_new();
                let content = gtk_box_new(0, 8);
                let label = gtk_label_new(cstring(&app.meta.name).as_ptr());
                gtk_label_set_ellipsize(label, 3);
                gtk_label_set_max_width_chars(label, 28);
                gtk_box_pack_start(content, image(&app.meta), 0, 0, 0);
                gtk_box_pack_start(content, label, 0, 0, 0);
                gtk_container_add(row, content);
                if app.windows.len() == 1 {
                    g_signal_connect_data(
                        row,
                        c"activate".as_ptr(),
                        callback(activated as *const ()),
                        Box::into_raw(Box::new(app.windows[0].address.clone())).cast(),
                        callback(drop_string as *const ()),
                        0,
                    );
                } else {
                    let submenu = gtk_menu_new();
                    selector(submenu, app);
                    gtk_menu_item_set_submenu(row, submenu);
                    gtk_widget_show_all(submenu);
                }
                gtk_menu_shell_append(menu, row);
            }
        }
        bar.menu = menu;
        menu
    });
    if menu.is_null() {
        return;
    }
    cancel_tooltip();
    gtk_widget_set_has_tooltip(button, 0);
    gtk_menu_attach_to_widget(menu, button, None);
    g_signal_connect_object(
        menu,
        c"deactivate".as_ptr(),
        callback(menu_done as *const ()),
        button,
        0,
    );
    gtk_widget_show_all(menu);
    gtk_menu_popup_at_widget(menu, button, 7, 1, null_mut());
}

unsafe extern "C" fn find_section(child: Ptr, data: Ptr) {
    let (class, found) = &mut *data.cast::<(&CStr, Ptr)>();
    if !found.is_null() {
        return;
    }
    if gtk_style_context_has_class(gtk_widget_get_style_context(child), class.as_ptr()) != 0 {
        *found = child;
    } else if g_type_check_instance_is_a(child, gtk_container_get_type()) != 0 {
        gtk_container_foreach(child, find_section, data);
    }
}

unsafe fn section_width(bar: Ptr, class: &CStr) -> i32 {
    let mut result: (&CStr, Ptr) = (class, null_mut());
    find_section(bar, (&raw mut result).cast());
    let mut natural = 0;
    if !result.1.is_null() {
        gtk_widget_get_preferred_width(result.1, null_mut(), &mut natural);
    }
    natural
}

unsafe fn available_width(bar: &Bar) -> i32 {
    let mut x = 0;
    gtk_widget_translate_coordinates(bar.row, bar.toplevel, 0, 0, &mut x, null_mut());
    let width = gtk_widget_get_allocated_width(bar.toplevel);
    let center = section_width(bar.toplevel, c"modules-center");
    let right = section_width(bar.toplevel, c"modules-right");
    ((width - center) / 2).min(width - center - right) - x - 12
}

unsafe fn refresh_bars(state: &mut State) {
    let State {
        bars,
        order,
        apps,
        active,
        ..
    } = state;
    for bar in bars {
        let stale: Vec<_> = bar
            .items
            .keys()
            .filter(|key| !apps.contains_key(*key))
            .cloned()
            .collect();
        for key in stale {
            let item = bar.items.remove(&key).unwrap();
            gtk_widget_destroy(item.button);
        }
        let wrapper = gtk_widget_get_parent(bar.row);
        let available = available_width(bar);
        bar.available = available;
        let label_space = LABEL + LABEL_GAP;
        let with_label = active.is_some() && available >= ITEM * 2 + label_space;
        let mut retarget = false;
        let slots =
            ((available - if with_label { label_space } else { 0 }) / ITEM).clamp(0, 12) as usize;
        let visible_count = if order.len() > slots {
            slots.saturating_sub(1)
        } else {
            slots
        };
        let mut visible = order
            .iter()
            .take(visible_count)
            .cloned()
            .collect::<HashSet<_>>();
        if visible_count > 0
            && let Some(key) = active
            && !visible.contains(key)
        {
            visible.remove(&order[visible_count - 1]);
            visible.insert(key.clone());
        }
        bar.hidden = order
            .iter()
            .filter(|key| !visible.contains(*key))
            .cloned()
            .collect();
        for (position, key) in order.iter().enumerate() {
            let app = &apps[key];
            let is_active = active.as_ref() == Some(key);
            let show = visible.contains(key);
            let item = bar.items.entry(key.clone()).or_insert_with(|| {
                let (widget, label, background) = app_button(key, &app.meta);
                gtk_box_pack_start(bar.row, widget, 0, 0, 0);
                Item {
                    button: widget,
                    label,
                    frame: Visual::default(),
                    from: Visual::default(),
                    target: Visual::default(),
                    background,
                    tooltip: String::new(),
                    active: false,
                    visible: false,
                    position: usize::MAX,
                }
            });
            if item.position != position {
                gtk_box_reorder_child(bar.row, item.button, position as i32);
                item.position = position;
            }
            let show_label = is_active && with_label && show;
            if item.target != Visual::target(is_active, show_label) {
                item.select(is_active, show_label);
                retarget = true;
            }
            if item.visible != show {
                gtk_widget_set_visible(item.button, show.into());
                item.visible = show;
                retarget = true;
            }
            update_tooltip(item, app, bar.menu);
        }
        if retarget {
            bar.retarget();
        } else {
            bar.moving.retain(|key| bar.items.contains_key(key));
            bar.moving.sort_by_key(|key| bar.items[key].position);
        }
        let overflow = !bar.hidden.is_empty() && slots != 0;
        if (gtk_widget_get_visible(bar.overflow) != 0) != overflow {
            gtk_widget_set_visible(bar.overflow, overflow.into());
        }
        let show = overflow || !visible.is_empty();
        if !wrapper.is_null() {
            let eventbox = gtk_widget_get_parent(wrapper);
            if !eventbox.is_null() && (gtk_widget_get_visible(eventbox) != 0) != show {
                gtk_widget_set_visible(eventbox, show.into());
            }
        }
    }
}

unsafe fn update_tooltip(item: &mut Item, app: &App, menu: Ptr) {
    let mut tooltip = app.meta.name.clone();
    if let Some(window) = app.windows.first()
        && !window.title.is_empty()
        && window.title != tooltip
    {
        tooltip.push('\n');
        tooltip.extend(window.title.chars().take(160));
    }
    if app.windows.len() > 1 {
        tooltip.push_str(&format!("\n{} windows", app.windows.len()));
    }
    if item.tooltip != tooltip {
        gtk_widget_set_tooltip_text(item.button, cstring(&tooltip).as_ptr());
        if !menu.is_null() && gtk_menu_get_attach_widget(menu) == item.button {
            gtk_widget_set_has_tooltip(item.button, 0);
        }
        item.tooltip = tooltip;
    }
}

unsafe fn change_focus(state: &mut State, address: &str) {
    let active = state.addresses.get(address).cloned();
    if let Some(key) = &active {
        let app = state.apps.get_mut(key).unwrap();
        if let Some(position) = app
            .windows
            .iter()
            .position(|window| window.address == address)
            && position != 0
        {
            app.windows[..=position].rotate_right(1);
            for bar in &mut state.bars {
                if let Some(item) = bar.items.get_mut(key) {
                    update_tooltip(item, app, bar.menu);
                }
            }
        }
    }
    if state.active == active {
        return;
    }
    let previous = std::mem::replace(&mut state.active, active);
    let (Some(previous), Some(active)) = (previous, &state.active) else {
        refresh_bars(state);
        return;
    };
    if state.bars.iter().any(|bar| {
        !bar.hidden.is_empty()
            && (bar.hidden.contains(active)
                || bar
                    .hidden
                    .iter()
                    .any(|key| bar.items[key].position < bar.items[&previous].position))
    }) {
        // The active item may need the reserved slot in the overflow layout.
        refresh_bars(state);
        return;
    }
    for bar in &mut state.bars {
        let label = bar.available >= ITEM * 2 + LABEL + LABEL_GAP;
        if let Some(item) = bar.items.get_mut(&previous) {
            item.select(false, false);
        }
        if let Some(item) = bar.items.get_mut(active) {
            item.select(true, label && item.visible);
        }
        bar.retarget();
    }
}

unsafe extern "C" fn resized(widget: Ptr, _: Ptr, row: Ptr) {
    // The animated children can allocate every frame without changing the
    // space available to the group. Defer that check until the transition ends,
    // unless the monitor changed the bar's allocation.
    STATE.with(|state| {
        if let Ok(mut state) = state.try_borrow_mut()
            && let Some(bar) = state.bars.iter_mut().find(|bar| bar.row == row)
        {
            let width = gtk_widget_get_allocated_width(widget);
            let check = bar.timeline.is_none() || bar.allocation_width != width;
            bar.allocation_width = width;
            if check && bar.idle == 0 {
                bar.idle = g_idle_add(layout, row);
            }
        }
    });
}
unsafe extern "C" fn layout(row: Ptr) -> c_int {
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        if let Some(bar) = state.bars.iter_mut().find(|bar| bar.row == row) {
            bar.idle = 0;
            // Animation frames can trigger allocation without changing the
            // available space. Recalculate overflow only when that space moves.
            if available_width(bar) != bar.available {
                refresh_bars(&mut state);
            }
        }
    });
    0
}

unsafe extern "C" fn destroyed(row: Ptr, _: Ptr) {
    STATE.with(|state| {
        if let Ok(mut state) = state.try_borrow_mut()
            && let Some(index) = state.bars.iter().position(|bar| bar.row == row)
        {
            let bar = state.bars.remove(index);
            if bar.idle != 0 {
                g_source_remove(bar.idle);
            }
        }
    });
}

struct Feed {
    socket: UnixStream,
    latest: Mailbox,
}

unsafe extern "C" fn feed_ready(_: c_int, _: c_int, data: Ptr) -> c_int {
    let feed = &mut *data.cast::<Feed>();
    let Ok(size) = feed.socket.read(&mut [0; 4096]) else {
        return 0;
    };
    if size == 0 {
        return 0;
    }
    let snapshot = feed.latest.lock().unwrap().take();
    if let Some(snapshot) = snapshot {
        let Some(windows) = snapshot.windows else {
            STATE.with(|state| change_focus(&mut state.borrow_mut(), &snapshot.active));
            return 1;
        };
        let menus = STATE.with(|state| {
            let state = state.borrow();
            let present: HashSet<_> = windows.iter().map(|w| w.address.as_str()).collect();
            let previous = state.apps.values().flat_map(|app| &app.windows);
            let changed = previous.clone().count() != present.len()
                || previous
                    .clone()
                    .any(|w| !present.contains(w.address.as_str()));
            state
                .bars
                .iter()
                .filter(|bar| changed && !bar.menu.is_null())
                .map(|bar| g_object_ref(bar.menu))
                .collect::<Vec<_>>()
        });
        for menu in menus {
            gtk_menu_shell_deactivate(menu);
            g_object_unref(menu);
        }
        STATE.with(|state| {
            let mut state = state.borrow_mut();
            let catalog = state.catalog.get_or_insert_with(|| Catalog::load());
            catalog
                .processes
                .retain(|pid, _| windows.iter().any(|w| w.pid == *pid));
            let mut apps = HashMap::new();
            let mut seen = Vec::new();
            let mut active = None;
            let mut addresses = HashMap::new();
            for window in windows {
                let meta = catalog.resolve(&window);
                if window.address == snapshot.active {
                    active = Some(meta.key.clone());
                }
                addresses.insert(window.address.clone(), meta.key.clone());
                apps.entry(meta.key.clone())
                    .or_insert_with(|| {
                        seen.push(meta.key.clone());
                        App {
                            meta,
                            windows: Vec::new(),
                        }
                    })
                    .windows
                    .push(window);
            }
            for app in apps.values_mut() {
                app.windows.sort_by_key(|window| {
                    (
                        window.address != snapshot.active,
                        if window.recent < 0 {
                            i64::MAX
                        } else {
                            window.recent
                        },
                    )
                });
            }
            state.order = seen;
            state.apps = apps;
            state.addresses = addresses;
            state.active = active;
            refresh_bars(&mut state);
        });
    }
    1
}
unsafe extern "C" fn drop_feed(data: Ptr) {
    drop(Box::from_raw(data.cast::<Feed>()));
}

unsafe extern "C" fn hide_placeholder(widget: Ptr, _: Ptr, _: Ptr) {
    if gtk_widget_get_visible(widget) != 0 {
        gtk_widget_set_visible(widget, 0);
    }
}

unsafe extern "C" fn attach(placeholder: Ptr) -> c_int {
    let content = gtk_widget_get_parent(placeholder);
    if content.is_null() {
        return 0;
    }
    let input = gtk_widget_get_parent(content);
    if input.is_null() {
        return 0;
    }
    let group = gtk_widget_get_parent(input);
    if group.is_null()
        || gtk_style_context_has_class(gtk_widget_get_style_context(group), GROUP.as_ptr()) == 0
    {
        return 0;
    }
    let toplevel = gtk_widget_get_toplevel(group);
    let row = gtk_box_new(0, 0);
    gtk_widget_set_name(row, GROUP.as_ptr());
    let icon = gtk_image_new_from_icon_name(c"view-more-symbolic".as_ptr(), 1);
    gtk_image_set_pixel_size(icon, ICON);
    let overflow = button("", icon);
    gtk_widget_set_tooltip_text(overflow, c"More running applications".as_ptr());
    gtk_box_pack_end(row, overflow, 0, 0, 0);
    gtk_box_pack_start(group, row, 0, 0, 0);
    gtk_widget_set_no_show_all(input, 1);
    g_signal_connect_data(
        input,
        c"notify::visible".as_ptr(),
        callback(hide_placeholder as *const ()),
        null_mut(),
        None,
        0,
    );
    hide_placeholder(input, null_mut(), null_mut());
    gtk_widget_set_visible(row, 1);
    let mut start = false;
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        state.bars.push(Bar {
            row,
            items: HashMap::new(),
            overflow,
            hidden: Vec::new(),
            toplevel,
            available: 0,
            idle: 0,
            timeline: None,
            moving: Vec::new(),
            allocation_width: gtk_widget_get_allocated_width(toplevel),
            menu: null_mut(),
        });
        start = !state.watching;
        state.watching = true;
        refresh_bars(&mut state);
    });
    g_signal_connect_data(
        row,
        c"destroy".as_ptr(),
        callback(destroyed as *const ()),
        null_mut(),
        None,
        0,
    );
    g_signal_connect_object(
        toplevel,
        c"size-allocate".as_ptr(),
        callback(resized as *const ()),
        row,
        0,
    );
    if start {
        if let Some((path, events)) = sockets()
            && let Ok(events) = UnixStream::connect(events)
            && let Ok((socket, sender)) = UnixStream::pair()
        {
            let latest = Mailbox::default();
            let fd = socket.as_raw_fd();
            let feed = Box::into_raw(Box::new(Feed {
                socket,
                latest: latest.clone(),
            }));
            g_unix_fd_add_full(0, fd, 1 | 8 | 16, feed_ready, feed.cast(), drop_feed);
            std::thread::spawn(move || watch(path, events, sender, latest));
        }
    }
    0
}

pub(super) unsafe fn scan(widget: Ptr, name: &[u8]) {
    if name == b"custom-running-applications" && g_object_get_data(widget, GROUP.as_ptr()).is_null()
    {
        g_object_set_data(widget, GROUP.as_ptr(), widget);
        g_idle_add_full(0, attach, g_object_ref(widget), g_object_unref);
    }
}

#[repr(C)]
struct List {
    data: Ptr,
    next: *mut List,
    previous: *mut List,
}

#[link(name = "gtk-3")]
unsafe extern "C" {
    fn gtk_box_new(orientation: c_int, spacing: c_int) -> Ptr;
    fn gtk_box_pack_start(container: Ptr, child: Ptr, expand: c_int, fill: c_int, padding: c_uint);
    fn gtk_box_pack_end(container: Ptr, child: Ptr, expand: c_int, fill: c_int, padding: c_uint);
    fn gtk_box_reorder_child(container: Ptr, child: Ptr, position: c_int);
    fn gtk_button_new() -> Ptr;
    fn gtk_label_new(text: *const c_char) -> Ptr;
    fn gtk_label_set_ellipsize(label: Ptr, mode: c_int);
    fn gtk_label_set_max_width_chars(label: Ptr, count: c_int);
    fn gtk_drawing_area_new() -> Ptr;
    fn gtk_widget_set_has_window(widget: Ptr, has_window: c_int);
    fn gtk_widget_hide(widget: Ptr);
    fn gtk_widget_set_opacity(widget: Ptr, opacity: f64);
    fn gtk_widget_queue_draw(widget: Ptr);
    fn gtk_widget_get_allocated_height(widget: Ptr) -> c_int;
    fn gtk_widget_create_pango_layout(widget: Ptr, text: *const c_char) -> Ptr;
    fn gtk_widget_get_screen(widget: Ptr) -> Ptr;
    fn gtk_widget_get_path(widget: Ptr) -> Ptr;
    fn gtk_style_context_new() -> Ptr;
    fn gtk_style_context_set_screen(style: Ptr, screen: Ptr);
    fn gtk_style_context_set_path(style: Ptr, path: Ptr);
    fn gtk_style_context_get_margin(style: Ptr, state: c_uint, margin: *mut GtkBorder);
    fn gtk_render_background(style: Ptr, cr: Ptr, x: f64, y: f64, w: f64, h: f64);
    fn gtk_render_layout(style: Ptr, cr: Ptr, x: f64, y: f64, layout: Ptr);
    fn gtk_container_add(container: Ptr, child: Ptr);
    fn gtk_bin_get_child(container: Ptr) -> Ptr;
    fn gtk_widget_set_name(widget: Ptr, name: *const c_char);
    fn gtk_widget_set_tooltip_text(widget: Ptr, text: *const c_char);
    fn gtk_widget_set_no_show_all(widget: Ptr, setting: c_int);
    fn gtk_widget_show_all(widget: Ptr);
    fn gtk_widget_destroy(widget: Ptr);
    fn gtk_widget_set_size_request(widget: Ptr, width: c_int, height: c_int);
    fn gtk_widget_get_settings(widget: Ptr) -> Ptr;
    fn gtk_widget_get_mapped(widget: Ptr) -> c_int;
    fn gtk_widget_add_tick_callback(
        widget: Ptr,
        callback: unsafe extern "C" fn(Ptr, Ptr, Ptr) -> c_int,
        data: Ptr,
        destroy: Option<Callback>,
    ) -> c_uint;
    fn gtk_widget_get_allocated_width(widget: Ptr) -> c_int;
    fn gtk_widget_get_preferred_width(widget: Ptr, minimum: *mut c_int, natural: *mut c_int);
    fn gtk_widget_get_toplevel(widget: Ptr) -> Ptr;
    fn gtk_widget_translate_coordinates(
        src: Ptr,
        dest: Ptr,
        x: c_int,
        y: c_int,
        dest_x: *mut c_int,
        dest_y: *mut c_int,
    ) -> c_int;
    fn gtk_image_new() -> Ptr;
    fn gtk_image_new_from_icon_name(name: *const c_char, size: c_int) -> Ptr;
    fn gtk_image_set_from_icon_name(widget: Ptr, name: *const c_char, size: c_int);
    fn gtk_image_set_from_surface(widget: Ptr, surface: Ptr);
    fn gtk_widget_get_scale_factor(widget: Ptr) -> c_int;
    fn gtk_icon_theme_get_default() -> Ptr;
    fn gtk_icon_theme_lookup_by_gicon_for_scale(
        theme: Ptr,
        icon: Ptr,
        size: c_int,
        scale: c_int,
        flags: c_uint,
    ) -> Ptr;
    fn gtk_icon_theme_load_icon_for_scale(
        theme: Ptr,
        name: *const c_char,
        size: c_int,
        scale: c_int,
        flags: c_uint,
        error: Ptr,
    ) -> Ptr;
    fn gtk_icon_info_load_icon(info: Ptr, error: Ptr) -> Ptr;
    fn gtk_image_set_pixel_size(image: Ptr, size: c_int);
    fn gtk_menu_new() -> Ptr;
    fn gtk_menu_attach_to_widget(menu: Ptr, widget: Ptr, detach: Option<Callback>);
    fn gtk_menu_get_attach_widget(menu: Ptr) -> Ptr;
    fn gtk_menu_shell_deactivate(menu: Ptr);
    fn gtk_menu_popup_at_widget(
        menu: Ptr,
        widget: Ptr,
        widget_anchor: c_int,
        menu_anchor: c_int,
        event: Ptr,
    );
    fn gtk_menu_item_new() -> Ptr;
    fn gtk_menu_item_new_with_label(label: *const c_char) -> Ptr;
    fn gtk_menu_item_set_submenu(item: Ptr, menu: Ptr);
    fn gtk_menu_shell_append(menu: Ptr, row: Ptr);
}
#[link(name = "gdk-3")]
unsafe extern "C" {
    fn gdk_frame_clock_get_frame_time(clock: Ptr) -> i64;
    fn gdk_cairo_surface_create_from_pixbuf(pixbuf: Ptr, scale: c_int, window: Ptr) -> Ptr;
}
#[link(name = "gobject-2.0")]
unsafe extern "C" {
    fn g_object_get(object: Ptr, property: *const c_char, ...);
    fn g_object_set_data_full(
        object: Ptr,
        key: *const c_char,
        data: Ptr,
        destroy: unsafe extern "C" fn(Ptr),
    );
}
#[link(name = "gio-2.0")]
unsafe extern "C" {
    fn g_app_info_get_all() -> *mut List;
    fn g_app_info_get_id(app: Ptr) -> *const c_char;
    fn g_app_info_get_display_name(app: Ptr) -> *const c_char;
    fn g_app_info_get_icon(app: Ptr) -> Ptr;
    fn g_app_info_get_executable(app: Ptr) -> *const c_char;
    fn g_desktop_app_info_get_type() -> usize;
    fn g_desktop_app_info_get_startup_wm_class(app: Ptr) -> *const c_char;
}
#[link(name = "glib-2.0")]
unsafe extern "C" {
    fn g_get_monotonic_time() -> i64;
    fn g_list_free(list: Ptr);
    fn g_idle_add(callback: unsafe extern "C" fn(Ptr) -> c_int, data: Ptr) -> c_uint;
    fn g_idle_add_full(
        priority: c_int,
        callback: unsafe extern "C" fn(Ptr) -> c_int,
        data: Ptr,
        destroy: unsafe extern "C" fn(Ptr),
    ) -> c_uint;
    fn g_source_remove(id: c_uint) -> c_int;
    fn g_unix_fd_add_full(
        priority: c_int,
        fd: c_int,
        condition: c_int,
        callback: unsafe extern "C" fn(c_int, c_int, Ptr) -> c_int,
        data: Ptr,
        destroy: unsafe extern "C" fn(Ptr),
    ) -> c_uint;
}
#[link(name = "json-glib-1.0")]
unsafe extern "C" {
    fn json_parser_new() -> Ptr;
    fn json_parser_load_from_data(
        parser: Ptr,
        data: *const c_char,
        size: isize,
        error: Ptr,
    ) -> c_int;
    fn json_parser_get_root(parser: Ptr) -> Ptr;
    fn json_node_get_array(node: Ptr) -> Ptr;
    fn json_node_get_object(node: Ptr) -> Ptr;
    fn json_array_get_length(array: Ptr) -> c_uint;
    fn json_array_get_int_element(array: Ptr, index: c_uint) -> i64;
    fn json_array_get_object_element(array: Ptr, index: c_uint) -> Ptr;
    fn json_object_get_boolean_member(object: Ptr, key: *const c_char) -> c_int;
    fn json_object_get_string_member(object: Ptr, key: *const c_char) -> *const c_char;
    fn json_object_get_int_member(object: Ptr, key: *const c_char) -> i64;
    fn json_object_has_member(object: Ptr, key: *const c_char) -> c_int;
    fn json_object_get_object_member(object: Ptr, key: *const c_char) -> Ptr;
    fn json_object_get_array_member(object: Ptr, key: *const c_char) -> Ptr;
}

#[link(name = "pango-1.0")]
unsafe extern "C" {
    fn pango_layout_set_width(layout: Ptr, width: c_int);
    fn pango_layout_set_ellipsize(layout: Ptr, mode: c_int);
    fn pango_layout_set_single_paragraph_mode(layout: Ptr, setting: c_int);
    fn pango_layout_get_pixel_size(layout: Ptr, width: *mut c_int, height: *mut c_int);
}

#[link(name = "cairo")]
unsafe extern "C" {
    fn cairo_surface_destroy(surface: Ptr);
    fn cairo_save(cr: Ptr);
    fn cairo_restore(cr: Ptr);
    fn cairo_rectangle(cr: Ptr, x: f64, y: f64, width: f64, height: f64);
    fn cairo_clip(cr: Ptr);
    fn cairo_push_group(cr: Ptr);
    fn cairo_pop_group_to_source(cr: Ptr);
    fn cairo_paint_with_alpha(cr: Ptr, alpha: f64);
}

#[link(name = "gdk_pixbuf-2.0")]
unsafe extern "C" {
    fn gdk_pixbuf_get_width(pixbuf: Ptr) -> c_int;
    fn gdk_pixbuf_get_height(pixbuf: Ptr) -> c_int;
    fn gdk_pixbuf_get_has_alpha(pixbuf: Ptr) -> c_int;
    fn gdk_pixbuf_get_rowstride(pixbuf: Ptr) -> c_int;
    fn gdk_pixbuf_read_pixels(pixbuf: Ptr) -> *const u8;
    fn gdk_pixbuf_new_subpixbuf(pixbuf: Ptr, x: c_int, y: c_int, w: c_int, h: c_int) -> Ptr;
    fn gdk_pixbuf_scale_simple(pixbuf: Ptr, w: c_int, h: c_int, interpolation: c_int) -> Ptr;
    fn gdk_pixbuf_new(colorspace: c_int, alpha: c_int, bits: c_int, w: c_int, h: c_int) -> Ptr;
    fn gdk_pixbuf_fill(pixbuf: Ptr, rgba: u32);
    fn gdk_pixbuf_copy_area(
        source: Ptr,
        x: c_int,
        y: c_int,
        w: c_int,
        h: c_int,
        destination: Ptr,
        dest_x: c_int,
        dest_y: c_int,
    );
}
