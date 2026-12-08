use super::backend::{self, State};
use crate::vpn::{
    dashboard::{ConnectionView, Dashboard},
    ip,
};
use gtk4::{glib, prelude::*};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::{Duration, Instant, SystemTime},
};

pub struct Panel {
    pub dashboard: Dashboard,
    shown: RefCell<State>,
    // The ready marker is published anew after each verified startup.
    session: Cell<Option<SystemTime>>,
    lookup: RefCell<Option<glib::JoinHandle<()>>>,
    retry_at: Cell<Option<Instant>>,
    info: RefCell<Option<ip::PublicIp>>,
    message: RefCell<String>,
}

impl Panel {
    pub fn new() -> Rc<Self> {
        let panel = Rc::new(Self {
            dashboard: Dashboard::new(),
            shown: RefCell::new(State::Disconnected),
            session: Cell::new(None),
            lookup: Default::default(),
            retry_at: Default::default(),
            info: Default::default(),
            message: RefCell::new("Not verified".into()),
        });
        for button in [&panel.dashboard.power, &panel.dashboard.cancel] {
            let weak = Rc::downgrade(&panel);
            button.connect_clicked(move |button| {
                let Some(panel) = weak.upgrade() else { return };
                let result = match *panel.shown.borrow() {
                    State::Connected => backend::disconnect(),
                    State::Disconnected => backend::connect(),
                    State::Connecting => backend::cancel(),
                    State::Disconnecting => return,
                    State::Error(_) => backend::toggle(),
                };
                panel.refresh();
                if let Err(e) = result {
                    button.set_tooltip_text(Some(&e.to_string()));
                }
            });
        }
        let weak = Rc::downgrade(&panel);
        panel.dashboard.widget.connect_map(move |_| {
            if let Some(panel) = weak.upgrade() {
                panel.refresh();
            }
        });
        panel
    }

    pub fn refresh(self: &Rc<Self>) {
        if !self.dashboard.widget.is_mapped() {
            return;
        }
        let state = backend::status().unwrap_or_else(|e| State::Error(e.to_string()));
        let connected = state == State::Connected;
        let session = if connected {
            backend::ready_since()
        } else {
            None
        };
        if self.session.replace(session) != session {
            if let Some(task) = self.lookup.borrow_mut().take() {
                task.abort();
            }
            self.info.replace(None);
            self.message.replace("Not verified".into());
            self.retry_at.set(None);
        }
        if session.is_some()
            && self.info.borrow().is_none()
            && self.lookup.borrow().is_none()
            && self.retry_at.get().is_none_or(|t| Instant::now() >= t)
        {
            self.message.replace("Checking…".into());
            let weak = Rc::downgrade(self);
            self.lookup
                .replace(Some(glib::spawn_future_local(async move {
                    let result = ip::fetch_outline().await;
                    if let Some(panel) = weak.upgrade()
                        && backend::ready_since() == session
                        && panel.session.get() == session
                    {
                        panel.lookup.borrow_mut().take();
                        match result {
                            Ok(info) => {
                                panel.info.replace(Some(info));
                            }
                            Err(_) => {
                                panel
                                    .retry_at
                                    .set(Some(Instant::now() + Duration::from_secs(60)));
                                panel.message.replace("Retrying in 1 min".into());
                            }
                        }
                        panel.refresh();
                    }
                })));
        }
        let (class, action) = match &state {
            State::Disconnected => ("disconnected", "Connect Outline"),
            State::Connecting => ("connecting", "Cancel Outline connection"),
            State::Connected => ("connected", "Disconnect Outline"),
            State::Disconnecting => ("connecting", "Disconnecting Outline"),
            State::Error(_) => ("unknown", "Retry Outline"),
        };
        self.dashboard.set_connection(ConnectionView {
            status: state.label(),
            class,
            action,
            enabled: state != State::Disconnecting,
            transitioning: matches!(state, State::Connecting | State::Disconnecting),
            cancellable: state == State::Connecting,
            elapsed: session.and_then(|s| s.elapsed().ok()),
        });
        self.dashboard.set_info(
            self.info.borrow().as_ref(),
            &self.message.borrow(),
            "Shadowsocks",
            connected,
        );
        self.shown.replace(state);
    }
}
