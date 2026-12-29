//! D-Bus server for `org.freedesktop.Notifications` and `org.arch.Notify` control API.
use super::popup::Anchor;
use super::{
    model::{
        NotificationParam, NotificationStore, NotifyConfig, REASON_CLOSED_BY_CALL,
        REASON_DISMISSED, REASON_EXPIRED,
    },
    ui::{NotifyUi, UiAction},
};
use gio::{
    BusNameOwnerFlags, DBusConnection, DBusNodeInfo, OwnerId,
    glib::{self, variant::ToVariant},
    prelude::*,
};
use gtk4::gdk::prelude::DisplayExt;
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    rc::Rc,
};

pub const NOTIF_BUS: &str = "org.freedesktop.Notifications";
pub const NOTIF_PATH: &str = "/org/freedesktop/Notifications";
pub const NOTIF_IFACE: &str = "org.freedesktop.Notifications";

pub const CTRL_BUS: &str = "org.arch.Notify";
pub const CTRL_PATH: &str = "/org/arch/Notify";
pub const CTRL_IFACE: &str = "org.arch.Notify";

const NOTIF_XML: &str = r#"
<node>
  <interface name="org.freedesktop.Notifications">
    <method name="Notify">
      <arg name="app_name" type="s" direction="in"/>
      <arg name="replaces_id" type="u" direction="in"/>
      <arg name="app_icon" type="s" direction="in"/>
      <arg name="summary" type="s" direction="in"/>
      <arg name="body" type="s" direction="in"/>
      <arg name="actions" type="as" direction="in"/>
      <arg name="hints" type="a{sv}" direction="in"/>
      <arg name="expire_timeout" type="i" direction="in"/>
      <arg name="id" type="u" direction="out"/>
    </method>
    <method name="CloseNotification">
      <arg name="id" type="u" direction="in"/>
    </method>
    <method name="GetCapabilities">
      <arg name="capabilities" type="as" direction="out"/>
    </method>
    <method name="GetServerInformation">
      <arg name="name" type="s" direction="out"/>
      <arg name="vendor" type="s" direction="out"/>
      <arg name="version" type="s" direction="out"/>
      <arg name="spec_version" type="s" direction="out"/>
    </method>
    <signal name="NotificationClosed">
      <arg name="id" type="u"/>
      <arg name="reason" type="u"/>
    </signal>
    <signal name="ActivationToken">
      <arg name="id" type="u"/>
      <arg name="activation_token" type="s"/>
    </signal>
    <signal name="ActionInvoked">
      <arg name="id" type="u"/>
      <arg name="action_key" type="s"/>
    </signal>
  </interface>
</node>
"#;

const CTRL_XML: &str = r#"
<node>
  <interface name="org.arch.Notify">
    <method name="Sound"><arg name="args" type="as" direction="in"/><arg name="status" type="s" direction="out"/></method>
    <method name="PlaySound"><arg name="kind" type="s" direction="in"/></method>
    <method name="ToggleQuickSettings">
      <arg name="monitor" type="s" direction="in"/>
      <arg name="top" type="i" direction="in"/>
      <arg name="left" type="i" direction="in"/>
    </method>
    <method name="ToggleQuickSettingsAt">
      <arg name="monitor" type="s" direction="in"/>
      <arg name="distance" type="i" direction="in"/>
      <arg name="left" type="i" direction="in"/>
      <arg name="bottom" type="b" direction="in"/>
    </method>
    <method name="TogglePopup"><arg type="s" direction="in"/></method>
    <method name="DismissPanels"/>
    <method name="ToggleVisibility"/>
    <method name="ToggleVisibilityAt">
      <arg name="monitor" type="s" direction="in"/>
      <arg name="left" type="i" direction="in"/>
      <arg name="bottom" type="b" direction="in"/>
    </method>
    <method name="SetVisibility">
      <arg name="visible" type="b" direction="in"/>
    </method>
    <method name="ToggleDnd">
      <arg name="dnd" type="b" direction="out"/>
    </method>
    <method name="GetDnd">
      <arg name="dnd" type="b" direction="out"/>
    </method>
    <method name="CloseAllNotifications"/>
    <method name="HistoryCleanupCount">
      <arg name="count" type="u" direction="out"/>
    </method>
    <method name="ClearHistory">
      <arg name="removed" type="u" direction="out"/>
    </method>
    <method name="NotificationCount">
      <arg name="count" type="u" direction="out"/>
    </method>
    <method name="GetSubscribeData">
      <arg name="json" type="s" direction="out"/>
    </method>
    <method name="ReloadConfig"/>
    <method name="ReloadCss"/>
    <signal name="SubscribeData">
      <arg name="json" type="s"/>
    </signal>
  </interface>
</node>
"#;

pub struct Daemon {
    conn: DBusConnection,
    store: RefCell<NotificationStore>,
    dnd_path: std::path::PathBuf,
    ui: Rc<NotifyUi>,
    activator: super::activation::Activator,
    activation: RefCell<Option<(u32, glib::JoinHandle<()>)>>,
    sounds: Rc<super::sound::Sounds>,
    pending_actions: RefCell<HashSet<u32>>,
    revisions: RefCell<HashMap<u32, u64>>,
    revision: Cell<u64>,
    recent_actions: RefCell<HashMap<(u32, String), std::time::Instant>>,
    popups: RefCell<std::collections::VecDeque<(String, gio::DBusMethodInvocation)>>,
    _notif_reg: gio::RegistrationId,
    _ctrl_reg: gio::RegistrationId,
    _notif_owner: OwnerId,
    _ctrl_owner: OwnerId,
}

