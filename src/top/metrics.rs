use super::{
    hardware::{self, Gpu, Power},
    process::{Identity, Metadata, Process},
};
use std::{
    collections::{HashMap, HashSet},
    ffi::CString,
    fs,
    path::{Path, PathBuf},
    time::Instant,
};

#[derive(Clone, Default, Debug)]
pub struct Cpu {
    pub usage: f64,
    pub cores: Vec<f64>,
    pub mhz: Option<f64>,
    pub load: [f64; 3],
    pub uptime: u64,
}
#[derive(Clone, Default, Debug)]
pub struct Memory {
    pub total: u64,
    pub available: u64,
    pub cache: u64,
    pub swap_used: u64,
    pub swap_total: u64,
}
impl Memory {
    pub fn used(&self) -> u64 {
        self.total.saturating_sub(self.available)
    }
    pub fn percent(&self) -> f64 {
        percent(self.used(), self.total)
    }
}
pub fn percent(used: u64, total: u64) -> f64 {
    if total == 0 {
        0.
    } else {
        100. * used as f64 / total as f64
    }
}
#[derive(Clone, Default, Debug)]
pub struct Network {
    pub name: String,
    pub received: u64,
    pub sent: u64,
    pub down: f64,
    pub up: f64,
    pub active: bool,
    pub default_route: bool,
}
#[derive(Clone, Default, Debug)]
pub struct Disk {
    pub mount: String,
    pub used: u64,
    pub free: u64,
}
#[derive(Clone, Default, Debug)]
pub struct Storage {
    pub disks: Vec<Disk>,
    pub devices: String,
    pub temperature: Option<f64>,
    pub throughput: Option<(f64, f64)>,
}
#[derive(Clone, Default, Debug)]
pub struct Snapshot {
    pub cpu: Cpu,
    pub memory: Memory,
    pub networks: Vec<Network>,
    pub processes: Vec<Process>,
    pub threads: u64,
}

