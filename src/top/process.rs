//! Linux process identities use starttime, not PID alone. pidfds close the
//! identity-check/signal race even when the original process exits mid-action.
use crate::common::{Result, fail};
use std::{
    collections::HashMap,
    fs,
    os::fd::{AsRawFd, FromRawFd, OwnedFd},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub struct Identity {
    pub pid: u32,
    pub start: u64,
}
#[derive(Clone, Debug)]
pub struct Process {
    pub id: Identity,
    pub parent: u32,
    pub name: String,
    pub executable: String,
    pub cpu: f64,
    pub memory: u64,
    pub threads: u64,
    pub ticks: u64,
    pub state: char,
    pub service: bool,
    pub scope: String,
}
impl Process {
    pub fn read(
        pid: u32,
        page_size: u64,
        metadata: &mut HashMap<Identity, Metadata>,
    ) -> Option<Self> {
        let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        let (name, mut fields) = parse_stat(&stat)?;
        let state = fields.next()?.chars().next()?;
        let parent = fields.next()?.parse().ok()?;
        let user_ticks: u64 = fields.nth(9)?.parse().ok()?;
        let system_ticks = fields.next()?.parse().ok()?;
        let threads = fields.nth(4)?.parse().ok()?;
        let id = Identity {
            pid,
            start: fields.nth(1)?.parse().ok()?,
        };
        let memory = fields.nth(1)?.parse::<i64>().unwrap_or(0).max(0) as u64;
        let metadata = metadata
            .entry(id)
            .or_insert_with(|| Metadata::read(pid, name));
        // An exec preserves starttime. Refresh when the kernel process name changes.
        if metadata.name != name {
            *metadata = Metadata::read(pid, name);
        }
        Some(Self {
            id,
            parent,
            name: name.into(),
            executable: metadata.executable.clone(),
            cpu: 0.,
            memory: memory.saturating_mul(page_size),
            threads,
            ticks: user_ticks.saturating_add(system_ticks),
            state,
            service: metadata.service,
            scope: metadata.scope.clone(),
        })
    }
}

pub struct Metadata {
    name: String,
    executable: String,
    service: bool,
    scope: String,
}
impl Metadata {
    fn read(pid: u32, name: &str) -> Self {
        let executable = fs::read_link(format!("/proc/{pid}/exe"))
            .ok()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        let cgroups = fs::read_to_string(format!("/proc/{pid}/cgroup")).unwrap_or_default();
        let path = cgroups
            .lines()
            .find_map(|line| line.strip_prefix("0::"))
            .unwrap_or("");
        let scope = path
            .split('/')
            .rev()
            .find(|part| {
                part.starts_with("app-") && (part.ends_with(".scope") || part.ends_with(".service"))
            })
            .map(|unit| path.split_once(unit).unwrap().0.to_owned() + unit)
            .unwrap_or_default();
        let service = scope.is_empty()
            && (path.starts_with("/system.slice/") || path.contains("/background.slice/"));
        Self {
            name: name.into(),
            executable,
            service,
            scope,
        }
    }
}
fn parse_stat(stat: &str) -> Option<(&str, std::str::SplitWhitespace<'_>)> {
    let begin = stat.find('(')?;
    let end = stat.rfind(')')?;
    if end <= begin {
        return None;
    }
    Some((&stat[begin + 1..end], stat[end + 1..].split_whitespace()))
}

pub fn identity(pid: u32) -> Option<Identity> {
    let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let (_, mut fields) = parse_stat(&stat)?;
    Some(Identity {
        pid,
        start: fields.nth(19)?.parse().ok()?,
    })
}
pub fn terminate(targets: &[Identity]) -> Result<()> {
    if targets.is_empty() {
        return fail("No process selected");
    }
    let mut handles = Vec::new();
    for target in targets {
        if target.pid <= 1 || target.pid == std::process::id() {
            return fail("Refusing to terminate init or this monitor");
        }
        // SAFETY: Linux pidfd_open returns a new descriptor or -1, no pointers.
        let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, target.pid, 0) } as i32;
        if fd < 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        // SAFETY: fd is a newly owned valid descriptor from pidfd_open.
        let fd = unsafe { OwnedFd::from_raw_fd(fd) };
        if identity(target.pid) != Some(*target) {
            return fail("Process exited or PID was reused; refresh before trying again");
        }
        // SAFETY: signal zero checks permission and liveness without sending
        // a signal. Preflight every member before terminating any of them.
        if unsafe {
            libc::syscall(
                libc::SYS_pidfd_send_signal,
                fd.as_raw_fd(),
                0,
                std::ptr::null::<libc::siginfo_t>(),
                0,
            )
        } < 0
        {
            return Err(std::io::Error::last_os_error().into());
        }
        handles.push(fd);
    }
    let mut sent = 0;
    let mut error = None;
    for fd in handles {
        // SAFETY: pidfd is live, null siginfo asks for a normal SIGTERM.
        if unsafe {
            libc::syscall(
                libc::SYS_pidfd_send_signal,
                fd.as_raw_fd(),
                libc::SIGTERM,
                std::ptr::null::<libc::siginfo_t>(),
                0,
            )
        } < 0
        {
            let failure = std::io::Error::last_os_error();
            if failure.raw_os_error() != Some(libc::ESRCH) {
                error.get_or_insert(failure);
            }
        } else {
            sent += 1;
        }
    }
    if let Some(error) = error {
        return fail(format!(
            "Sent SIGTERM to {sent}/{} processes: {error}",
            targets.len()
        ));
    }
    Ok(())
}

