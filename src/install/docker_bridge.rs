use super::{RealSystem, System, strings};
use crate::common::{Result, check_parents, fail, write_atomic};
use serde::Deserialize;
use std::{
    collections::{BTreeSet, HashMap},
    fs,
    io::{BufRead, BufReader},
    os::unix::fs::PermissionsExt,
    path::Path,
    process::{Command, Stdio},
    time::{SystemTime, UNIX_EPOCH},
};

const SERVICE: &str = "arch-docker-bridges.service";
const UNIT: &str = include_str!("../../.config/systemd/system/arch-docker-bridges.service");
const RULE: &str = "/run/udev/rules.d/90-arch-docker-bridges.rules";
const LEGACY: &str = "/etc/udev/rules.d/90-arch-pos-docker-bridge.rules";
const OLD_RULE: &[u8] = b"# Reserved for the POS Compose bridge created with com.docker.network.bridge.name.\nSUBSYSTEM==\"net\", ENV{DEVTYPE}==\"bridge\", KERNEL==\"br-pos-dev\", ENV{NM_UNMANAGED}=\"1\"\n";
const USAGE: &str = "Usage: arch install --docker-bridge [--dry-run | --apply]\n\
    Install the system service that keeps Docker-owned bridges unmanaged.\n\
    Apply with sudo. Works with the local, rootful Docker daemon.";

fn system(program: &str, args: &[&str]) -> Result<()> {
    RealSystem.run(program, &strings(args), None)
}

pub(super) fn main(args: &[String]) -> Result<()> {
    match args {
        [flag] if matches!(flag.as_str(), "-h" | "--help") => {
            println!("{USAGE}");
            return Ok(());
        }
        [] => return preview(),
        [flag] if flag == "--dry-run" => return preview(),
        [flag] if matches!(flag.as_str(), "--apply" | "--watch") => (),
        _ => return fail(USAGE),
    }
    if !rustix::process::geteuid().is_root() {
        return fail("Run arch install --docker-bridge --apply with sudo");
    }
    if args[0] == "--watch" {
        return watch();
    }
    install(
        Path::new("/usr/local/lib/arch/docker-bridges"),
        &fs::read(std::env::current_exe()?)?,
        0o755,
    )?;
    install(
        &Path::new("/etc/systemd/system").join(SERVICE),
        UNIT.as_bytes(),
        0o644,
    )?;
    system("/usr/bin/systemctl", &["daemon-reload"])?;
    system("/usr/bin/systemctl", &["enable", SERVICE])?;
    if Command::new("/usr/bin/systemctl")
        .args(["is-active", "--quiet", "docker.service"])
        .status()?
        .success()
    {
        system("/usr/bin/systemctl", &["restart", SERVICE])?;
    }
    println!("Installed {SERVICE}");
    Ok(())
}