pub struct Collector {
    previous_cpu: Vec<(u64, u64)>,
    previous_processes: HashMap<Identity, u64>,
    metadata: HashMap<Identity, Metadata>,
    previous_net: HashMap<String, (u64, u64)>,
    last: Instant,
    page_size: u64,
    ticks: f64,
}
impl Collector {
    pub fn new() -> Self {
        // SAFETY: sysconf has no pointer arguments; sane fallback on error.
        let (pages, ticks) = unsafe {
            (
                libc::sysconf(libc::_SC_PAGESIZE),
                libc::sysconf(libc::_SC_CLK_TCK),
            )
        };
        Self {
            previous_cpu: Vec::new(),
            previous_processes: HashMap::new(),
            metadata: HashMap::new(),
            previous_net: HashMap::new(),
            last: Instant::now(),
            page_size: pages.max(1) as u64,
            ticks: ticks.max(1) as f64,
        }
    }
    pub fn collect(&mut self, sections: u64) -> Snapshot {
        let now = Instant::now();
        let elapsed = now.duration_since(self.last).as_secs_f64().max(0.001);
        self.last = now;
        let mut result = Snapshot::default();
        if sections & (1 << 0) != 0 {
            let stat = fs::read_to_string("/proc/stat").unwrap_or_default();
            let counters: Vec<_> = stat
                .lines()
                .take_while(|l| l.starts_with("cpu"))
                .map(|line| {
                    let values: Vec<u64> = line
                        .split_whitespace()
                        .skip(1)
                        .take(8)
                        .map(|s| s.parse().unwrap_or(0))
                        .collect();
                    let idle = values
                        .get(3)
                        .unwrap_or(&0)
                        .saturating_add(*values.get(4).unwrap_or(&0));
                    (values.iter().sum::<u64>(), idle)
                })
                .collect();
            let usage: Vec<_> = counters
                .iter()
                .enumerate()
                .map(|(index, &(total, idle))| {
                    self.previous_cpu
                        .get(index)
                        .map(|&(old_total, old_idle)| {
                            let delta = total.saturating_sub(old_total);
                            let idle = idle.saturating_sub(old_idle);
                            percent(delta.saturating_sub(idle), delta).clamp(0., 100.)
                        })
                        .unwrap_or(0.)
                })
                .collect();
            self.previous_cpu = counters;
            result.cpu.usage = usage.first().copied().unwrap_or(0.);
            result.cpu.cores = usage.into_iter().skip(1).collect();
            result.cpu.mhz =
                hardware::number("/sys/devices/system/cpu/cpu0/cpufreq/scaling_cur_freq")
                    .map(|khz| khz / 1000.)
                    .or_else(|| {
                        fs::read_to_string("/proc/cpuinfo")
                            .ok()?
                            .lines()
                            .find_map(|line| {
                                let (key, value) = line.split_once(':')?;
                                if key.trim() == "cpu MHz" {
                                    value.trim().parse().ok()
                                } else {
                                    None
                                }
                            })
                    });
        } else {
            self.previous_cpu.clear();
        }
        result.cpu.uptime = fs::read_to_string("/proc/uptime")
            .ok()
            .and_then(|s| s.split_whitespace().next()?.parse::<f64>().ok())
            .unwrap_or(0.) as u64;
        let load = fs::read_to_string("/proc/loadavg").unwrap_or_default();
        for (index, value) in load.split_whitespace().take(3).enumerate() {
            result.cpu.load[index] = value.parse().unwrap_or(0.);
        }
        if sections & (1 << 1) != 0 {
            let mem: HashMap<String, u64> = fs::read_to_string("/proc/meminfo")
                .unwrap_or_default()
                .lines()
                .filter_map(|l| {
                    let (k, v) = l.split_once(':')?;
                    Some((
                        k.into(),
                        v.split_whitespace()
                            .next()?
                            .parse::<u64>()
                            .ok()?
                            .saturating_mul(1024),
                    ))
                })
                .collect();
            let get = |key| *mem.get(key).unwrap_or(&0);
            result.memory = Memory {
                total: get("MemTotal"),
                available: get("MemAvailable"),
                cache: get("Cached")
                    .saturating_add(get("SReclaimable"))
                    .saturating_sub(get("Shmem")),
                swap_total: get("SwapTotal"),
                swap_used: get("SwapTotal").saturating_sub(get("SwapFree")),
            };
        }
        if sections & (1 << 5) != 0 {
            let mut previous = HashMap::new();
            for entry in fs::read_dir("/proc").into_iter().flatten().flatten() {
                let Some(pid) = entry.file_name().to_str().and_then(|s| s.parse().ok()) else {
                    continue;
                };
                let Some(mut process) = Process::read(pid, self.page_size, &mut self.metadata)
                else {
                    continue;
                };
                if pid == std::process::id() {
                    process.name = "arch top".into();
                }
                process.cpu = self
                    .previous_processes
                    .get(&process.id)
                    .map(|old| {
                        process.ticks.saturating_sub(*old) as f64 / self.ticks / elapsed * 100.
                    })
                    .unwrap_or(0.);
                previous.insert(process.id, process.ticks);
                result.threads += process.threads;
                result.processes.push(process);
            }
            self.metadata.retain(|id, _| previous.contains_key(id));
            self.previous_processes = previous;
        } else {
            self.previous_processes.clear();
            self.metadata.clear();
        }
        if sections & (1 << 3) != 0 {
            let route = fs::read_to_string("/proc/net/route").unwrap_or_default();
            let mut defaults: HashSet<_> = route
                .lines()
                .skip(1)
                .filter_map(|l| {
                    let f: Vec<_> = l.split_whitespace().collect();
                    (f.get(1) == Some(&"00000000")).then(|| f[0].to_owned())
                })
                .collect();
            let routes6 = fs::read_to_string("/proc/net/ipv6_route").unwrap_or_default();
            defaults.extend(routes6.lines().filter_map(|line| {
                let mut fields = line.split_whitespace();
                if fields.next()? != "00000000000000000000000000000000" || fields.next()? != "00" {
                    return None;
                }
                let name = fields.last()?;
                (name != "lo").then(|| name.to_owned())
            }));
            let net = fs::read_to_string("/proc/net/dev").unwrap_or_default();
            let mut previous = HashMap::new();
            for line in net.lines().skip(2) {
                let Some((name, values)) = line.split_once(':') else {
                    continue;
                };
                let name = name.trim();
                if name == "lo" {
                    continue;
                }
                let values: Vec<u64> = values
                    .split_whitespace()
                    .map(|v| v.parse().unwrap_or(0))
                    .collect();
                let (Some(&received), Some(&sent)) = (values.first(), values.get(8)) else {
                    continue;
                };
                let old = self.previous_net.get(name);
                let rate = |value: u64, index: usize| {
                    old.map(|pair| {
                        delta_rate(value, if index == 0 { pair.0 } else { pair.1 }, elapsed)
                    })
                    .unwrap_or(0.)
                };
                result.networks.push(Network {
                    name: name.into(),
                    received,
                    sent,
                    down: rate(received, 0),
                    up: rate(sent, 1),
                    active: matches!(
                        hardware::text(format!("/sys/class/net/{name}/operstate")).as_deref(),
                        Some("up" | "unknown")
                    ),
                    default_route: defaults.contains(name),
                });
                previous.insert(name.to_owned(), (received, sent));
            }
            result.networks.sort_by(|a, b| {
                b.default_route
                    .cmp(&a.default_route)
                    .then(b.active.cmp(&a.active))
                    .then(a.name.cmp(&b.name))
            });
            self.previous_net = previous;
        } else {
            self.previous_net.clear();
        }
        result
    }
}
pub fn delta_rate(current: u64, old: u64, seconds: f64) -> f64 {
    if current < old || seconds <= 0. {
        0.
    } else {
        (current - old) as f64 / seconds
    }
}

