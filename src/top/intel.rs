//! Intel exposes per-engine nanoseconds through DRM sysfs on some kernels
//! and through i915's perf PMU on others. Report the busiest engine so
//! concurrent engines cannot produce a misleading sum above 100%.
use super::hardware::{entries, text};
use std::{
    fs::File,
    io::Read,
    os::fd::FromRawFd,
    path::{Path, PathBuf},
    time::Instant,
};

enum Counter {
    Sysfs(PathBuf),
    Perf(File),
}
impl Counter {
    fn read(&mut self) -> Option<u64> {
        match self {
            Self::Sysfs(path) => text(&*path)?.parse().ok(),
            Self::Perf(fd) => {
                let mut bytes = [0; 8];
                fd.read_exact(&mut bytes).ok()?;
                Some(u64::from_ne_bytes(bytes))
            }
        }
    }
}
pub struct Engines {
    counters: Vec<(Counter, Option<u64>)>,
    updated: Instant,
}
impl Engines {
    pub fn new(card: &Path, device: &Path) -> Option<Self> {
        let mut paths = entries(card.join("engine"));
        for tile in entries(card).into_iter().filter(|p| {
            p.file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with("tile"))
        }) {
            for gt in entries(tile).into_iter().filter(|p| {
                p.file_name()
                    .is_some_and(|n| n.to_string_lossy().starts_with("gt"))
            }) {
                paths.extend(entries(gt.join("engines")));
            }
        }
        let mut counters: Vec<_> = paths
            .into_iter()
            .map(|p| p.join("busy"))
            .filter(|p| text(p).is_some_and(|v| v.parse::<u64>().is_ok()))
            .map(Counter::Sysfs)
            .collect();
        if counters.is_empty() && device.join("driver").canonicalize().ok()?.file_name()? == "i915"
        {
            let real = device.canonicalize().ok()?;
            let address = real.file_name()?.to_str()?.replace(':', "_");
            let root = Path::new("/sys/bus/event_source/devices");
            let specific = root.join(format!("i915_{address}"));
            let pmu = if specific.is_dir() {
                specific
            } else {
                root.join("i915")
            };
            let event_type: u32 = text(pmu.join("type"))?.parse().ok()?;
            for path in entries(pmu.join("events")) {
                if !path.file_name()?.to_str()?.ends_with("-busy") {
                    continue;
                }
                let Some(config) = text(path)
                    .and_then(|v| u64::from_str_radix(v.strip_prefix("config=0x")?, 16).ok())
                else {
                    continue;
                };
                match perf(event_type, config) {
                    Ok(file) => counters.push(Counter::Perf(file)),
                    Err(err) if err.kind() == std::io::ErrorKind::PermissionDenied => break,
                    Err(_) => {}
                }
            }
        }
        if counters.is_empty() {
            return None;
        }
        Some(Self {
            counters: counters
                .into_iter()
                .map(|counter| (counter, None))
                .collect(),
            updated: Instant::now(),
        })
    }
    pub fn sample(&mut self) -> Option<f64> {
        let now = Instant::now();
        let nanos = now.duration_since(self.updated).as_nanos();
        self.updated = now;
        if nanos == 0 {
            return None;
        }
        self.counters
            .iter_mut()
            .filter_map(|(counter, previous)| {
                let current = counter.read();
                let old = std::mem::replace(previous, current)?;
                let elapsed_busy = current?.checked_sub(old)?;
                Some((100. * elapsed_busy as f64 / nanos as f64).min(100.))
            })
            .reduce(f64::max)
    }
}

fn perf(event_type: u32, config: u64) -> std::io::Result<File> {
    // perf_event_attr version 0, 64 bytes. Only type, size and config are
    // needed for an enabled, system-wide, counting-mode i915 event.
    #[repr(C)]
    struct Attr {
        event_type: u32,
        size: u32,
        config: u64,
        rest: [u64; 6],
    }
    let attr = Attr {
        event_type,
        size: 64,
        config,
        rest: [0; 6],
    };
    // SAFETY: Linux's perf_event_open reads the initialized 64-byte attr
    // and returns an owned descriptor. PERF_FLAG_FD_CLOEXEC is bit 3.
    let fd =
        unsafe { libc::syscall(libc::SYS_perf_event_open, &attr, -1i32, 0i32, -1i32, 8u64) } as i32;
    if fd < 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: successful syscall returned a new, live fd.
    Ok(unsafe { File::from_raw_fd(fd) })
}
