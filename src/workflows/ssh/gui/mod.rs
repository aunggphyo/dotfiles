//! On-demand GTK4 SSH Manager.
mod action_menu;
mod dialog;
mod editor;
mod feedback;
mod help;
mod hosts;
mod transfer;
use feedback::Notice;
mod keys;
mod layout;
mod segments;
mod select;
mod sessions;
mod settings;
mod terminal;
mod unlock;
mod window;
mod workspace;

use super::{Result, fail, harden};
use dialog::Confirmation;
use gtk4::{self as gtk, glib, prelude::*};
use std::rc::Rc;

const APP_ID: &str = "io.github.arch.SshManager";
const APP_PATH: &str = "/io/github/arch/SshManager";

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Route {
    Hosts,
    Sessions,
    Add,
    Edit(String),
    Duplicate(String),
    Delete(String),
    Import,
    Keys,
    ImportKey,
    Settings,
    Help,
    Vault,
}

impl Route {
    pub(super) fn parse(args: &[String]) -> Result<Self> {
        Ok(match args {
            [] => Self::Hosts,
            [flag] if flag == "--sessions" => Self::Sessions,
            [flag] if flag == "--add" => Self::Add,
            [flag] if flag == "--import" => Self::Import,
            [flag] if flag == "--keys" => Self::Keys,
            [flag] if flag == "--import-key" => Self::ImportKey,
            [flag] if flag == "--help-page" => Self::Help,
            [flag] if flag == "--settings" => Self::Settings,
            [flag] if flag == "--vault" => Self::Vault,
            [flag, host] if flag == "--edit" && !host.trim().is_empty() => Self::Edit(host.clone()),
            [flag, host] if flag == "--duplicate" && !host.trim().is_empty() => {
                Self::Duplicate(host.clone())
            }
            [flag, host] if flag == "--delete" && !host.trim().is_empty() => {
                Self::Delete(host.clone())
            }
            _ => return fail("Usage: arch ssh manager [--add | --edit <host>]"),
        })
    }

    fn args(self) -> Vec<String> {
        match self {
            Self::Hosts => vec![],
            Self::Sessions => vec!["--sessions".into()],
            Self::Add => vec!["--add".into()],
            Self::Edit(name) => vec!["--edit".into(), name],
            Self::Duplicate(name) => vec!["--duplicate".into(), name],
            Self::Delete(name) => vec!["--delete".into(), name],
            Self::Import => vec!["--import".into()],
            Self::Keys => vec!["--keys".into()],
            Self::ImportKey => vec!["--import-key".into()],
            Self::Help => vec!["--help-page".into()],
            Self::Settings => vec!["--settings".into()],
            Self::Vault => vec!["--vault".into()],
        }
    }
}

fn activate_running(args: &[String]) -> bool {
    let Ok(bus) = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE) else {
        return false;
    };
    if bus
        .call_sync(
            Some(APP_ID),
            APP_PATH,
            "org.gtk.Actions",
            "Describe",
            Some(&("route",).to_variant()),
            None,
            gio::DBusCallFlags::NO_AUTO_START,
            300,
            gio::Cancellable::NONE,
        )
        .is_err()
    {
        return false;
    }
    let mut platform = std::collections::HashMap::<String, glib::Variant>::new();
    for (environment, key) in [
        ("XDG_ACTIVATION_TOKEN", "activation-token"),
        ("DESKTOP_STARTUP_ID", "desktop-startup-id"),
    ] {
        if let Ok(value) = std::env::var(environment) {
            platform.insert(key.into(), value.to_variant());
        }
    }
    let parameters = ("route", vec![args.to_variant()], platform).to_variant();
    bus.call_sync(
        Some(APP_ID),
        APP_PATH,
        "org.gtk.Actions",
        "Activate",
        Some(&parameters),
        None,
        gio::DBusCallFlags::NO_AUTO_START,
        300,
        gio::Cancellable::NONE,
    )
    .is_ok()
}

