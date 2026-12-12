//! Optional hardware is capability-based. Every absent reading stays None.
use libloading::Library;
use std::{
    fs,
    path::{Path, PathBuf},
};

pub fn text(path: impl AsRef<Path>) -> Option<String> {
    fs::read_to_string(path).ok().map(|s| s.trim().to_owned())
}
pub fn number(path: impl AsRef<Path>) -> Option<f64> {
    text(path)?.parse().ok()
}
pub fn entries(path: impl AsRef<Path>) -> Vec<PathBuf> {
    fs::read_dir(path)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .collect()
}
fn hwmon(device: &Path) -> Option<PathBuf> {
    entries(device.join("hwmon")).into_iter().next()
}
pub fn cpu_temperature() -> Option<f64> {
    for hw in entries("/sys/class/hwmon") {
        if !matches!(
            text(hw.join("name")).as_deref(),
            Some("coretemp" | "k10temp" | "zenpower" | "cpu_thermal")
        ) {
            continue;
        }
        if let Some(v) = number(hw.join("temp1_input")) {
            return Some(v / 1000.);
        }
    }
    for zone in entries("/sys/class/thermal") {
        if text(zone.join("type")).is_some_and(|s| s.contains("cpu") || s.contains("x86_pkg")) {
            if let Some(v) = number(zone.join("temp")) {
                return Some(v / 1000.);
            }
        }
    }
    None
}
#[derive(Clone, Default, Debug)]
pub struct Gpu {
    pub name: String,
    pub usage: Option<f64>,
    pub engine_usage: bool,
    pub used: Option<u64>,
    pub total: Option<u64>,
    pub temperature: Option<f64>,
    pub clock: Option<f64>,
    pub power: Option<f64>,
}
struct Device {
    path: PathBuf,
    name: String,
    hwmon: Option<PathBuf>,
    engines: Option<super::intel::Engines>,
    nvidia: bool,
}
pub struct Gpus {
    devices: Vec<Device>,
    nvml: Option<Nvml>,
}
impl Gpus {
    pub fn new() -> Self {
        let mut devices = Vec::new();
        for card in entries("/sys/class/drm") {
            if !card
                .file_name()
                .unwrap()
                .to_string_lossy()
                .strip_prefix("card")
                .is_some_and(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit()))
            {
                continue;
            }
            let path = card.join("device");
            let vendor = text(path.join("vendor")).unwrap_or_default();

            let name = match vendor.as_str() {
                "0x1002" => "AMD",
                "0x8086" => "Intel",
                "0x10de" => "NVIDIA",
                _ => "GPU",
            };
            devices.push(Device {
                hwmon: hwmon(&path),
                engines: if vendor == "0x8086" {
                    super::intel::Engines::new(&card, &path)
                } else {
                    None
                },
                nvidia: vendor == "0x10de",
                path,
                name: format!("{name} {}", card.file_name().unwrap().to_string_lossy()),
            });
        }
        Self {
            devices,
            nvml: Nvml::new(),
        }
    }
    pub fn read(&mut self) -> Vec<Gpu> {
        let nvidia = self.nvml.as_ref().map(Nvml::read).unwrap_or_default();
        let mut result = Vec::new();
        for device in &mut self.devices {
            if device.nvidia && !nvidia.is_empty() {
                continue;
            }
            let p = &device.path;
            let mut gpu = Gpu {
                name: device.name.clone(),
                usage: number(p.join("gpu_busy_percent")),
                used: number(p.join("mem_info_vram_used")).map(|v| v as u64),
                total: number(p.join("mem_info_vram_total")).map(|v| v as u64),
                ..Gpu::default()
            };
            if gpu.usage.is_none() {
                gpu.usage = device
                    .engines
                    .as_mut()
                    .and_then(super::intel::Engines::sample);
                gpu.engine_usage = gpu.usage.is_some();
            }
            // i915 exposes frequency but often no global busy counter. Do not
            // substitute frequency for utilization or steal per-client counters.
            gpu.clock = p
                .parent()
                .and_then(|card| {
                    number(card.join("gt/gt0/rps_act_freq_mhz"))
                        .or_else(|| number(card.join("tile0/gt0/freq0/act_freq")))
                })
                .or_else(|| number(p.join("gt_cur_freq_mhz")))
                .or_else(|| p.parent().and_then(|p| number(p.join("gt_cur_freq_mhz"))));
            if let Some(hw) = &device.hwmon {
                gpu.temperature = number(hw.join("temp1_input")).map(|v| v / 1000.);
                gpu.power = number(hw.join("power1_average"))
                    .or_else(|| number(hw.join("power1_input")))
                    .map(|v| v / 1_000_000.);
                gpu.clock = gpu
                    .clock
                    .or_else(|| number(hw.join("freq1_input")).map(|v| v / 1_000_000.));
            }
            result.push(gpu);
        }
        result.extend(nvidia);
        result
    }
}

