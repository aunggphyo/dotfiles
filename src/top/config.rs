use crate::common::{Result, fail};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub const HELP: &str = "Usage: arch top [OPTIONS]

Native Linux system monitor. No subprocesses are used for metric collection.

  --cpu --memory --gpu --network --disk --processes
                    Show selected sections (combine flags; default: all)
  --power           Show battery and power profile
  --compact         Reserve more space for applications
  --refresh MS      Refresh every 250–60000 ms (default: 1000)
  --help, -h        Show this help

↑↓ Select  Enter Expand  f Focus  / Filter  F2 Setup  F9 Kill  q Quit
Additional controls: n/p/c/m/t sort, r reverse, g grouped/raw, i details,
Tab cycle network, ] cycle GPU, [ / } scroll disks, PgUp/PgDn scroll tasks.
F2: arrows select settings, Space/Enter change, s save, Esc close.
Preferences: $XDG_CONFIG_HOME/arch/top.json (otherwise ~/.config/arch/top.json).";

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub refresh: u64,
    pub compact: bool,
    pub sections: Vec<String>,
    pub sort: String,
    pub descending: bool,
    pub grouped: bool,
    pub interface: String,
    pub theme: String,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            refresh: 1000,
            compact: false,
            sections: [
                "cpu",
                "memory",
                "gpu",
                "network",
                "disk",
                "processes",
                "power",
            ]
            .map(str::to_owned)
            .to_vec(),
            sort: "cpu".into(),
            descending: true,
            grouped: true,
            interface: String::new(),
            theme: "arch".into(),
        }
    }
}
pub fn config_root() -> PathBuf {
    crate::workflows::runtime::config().unwrap_or_else(|_| PathBuf::from(".config"))
}
impl Config {
    pub fn path() -> PathBuf {
        config_root().join("arch/top.json")
    }
    pub fn load() -> Result<Self> {
        match std::fs::read(Self::path()) {
            Ok(bytes) => {
                let c: Self = serde_json::from_slice(&bytes)?;
                c.validate()?;
                Ok(c)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e.into()),
        }
    }
    pub fn validate(&self) -> Result<()> {
        if !(250..=60000).contains(&self.refresh) {
            return fail("Refresh must be between 250 and 60000 milliseconds");
        }
        if !["name", "pid", "cpu", "memory", "threads"].contains(&self.sort.as_str()) {
            return fail("Unknown top sort field");
        }
        if self.sections.iter().any(|s| {
            ![
                "cpu",
                "memory",
                "gpu",
                "disk",
                "network",
                "processes",
                "power",
            ]
            .contains(&s.as_str())
        }) {
            return fail("Unknown top section");
        }
        if !["arch", "terminal"].contains(&self.theme.as_str()) {
            return fail("Top theme must be arch or terminal");
        }
        Ok(())
    }
    pub fn parse(&mut self, args: &[String]) -> Result<()> {
        let mut sections = Vec::new();
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--cpu" | "--memory" | "--gpu" | "--network" | "--disk" | "--processes"
                | "--power" => sections.push(arg[2..].to_owned()),
                "--compact" => self.compact = true,
                "--refresh" => {
                    self.refresh = args
                        .next()
                        .ok_or("Missing --refresh milliseconds")?
                        .parse()
                        .map_err(|_| "Invalid --refresh milliseconds")?
                }
                _ => return fail(format!("Unknown top option: {arg}; use arch top --help")),
            }
        }
        if !sections.is_empty() {
            self.sections = sections;
        }
        self.validate()
    }
    pub fn has(&self, name: &str) -> bool {
        self.sections.iter().any(|s| s == name)
    }
    pub fn collection_mask(&self) -> u64 {
        [
            "cpu",
            "memory",
            "gpu",
            "network",
            "disk",
            "processes",
            "power",
        ]
        .into_iter()
        .enumerate()
        .filter(|(_, name)| self.has(name))
        .fold(0, |mask, (index, _)| mask | (1 << index))
    }
    pub fn save(&self) -> Result<()> {
        self.validate()?;
        crate::common::write_atomic(&Self::path(), &serde_json::to_vec_pretty(self)?)
    }
}