pub struct SlowCollector {
    gpus: Option<hardware::Gpus>,
    previous_io: HashMap<String, (u64, u64)>,
    last: Instant,
    pub cpu_temperature: Option<f64>,
    mount_info: String,
    mounts: Vec<(String, CString)>,
    drives: HashSet<String>,
    drive_labels: String,
    drive_sensors: Vec<PathBuf>,
    power_bus: Option<gio::DBusConnection>,
}
impl SlowCollector {
    pub fn new() -> Self {
        Self {
            gpus: None,
            previous_io: HashMap::new(),
            last: Instant::now(),
            cpu_temperature: None,
            mount_info: String::new(),
            mounts: Vec::new(),
            drives: HashSet::new(),
            drive_labels: String::new(),
            drive_sensors: Vec::new(),
            power_bus: crate::bus::connect(gio::BusType::System).ok(),
        }
    }
    pub fn collect(&mut self, sections: u64) -> (Storage, Vec<Gpu>, Option<Power>) {
        let elapsed = self.last.elapsed().as_secs_f64();
        self.last = Instant::now();
        self.cpu_temperature = (sections & 1 != 0)
            .then(hardware::cpu_temperature)
            .flatten();
        let storage = if sections & (1 << 4) != 0 {
            self.storage(elapsed)
        } else {
            self.previous_io.clear();
            Storage::default()
        };
        let gpus = if sections & (1 << 2) != 0 {
            self.gpus.get_or_insert_with(hardware::Gpus::new).read()
        } else {
            Vec::new()
        };
        let power = if sections & (1 << 6) != 0 {
            hardware::power(self.power_bus.as_ref())
        } else {
            None
        };
        (storage, gpus, power)
    }
    fn storage(&mut self, elapsed: f64) -> Storage {
        let mounts = fs::read_to_string("/proc/self/mountinfo").unwrap_or_default();
        if mounts != self.mount_info {
            self.mount_info = mounts;
            self.discover_mounts();
        }
        let mut result = Storage {
            devices: self.drive_labels.clone(),
            temperature: self
                .drive_sensors
                .iter()
                .filter_map(hardware::number)
                .map(|t| t / 1000.)
                .reduce(f64::max),
            ..Storage::default()
        };
        for (mount, path) in &self.mounts {
            let mut stat = std::mem::MaybeUninit::<libc::statvfs>::uninit();
            // SAFETY: NUL-terminated mount path and writable output struct.
            if unsafe { libc::statvfs(path.as_ptr(), stat.as_mut_ptr()) } != 0 {
                continue;
            }
            // SAFETY: statvfs initialized the structure on success.
            let stat = unsafe { stat.assume_init() };
            result.disks.push(Disk {
                mount: mount.clone(),
                free: stat.f_bavail.saturating_mul(stat.f_frsize),
                used: stat
                    .f_blocks
                    .saturating_sub(stat.f_bfree)
                    .saturating_mul(stat.f_frsize),
            });
        }
        let io = fs::read_to_string("/proc/diskstats").unwrap_or_default();
        let mut previous = HashMap::new();
        for line in io.lines() {
            let mut f = line.split_whitespace().skip(2);
            let Some(device) = f.next().filter(|d| self.drives.contains(*d)) else {
                continue;
            };
            let sectors = |value: Option<&str>| value?.parse::<u64>().ok()?.checked_mul(512);
            let Some(read) = sectors(f.nth(2)) else {
                continue;
            };
            let Some(write) = sectors(f.nth(3)) else {
                continue;
            };
            if let Some(&(r, w)) = self.previous_io.get(device) {
                let (rx, tx) = result.throughput.get_or_insert((0., 0.));
                *rx += delta_rate(read, r, elapsed);
                *tx += delta_rate(write, w, elapsed);
            }
            previous.insert(device.to_owned(), (read, write));
        }
        self.previous_io = previous;
        result
    }

