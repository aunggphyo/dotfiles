use super::{
    ip,
    network::{Event, NetworkStateManager, Phase},
    outline::backend as outline,
};
use gtk4::glib;
use std::{
    cell::{Cell, RefCell},
    fs,
    rc::Rc,
    time::Duration,
};

pub struct VpnManager {
    pub opening: Cell<bool>,
    pub network: RefCell<NetworkStateManager>,
    pub outline: RefCell<(outline::State, Option<std::time::SystemTime>)>,
    scheduled: Cell<Option<u64>>,
    pub network_monitor: RefCell<Option<crate::vpn::network_monitor::NetworkMonitor>>,
    cancel_marker: RefCell<Option<Option<String>>>,
    pub ui: RefCell<Option<super::ui::Ui>>,
    pub app: gtk4::Application,
}

impl VpnManager {
    pub fn new(app: &gtk4::Application) -> Rc<Self> {
        Rc::new(Self {
            opening: Cell::new(false),
            network: Default::default(),
            outline: RefCell::new((outline::State::Disconnected, None)),
            scheduled: Default::default(),
            network_monitor: Default::default(),
            cancel_marker: Default::default(),
            ui: RefCell::new(None),
            app: app.clone(),
        })
    }
    pub fn publish(&self) {
        if let Some(ui) = self.ui.borrow().as_ref() {
            ui.render(self);
        }
    }
    pub fn network_event(self: &Rc<Self>, event: Event) {
        let before = self.network.borrow().generation();
        self.network.borrow_mut().observe(event);
        if self.network.borrow().generation() != before {
            self.publish();
        }
        self.schedule_lookup();
    }

    pub(crate) fn schedule_lookup(self: &Rc<Self>) {
        let Some(ticket) = self.network.borrow().ticket() else {
            return;
        };
        if self.scheduled.replace(Some(ticket)) == Some(ticket) {
            return;
        }
        let this = self.clone();
        glib::spawn_future_local(async move {
            glib::timeout_future(Duration::from_millis(900)).await;
            if this.scheduled.get() != Some(ticket) {
                return;
            }
            this.scheduled.set(None);
            let outline = this.network.borrow_mut().begin(ticket);
            if let Some(outline) = outline {
                let result = ip::IpDetectionService::fetch(outline).await;
                this.network.borrow_mut().finish(ticket, result);
                this.publish();
                this.schedule_lookup();
            }
        });
    }

    pub fn observe_outline(self: &Rc<Self>) {
        let state = outline::status().unwrap_or_else(|e| outline::State::Error(e.to_string()));
        let session = if state == outline::State::Connected {
            outline::ready_since()
        } else {
            None
        };
        let phase = match &state {
            outline::State::Connecting => Phase::Connecting,
            outline::State::Disconnecting => Phase::Disconnecting,
            outline::State::Connected => Phase::Up(format!("{session:?}")),
            outline::State::Disconnected => Phase::Down,
            outline::State::Error(_) => Phase::Unknown,
        };
        self.network_event(Event::Vpn(phase));
        if state == outline::State::Disconnected || state == outline::State::Connected {
            let marker = outline::runtime()
                .ok()
                .and_then(|dir| fs::read_to_string(dir.join("last-cancel")).ok());
            if self
                .cancel_marker
                .replace(Some(marker.clone()))
                .is_some_and(|previous| previous != marker)
            {
                self.network_event(Event::Cancelled);
            }
        }
        if *self.outline.borrow() != (state.clone(), session) {
            self.outline.replace((state, session));
            self.publish();
        }
    }
}