// Ask GDK for the compositor's token while handling the input event.
fn activation_token() -> Option<String> {
    gtk4::gdk::Display::default()?
        .app_launch_context()
        .startup_notify_id(None::<&gio::AppInfo>, &[])
        .filter(|t| !t.is_empty())
        .map(Into::into)
}

impl Daemon {
    pub fn start(app: &gtk4::Application) -> crate::common::Result<Rc<Self>> {
        Self::start_with_state(
            app,
            crate::workflows::runtime::state()?.join("notifications/dnd"),
        )
    }

    fn start_with_state(
        app: &gtk4::Application,
        dnd_path: std::path::PathBuf,
    ) -> crate::common::Result<Rc<Self>> {
        let conn = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE)?;
        let cfg = NotifyConfig::load();
        let mut store = NotificationStore::new(cfg.clone());
        let dnd = std::fs::read_to_string(&dnd_path).is_ok_and(|value| value.trim() == "true");
        store.dnd = dnd;

        let slot: Rc<RefCell<Option<Rc<Self>>>> = Rc::new(RefCell::new(None));
        let slot_ui = slot.clone();
        let on_action: Rc<dyn Fn(UiAction)> = Rc::new(move |act| {
            if let Some(daemon) = slot_ui.borrow().as_ref() {
                daemon.handle_ui_action(act);
            }
        });

        let ui = NotifyUi::new(app, cfg, on_action);

        let notif_node = DBusNodeInfo::for_xml(NOTIF_XML)?;
        let notif_iface = notif_node
            .lookup_interface(NOTIF_IFACE)
            .ok_or("Missing notifications interface")?;
        let slot_notif = slot.clone();
        let notif_reg = conn
            .register_object(NOTIF_PATH, &notif_iface)
            .method_call(move |_, _, _, _, method, params, invocation| {
                if let Some(daemon) = slot_notif.borrow().as_ref() {
                    daemon.handle_notif_call(method, &params, invocation);
                } else {
                    invocation.return_error(
                        gio::DBusError::Failed,
                        "Notification daemon not initialized",
                    );
                }
            })
            .build()?;

        let ctrl_node = DBusNodeInfo::for_xml(CTRL_XML)?;
        let ctrl_iface = ctrl_node
            .lookup_interface(CTRL_IFACE)
            .ok_or("Missing control interface")?;
        let slot_ctrl = slot.clone();
        let ctrl_reg = conn
            .register_object(CTRL_PATH, &ctrl_iface)
            .method_call(move |_, _, _, _, method, params, invocation| {
                if let Some(daemon) = slot_ctrl.borrow().as_ref() {
                    daemon.handle_ctrl_call(method, &params, invocation);
                } else {
                    invocation.return_error(
                        gio::DBusError::Failed,
                        "Notification daemon not initialized",
                    );
                }
            })
            .build()?;

        let flags = BusNameOwnerFlags::REPLACE | BusNameOwnerFlags::ALLOW_REPLACEMENT;
        let weak = app.downgrade();
        let notif_owner = gio::bus_own_name_on_connection(
            &conn,
            NOTIF_BUS,
            flags,
            |_, _| {},
            move |_, _| {
                if let Some(app) = weak.upgrade() {
                    app.quit();
                }
            },
        );
        let weak = app.downgrade();
        let ctrl_owner = gio::bus_own_name_on_connection(
            &conn,
            CTRL_BUS,
            flags,
            |_, _| {},
            move |_, _| {
                if let Some(app) = weak.upgrade() {
                    app.quit();
                }
            },
        );