fn install(path: &Path, data: &[u8], mode: u32) -> Result<()> {
    check_parents(Path::new("/"), path)?;
    if fs::symlink_metadata(path).is_ok_and(|meta| !meta.is_file()) {
        return fail(format!("Expected a regular file at {}", path.display()));
    }
    match fs::read(path) {
        Ok(existing) if existing == data => (),
        Ok(existing) => {
            let backup = tempfile::Builder::new()
                .prefix(&format!(
                    "{}.bak.",
                    path.file_name().unwrap().to_string_lossy()
                ))
                .tempfile_in(path.parent().unwrap())?;
            fs::write(backup.path(), existing)?;
            let (_, name) = backup.keep()?;
            println!("Backup: {}", name.display());
            write_atomic(path, data)?;
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => write_atomic(path, data)?,
        Err(error) => return Err(error.into()),
    }
    fs::set_permissions(path, fs::Permissions::from_mode(mode))?;
    Ok(())
}

fn preview() -> Result<()> {
    println!("Would install and enable {SERVICE}. Apply with sudo.");
    Ok(())
}

fn docker() -> Command {
    let mut command = Command::new("/usr/bin/docker");
    command
        .env_remove("DOCKER_CONTEXT")
        .args(["--host", "unix:///run/docker.sock"]);
    command
}

fn docker_output(args: &[&str]) -> Result<String> {
    let out = docker().args(args).output()?;
    if !out.status.success() {
        return fail(format!(
            "Docker {:?}: {}",
            args,
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(String::from_utf8(out.stdout)?)
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Network {
    id: String,
    driver: String,
    scope: String,
    options: Option<HashMap<String, String>>,
}

impl Network {
    fn bridge(&self) -> Option<String> {
        if self.driver != "bridge" || self.scope != "local" {
            return None;
        }
        let explicit = self
            .options
            .as_ref()
            .and_then(|opts| opts.get("com.docker.network.bridge.name"))
            .filter(|name| !name.is_empty());
        let name = match explicit {
            Some(name) => name.clone(),
            None => {
                let prefix = self.id.get(..12)?;
                if !prefix.bytes().all(|b| b.is_ascii_hexdigit()) {
                    return None;
                }
                format!("br-{prefix}")
            }
        };
        // Accept literal kernel names only. Never interpolate patterns or
        // configuration syntax from a Docker network into the udev rule.
        (name.len() <= 15
            && name != "."
            && name != ".."
            && name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b)))
        .then_some(name)
    }
}

fn bridges() -> Result<BTreeSet<String>> {
    let ids = docker_output(&[
        "network",
        "ls",
        "--filter",
        "driver=bridge",
        "--filter",
        "scope=local",
        "--quiet",
        "--no-trunc",
    ])?;
    let mut args = vec!["network", "inspect"];
    args.extend(ids.split_whitespace());
    if args.len() == 2 {
        return Ok(BTreeSet::new());
    }
    let inspected: Vec<Network> = serde_json::from_str(&docker_output(&args)?)?;
    Ok(inspected.iter().filter_map(Network::bridge).collect())
}

fn reconcile(previous: &mut BTreeSet<String>) -> Result<()> {
    let current = bridges()?;
    let mut rules = String::from("# Generated by arch-docker-bridges.service.\n");
    for name in &current {
        rules.push_str(&format!(
            "SUBSYSTEM==\"net\", ENV{{DEVTYPE}}==\"bridge\", KERNEL==\"{name}\", ENV{{NM_UNMANAGED}}=\"1\"\n"
        ));
    }
    let legacy = fs::read(LEGACY).is_ok_and(|contents| contents == OLD_RULE);
    if &current == previous
        && !legacy
        && fs::read(RULE).is_ok_and(|bytes| bytes == rules.as_bytes())
    {
        return Ok(());
    }
    write_atomic(Path::new(RULE), rules.as_bytes())?;
    fs::set_permissions(RULE, fs::Permissions::from_mode(0o644))?;
    if legacy {
        fs::remove_file(LEGACY)?;
    }
    system("/usr/bin/udevadm", &["control", "--reload-rules"])?;
    let nm_running = Command::new("/usr/bin/systemctl")
        .args(["is-active", "--quiet", "NetworkManager.service"])
        .status()?
        .success();
    for name in current.union(previous) {
        if Path::new("/sys/class/net")
            .join(name)
            .join("bridge")
            .is_dir()
        {
            system(
                "/usr/bin/udevadm",
                &[
                    "trigger",
                    "--action=change",
                    "--settle",
                    "--subsystem-match=net",
                    &format!("--sysname-match={name}"),
                ],
            )?;
            // NetworkManager can see a new link before Docker reports its
            // creation. Apply the policy to already registered devices too.
            if nm_running && current.contains(name) {
                let state = Command::new("/usr/bin/nmcli")
                    .args(["-g", "GENERAL.NM-MANAGED", "device", "show", name])
                    .output()?;
                if state.status.success() && state.stdout == b"yes\n" {
                    system("/usr/bin/nmcli", &["device", "set", name, "managed", "no"])?;
                }
            }
        }
    }
    *previous = current;
    Ok(())
}

fn watch() -> Result<()> {
    // Replay events emitted between the initial snapshot and subscription.
    let since = SystemTime::now()
        .duration_since(UNIX_EPOCH)?
        .as_secs()
        .to_string();
    let mut events = docker()
        .args([
            "events",
            "--since",
            &since,
            "--filter",
            "type=network",
            "--format",
            "{{.Action}}",
        ])
        .stdout(Stdio::piped())
        .spawn()?;
    let lines = BufReader::new(events.stdout.take().unwrap()).lines();
    let result = (|| {
        let mut known = BTreeSet::new();
        reconcile(&mut known)?;
        for line in lines {
            if matches!(line?.as_str(), "create" | "destroy" | "connect") {
                reconcile(&mut known)?;
            }
        }
        fail("Docker network event stream closed")
    })();
    let _ = events.kill();
    let _ = events.wait();
    result
}

#[cfg(test)]
mod tests {
    use super::Network;

    #[test]
    fn uses_only_local_docker_bridge_names() {
        fn name(driver: &str, scope: &str, name: &str) -> Option<String> {
            Network {
                id: "aabbccddeeff1234".into(),
                driver: driver.into(),
                scope: scope.into(),
                options: Some([("com.docker.network.bridge.name".into(), name.into())].into()),
            }
            .bridge()
        }
        assert_eq!(name("bridge", "local", ""), Some("br-aabbccddeeff".into()));
        assert_eq!(name("bridge", "local", "docker0"), Some("docker0".into()));
        assert_eq!(
            name("bridge", "local", "custom-dev"),
            Some("custom-dev".into())
        );
        assert_eq!(name("bridge", "local", "br-*"), None);
        assert_eq!(name("bridge", "local", "br-test\n"), None);
        assert_eq!(name("host", "local", "br0"), None);
        assert_eq!(name("bridge", "swarm", "br0"), None);
    }
}