// NVML is loaded from the already-installed NVIDIA driver, never a mandatory
// runtime dependency. Symbols and C layouts match NVIDIA's stable NVML ABI.
type DeviceHandle = *mut std::ffi::c_void;
#[repr(C)]
struct Utilization {
    gpu: u32,
    memory: u32,
}
#[repr(C)]
struct Memory {
    total: u64,
    free: u64,
    used: u64,
}
struct Nvml {
    library: Library,
}
impl Nvml {
    fn new() -> Option<Self> {
        // SAFETY: driver library has a stable C ABI; every symbol is optional
        // and retained only while its owning Library is loaded.
        unsafe {
            let library = Library::new("libnvidia-ml.so.1").ok()?;
            let init = library
                .get::<unsafe extern "C" fn() -> u32>(b"nvmlInit_v2\0")
                .ok()?;
            if init() != 0 {
                return None;
            }
            Some(Self { library })
        }
    }
    fn read(&self) -> Vec<Gpu> {
        let mut result = Vec::new();
        // SAFETY: each queried symbol is checked for availability, buffers are
        // sized per NVML ABI, and handles are used only after a successful query.
        unsafe {
            let Ok(count_fn) = self
                .library
                .get::<unsafe extern "C" fn(*mut u32) -> u32>(b"nvmlDeviceGetCount_v2\0")
            else {
                return result;
            };
            let Ok(handle_fn) = self
                .library
                .get::<unsafe extern "C" fn(u32, *mut DeviceHandle) -> u32>(
                    b"nvmlDeviceGetHandleByIndex_v2\0",
                )
            else {
                return result;
            };
            let mut count = 0;
            if count_fn(&mut count) != 0 {
                return result;
            }
            for index in 0..count.min(32) {
                let mut handle = std::ptr::null_mut();
                if handle_fn(index, &mut handle) != 0 {
                    continue;
                }
                let mut g = Gpu {
                    name: format!("NVIDIA {index}"),
                    ..Gpu::default()
                };
                if let Ok(f) =
                    self.library
                        .get::<unsafe extern "C" fn(DeviceHandle, *mut Utilization) -> u32>(
                            b"nvmlDeviceGetUtilizationRates\0",
                        )
                {
                    let mut u = Utilization { gpu: 0, memory: 0 };
                    if f(handle, &mut u) == 0 {
                        g.usage = Some(u.gpu as f64);
                    }
                }
                if let Ok(f) = self
                    .library
                    .get::<unsafe extern "C" fn(DeviceHandle, *mut Memory) -> u32>(
                        b"nvmlDeviceGetMemoryInfo\0",
                    )
                {
                    let mut m = Memory {
                        total: 0,
                        free: 0,
                        used: 0,
                    };
                    if f(handle, &mut m) == 0 {
                        g.used = Some(m.used);
                        g.total = Some(m.total);
                    }
                }
                g.temperature = self.query(handle, b"nvmlDeviceGetTemperature\0", Some(0));
                g.clock = self.query(handle, b"nvmlDeviceGetClockInfo\0", Some(0));
                g.power = self
                    .query(handle, b"nvmlDeviceGetPowerUsage\0", None)
                    .map(|v| v / 1000.);
                result.push(g);
            }
        }
        result
    }
    unsafe fn query(&self, handle: DeviceHandle, name: &[u8], arg: Option<u32>) -> Option<f64> {
        let mut value = 0;
        // SAFETY: caller supplies only documented NVML query names with these
        // signatures. Device handle belongs to the initialized driver.
        let code = unsafe {
            if let Some(arg) = arg {
                self.library
                    .get::<unsafe extern "C" fn(DeviceHandle, u32, *mut u32) -> u32>(name)
                    .ok()?(handle, arg, &mut value)
            } else {
                self.library
                    .get::<unsafe extern "C" fn(DeviceHandle, *mut u32) -> u32>(name)
                    .ok()?(handle, &mut value)
            }
        };
        (code == 0).then_some(value as f64)
    }
}
impl Drop for Nvml {
    fn drop(&mut self) {
        // SAFETY: balanced with the successful initialization, library is live.
        unsafe {
            if let Ok(f) = self
                .library
                .get::<unsafe extern "C" fn() -> u32>(b"nvmlShutdown\0")
            {
                f();
            }
        }
    }
}