pub(super) fn run(route: Route) -> Result<()> {
    harden()?;
    let route_args = route.args();
    if activate_running(&route_args) {
        return Ok(());
    }
    glib::set_application_name("SSH Manager");
    let app = gtk::Application::new(Some(APP_ID), gio::ApplicationFlags::HANDLES_COMMAND_LINE);
    let active = Rc::new(std::cell::RefCell::new(None::<Rc<window::Manager>>));
    let action = gio::SimpleAction::new("route", Some(&Vec::<String>::static_variant_type()));
    action.connect_activate({
        let active = active.clone();
        move |_, parameter| {
            let route = parameter
                .and_then(glib::Variant::get::<Vec<String>>)
                .and_then(|args| Route::parse(&args).ok());
            if let Some(route) = route
                && let Some(manager) = active.borrow().as_ref()
            {
                manager.present(true);
                if route != Route::Hosts {
                    manager.navigate(route);
                }
            }
        }
    });
    app.add_action(&action);
    app.connect_command_line({
        let active = active.clone();
        move |app, command| {
            let args = command
                .arguments()
                .into_iter()
                .skip(1)
                .map(|arg| arg.to_string_lossy().into_owned())
                .collect::<Vec<_>>();
            let Ok(route) = Route::parse(&args) else {
                return glib::ExitCode::FAILURE;
            };
            let manager = active.borrow().clone();
            if let Some(manager) = manager {
                manager.present(true);
                if route != Route::Hosts {
                    manager.navigate(route);
                }
            } else {
                // GTK registers with the desktop portal during startup. The portal
                // needs /proc/<pid>/root then. Protect the process before creating
                // any vault worker or password widget and keep it protected.
                if let Err(error) = rustix::process::set_dumpable_behavior(
                    rustix::process::DumpableBehavior::NotDumpable,
                ) {
                    eprintln!("Cannot protect SSH Manager memory: {error}");
                    return glib::ExitCode::FAILURE;
                }
                let manager = window::Manager::new(app, route);
                manager.window.connect_destroy({
                    let active = active.clone();
                    move |_| {
                        active.borrow_mut().take();
                    }
                });
                manager.present(false);
                *active.borrow_mut() = Some(manager);
            }
            glib::ExitCode::SUCCESS
        }
    });
    let mut args = vec!["arch-ssh-manager".to_string()];
    args.extend(route_args);
    if app.run_with_args(&args) == glib::ExitCode::SUCCESS {
        Ok(())
    } else {
        fail("Could not open the SSH Manager")
    }
}

fn icon(name: &'static str) -> gtk::DrawingArea {
    outline(name, 16)
}

