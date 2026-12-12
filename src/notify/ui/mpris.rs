//! Keep selection by bus name across metadata, status and owner changes.
use super::*;
use glib::variant::ToVariant;
use std::time::Instant;
const PATH: &str = "/org/mpris/MediaPlayer2";
const PREFIX: &str = "org.mpris.MediaPlayer2.";

#[derive(Default)]
pub(super) struct MprisSnapshot {
    identity: String,
    pub(super) sampled: Option<std::time::Instant>,
    pub(super) bus_name: String,
    pub(super) track_id: Option<glib::variant::ObjectPath>,
    status: String,
    title: String,
    artist: String,
    art_url: String,
    pub(super) position_us: i64,
    pub(super) length_us: i64,
}

impl MprisSnapshot {
    pub(super) fn playing(&self) -> bool {
        self.status == "Playing"
    }
    pub(super) fn position(&self) -> i64 {
        let elapsed = if self.playing() {
            self.sampled.map_or(0, |t| t.elapsed().as_micros() as i64)
        } else {
            0
        };
        self.position_us
            .saturating_add(elapsed)
            .clamp(0, self.length_us.max(0))
    }
}

#[derive(Default)]
pub(super) struct Players {
    items: Vec<MprisSnapshot>,
    index: usize,
}
impl Players {
    pub(super) fn current(&self) -> Option<&MprisSnapshot> {
        self.items.get(self.index)
    }
    pub(super) fn current_mut(&mut self) -> Option<&mut MprisSnapshot> {
        self.items.get_mut(self.index)
    }
    fn replace(&mut self, items: Vec<MprisSnapshot>) {
        self.index = self
            .current()
            .and_then(|old| items.iter().position(|p| p.bus_name == old.bus_name))
            .or_else(|| items.iter().position(MprisSnapshot::playing))
            .unwrap_or(0);
        self.items = items;
    }
    fn adjacent(&self, step: isize) -> Option<usize> {
        let count = self.items.len();
        (count > 1).then(|| (self.index as isize + step).rem_euclid(count as isize) as usize)
    }
}

async fn discover() -> Option<Vec<MprisSnapshot>> {
    let bus = gio::bus_get_future(gio::BusType::Session).await.ok()?;
    let names = bus
        .call_future(
            Some("org.freedesktop.DBus"),
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus",
            "ListNames",
            None,
            None,
            gio::DBusCallFlags::NONE,
            1000,
        )
        .await
        .ok()?;
    let mut names = names.child_value(0).get::<Vec<String>>()?;
    names.retain(|n| n.starts_with(PREFIX));
    names.sort();
    // Launch concurrently but preserve deterministic order across replies.
    let reads: Vec<_> = names
        .into_iter()
        .map(|name| glib::spawn_future_local(read_player(bus.clone(), name)))
        .collect();
    let mut players = Vec::new();
    for read in reads {
        if let Ok(Some(snapshot)) = read.await {
            players.push(snapshot);
        }
    }
    Some(players)
}

async fn read_player(bus: gio::DBusConnection, name: String) -> Option<MprisSnapshot> {
    let get = |interface: &str| {
        bus.call_future(
            Some(&name),
            PATH,
            "org.freedesktop.DBus.Properties",
            "GetAll",
            Some(&(interface,).to_variant()),
            None,
            gio::DBusCallFlags::NO_AUTO_START,
            1000,
        )
    };
    let props = get("org.mpris.MediaPlayer2.Player").await.ok()?;
    let sampled = Instant::now();
    let props = VariantDict::new(Some(&props.child_value(0)));
    let status = props.lookup::<String>("PlaybackStatus").ok()??;
    if !matches!(status.as_str(), "Playing" | "Paused") {
        return None;
    }
    let identity = get("org.mpris.MediaPlayer2")
        .await
        .ok()
        .and_then(|v| {
            VariantDict::new(Some(&v.child_value(0)))
                .lookup::<String>("Identity")
                .ok()
                .flatten()
        })
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| {
            name.trim_start_matches(PREFIX)
                .split('.')
                .next()
                .unwrap_or(&name)
                .to_owned()
        });
    let meta_val = props.lookup_value("Metadata", None);
    let meta = VariantDict::new(meta_val.as_ref());
    let title = meta
        .lookup::<String>("xesam:title")
        .ok()
        .flatten()
        .unwrap_or_default();
    let artist = meta
        .lookup::<Vec<String>>("xesam:artist")
        .ok()
        .flatten()
        .unwrap_or_default()
        .join(", ");
    let art_url = meta
        .lookup::<String>("mpris:artUrl")
        .ok()
        .flatten()
        .unwrap_or_default();
    let length_us = meta
        .lookup_value("mpris:length", None)
        .and_then(|v| v.get::<i64>().or_else(|| v.get::<u64>().map(|n| n as i64)))
        .unwrap_or(0);
    let position_us = props
        .lookup_value("Position", None)
        .and_then(|v| v.get::<i64>())
        .unwrap_or(0);

    Some(MprisSnapshot {
        bus_name: name,
        identity,
        sampled: Some(sampled),
        track_id: if props.lookup::<bool>("CanSeek").ok().flatten() == Some(true) {
            meta.lookup("mpris:trackid").ok().flatten()
        } else {
            None
        },
        status,
        title,
        artist,
        art_url,
        position_us,
        length_us,
    })
}