#[derive(Clone, Default, Debug)]
pub struct Power {
    pub percent: Option<f64>,
    pub watts: Option<f64>,
    pub seconds: Option<f64>,
    pub health: Option<f64>,
    pub status: String,
    pub plugged_in: bool,
    pub profile: String,
}
pub fn power(bus: Option<&gio::DBusConnection>) -> Option<Power> {
    // Multiple batteries are energy-weighted; time is shown only when every
    // battery reports compatible units and a real rate. Charge-only batteries
    // retain capacity and health without invented watt/time estimates.
    let supplies = entries("/sys/class/power_supply");
    let batteries: Vec<_> = supplies
        .iter()
        .filter(|p| {
            text(p.join("type")).as_deref() == Some("Battery")
                && text(p.join("present")).as_deref() != Some("0")
        })
        .collect();
    let profile = || {
        bus.and_then(crate::workflows::active_power_profile)
            .or_else(|| text("/sys/firmware/acpi/platform_profile"))
    };
    if batteries.is_empty() {
        return profile().map(|profile| Power {
            profile,
            ..Power::default()
        });
    }
    let mut energy = 0.;
    let mut full = 0.;
    let mut design = 0.;
    let mut watts = 0.;
    let mut all_energy = true;
    let mut all_rate = true;
    let mut all_design = true;
    let statuses: Vec<_> = batteries
        .iter()
        .map(|p| text(p.join("status")).unwrap_or_default())
        .collect();
    for p in &batteries {
        match (number(p.join("energy_now")), number(p.join("energy_full"))) {
            (Some(e), Some(f)) => {
                energy += e;
                full += f;
            }
            _ => all_energy = false,
        }
        match number(p.join("energy_full_design")) {
            Some(d) => design += d,
            None => all_design = false,
        }
        let rate = number(p.join("power_now")).or_else(|| {
            Some(number(p.join("current_now"))? * number(p.join("voltage_now"))? / 1_000_000.)
        });
        match rate {
            Some(w) => watts += w,
            None => all_rate = false,
        }
    }
    let status = if statuses.iter().all(|s| s == &statuses[0]) {
        statuses[0].clone()
    } else {
        "Mixed".into()
    };
    let percent = if all_energy && full > 0. {
        Some(100. * energy / full)
    } else if batteries.len() == 1 {
        number(batteries[0].join("capacity"))
    } else {
        None
    };
    let health = if all_energy && all_design && design > 0. {
        Some(100. * full / design)
    } else if batteries.len() == 1 {
        number(batteries[0].join("charge_full"))
            .zip(number(batteries[0].join("charge_full_design")))
            .and_then(|(full, design)| (design > 0.).then_some(100. * full / design))
    } else {
        None
    };
    let seconds = if all_energy && all_rate && watts > 0. {
        match status.as_str() {
            "Discharging" => Some(3600. * energy / watts),
            "Charging" => Some(3600. * (full - energy).max(0.) / watts),
            _ => None,
        }
    } else {
        None
    };
    let plugged_in = status == "Not charging"
        && supplies.iter().any(|supply| {
            let scope = text(supply.join("scope"));
            (scope.as_deref() == Some("System")
                || (scope.as_deref() != Some("Device")
                    && text(supply.join("type")).as_deref() == Some("Mains")))
                && text(supply.join("online")).as_deref() == Some("1")
        });
    Some(Power {
        percent,
        watts: all_rate.then_some(watts / 1_000_000.),
        seconds,
        health,
        status,
        plugged_in,
        profile: profile().unwrap_or_else(|| "N/A".into()),
    })
}
