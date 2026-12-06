use crate::common::Result;
use serde_json::{Value, json};
use std::{
    fs,
    io::{self, Write},
    process::Command,
    sync::{
        Arc,
        atomic::{AtomicU8, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

// Connectivity probes run independently so a stalled request never freezes the bar.
const CHECKING: u8 = 0;
const ONLINE: u8 = 1;
const OFFLINE: u8 = 2;

fn internet_available() -> bool {
    [
        "https://connectivitycheck.gstatic.com/generate_204",
        "https://cp.cloudflare.com/generate_204",
    ]
    .iter()
    .any(|url| {
        Command::new("curl")
            .args([
                "--silent",
                "--output",
                "/dev/null",
                "--write-out",
                "%{http_code}",
                "--connect-timeout",
                "2",
                "--max-time",
                "3",
                url,
            ])
            .output()
            .is_ok_and(|out| out.status.success() && out.stdout == b"204")
    })
}

fn route_interface() -> Option<String> {
    // Route lookup also respects VPN policy routing. IPv6-only connections work too.
    for address in ["1.1.1.1", "2606:4700:4700::1111"] {
        let Ok(out) = Command::new("ip")
            .args(["-j", "route", "get", address])
            .output()
        else {
            continue;
        };
        if !out.status.success() {
            continue;
        }
        let Ok(routes) = serde_json::from_slice::<Value>(&out.stdout) else {
            continue;
        };
        if let Some(name) = routes[0]["dev"].as_str().filter(|s| *s != "lo") {
            return Some(name.to_owned());
        }
    }
    None
}

fn counters(text: &str, interface: &str) -> Option<(u64, u64)> {
    text.lines().find_map(|line| {
        let (name, fields) = line.split_once(':')?;
        if name.trim() != interface {
            return None;
        }
        let values: Vec<_> = fields.split_whitespace().collect();
        Some((values.first()?.parse().ok()?, values.get(8)?.parse().ok()?))
    })
}

fn rate(previous: u64, current: u64, seconds: f64) -> f64 {
    current.checked_sub(previous).unwrap_or_default() as f64 / seconds.max(0.001)
}

fn frame_duration(bytes_per_second: f64) -> Duration {
    // Log scaling spans idle traffic through large transfers without abrupt steps.
    let activity = (bytes_per_second.max(0.0) / 1024.0 + 1.0).log10() / 4.0;
    Duration::from_millis((800.0 - 740.0 * activity.clamp(0.0, 1.0)) as u64)
}

fn speed(bytes: f64) -> String {
    if bytes >= 1_048_576.0 {
        format!("{:5.1} MiB/s", bytes / 1_048_576.0)
    } else {
        format!("{:5.1} KiB/s", bytes / 1024.0)
    }
}

pub fn main() -> Result<()> {
    let connectivity = Arc::new(AtomicU8::new(CHECKING));
    let worker_state = Arc::clone(&connectivity);
    thread::spawn(move || {
        loop {
            worker_state.store(CHECKING, Ordering::Relaxed);
            worker_state.store(
                if internet_available() {
                    ONLINE
                } else {
                    OFFLINE
                },
                Ordering::Relaxed,
            );
            thread::sleep(Duration::from_secs(10));
        }
    });

    let download_animation = rattles::presets::prelude::diagswipe();
    let upload_animation = rattles::presets::prelude::fillsweep();
    let (mut down_frame, mut up_frame) = (0usize, 0usize);
    let (mut down_tick, mut up_tick) = (Instant::now(), Instant::now());
    let mut previous: Option<(String, u64, u64, Instant)> = None;
    let mut sampled = Instant::now() - Duration::from_secs(2);
    let mut interface = None;
    let (mut download, mut upload) = (0.0, 0.0);
    let mut output = io::BufWriter::new(io::stdout().lock());
    loop {
        if sampled.elapsed() >= Duration::from_secs(1) {
            let now = Instant::now();
            interface = route_interface();
            let current = interface
                .as_ref()
                .and_then(|name| counters(&fs::read_to_string("/proc/net/dev").ok()?, name));
            download = 0.0;
            upload = 0.0;
            if let (Some(name), Some((rx, tx))) = (&interface, current) {
                if let Some((old_name, old_rx, old_tx, time)) = &previous {
                    if old_name == name {
                        let seconds = now.duration_since(*time).as_secs_f64();
                        download = rate(*old_rx, rx, seconds);
                        upload = rate(*old_tx, tx, seconds);
                    }
                }
                previous = Some((name.clone(), rx, tx, now));
            } else {
                previous = None;
                interface = None;
            }
            sampled = now;
        }
        let state = connectivity.load(Ordering::Relaxed);
        let offline = interface.is_none() || state == OFFLINE;
        let (class, status, down_interval, up_interval) = if offline {
            (
                "disconnected",
                "No internet access",
                Duration::from_millis(800),
                Duration::from_millis(800),
            )
        } else if state == CHECKING {
            (
                "checking",
                "Checking internet access",
                Duration::from_millis(60),
                Duration::from_millis(60),
            )
        } else {
            (
                "connected",
                "Internet available",
                frame_duration(download),
                frame_duration(upload),
            )
        };
        let now = Instant::now();
        if now.duration_since(down_tick) >= down_interval {
            down_frame = down_frame.wrapping_add(1);
            down_tick = now;
        }
        if now.duration_since(up_tick) >= up_interval {
            up_frame = up_frame.wrapping_add(1);
            up_tick = now;
        }
        let text = format!(
            "↓ {}  ↑ {}",
            download_animation.frame(down_frame),
            upload_animation.frame(up_frame)
        );
        let value = json!({
            "text": text,
            "class": class,
            "tooltip": format!("{status}\nInterface: {}\nDownload: {}\nUpload: {}\nRight-click: network settings",
                interface.as_deref().unwrap_or("none"), speed(download), speed(upload)),
        });
        // Exiting on a closed pipe lets Waybar own this process's lifecycle.
        if let Err(error) = writeln!(output, "{value}").and_then(|_| output.flush()) {
            if error.kind() == io::ErrorKind::BrokenPipe {
                return Ok(());
            }
            return Err(error.into());
        }
        thread::sleep(
            down_interval
                .saturating_sub(down_tick.elapsed())
                .min(up_interval.saturating_sub(up_tick.elapsed()))
                .max(Duration::from_millis(1)),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn traffic_controls_animation_speed() {
        assert_eq!(frame_duration(0.0).as_millis(), 800);
        assert!(frame_duration(1024.0) > frame_duration(1_048_576.0));
        assert_eq!(frame_duration(100_000_000.0).as_millis(), 60);
    }

    #[test]
    fn handles_counter_reset_and_elapsed_time() {
        assert_eq!(rate(1000, 500, 1.0), 0.0);
        assert_eq!(rate(1000, 3000, 2.0), 1000.0);
    }

    #[test]
    fn reads_only_the_routed_interface() {
        let data = "Inter-| Receive | Transmit\n lo: 999 0 0 0 0 0 0 0 888 0\n wlan0: 100 0 0 0 0 0 0 0 200 0";
        assert_eq!(counters(data, "wlan0"), Some((100, 200)));
        assert_eq!(counters(data, "eth0"), None);
        assert_eq!(counters("wlan0: bad", "wlan0"), None);
    }
}