impl ControlCenterWidgets {
    pub(super) fn setup_pagination(self: &Rc<Self>) {
        self.mpris_title.set_single_line_mode(true);
        self.mpris_subtitle.set_single_line_mode(true);
        let keys = EventControllerKey::new();
        keys.set_propagation_phase(gtk4::PropagationPhase::Capture);
        let weak = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, _| {
            let step = match key {
                gdk::Key::Left => -1,
                gdk::Key::Right => 1,
                _ => return glib::Propagation::Proceed,
            };
            if let Some(cc) = weak.upgrade() {
                cc.step_player(step, true);
            }
            glib::Propagation::Stop
        });
        self.mpris_pages.add_controller(keys);
        // Never intercept a drag on the seek scale.
        let swipe = gtk4::GestureSwipe::new();
        let weak = Rc::downgrade(self);
        swipe.connect_swipe(move |_, x, y| {
            if x.abs() > y.abs()
                && let Some(cc) = weak.upgrade()
            {
                cc.step_player(if x < 0.0 { 1 } else { -1 }, false);
            }
        });
        self.mpris_header.add_controller(swipe);
        let scroll = gtk4::EventControllerScroll::new(
            gtk4::EventControllerScrollFlags::HORIZONTAL
                | gtk4::EventControllerScrollFlags::DISCRETE,
        );
        let weak = Rc::downgrade(self);
        scroll.connect_scroll(move |_, x, _| {
            if x != 0.0
                && let Some(cc) = weak.upgrade()
                && cc.mpris_pages.is_visible()
            {
                cc.step_player(if x > 0.0 { 1 } else { -1 }, false);
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        self.mpris_header.add_controller(scroll);
    }

    fn step_player(self: &Rc<Self>, step: isize, focus: bool) {
        let next = self.mpris_state.borrow().adjacent(step);
        if let Some(index) = next {
            self.select_player(index, focus)
        }
    }

    fn select_player(self: &Rc<Self>, index: usize, focus: bool) {
        let mut players = self.mpris_state.borrow_mut();
        if index >= players.items.len() || index == players.index {
            return;
        }
        players.index = index;
        drop(players);
        self.render_player(focus);
        let revision = self.mpris_animation.get().wrapping_add(1);
        self.mpris_animation.set(revision);
        if !self.mpris_header.is_mapped() || !motion_enabled(&self.window) {
            self.mpris_header.set_opacity(1.0);
            return;
        }
        let weak = Rc::downgrade(self);
        let start = Instant::now();
        self.mpris_header.set_opacity(0.75);
        self.mpris_header.add_tick_callback(move |header, _| {
            if weak
                .upgrade()
                .is_none_or(|cc| cc.mpris_animation.get() != revision)
            {
                return ControlFlow::Break;
            }
            let t = (start.elapsed().as_secs_f64() * 1000. / f64::from(TOKENS.content)).min(1.0);
            header.set_opacity(1.0 - 0.25 * (1.0 - t).powi(3));
            if t >= 1.0 {
                ControlFlow::Break
            } else {
                ControlFlow::Continue
            }
        });
    }
    fn update_pages(self: &Rc<Self>, players: &Players, focus: bool) {
        let mut child = self.mpris_pages.first_child();
        if players.items.len() > 1 {
            for (index, player) in players.items.iter().enumerate() {
                let button = if let Some(widget) = child.take() {
                    child = widget.next_sibling();
                    widget.downcast::<Button>().unwrap()
                } else {
                    let button = Button::new();
                    let dot = GtkBox::new(Orientation::Horizontal, 0);
                    dot.set_halign(Align::Center);
                    dot.set_valign(Align::Center);
                    dot.add_css_class("player-dot");
                    button.set_child(Some(&dot));
                    let weak = Rc::downgrade(self);
                    button.connect_clicked(move |_| {
                        if let Some(cc) = weak.upgrade() {
                            cc.select_player(index, false)
                        }
                    });
                    self.mpris_pages.append(&button);
                    button
                };
                button.set_tooltip_text(Some(&player.identity));
                button.update_property(&[accessible::Property::Label(&player.identity)]);
                let selected = index == players.index;
                button.update_state(&[accessible::State::Selected(Some(selected))]);
                if selected {
                    button.add_css_class("current");
                    if focus {
                        button.grab_focus();
                    }
                } else {
                    button.remove_css_class("current");
                }
            }
        }
        while let Some(widget) = child {
            child = widget.next_sibling();
            self.mpris_pages.remove(&widget);
        }
        self.mpris_pages.set_visible(players.items.len() > 1);
    }

    pub(super) fn refresh_mpris(self: &Rc<Self>) {
        self.media_revision
            .set(self.media_revision.get().wrapping_add(1));
        if self.mpris_loading.replace(true) {
            return;
        }
        let cc = self.clone();
        glib::spawn_future_local(async move {
            loop {
                let revision = cc.media_revision.get();
                let result = discover().await;
                if !cc.motion.opened() {
                    break;
                }
                // Coalesce bursts without starving the UI when a player emits
                // continuous updates. Always reconcile against the current selection.
                if let Some(items) = result {
                    cc.mpris_state.borrow_mut().replace(items);
                    cc.render_player(false);
                }
                if revision == cc.media_revision.get() {
                    break;
                }
            }
            cc.mpris_loading.set(false);
        });
    }

    fn render_player(self: &Rc<Self>, focus: bool) {
        let pages_visible = self.mpris_pages.is_visible();
        let players = self.mpris_state.borrow();
        self.update_pages(&players, focus);
        let has_media = players.current().is_some();
        if let Some(snap) = players.current() {
            self.mpris_title.set_text(if snap.title.is_empty() {
                "Unknown Track"
            } else {
                &snap.title
            });
            self.mpris_subtitle.set_text(if !snap.artist.is_empty() {
                &snap.artist
            } else if snap.status == "Playing" {
                "Now playing"
            } else {
                "Paused"
            });
            let play_icon = if snap.status == "Playing" {
                "media-playback-pause-symbolic"
            } else {
                "media-playback-start-symbolic"
            };
            self.mpris_play_btn
                .set_icon_name(crate::icons::symbolic(play_icon));
            self.set_artwork(snap.art_url.clone());
            self.mpris_progress
                .set_sensitive(snap.length_us > 0 && snap.track_id.is_some());
            self.update_mpris_timeline(snap.position(), snap.length_us);
        } else {
            self.set_artwork(String::new());
        }
        drop(players);
        if has_media != self.mpris_revealer.reveals_child() {
            let duration = if self.window.is_mapped() && motion_enabled(&self.window) {
                TOKENS.content
            } else {
                0
            };
            self.mpris_revealer.set_transition_duration(duration);
            self.mpris_revealer.set_can_target(has_media);
            if has_media {
                self.mpris_revealer.set_visible(true);
            }
            self.mpris_revealer.set_reveal_child(has_media);
            self.fit_history();
        } else if pages_visible != self.mpris_pages.is_visible() {
            self.fit_history();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn player(name: &str, status: &str) -> MprisSnapshot {
        MprisSnapshot {
            bus_name: format!("{PREFIX}{name}"),
            identity: name.into(),
            status: status.into(),
            title: name.into(),
            length_us: 120_000_000,
            ..Default::default()
        }
    }

    #[test]
    fn selection_survives_reordering_and_playback_changes() {
        let mut players = Players::default();
        assert_eq!(players.adjacent(1), None);
        players.replace(vec![player("A", "Paused"), player("B", "Playing")]);
        assert_eq!(players.index, 1);
        players.index = players.adjacent(1).unwrap();
        assert_eq!(players.adjacent(-1), Some(1));
        let mut updated = player("A", "Paused");
        updated.title = "Edited".into();
        players.replace(vec![player("B", "Playing"), updated]);
        assert_eq!(players.current().unwrap().title, "Edited");
        players.replace(vec![player("A", "Playing"), player("B", "Paused")]);
        assert_eq!(players.index, 0);
        players.replace(vec![player("B", "Paused")]);
        assert_eq!(players.current().unwrap().identity, "B");
        assert_eq!(players.adjacent(-1), None);
        players.replace(vec![]);
        assert!(players.current().is_none());
    }

    #[test]
    #[ignore = "requires GTK and a Wayland layer-shell compositor"]
    fn gtk_player_pagination() {
        gtk4::init().unwrap();
        let app = Application::builder()
            .application_id("org.arch.MediaTest")
            .flags(gio::ApplicationFlags::NON_UNIQUE)
            .build();
        app.register(gio::Cancellable::NONE).unwrap();
        let provider = CssProvider::new();
        provider.load_from_path(crate::common::repo().join(".config/arch/notifications/style.css"));
        gtk4::style_context_add_provider_for_display(
            &gdk::Display::default().unwrap(),
            &provider,
            gtk4::STYLE_PROVIDER_PRIORITY_USER,
        );
        let cc = ControlCenterWidgets::new(&app, &NotifyConfig::default(), Rc::new(|_| {}));
        let settle = || {
            glib::MainContext::default().block_on(glib::timeout_future(Duration::from_millis(300)))
        };
        cc.window.set_keyboard_mode(KeyboardMode::None);
        cc.motion.dropdown(true, false);
        cc.window.present();
        let mut b = player("B", "Paused");
        b.title = "very long title\n".repeat(50);
        b.length_us = 0;
        cc.mpris_state
            .borrow_mut()
            .replace(vec![player("A", "Playing"), b]);
        cc.render_player(false);
        settle();
        let pages = &cc.mpris_pages;
        let first = pages.first_child().unwrap().downcast::<Button>().unwrap();
        let last = pages.last_child().unwrap().downcast::<Button>().unwrap();
        let dot = first.child().unwrap();
        assert_eq!((dot.width(), dot.height()), (5, 5));
        assert_eq!(pages.width(), 26);
        let scale = cc.mpris_progress.compute_bounds(&cc.root).unwrap();
        let marker = dot.compute_bounds(&cc.root).unwrap();
        let gap = marker.y() - (scale.y() + scale.height() / 2.0 + 1.5);
        assert!((5.0..=8.0).contains(&gap), "dot gap {gap}");
        let row = pages.compute_bounds(&cc.root).unwrap();
        assert!((row.x() * 2.0 + row.width() - cc.root.width() as f32).abs() <= 1.0);
        assert_eq!(last.tooltip_text().unwrap(), "B");
        let bounds = || {
            (
                cc.mpris_revealer.height(),
                cc.mpris_header.width(),
                cc.mpris_header.height(),
            )
        };
        let before = bounds();
        last.emit_clicked();
        assert!(last.has_css_class("current"));
        assert!(!first.has_css_class("current"));
        assert_eq!(cc.mpris_state.borrow().current().unwrap().identity, "B");
        settle();
        assert_eq!(before, bounds());
        assert_eq!(cc.mpris_header.opacity(), 1.0);
        let keys = pages
            .observe_controllers()
            .iter::<glib::Object>()
            .filter_map(Result::ok)
            .find_map(|o| o.downcast::<EventControllerKey>().ok())
            .unwrap();
        keys.emit_by_name::<bool>(
            "key-pressed",
            &[&gdk::Key::Left, &0u32, &gdk::ModifierType::empty()],
        );
        assert!(first.has_css_class("current"));
        let swipe = cc
            .mpris_header
            .observe_controllers()
            .iter::<glib::Object>()
            .filter_map(Result::ok)
            .find_map(|o| o.downcast::<gtk4::GestureSwipe>().ok())
            .unwrap();
        swipe.emit_by_name::<()>("swipe", &[&-200.0f64, &1.0f64]);
        assert!(last.has_css_class("current"));
        cc.mpris_state
            .borrow_mut()
            .replace(vec![player("B", "Paused")]);
        cc.render_player(false);
        assert!(!pages.is_visible());
        assert!(cc.mpris_revealer.reveals_child());
        cc.mpris_state.borrow_mut().replace(vec![]);
        cc.render_player(false);
        assert!(!cc.mpris_revealer.reveals_child());
        settle();
        assert_eq!(cc.mpris_revealer.measure(Orientation::Vertical, -1).1, 0);
        cc.window.close();
    }
}