fn outline(name: &'static str, size: i32) -> gtk::DrawingArea {
    type Cache = std::collections::BTreeMap<(&'static str, i32), gdk_pixbuf::Pixbuf>;
    thread_local! { static ICONS: std::cell::RefCell<Cache> = Default::default(); }
    let image = gtk::DrawingArea::builder()
        .content_width(size)
        .content_height(size)
        .can_target(false)
        .build();
    image.set_draw_func(move |widget, context, width, height| {
        let size = size.min(width).min(height);
        if size <= 0 { return; }
        let scale = widget.native().and_then(|native| native.surface())
            .map_or_else(|| f64::from(widget.scale_factor()), |surface| surface.scale());
        let pixels = (f64::from(size) * scale).ceil() as i32;
        let pixbuf = ICONS.with(|cache| {
            let mut cache = cache.borrow_mut();
            if let Some(pixbuf) = cache.get(&(name, pixels)) { return Some(pixbuf.clone()); }
            let svg = match name {
                "layout-grid" => include_str!("icons/layout-grid.svg"),
                "list" => include_str!("icons/list.svg"),
                "arrow-down-up" => include_str!("icons/arrow-down-up.svg"),
                "vault" => include_str!("icons/vault.svg"),
                "circle-help" => include_str!("icons/circle-help.svg"),
                "lock-keyhole-open" => include_str!("icons/lock-keyhole-open.svg"),
                "key-round" => include_str!("../../../../assets/icons/hicolor/scalable/actions/arch-lucide-key-round-symbolic.svg"),
                "terminal" => include_str!("../../../../assets/icons/lucide/terminal.svg"),
                "columns-2" => include_str!("icons/columns-2.svg"),
                "rows-2" => include_str!("icons/rows-2.svg"),
                "search" => include_str!("../../../../assets/icons/lucide/search.svg"),
                "x" => include_str!("../../../../assets/icons/lucide/x.svg"),
                "chevron-up" => include_str!("icons/chevron-up.svg"),
                "file-key" => include_str!("icons/file-key.svg"),
                "chevron-down" => include_str!("../../../../assets/icons/lucide/chevron-down.svg"),
                "check" => include_str!("../../../../assets/icons/lucide/check.svg"),
                "chevron-left" => include_str!("../../../../assets/icons/lucide/chevron-left.svg"),
                "chevron-right" => include_str!("../../../../assets/icons/lucide/chevron-right.svg"),
                "external-link" => include_str!("../../../../assets/icons/lucide/external-link.svg"),
                "save" => include_str!("icons/save.svg"),
                "file-output" => include_str!("icons/file-output.svg"),
                "history" => include_str!("icons/history.svg"),
                "unplug" => include_str!("icons/unplug.svg"),
                "eraser" => include_str!("icons/eraser.svg"),
                "refresh-cw" => include_str!("../../../../assets/icons/lucide/refresh-cw.svg"),
                "clipboard-paste" => include_str!("../../../../assets/icons/lucide/clipboard-paste.svg"),
                "rotate-cw" => include_str!("../../../../assets/icons/lucide/rotate-cw.svg"),
                "pencil" => include_str!("icons/pencil.svg"),
                "server" => include_str!("../../../../assets/icons/lucide/server.svg"),
                "settings" => include_str!("../../../../assets/icons/lucide/settings.svg"),
                "lock-keyhole" => include_str!("../../../../assets/icons/lucide/lock-keyhole.svg"),
                "plus" => include_str!("../../../../assets/icons/lucide/plus.svg"),
                "file-input" => include_str!("../../../../assets/icons/lucide/file-input.svg"),
                "copy" => include_str!("../../../../assets/icons/lucide/copy.svg"),
                "ellipsis" => include_str!("../../../../assets/icons/lucide/ellipsis.svg"),
                "trash-2" => include_str!("../../../../assets/icons/lucide/trash.svg"),
                "folder-open" => include_str!("../../../../assets/icons/lucide/folder-open.svg"),
                _ => return None,
            };
            let loader = gdk_pixbuf::PixbufLoader::with_type("svg").ok()?;
            loader.set_size(pixels, pixels);
            loader.write(svg.as_bytes()).ok()?;
            loader.close().ok()?;
            let pixbuf = loader.pixbuf()?;
            cache.insert((name, pixels), pixbuf.clone());
            Some(pixbuf)
        });
        if let Some(pixbuf) = pixbuf {
            let color = widget.color();
            context.translate(f64::from(width - size) / 2., f64::from(height - size) / 2.);
            let scale = f64::from(size) / f64::from(pixels);
            context.scale(scale, scale);
            context.set_source_pixbuf(&pixbuf, 0., 0.);
            let mask = context.source();
            context.set_source_rgba(color.red().into(), color.green().into(), color.blue().into(), color.alpha().into());
            let _ = context.mask(&mask);
        }
    });
    image
}

fn toolbar(title: &str, actions: &[&gtk::Button]) -> gtk::Box {
    let bar = segments::bar();
    let title = ellipsized(title);
    title.add_css_class("ssh-page-title");
    title.set_hexpand(true);
    bar.append(&title);
    for action in actions {
        segments::trailing(&bar, *action);
    }
    bar
}

fn identity_location(path: &str) -> String {
    if let Ok(home) = crate::common::home()
        && let Ok(relative) = std::path::Path::new(path).strip_prefix(home)
    {
        format!("~/{}", relative.display())
    } else {
        path.to_owned()
    }
}

fn icon_button(name: &'static str, label: &str) -> gtk::Button {
    let button = gtk::Button::builder()
        .child(&icon(name))
        .tooltip_text(label)
        .build();
    button.update_property(&[gtk::accessible::Property::Label(label)]);
    button.add_css_class("flat");
    button.add_css_class("ssh-icon-button");
    button
}

fn label(text: &str) -> gtk::Label {
    gtk::Label::builder().label(text).xalign(0.0).build()
}

fn ellipsized(text: &str) -> gtk::Label {
    let label = label(text);
    label.set_ellipsize(gtk::pango::EllipsizeMode::End);
    label
}

fn muted(text: &str) -> gtk::Label {
    let label = label(text);
    label.add_css_class("ssh-muted");
    label.set_wrap(true);
    label
}

fn field(label_text: &str, input: &impl IsA<gtk::Widget>) -> gtk::Box {
    let field = gtk::Box::new(gtk::Orientation::Vertical, 4);
    field.add_css_class("ssh-field");
    let label = label(label_text);
    label.add_css_class("ssh-field-label");
    label.set_mnemonic_widget(Some(input));
    input
        .as_ref()
        .update_property(&[gtk::accessible::Property::Label(label_text)]);
    field.append(&label);
    field.append(input);
    field
}

fn padded() -> gtk::Box {
    let panel = gtk::Box::new(gtk::Orientation::Vertical, 8);
    panel.add_css_class("ssh-pad");
    panel
}

fn section(title: &str) -> gtk::Box {
    let content = padded();
    let heading = label(&title.to_uppercase());
    heading.add_css_class("ssh-section-heading");
    content.append(&heading);
    content
}

fn section_separator() -> gtk::Separator {
    gtk::Separator::new(gtk::Orientation::Horizontal)
}

fn scrolled(child: &impl IsA<gtk::Widget>) -> gtk::ScrolledWindow {
    gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vscrollbar_policy(gtk::PolicyType::Automatic)
        .vexpand(true)
        .child(child)
        .build()
}

fn clear(container: &gtk::Box) {
    while let Some(child) = container.first_child() {
        container.remove(&child);
    }
}

fn action_caption(glyph: &'static str, title: &str) -> gtk::Box {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    row.add_css_class("ssh-action-caption");
    row.set_valign(gtk::Align::Center);
    let text = label(title);
    text.set_single_line_mode(true);
    text.set_valign(gtk::Align::Center);
    let icon = outline(glyph, 16);
    icon.set_valign(gtk::Align::Center);
    row.append(&icon);
    row.append(&text);
    row
}

fn set_action_caption(button: &gtk::Button, glyph: &'static str, title: &str) {
    let row = action_caption(glyph, title);
    row.set_halign(gtk::Align::Center);
    button.set_child(Some(&row));
    button.add_css_class("ssh-labeled-action");
    button.update_property(&[gtk::accessible::Property::Label(title)]);
}

fn button(title: &str) -> gtk::Button {
    let glyph = match title {
        "Connect" => "terminal",
        "Save changes" | "Save settings" => "save",
        "Delete" => "trash-2",
        "Unlock" => "lock-keyhole-open",
        "Import config" => "file-input",
        "Generate key" | "Change password" => "key-round",
        "Export backup" | "Export" => "file-output",
        "Restore backup" => "history",
        "Disconnect" => "unplug",
        _ => return gtk::Button::with_label(title),
    };
    let button = gtk::Button::new();
    set_action_caption(&button, glyph, title);
    button
}