    fn discover_mounts(&mut self) {
        self.drives.clear();
        self.drive_sensors.clear();
        let mut filesystems: HashMap<_, String> = HashMap::new();
        for line in self.mount_info.lines() {
            let Some((before, after)) = line.split_once(" - ") else {
                continue;
            };
            let mut f = before.split_whitespace().skip(2);
            let Some(device) = f.next() else { continue };
            let Some(mount) = f.nth(1).map(unescape_mount) else {
                continue;
            };
            let mut a = after.split_whitespace();
            let Some(kind) = a.next() else { continue };
            let Some(source) = a.next().map(unescape_mount) else {
                continue;
            };
            let physical = source.starts_with("/dev/") && !source.starts_with("/dev/loop");
            if !physical && kind != "zfs" {
                continue;
            }
            // Btrfs supplies a virtual major/minor for mounted subvolumes.
            // Its sysfs device links also expose the other drives in a pool.
            if kind == "btrfs" {
                btrfs_devices(&source, &mut self.drives);
            }
            resolve_devices(&Path::new("/sys/dev/block").join(device), &mut self.drives);
            if physical
                && let Ok(path) = Path::new(&source).canonicalize()
                && let Some(name) = path.file_name()
            {
                resolve_devices(&Path::new("/sys/class/block").join(name), &mut self.drives);
            }
            let key = if kind == "btrfs" || kind == "zfs" {
                source
            } else {
                device.to_owned()
            };
            let chosen = filesystems.entry(key).or_insert_with(|| mount.clone());
            if (mount.len(), &mount) < (chosen.len(), chosen) {
                *chosen = mount;
            }
        }
        self.mounts = filesystems
            .into_values()
            .filter_map(|mount| {
                let path = CString::new(mount.as_bytes()).ok()?;
                Some((mount, path))
            })
            .collect();
        self.mounts
            .sort_by(|(a, _), (b, _)| a.len().cmp(&b.len()).then(a.cmp(b)));
        let mut labels = Vec::new();
        for device in &self.drives {
            let path = Path::new("/sys/class/block").join(device).join("device");
            let model = hardware::text(path.join("model")).unwrap_or_else(|| device.clone());
            let kind = if device.starts_with("nvme") {
                "NVMe "
            } else {
                ""
            };
            labels.push(format!("{kind}{model}"));
            self.drive_sensors.extend(
                hardware::entries(path.join("hwmon"))
                    .into_iter()
                    .chain(hardware::entries(&path).into_iter().filter(|p| {
                        p.file_name()
                            .is_some_and(|n| n.to_string_lossy().starts_with("hwmon"))
                    }))
                    .map(|hw| hw.join("temp1_input"))
                    .filter(|p| p.is_file()),
            );
        }
        labels.sort();
        self.drive_labels = labels.join(", ");
    }
}

fn btrfs_devices(source: &str, devices: &mut HashSet<String>) {
    let Ok(source) = Path::new(source).canonicalize() else {
        return;
    };
    let Some(name) = source.file_name() else {
        return;
    };
    for fs in fs::read_dir("/sys/fs/btrfs")
        .into_iter()
        .flatten()
        .flatten()
    {
        let dir = fs.path().join("devices");
        if !dir.join(name).exists() {
            continue;
        }
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            resolve_devices(&entry.path(), devices);
        }
        break;
    }
}

fn resolve_devices(path: &Path, devices: &mut HashSet<String>) {
    fn descend(path: std::path::PathBuf, devices: &mut HashSet<String>, depth: u8) {
        if depth > 8 {
            return;
        }
        let Ok(path) = path.canonicalize() else {
            return;
        };
        let slaves: Vec<_> = fs::read_dir(path.join("slaves"))
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .collect();
        if !slaves.is_empty() {
            for slave in slaves {
                descend(slave, devices, depth + 1);
            }
            return;
        }
        let path = if path.join("partition").exists() {
            path.parent().unwrap_or(&path).to_owned()
        } else {
            path
        };
        if let Some(name) = path.file_name().and_then(|s| s.to_str()) {
            devices.insert(name.into());
        }
    }
    descend(path.to_owned(), devices, 0);
}
pub fn unescape_mount(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\'
            && i + 3 < bytes.len()
            && bytes[i + 1..=i + 3]
                .iter()
                .all(|b| (b'0'..=b'7').contains(b))
        {
            let value = ((bytes[i + 1] - b'0') as u16) * 64
                + ((bytes[i + 2] - b'0') as u16) * 8
                + (bytes[i + 3] - b'0') as u16;
            if value <= 255 {
                out.push(value as u8);
                i += 4;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn counter_resets_are_zero_not_spikes() {
        assert_eq!(delta_rate(5, 100, 1.), 0.);
        assert_eq!(delta_rate(200, 100, 0.5), 200.);
    }
    #[test]
    fn mount_escapes_are_decoded_once() {
        assert_eq!(unescape_mount(r"/a\040b\134040"), "/a b\\040");
    }
    #[test]
    fn live_metrics_are_consistent() {
        let mut c = Collector::new();
        let s = c.collect(u64::MAX);
        assert!(s.memory.total > 0);
        assert!(s.memory.available <= s.memory.total);
        assert!(s.processes.iter().any(|p| p.id.pid == std::process::id()));
        assert!(s.threads >= s.processes.len() as u64);
    }
}