        let sounds = ui.sounds();
        ui.set_dnd(dnd);
        sounds.dnd.set(dnd);
        sounds.watch_power();
        let daemon = Rc::new(Self {
            conn,
            store: RefCell::new(store),
            dnd_path,
            ui,
            activator: super::activation::Activator::default(),
            activation: RefCell::default(),
            sounds,
            pending_actions: RefCell::default(),
            revisions: RefCell::default(),
            revision: Cell::new(0),
            recent_actions: RefCell::default(),
            popups: RefCell::default(),
            _notif_reg: notif_reg,
            _ctrl_reg: ctrl_reg,
            _notif_owner: notif_owner,
            _ctrl_owner: ctrl_owner,
        });
        *slot.borrow_mut() = Some(daemon.clone());
        Ok(daemon)
    }

    fn emit_closed(&self, id: u32, reason: u32) {
        let _ = self.conn.emit_signal(
            None,
            NOTIF_PATH,
            NOTIF_IFACE,
            "NotificationClosed",
            Some(&(id, reason).to_variant()),
        );
    }

    fn emit_action(&self, id: u32, action: &str) -> Result<(), glib::Error> {
        self.conn.emit_signal(
            None,
            NOTIF_PATH,
            NOTIF_IFACE,
            "ActionInvoked",
            Some(&(id, action).to_variant()),
        )
    }

    fn emit_subscribe(&self) {
        let json = self.store.borrow().status_json();
        let _ = self.conn.emit_signal(
            None,
            CTRL_PATH,
            CTRL_IFACE,
            "SubscribeData",
            Some(&(json,).to_variant()),
        );
    }

    fn handle_ui_action(self: &Rc<Self>, action: UiAction) {
        match action {
            UiAction::Close { id, reason } => {
                if reason == REASON_EXPIRED {
                    let removed = self.store.borrow_mut().expire_popup(id);
                    self.ui.hide_popup(id);
                    if let Some(r) = removed {
                        self.revisions.borrow_mut().remove(&id);
                        self.emit_closed(id, r);
                        self.emit_subscribe();
                    }
                } else if self.store.borrow_mut().close(id) {
                    self.cancel_for(id);
                    self.revisions.borrow_mut().remove(&id);
                    self.ui.remove_notification(id);
                    self.emit_closed(id, reason);
                    self.emit_subscribe();
                }
            }
            UiAction::Body { id } => {
                super::trace::mark("notification_body_clicked", id);
                let Some(param) = self.store.borrow().get(id).cloned() else {
                    return;
                };
                if param.has_default_action {
                    self.invoke(id, "default".into());
                } else if !param.is_hardware_osd() && param.category != "screenshot.saved" {
                    if let Some(open) = param.actions.iter().find(|a| a.opens_application()) {
                        self.invoke(id, open.id.clone());
                    } else {
                        self.activate(param, false);
                    }
                }
            }
            UiAction::Invoke { id, action } => self.invoke(id, action),
            UiAction::ToggleDnd(dnd) => self.set_dnd(dnd),
            UiAction::ClearAll => {
                self.cancel_activation();
                let ids = self.store.borrow_mut().close_all();
                let hide_panel = self.store.borrow().config().hide_on_clear;
                self.revisions.borrow_mut().clear();
                self.ui.clear_all();
                for id in ids {
                    self.emit_closed(id, REASON_DISMISSED);
                }
                if hide_panel {
                    self.set_panel_open(false);
                }
                self.emit_subscribe();
            }
            UiAction::SetPanelOpen(open) => {
                self.set_panel_open(open);
            }
        }
    }

    fn finish_action(&self, id: u32) {
        let hide = self.store.borrow().config().hide_on_action;
        if hide
            && self
                .store
                .borrow()
                .get(id)
                .is_some_and(|p| p.resident && !p.transient)
        {
            self.ui.hide_popup(id);
            return;
        }
        let removed = hide && self.store.borrow_mut().close(id);
        if removed {
            self.revisions.borrow_mut().remove(&id);
            self.ui.remove_notification(id);
            self.emit_closed(id, REASON_DISMISSED);
            self.emit_subscribe();
        }
    }
    fn invoke(self: &Rc<Self>, id: u32, action: String) {
        let Some(param) = self.store.borrow().get(id).cloned() else {
            return;
        };
        let now = std::time::Instant::now();
        let double_click_ms = gtk4::Settings::default()
            .map(|s| s.property::<i32>("gtk-double-click-time").max(0) as u64)
            .unwrap_or(250);
        let mut recent = self.recent_actions.borrow_mut();
        recent.retain(|_, time| now.duration_since(*time) < std::time::Duration::from_secs(1));
        if recent.get(&(id, action.clone())).is_some_and(|time| {
            now.duration_since(*time) < std::time::Duration::from_millis(double_click_ms)
        }) {
            return;
        }
        recent.insert((id, action.clone()), now);
        drop(recent);
        let revision = self.revisions.borrow().get(&id).copied();
        if action != "default" && !param.actions.iter().any(|a| a.id == action) {
            return;
        }
        if action == "default" && !param.has_default_action {
            return;
        }
        if let Some(path) = param
            .screenshot_path
            .clone()
            .filter(|_| ["folder", "action1", "action2"].contains(&action.as_str()))
        {
            if !self.pending_actions.borrow_mut().insert(id) {
                return;
            }
            let daemon = self.clone();
            glib::spawn_future_local(async move {
                let result: crate::common::Result<()> = async {
                    let path = std::path::PathBuf::from(path);
                    if !path.is_absolute() {
                        return crate::common::fail("Screenshot path is not absolute");
                    }
                    if action == "action2" {
                        gio::spawn_blocking(move || std::fs::remove_file(path))
                            .await
                            .map_err(|_| "Delete worker failed")??;
                    } else {
                        let target = if action == "folder" {
                            path.parent()
                                .ok_or("Screenshot has no folder")?
                                .to_path_buf()
                        } else {
                            path
                        };
                        let uri = gio::File::for_path(target).uri();
                        gio::AppInfo::launch_default_for_uri_future(
                            &uri,
                            gio::AppLaunchContext::NONE,
                        )
                        .await?;
                    }
                    Ok(())
                }
                .await;
                daemon.pending_actions.borrow_mut().remove(&id);
                match result {
                    Ok(()) => {
                        let current = daemon.revisions.borrow().get(&id).copied() == revision;
                        if current {
                            daemon.finish_action(id);
                        }
                    }
                    Err(error) => eprintln!("arch: screenshot action: {error}"),
                }
            });
            return;
        }
        let opens = action == "default"
            || param
                .actions
                .iter()
                .any(|a| a.id == action && a.opens_application());
        let mut param = param;
        if param.activation_token.is_none() {
            param.activation_token = activation_token();
        }
        if let Some(token) = &param.activation_token {
            let _ = self.conn.emit_signal(
                None,
                NOTIF_PATH,
                NOTIF_IFACE,
                "ActivationToken",
                Some(&(id, token).to_variant()),
            );
        }
        if let Err(err) = self.emit_action(id, &action) {
            eprintln!("arch: notification action: {err}");
            return;
        }
        super::trace::mark("notification_action_dispatched", id);
        self.finish_action(id);
        if opens {
            // Release the panel's keyboard grab before the application maps.
            self.set_panel_open(false);
            self.activate(param, true);
        }
    }
    fn cancel_for(&self, id: u32) {
        if self
            .activation
            .borrow()
            .as_ref()
            .is_some_and(|(current, _)| *current == id)
        {
            self.cancel_activation();
        }
    }
    fn cancel_activation(&self) {
        if let Some((id, task)) = self.activation.borrow_mut().take() {
            task.abort();
            self.pending_actions.borrow_mut().remove(&id);
        }
    }
    fn activate(self: &Rc<Self>, mut param: NotificationParam, native: bool) {
        let id = param.id;
        if self.pending_actions.borrow().contains(&id) {
            return;
        }
        self.cancel_activation();
        self.pending_actions.borrow_mut().insert(id);
        if !native && param.activation_token.is_none() {
            param.activation_token = activation_token();
        }
        let daemon = self.clone();
        let revision = self.revisions.borrow().get(&id).copied();
        let task = glib::spawn_future_local(async move {
            let result = if native {
                daemon
                    .activator
                    .activate_after(&daemon.conn, &param, true)
                    .await
            } else {
                daemon.activator.activate(&daemon.conn, &param).await
            };
            daemon.activation.borrow_mut().take();
            daemon.pending_actions.borrow_mut().remove(&id);
            match result {
                Ok(true) if !native && daemon.revisions.borrow().get(&id).copied() == revision => {
                    daemon.set_panel_open(false);
                    if param.transient {
                        daemon.finish_action(id);
                    } else if daemon.store.borrow().config().hide_on_action {
                        daemon.ui.hide_popup(id);
                    }
                }
                Ok(_) => {}
                Err(error) => eprintln!("arch: notification activation: {error}"),
            }
        });
        self.activation.replace(Some((id, task)));
    }

    fn dismiss_transients(&self) {
        for id in self.store.borrow_mut().dismiss_transient_popups() {
            self.revisions.borrow_mut().remove(&id);
            self.emit_closed(id, REASON_DISMISSED);
        }
    }

    fn set_dnd(&self, dnd: bool) {
        self.store.borrow_mut().dnd = dnd;
        self.sounds.dnd.set(dnd);
        let value: &[u8] = if dnd { b"true" } else { b"false" };
        if let Err(err) = crate::common::write_atomic(&self.dnd_path, value) {
            eprintln!("Could not save Do Not Disturb state: {err}");
        }
        if dnd {
            let ids = self.store.borrow().dnd_suppressed_ids();
            for id in ids {
                self.ui.hide_popup(id);
                if self.store.borrow_mut().expire_popup(id).is_some() {
                    self.revisions.borrow_mut().remove(&id);
                    self.emit_closed(id, REASON_DISMISSED);
                }
            }
        }
        self.emit_subscribe();
    }

    fn set_panel_open(&self, open: bool) {
        self.set_panel_open_at(open, None);
    }

    fn set_panel_open_at(&self, open: bool, anchor: Option<Anchor>) {
        if open {
            self.dismiss_transients();
        }
        if self.ui.set_panel_open(open, anchor) {
            self.store.borrow_mut().panel_open = open;
        }
    }

    fn handle_notif_call(
        &self,
        method: &str,
        params: &glib::Variant,
        invocation: gio::DBusMethodInvocation,
    ) {
        match method {
            "Notify" => {
                super::trace::mark("notify_received", 0);
                let Some(mut param) = NotificationParam::from_dbus_args(params) else {
                    invocation.return_error(gio::DBusError::InvalidArgs, "Invalid Notify args");
                    return;
                };
                param.sender = invocation
                    .sender()
                    .map(|s| s.to_string())
                    .unwrap_or_default();
                if self.sounds.duplicate_reminder(&param) {
                    invocation
                        .return_value(Some(&(self.store.borrow_mut().alloc_id(),).to_variant()));
                    return;
                }
                let count = self.store.borrow().count();
                if self.store.borrow().dnd && param.transient && param.is_browser() {
                    // Keep suppressed web notifications accessible in the center.
                    param.transient = false;
                }
                param.transient |= param.is_hardware_osd();
                let transient = param.transient;
                let res = self.store.borrow_mut().upsert(param.clone());
                if res.replaced {
                    self.cancel_for(res.id);
                }
                self.revision.set(self.revision.get().wrapping_add(1));
                self.revisions
                    .borrow_mut()
                    .insert(res.id, self.revision.get());
                let mut final_param = param;
                final_param.id = res.id;
                if self.store.borrow().inhibitors.is_empty() || final_param.bypass_dnd {
                    self.sounds
                        .notification(&final_param, res.replaced, self.store.borrow().dnd);
                }
                // D-Bus acknowledgement and sound scheduling do not wait for
                // widget construction, image decode, or playback completion.
                super::trace::mark("notify_reply", res.id);
                invocation.return_value(Some(&(res.id,).to_variant()));
                // A replacement updates history in place. Never resurrect an overflow card.
                let show = res.show_popup
                    && (!res.replaced
                        || final_param.is_hardware_osd()
                        || self.ui.visible_toast(res.id));
                self.ui
                    .upsert_notification(final_param, show, res.timeout_secs);
                if transient && !res.show_popup {
                    self.revisions.borrow_mut().remove(&res.id);
                    self.emit_closed(res.id, REASON_EXPIRED);
                }
                if count != self.store.borrow().count() {
                    self.emit_subscribe();
                }
            }
            "CloseNotification" => {
                let id: u32 = params.child_value(0).get().unwrap_or(0);
                if self.store.borrow_mut().close(id) {
                    self.cancel_for(id);
                    self.revisions.borrow_mut().remove(&id);
                    self.ui.remove_notification(id);
                    self.emit_closed(id, REASON_CLOSED_BY_CALL);
                    self.emit_subscribe();
                }
                invocation.return_value(None);
            }
            "GetCapabilities" => {
                let caps = vec![
                    "actions",
                    "x-arch-screenshot-actions",
                    "action-icons",
                    "body",
                    "body-markup",
                    "body-images",
                    "icon-static",
                    "persistence",
                    "synchronous",
                ];
                invocation.return_value(Some(&(caps,).to_variant()));
            }
            "GetServerInformation" => {
                invocation.return_value(Some(
                    &("arch-notify", "arch", env!("CARGO_PKG_VERSION"), "1.2").to_variant(),
                ));
            }
            _ => invocation.return_error(gio::DBusError::UnknownMethod, "Unknown method"),
        }
    }

    fn queue_popup(self: &Rc<Self>, name: String, invocation: gio::DBusMethodInvocation) {
        // These allowlisted workflows own their own startup locks and keep a
        // connection to the menu until dismissal. Never serialize their lifetime
        // with short toggles or run the backend on the GTK main context.
        if matches!(
            name.as_str(),
            "wlogout" | "clipmanager" | "rofiemoji" | "keyhints" | "wallpaperselect"
        ) && let Some(entry) = crate::workflows::lookup(&name)
        {
            gio::spawn_blocking(move || {
                if let Err(error) = (entry.handler)(&[]) {
                    eprintln!("{}: {error}", entry.name);
                }
            });
            invocation.return_value(None);
            return;
        }
        let mut queue = self.popups.borrow_mut();
        if queue.len() >= 32 {
            invocation.return_value(None);
            return;
        }
        queue.push_back((name, invocation));
        if queue.len() != 1 {
            return;
        }
        let daemon = self.clone();
        glib::spawn_future_local(async move {
            use super::popup::{Request::*, prepare};
            // Keep the current request at the head until delivery, so fast
            // successive toggles cannot race geometry queries or reorder.
            loop {
                let Some((name, reply)) = daemon.popups.borrow().front().cloned() else {
                    break;
                };
                let request = gio::spawn_blocking(move || prepare(&name).ok()).await;
                let delivered = match request {
                    Ok(Some(Quick(anchor))) => {
                        daemon.ui.toggle_quick_settings(anchor.into());
                        true
                    }
                    Ok(Some(Center(anchor))) => {
                        let next = !daemon.store.borrow().panel_open;
                        daemon.set_panel_open_at(next, Some(anchor.into()));
                        true
                    }
                    Ok(Some(Shell(target, args, dismiss))) => {
                        if dismiss {
                            daemon.ui.dismiss_quick_settings();
                            daemon.set_panel_open(false);
                            daemon.ui.finish_popup_handoff();
                        }
                        use crate::workflows::runtime::{popup_reply, send_popup};
                        let sent = gio::spawn_blocking(move || {
                            send_popup(target, args).map_err(|e| e.to_string())
                        })
                        .await;
                        match sent {
                            Ok(Ok(Some(socket))) => {
                                // A slow or missing acknowledgement must not hold
                                // up the next click, even on a different popup.
                                daemon.popups.borrow_mut().pop_front();
                                glib::spawn_future_local(async move {
                                    let result = gio::spawn_blocking(move || {
                                        popup_reply(socket).map_err(|e| e.to_string())
                                    })
                                    .await;
                                    if matches!(result, Ok(Ok(None))) {
                                        reply.return_error(
                                            gio::DBusError::Failed,
                                            "Popup host unavailable",
                                        );
                                    } else {
                                        reply.return_value(None);
                                    }
                                });
                                continue;
                            }
                            Ok(Ok(None)) => false,
                            _ => true,
                        }
                    }
                    _ => false,
                };
                // Fall back to the normal cold launcher only when no request
                // was delivered. A lost acknowledgement must never toggle twice.
                if delivered {
                    reply.return_value(None);
                } else {
                    reply.return_error(gio::DBusError::Failed, "Popup host unavailable");
                }
                daemon.popups.borrow_mut().pop_front();
            }
        });
    }

    fn handle_ctrl_call(
        self: &Rc<Self>,
        method: &str,
        params: &glib::Variant,
        invocation: gio::DBusMethodInvocation,
    ) {
        match method {
            "Sound" => {
                let args = params.child_get::<Vec<String>>(0);
                match self.sounds.command(&args) {
                    Ok(status) => {
                        self.ui.sync_sounds();
                        invocation.return_value(Some(&(status,).to_variant()));
                    }
                    Err(e) => invocation.return_error(gio::DBusError::InvalidArgs, &e.to_string()),
                }
            }
            "PlaySound" => {
                if let Some((kind,)) = params.get::<(String,)>()
                    && !self.store.borrow().dnd
                {
                    self.sounds.play(&kind);
                }
                invocation.return_value(None);
            }
            "TogglePopup" => self.queue_popup(params.child_get(0), invocation),
            "ToggleQuickSettings" => {
                if let Some((monitor, top, left)) = params.get::<(String, i32, i32)>() {
                    self.ui.toggle_quick_settings(Anchor {
                        screen: monitor,
                        distance: Some(top),
                        left: Some(left),
                        bottom: false,
                    });
                }
                invocation.return_value(None);
            }
            "ToggleQuickSettingsAt" => {
                if let Some((monitor, distance, left, bottom)) =
                    params.get::<(String, i32, i32, bool)>()
                {
                    self.ui.toggle_quick_settings(Anchor {
                        screen: monitor,
                        distance: Some(distance),
                        left: Some(left),
                        bottom,
                    });
                }
                invocation.return_value(None);
            }
            "DismissPanels" => {
                self.ui.dismiss_quick_settings();
                self.set_panel_open(false);
                self.ui.finish_popup_handoff();
                invocation.return_value(None);
            }
            "ToggleVisibility" | "ToggleVisibilityAt" => {
                let next = !self.store.borrow().panel_open;
                let anchor = params
                    .get::<(String, i32, bool)>()
                    .map(|(screen, left, bottom)| Anchor {
                        screen,
                        distance: None,
                        left: Some(left),
                        bottom,
                    });
                self.set_panel_open_at(next, anchor);
                invocation.return_value(None);
            }
            "SetVisibility" => {
                let open: bool = params.child_value(0).get().unwrap_or(false);
                self.set_panel_open(open);
                invocation.return_value(None);
            }
            "ToggleDnd" => {
                let dnd = !self.store.borrow().dnd;
                self.set_dnd(dnd);
                self.ui.set_dnd(dnd);
                invocation.return_value(Some(&(dnd,).to_variant()));
            }
            "GetDnd" => {
                let dnd = self.store.borrow().dnd;
                invocation.return_value(Some(&(dnd,).to_variant()));
            }
            "CloseAllNotifications" => {
                self.cancel_activation();
                let ids = self.store.borrow_mut().close_all();
                self.revisions.borrow_mut().clear();
                self.ui.clear_all();
                for id in ids {
                    self.emit_closed(id, REASON_DISMISSED);
                }
                self.emit_subscribe();
                invocation.return_value(None);
            }
            "ClearHistory" => {
                let ids = self.store.borrow_mut().clear_history();
                let removed = ids.len() as u32;
                for id in ids {
                    self.cancel_for(id);
                    self.revisions.borrow_mut().remove(&id);
                    self.ui.remove_notification(id);
                    self.emit_closed(id, REASON_DISMISSED);
                }
                self.emit_subscribe();
                invocation.return_value(Some(&(removed,).to_variant()));
            }
            "HistoryCleanupCount" | "NotificationCount" => {
                let count = self.store.borrow().count() as u32;
                invocation.return_value(Some(&(count,).to_variant()));
            }
            "GetSubscribeData" => {
                let json = self.store.borrow().status_json();
                invocation.return_value(Some(&(json,).to_variant()));
            }
            "ReloadConfig" => {
                let cfg = NotifyConfig::load();
                self.store.borrow_mut().update_config(cfg.clone());
                self.ui.update_config(cfg);
                invocation.return_value(None);
            }
            "ReloadCss" => {
                self.ui.reload_css();
                invocation.return_value(None);
            }
            _ => invocation.return_error(gio::DBusError::UnknownMethod, "Unknown method"),
        }
    }
}

