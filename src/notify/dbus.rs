//! D-Bus server for `org.freedesktop.Notifications` and `org.arch.Notify` control API.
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
use std::{cell::RefCell, rc::Rc};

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
    <method name="ToggleQuickSettings">
      <arg name="monitor" type="s" direction="in"/>
      <arg name="top" type="i" direction="in"/>
      <arg name="left" type="i" direction="in"/>
    </method>
    <method name="ToggleVisibility"/>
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
    ui: Rc<NotifyUi>,
    _notif_reg: gio::RegistrationId,
    _ctrl_reg: gio::RegistrationId,
    _notif_owner: OwnerId,
    _ctrl_owner: OwnerId,
}

impl Daemon {
    pub fn start(app: &gtk4::Application) -> crate::common::Result<Rc<Self>> {
        let conn = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE)?;
        let cfg = NotifyConfig::load();
        let store = RefCell::new(NotificationStore::new(cfg.clone()));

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

        let daemon = Rc::new(Self {
            conn,
            store,
            ui,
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

    fn emit_action(&self, id: u32, action: &str) {
        let _ = self.conn.emit_signal(
            None,
            NOTIF_PATH,
            NOTIF_IFACE,
            "ActionInvoked",
            Some(&(id, action).to_variant()),
        );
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

    fn handle_ui_action(&self, action: UiAction) {
        match action {
            UiAction::Close { id, reason } => {
                if reason == REASON_EXPIRED {
                    let removed = self.store.borrow_mut().expire_popup(id);
                    self.ui.hide_popup(id);
                    if let Some(r) = removed {
                        self.emit_closed(id, r);
                        self.emit_subscribe();
                    }
                } else if self.store.borrow_mut().close(id) {
                    self.ui.remove_notification(id);
                    self.emit_closed(id, reason);
                    self.emit_subscribe();
                }
            }
            UiAction::Invoke { id, action } => {
                self.emit_action(id, &action);
                let hide = self.store.borrow().config().hide_on_action;
                if hide && self.store.borrow_mut().close(id) {
                    self.ui.remove_notification(id);
                    self.emit_closed(id, REASON_DISMISSED);
                    self.emit_subscribe();
                }
            }
            UiAction::ToggleDnd(dnd) => {
                self.store.borrow_mut().dnd = dnd;
                self.emit_subscribe();
            }
            UiAction::ClearAll => {
                let ids = self.store.borrow_mut().close_all();
                let hide_panel = self.store.borrow().config().hide_on_clear;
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

    fn set_panel_open(&self, open: bool) {
        if open {
            for id in self.store.borrow_mut().dismiss_transient_popups() {
                self.emit_closed(id, REASON_DISMISSED);
            }
        }
        if self.ui.set_panel_open(open) {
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
                let Some(mut param) = NotificationParam::from_dbus_args(params) else {
                    invocation.return_error(gio::DBusError::InvalidArgs, "Invalid Notify args");
                    return;
                };
                let count = self.store.borrow().count();
                param.transient |= param.is_hardware_osd();
                let transient = param.transient;
                let res = self.store.borrow_mut().upsert(param.clone());
                let mut final_param = param;
                final_param.id = res.id;
                self.ui
                    .upsert_notification(final_param, res.show_popup, res.timeout_secs);
                invocation.return_value(Some(&(res.id,).to_variant()));
                if transient && !res.show_popup {
                    self.emit_closed(res.id, REASON_EXPIRED);
                }
                if count != self.store.borrow().count() {
                    self.emit_subscribe();
                }
            }
            "CloseNotification" => {
                let id: u32 = params.child_value(0).get().unwrap_or(0);
                if self.store.borrow_mut().close(id) {
                    self.ui.remove_notification(id);
                    self.emit_closed(id, REASON_CLOSED_BY_CALL);
                    self.emit_subscribe();
                }
                invocation.return_value(None);
            }
            "GetCapabilities" => {
                let caps = vec![
                    "actions",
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

    fn handle_ctrl_call(
        &self,
        method: &str,
        params: &glib::Variant,
        invocation: gio::DBusMethodInvocation,
    ) {
        match method {
            "ToggleQuickSettings" => {
                if let Some((monitor, top, left)) = params.get::<(String, i32, i32)>() {
                    self.ui.toggle_quick_settings(&monitor, top, left);
                }
                invocation.return_value(None);
            }
            "ToggleVisibility" => {
                let next = !self.store.borrow().panel_open;
                self.set_panel_open(next);
                invocation.return_value(None);
            }
            "SetVisibility" => {
                let open: bool = params.child_value(0).get().unwrap_or(false);
                self.set_panel_open(open);
                invocation.return_value(None);
            }
            "ToggleDnd" => {
                let dnd = {
                    let mut s = self.store.borrow_mut();
                    s.dnd = !s.dnd;
                    s.dnd
                };
                self.ui.set_dnd(dnd);
                self.emit_subscribe();
                invocation.return_value(Some(&(dnd,).to_variant()));
            }
            "GetDnd" => {
                let dnd = self.store.borrow().dnd;
                invocation.return_value(Some(&(dnd,).to_variant()));
            }
            "CloseAllNotifications" => {
                let ids = self.store.borrow_mut().close_all();
                self.ui.clear_all();
                for id in ids {
                    self.emit_closed(id, REASON_DISMISSED);
                }
                self.emit_subscribe();
                invocation.return_value(None);
            }
            "NotificationCount" => {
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