/// Group by a real ancestor boundary. Shared executable names alone never
/// merge independent launches. Window PIDs anchor desktop application trees.
pub fn roots(processes: &[Process], windows: &[super::hypr::Window]) -> HashMap<u32, u32> {
    let by_pid: HashMap<_, _> = processes.iter().map(|p| (p.id.pid, p)).collect();
    let window_pids: std::collections::HashSet<_> = windows
        .iter()
        .filter(|w| by_pid.get(&w.id.pid).is_some_and(|p| p.id == w.id))
        .map(|w| w.id.pid)
        .collect();
    let mut scopes = HashMap::<&str, &Process>::new();
    for process in processes.iter().filter(|p| !p.scope.is_empty()) {
        let weight = |p: &Process| (!window_pids.contains(&p.id.pid), p.id.start, p.id.pid);
        let current = scopes.entry(&process.scope).or_insert(process);
        if weight(process) < weight(current) {
            *current = process;
        }
    }

    processes
        .iter()
        .map(|p| {
            if let Some(root) = scopes.get(p.scope.as_str()) {
                return (p.id.pid, root.id.pid);
            }
            let mut root = p;
            let mut cursor = p;
            let mut same_exe = true;
            let mut remaining = processes.len();
            while let Some(parent) = by_pid.get(&cursor.parent).copied() {
                if remaining == 0
                    || parent.id.start > cursor.id.start
                    || parent.id.pid <= 1
                    || parent.id == cursor.id
                    || matches!(
                        parent.name.as_str(),
                        "systemd"
                            | "kthreadd"
                            | "bash"
                            | "zsh"
                            | "fish"
                            | "sh"
                            | "sudo"
                            | "Hyprland"
                            | "hyprland"
                    )
                {
                    break;
                }
                // Keep independent window roots distinct unless they share an
                // executable ancestry or were launched in the same app scope.
                same_exe &= !parent.executable.is_empty() && parent.executable == cursor.executable;
                if !same_exe && window_pids.contains(&root.id.pid) {
                    break;
                }
                if same_exe || window_pids.contains(&parent.id.pid) {
                    root = parent;
                }
                if window_pids.contains(&parent.id.pid) && !same_exe {
                    break;
                }
                cursor = parent;
                remaining -= 1;
            }
            (p.id.pid, root.id.pid)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stat_names_can_contain_parentheses_and_spaces() {
        let (name, mut fields) = parse_stat("12 (a ) b) S 1 2 3").unwrap();
        assert_eq!(name, "a ) b");
        assert_eq!(fields.nth(1), Some("1"));
    }
    #[test]
    fn self_and_init_are_protected() {
        assert!(terminate(&[Identity { pid: 1, start: 0 }]).is_err());
        assert!(
            terminate(&[Identity {
                pid: std::process::id(),
                start: 0
            }])
            .is_err()
        );
    }
    #[test]
    fn reused_identity_is_rejected_without_signalling() {
        let mut child = std::process::Command::new("sleep")
            .arg("10")
            .spawn()
            .unwrap();
        let id = Identity {
            pid: child.id(),
            start: u64::MAX,
        };
        assert!(terminate(&[id]).is_err());
        assert!(child.try_wait().unwrap().is_none());
        child.kill().unwrap();
        child.wait().unwrap();
    }
}
