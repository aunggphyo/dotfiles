use crate::{bus, common::Result};
use gio::{
    DBusConnection,
    glib::{MainLoop, VariantDict},
};

const PREFIX: &str = "org.mpris.MediaPlayer2.";
const PATH: &str = "/org/mpris/MediaPlayer2";
const PLAYER: &str = "org.mpris.MediaPlayer2.Player";

#[derive(Default, Clone)]
pub struct Player {
    pub name: String,
    pub status: String,
    pub title: String,
    pub artist: String,
}

fn snapshot(bus: &DBusConnection) -> Result<Player> {
    let names = bus::call(
        bus,
        "org.freedesktop.DBus",
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
        "ListNames",
        None,
    )?;
    let mut best = Player::default();
    let mut rank = 0;
    let mut names: Vec<String> = names
        .child_value(0)
        .get()
        .ok_or("Invalid D-Bus name list")?;
    names.sort();
    for name in names.iter().filter(|name| name.starts_with(PREFIX)) {
        let Ok(props) = bus::properties(bus, name, PATH, PLAYER) else {
            continue;
        };
        let status = props
            .lookup::<String>("PlaybackStatus")?
            .unwrap_or_default();
        let priority = match status.as_str() {
            "Playing" => 3,
            "Paused" => 2,
            _ => 1,
        };
        if priority <= rank {
            continue;
        }
        let meta = props.lookup_value("Metadata", None);
        let meta = VariantDict::new(meta.as_ref());
        best = Player {
            name: name[PREFIX.len()..].into(),
            status,
            title: meta.lookup("xesam:title")?.unwrap_or_default(),
            artist: meta
                .lookup::<Vec<String>>("xesam:artist")?
                .unwrap_or_default()
                .join(", "),
        };
        rank = priority;
        if rank == 3 {
            break;
        }
    }
    Ok(best)
}

pub fn control(method: &str) -> Result<String> {
    let bus = bus::connect(gio::BusType::Session)?;
    let player = snapshot(&bus)?;
    if player.name.is_empty() {
        return crate::common::fail("No media player available");
    }
    let name = format!("{PREFIX}{}", player.name);
    bus::call(&bus, &name, PATH, PLAYER, method, None)?;
    let info = bus::properties(&bus, &name, PATH, PLAYER)?;
    let meta = info.lookup_value("Metadata", None);
    let meta = VariantDict::new(meta.as_ref());
    Ok(format!(
        "{} · {}",
        meta.lookup::<String>("xesam:title")?.unwrap_or_default(),
        meta.lookup::<Vec<String>>("xesam:artist")?
            .unwrap_or_default()
            .join(", ")
    ))
}

pub fn watch(changed: impl Fn(Player) + Clone + 'static) -> Result<()> {
    let bus = bus::connect(gio::BusType::Session)?;
    let refresh = {
        let bus = bus.clone();
        move || changed(snapshot(&bus).unwrap_or_default())
    };
    let _metadata = bus::watch_properties(&bus, None, PATH, PLAYER, refresh.clone());
    let owners = refresh.clone();
    let _names = bus::watch_owners(&bus, move |name| {
        if name.starts_with(PREFIX) {
            owners();
        }
    });
    refresh();
    MainLoop::new(None, false).run();
    Ok(())
}