#[cfg(test)]
mod protocol_tests {
    use super::*;
    use std::{collections::HashMap, time::Duration};
    async fn pause() {
        glib::timeout_future(Duration::from_millis(30)).await;
    }
    #[test]
    #[ignore = "cargo test --test desktop notifications::protocol_fixture -- --ignored"]
    fn notification_protocol_fixture_actions_dnd_and_history() {
        assert_eq!(
            std::env::var("ARCH_NOTIFICATION_FIXTURE").as_deref(),
            Ok("1")
        );
        gtk4::init().unwrap();
        let context = glib::MainContext::default();
        let app = gtk4::Application::builder()
            .application_id("org.arch.NotificationProtocolTest")
            .flags(gio::ApplicationFlags::NON_UNIQUE)
            .build();
        app.register(gio::Cancellable::NONE).unwrap();
        context.block_on(async {
            let state = tempfile::tempdir().unwrap();
            let dnd_path = state.path().join("dnd");
            let daemon = Daemon::start_with_state(&app, dnd_path.clone()).unwrap();
            pause().await;
            let signals=Rc::new(RefCell::new(Vec::new()));let received=signals.clone();
            let _subscription=daemon.conn.subscribe_to_signal(None,Some(NOTIF_IFACE),None,Some(NOTIF_PATH),None,gio::DBusSignalFlags::NONE,move |signal|{
                received.borrow_mut().push((signal.signal_name.to_string(),signal.parameters.clone()));
            });
            let submit=|actions:Vec<&str>,hints:HashMap<&str,glib::Variant>| {
                let args=("Unknown display name",0u32,"","Fixture","Body",actions,hints,-1i32).to_variant();
                let conn=daemon.conn.clone();
                async move {conn.call_future(Some(CTRL_BUS),NOTIF_PATH,NOTIF_IFACE,"Notify",Some(&args),None,gio::DBusCallFlags::NONE,1000).await.unwrap().child_get::<u32>(0)}
            };
            daemon.conn.call_future(Some("org.arch.NotificationTest"),"/test","org.arch.NotificationTest","Configure",Some(&("current",).to_variant()),None,gio::DBusCallFlags::NONE,1000).await.unwrap();
            let id=submit(vec!["default","Open"],HashMap::from([("activation-token","provided-token".to_variant()),("desktop-entry","org.example.NotificationFixture".to_variant())])).await;
            daemon.handle_ui_action(UiAction::Body{id});
            daemon.handle_ui_action(UiAction::Body{id});
            pause().await;
            for _ in 0..20 {if !daemon.pending_actions.borrow().contains(&id){break;}pause().await;}
            let state=daemon.conn.call_future(Some("org.arch.NotificationTest"),"/test","org.arch.NotificationTest","State",None,None,gio::DBusCallFlags::NONE,1000).await.unwrap().child_get::<String>(0);
            assert_eq!(state.matches("address:0xabc").count(),1,"{state}");
            {
                let received=signals.borrow();
                let ordered:Vec<_>=received.iter().filter(|(_,args)|args.child_get::<u32>(0)==id).collect();
                assert_eq!(ordered.iter().map(|(name,_)|name.as_str()).collect::<Vec<_>>(),["ActivationToken","ActionInvoked","NotificationClosed"]);
                assert_eq!(ordered[0].1.child_get::<String>(1),"provided-token");
                assert_eq!(ordered[1].1.child_get::<String>(1),"default");
                assert_eq!(ordered[2].1.child_get::<u32>(1),REASON_DISMISSED);
            }
            let actions=signals.borrow().iter().filter(|(name,_)| name=="ActionInvoked").count();
            assert_eq!(actions,1);assert!(signals.borrow().iter().any(|(name,_)|name=="ActivationToken"));
            assert!(daemon.store.borrow().get(id).is_none());
            let unknown=submit(vec![],HashMap::new()).await;
            // Do not associate this unknown client with fixture process windows.
            daemon.store.borrow_mut().history.iter_mut().find(|p|p.id==unknown).unwrap().sender.clear();
            daemon.handle_ui_action(UiAction::Body{id:unknown});pause().await;
            assert!(daemon.store.borrow().get(unknown).is_some(),"unknown body remains unchanged");
            let explicit=submit(vec!["custom","Keep action"],HashMap::new()).await;
            daemon.handle_ui_action(UiAction::Invoke{id:explicit,action:"custom".into()});pause().await;
            assert_eq!(signals.borrow().iter().filter(|(name,_)|name=="ActionInvoked").count(),actions+1);
            let resident=submit(vec!["open-app","Open Application"],HashMap::from([("resident",true.to_variant()),("app-id","org.example.NotificationFixture".to_variant())])).await;
            daemon.handle_ui_action(UiAction::Body{id:resident});
            daemon.handle_ui_action(UiAction::Invoke{id:resident,action:"open-app".into()});
            pause().await;
            assert!(daemon.store.borrow().get(resident).is_some());
            assert_eq!(signals.borrow().iter().filter(|(n,a)|n=="ActionInvoked" && a.get::<(u32,String)>()==Some((resident,"open-app".into()))).count(),1);
            assert!(signals.borrow().iter().any(|(n,a)|n=="ActivationToken"&&a.child_get::<u32>(0)==resident));
            let generic=submit(vec![],HashMap::from([("app-id","org.example.NotificationFixture".to_variant())])).await;
            daemon.handle_ui_action(UiAction::Body{id:generic});
            for _ in 0..20 {if !daemon.pending_actions.borrow().contains(&generic){break;}pause().await;}
            assert!(daemon.store.borrow().get(generic).is_some());
            assert!(!daemon.ui.visible_toast(generic));
            let before=daemon.store.borrow().count();
            for tag in ["volume_notif","microphone_notif","brightness_notif"] {
                submit(vec![],HashMap::from([("x-canonical-private-synchronous",tag.to_variant()),("value",40i32.to_variant())])).await;
            }
            assert_eq!(daemon.store.borrow().count(),before,"OSDs never enter persistent history");
            let active=submit(vec![],HashMap::new()).await;
            assert!(daemon.ui.visible_toast(active));
            daemon.handle_ui_action(UiAction::ToggleDnd(true));
            assert_eq!(std::fs::read_to_string(&dnd_path).unwrap(), "true");
            assert!(!daemon.ui.visible_toast(active));
            let requests=daemon.sounds.requests.get();
            for hints in [
                HashMap::new(),
                HashMap::from([("nox-bypass-dnd",true.to_variant())]),
                HashMap::from([("SWAYNC_BYPASS_DND",true.to_variant())]),
            ] {
                let id=submit(vec![],hints).await;
                assert!(daemon.store.borrow().get(id).is_some());
                assert!(!daemon.ui.visible_toast(id));
            }
            for tag in ["volume_notif","brightness_notif"] {
                let id=submit(vec![],HashMap::from([("x-canonical-private-synchronous",tag.to_variant()),("value",40i32.to_variant()),("nox-bypass-dnd",true.to_variant())])).await;
                assert!(daemon.store.borrow().get(id).is_some());
            }
            assert_eq!(daemon.sounds.requests.get(),requests);
            for transient in [false, true] {
                let web=submit(vec![],HashMap::from([
                    ("desktop-entry","google-chrome".to_variant()),
                    ("urgency",2u8.to_variant()),
                    ("transient",transient.to_variant()),
                    ("nox-bypass-dnd",true.to_variant()),
                ])).await;
                assert!(!daemon.ui.visible_toast(web));
                assert!(!daemon.store.borrow().get(web).unwrap().transient);
                assert_eq!(daemon.sounds.requests.get(),requests);
            }
            let critical=submit(vec![],HashMap::from([("urgency",2u8.to_variant())])).await;
            assert!(daemon.ui.visible_toast(critical));
            assert_eq!(daemon.sounds.requests.get(),requests+1);
            daemon.handle_ui_action(UiAction::ToggleDnd(false));
            assert_eq!(std::fs::read_to_string(&dnd_path).unwrap(), "false");
            daemon.handle_ui_action(UiAction::ToggleDnd(true));
            assert!(daemon.ui.visible_toast(critical));
            daemon.handle_ui_action(UiAction::ToggleDnd(false));
            let root=std::path::PathBuf::from(std::env::var("ARCH_NOTIFICATION_FIXTURE_ROOT").unwrap());
            // A slow restore must never dismiss a newer replacement of the card.
            daemon.conn.call_future(Some("org.arch.NotificationTest"),"/test","org.arch.NotificationTest","Configure",Some(&("rapid",).to_variant()),None,gio::DBusCallFlags::NONE,1000).await.unwrap();
            let stale=submit(vec![],HashMap::from([("desktop-entry","org.example.NotificationFixture".to_variant())])).await;
            daemon.handle_ui_action(UiAction::Body{id:stale});pause().await;
            let replacement=("Fixture",stale,"","Replacement","New content",Vec::<String>::new(),HashMap::<String,glib::Variant>::new(),-1i32).to_variant();
            daemon.conn.call_future(Some(CTRL_BUS),NOTIF_PATH,NOTIF_IFACE,"Notify",Some(&replacement),None,gio::DBusCallFlags::NONE,1000).await.unwrap();
            for _ in 0..20 {if !daemon.pending_actions.borrow().contains(&stale){break;}pause().await;}
            assert_eq!(daemon.store.borrow().get(stale).unwrap().summary,"Replacement");
            assert!(!daemon.pending_actions.borrow().contains(&stale));
            // DND and suppress-sound must leave the existing audio worker idle.
            let sound_count=||daemon.sounds.requests.get();
            let count=sound_count();
            daemon.store.borrow_mut().dnd=true;
            submit(vec![],HashMap::from([("x-arch-sound","screenshot".to_variant())])).await;pause().await;
            daemon.store.borrow_mut().dnd=false;
            submit(vec![],HashMap::from([("x-arch-sound","screenshot".to_variant()),("suppress-sound",true.to_variant())])).await;pause().await;
            assert_eq!(sound_count(),count,"DND/suppress-sound prevent playback");
            let file=root.join("literal $name ; screenshot.png");std::fs::write(&file,b"saved").unwrap();
            for action in ["folder","action1","action2"] {
                let path=file.clone();
                assert!(gio::spawn_blocking(move || super::super::client::screenshot(&path).unwrap()).await.unwrap());
                let id=daemon.store.borrow().history.first().unwrap().id;
                daemon.handle_ui_action(UiAction::Close{id,reason:REASON_EXPIRED});
                assert!(daemon.store.borrow().get(id).is_some(),"contextual actions outlive popup expiry");
                daemon.handle_ui_action(UiAction::Invoke{id,action:action.into()});
                for _ in 0..50 {if daemon.store.borrow().get(id).is_none(){break;}pause().await;}
                assert!(daemon.store.borrow().get(id).is_none(),"native screenshot {action} action completed");
            }
            assert_eq!(sound_count(),count+3,"exactly one asynchronous sound per screenshot");
            assert!(!file.exists());
            let opened=std::fs::read_to_string(root.join("opened-uri")).unwrap();assert!(opened.contains("literal $name ; screenshot.png")||opened.contains("literal%20%24name")||opened.contains("literal%20$name"),"file URI passed as data: {opened}");
            super::super::ui::test_click_routing(&daemon.store.borrow().config().clone());
            let osd = submit(vec![], HashMap::from([
                ("x-canonical-private-synchronous", "volume_notif".to_variant()),
                ("value", 35i32.to_variant()),
            ])).await;
            daemon.store.borrow_mut().dnd = true;
            let before = daemon.store.borrow().count();
            assert!(before > 0);
            let result = gio::spawn_blocking(|| {
                crate::dispatch(&["clean", "--notifications", "--yes"].map(String::from)).map_err(|e| e.to_string())
            }).await.unwrap();
            assert!(result.is_ok(), "{result:?}");
            assert_eq!(daemon.store.borrow().count(), 0);
            assert!(daemon.store.borrow().get(osd).is_some());
            assert!(daemon.store.borrow().dnd);
            let indicator: serde_json::Value = serde_json::from_str(&daemon.store.borrow().status_json()).unwrap();
            assert_eq!(indicator["text"], "0");
            assert_eq!(indicator["class"], "dnd-none");
            eprintln!("FIXTURE actions: default/token, explicit action, unknown, OSD history, DND, screenshot history Open/Folder/Delete, body propagation PASS");
        });
    }
}
