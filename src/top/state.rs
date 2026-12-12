use super::{
    config::Config,
    hardware::{Gpu, Power},
    hypr::Window,
    metrics::{Network, Snapshot, Storage},
    process::{Identity, roots},
};
use std::collections::{HashMap, HashSet, VecDeque};

const HISTORY: usize = 240;
type History = VecDeque<f64>;
fn push(history: &mut History, value: f64) {
    if history.len() == HISTORY {
        history.pop_front();
    }
    history.push_back(value);
}

#[derive(Clone, Debug)]
pub struct Row {
    pub id: Identity,
    pub group: bool,
    pub depth: usize,
    pub name: String,
    pub cpu: f64,
    pub memory: u64,
    pub threads: u64,
    pub windows: Vec<Window>,
    pub members: Vec<Identity>,
    pub service: bool,
}
impl Row {
    pub fn workspace(&self) -> String {
        let mut ids: Vec<_> = self.windows.iter().map(|w| w.workspace).collect();
        ids.sort_unstable();
        ids.dedup();
        if ids.is_empty() {
            "—".into()
        } else {
            ids.into_iter()
                .map(|id| id.to_string())
                .collect::<Vec<_>>()
                .join(",")
        }
    }
}
pub enum Modal {
    Setup(usize),
    Kill {
        name: String,
        targets: Vec<Identity>,
    },
    Details(Identity),
    Message(String),
}
pub struct App {
    pub config: Config,
    pub snapshot: Snapshot,
    pub windows: Vec<Window>,
    pub storage: Storage,
    pub gpus: Vec<Gpu>,
    pub power: Option<Power>,
    pub temperature: Option<f64>,
    pub cpu_history: History,
    pub net_history: HashMap<String, (History, History)>,
    pub rows: Vec<Row>,
    pub cursor: usize,
    pub offset: usize,
    pub disk_offset: usize,
    pub gpu_index: usize,
    pub core_offset: usize,
    pub filter: String,
    pub filtering: bool,
    pub modal: Option<Modal>,
    pub focus_index: usize,
    expanded: HashSet<Identity>,
}
impl App {
    pub fn new(config: Config) -> Self {
        Self {
            config,
            snapshot: Snapshot::default(),
            windows: Vec::new(),
            storage: Storage::default(),
            gpus: Vec::new(),
            power: None,
            temperature: None,
            cpu_history: History::new(),
            net_history: HashMap::new(),
            rows: Vec::new(),
            cursor: 0,
            offset: 0,
            disk_offset: 0,
            gpu_index: 0,
            core_offset: 0,
            filter: String::new(),
            filtering: false,
            modal: None,
            focus_index: 0,
            expanded: HashSet::new(),
        }
    }
    pub fn update(&mut self, snapshot: Snapshot) {
        push(&mut self.cpu_history, snapshot.cpu.usage);
        self.net_history
            .retain(|name, _| snapshot.networks.iter().any(|n| &n.name == name));
        for net in &snapshot.networks {
            let (down, up) = self.net_history.entry(net.name.clone()).or_default();
            push(down, net.down);
            push(up, net.up);
        }
        self.snapshot = snapshot;
        self.rebuild();
    }
    pub fn network(&self) -> Option<&Network> {
        self.snapshot
            .networks
            .iter()
            .find(|n| n.name == self.config.interface && n.active)
            .or_else(|| self.snapshot.networks.iter().find(|n| n.active))
            .or_else(|| self.snapshot.networks.first())
    }
    pub fn cycle_network(&mut self) {
        let options: Vec<_> = self.snapshot.networks.iter().filter(|n| n.active).collect();
        let next = options
            .iter()
            .position(|n| n.name == self.config.interface)
            .map_or(0, |i| i + 1);
        self.config.interface = options
            .get(next)
            .map(|n| n.name.clone())
            .unwrap_or_default();
    }
    pub fn selected(&self) -> Option<&Row> {
        self.rows.get(self.cursor)
    }
    pub fn navigate(&mut self, delta: isize) {
        self.cursor = self
            .cursor
            .saturating_add_signed(delta)
            .min(self.rows.len().saturating_sub(1));
        self.focus_index = 0;
    }
    pub fn toggle(&mut self) {
        if let Some(row) = self.selected().filter(|r| r.group) {
            let id = row.id;
            if !self.expanded.remove(&id) {
                self.expanded.insert(id);
            }
            self.rebuild();
        }
    }
    pub fn expanded(&self, id: Identity) -> bool {
        self.expanded.contains(&id) || !self.filter.is_empty()
    }
    pub fn sort(&mut self, key: &str) {
        if key == self.config.sort {
            self.config.descending = !self.config.descending;
        } else {
            self.config.sort = key.into();
            self.config.descending = key != "name" && key != "pid";
        }
        self.rebuild();
    }
    pub fn rebuild(&mut self) {
        let selected = self.selected().map(|row| (row.id, row.group));
        if !self.config.has("processes") {
            self.rows.clear();
            return;
        }
        let needle = self.filter.to_lowercase();
        let matches = |name: &str, pid: u32| {
            needle.is_empty()
                || name.to_lowercase().contains(&needle)
                || pid.to_string().contains(&needle)
        };
        let mut windows: HashMap<Identity, Vec<Window>> = HashMap::new();
        for w in &self.windows {
            windows.entry(w.id).or_default().push(w.clone());
        }
        let raw = |p: &super::process::Process, depth| {
            let mut windows = windows.get(&p.id).cloned().unwrap_or_default();
            windows.sort_unstable_by(|a, b| a.address.cmp(&b.address));
            Row {
                id: p.id,
                group: false,
                depth,
                name: p.name.clone(),
                cpu: p.cpu,
                memory: p.memory,
                threads: p.threads,
                windows,
                members: Vec::new(),
                service: p.service,
            }
        };
        let sort = |a: &Row, b: &Row| {
            let order = match self.config.sort.as_str() {
                "name" => a.name.cmp(&b.name),
                "pid" => a.id.pid.cmp(&b.id.pid),
                "memory" => a.memory.cmp(&b.memory),
                "threads" => a.threads.cmp(&b.threads),
                _ => a.cpu.total_cmp(&b.cpu),
            };
            (if self.config.descending {
                order.reverse()
            } else {
                order
            })
            .then(a.id.cmp(&b.id))
        };
        let pids: HashMap<_, _> = self
            .snapshot
            .processes
            .iter()
            .map(|p| (p.id.pid, p))
            .collect();
        self.expanded
            .retain(|id| pids.get(&id.pid).is_some_and(|p| p.id == *id));
        let mut rows = Vec::new();
        let mut children = HashMap::new();
        if self.config.grouped {
            let roots = roots(&self.snapshot.processes, &self.windows);
            let mut groups: HashMap<u32, Vec<_>> = HashMap::new();
            for p in &self.snapshot.processes {
                groups.entry(roots[&p.id.pid]).or_default().push(p);
            }
            for (root, group) in groups {
                let mut row = raw(pids[&root], 0);
                let by_name = matches(&row.name, row.id.pid);
                if group.len() == 1 {
                    if let Some(w) = row.windows.first().filter(|w| !w.class.is_empty()) {
                        row.name.clone_from(&w.class);
                    }
                    if by_name || matches(&row.name, row.id.pid) {
                        rows.push(row);
                    }
                    continue;
                }
                row.group = true;
                row.members = group.iter().map(|p| p.id).collect();
                row.cpu = group.iter().map(|p| p.cpu).sum();
                row.memory = group.iter().map(|p| p.memory).sum();
                row.threads = group.iter().map(|p| p.threads).sum();
                row.windows = group
                    .iter()
                    .flat_map(|p| windows.get(&p.id).into_iter().flatten().cloned())
                    .collect();
                row.windows
                    .sort_unstable_by(|a, b| a.address.cmp(&b.address));
                if let Some(w) = row.windows.first().filter(|w| !w.class.is_empty()) {
                    row.name.clone_from(&w.class);
                }
                let by_name = by_name || matches(&row.name, row.id.pid);
                if !by_name && !group.iter().any(|p| matches(&p.name, p.id.pid)) {
                    continue;
                }
                if self.expanded(row.id) {
                    let mut by_parent: HashMap<_, Vec<_>> = HashMap::new();
                    let group_pids: HashSet<_> = group.iter().map(|p| p.id.pid).collect();
                    for p in &group {
                        let parent = if p.id.pid == root {
                            0
                        } else if group_pids.contains(&p.parent) {
                            p.parent
                        } else {
                            root
                        };
                        by_parent.entry(parent).or_default().push(raw(p, 1));
                    }
                    for siblings in by_parent.values_mut() {
                        siblings.sort_unstable_by(&sort);
                    }
                    let mut stack: Vec<_> = by_parent
                        .remove(&0)
                        .unwrap_or_default()
                        .into_iter()
                        .rev()
                        .map(|row| (row, 1))
                        .collect();
                    let mut branch = Vec::new();
                    while let Some((mut child, depth)) = stack.pop() {
                        if let Some(next) = by_parent.remove(&child.id.pid) {
                            stack.extend(next.into_iter().rev().map(|row| (row, depth + 1)));
                        }
                        if by_name || matches(&child.name, child.id.pid) {
                            child.depth = depth;
                            branch.push(child);
                        }
                    }
                    children.insert(row.id, branch);
                }
                rows.push(row);
            }
        } else {
            rows.extend(
                self.snapshot
                    .processes
                    .iter()
                    .filter(|p| matches(&p.name, p.id.pid))
                    .map(|p| raw(p, 0)),
            );
        }
        rows.sort_unstable_by(sort);
        self.rows = rows
            .into_iter()
            .flat_map(|row| {
                let branch = children.remove(&row.id).unwrap_or_default();
                std::iter::once(row).chain(branch)
            })
            .collect();
        self.cursor = selected
            .and_then(|id| {
                self.rows
                    .iter()
                    .position(|r| (r.id, r.group) == id)
                    .or_else(|| self.rows.iter().position(|r| r.id == id.0))
            })
            .unwrap_or(self.cursor)
            .min(self.rows.len().saturating_sub(1));
    }
    pub fn ensure_visible(&mut self, height: usize) {
        if self.cursor < self.offset {
            self.offset = self.cursor;
        }
        if height > 0 && self.cursor >= self.offset + height {
            self.offset = self.cursor + 1 - height;
        }
        self.offset = self.offset.min(self.rows.len().saturating_sub(height));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::top::process::Process;

    fn process(pid: u32, parent: u32, name: &str, cpu: f64) -> Process {
        Process {
            id: Identity {
                pid,
                start: u64::from(pid),
            },
            parent,
            name: name.into(),
            executable: format!("/usr/bin/{name}"),
            cpu,
            memory: u64::from(pid),
            threads: 2,
            ticks: 0,
            state: 'S',
            service: false,
            scope: String::new(),
        }
    }

    #[test]
    fn groups_only_related_processes_and_keeps_selection_when_sorting() {
        let mut app = App::new(Config::default());
        let browser = process(10, 1, "browser", 2.);
        let helper = process(11, 10, "helper", 4.);
        let other = process(12, 1, "browser", 1.);
        app.windows = vec![Window {
            id: browser.id,
            address: "0x10".into(),
            workspace: 5,
            class: "Browser".into(),
            floating: false,
            focus_rank: 0,
        }];
        app.update(Snapshot {
            threads: 6,
            processes: vec![browser.clone(), helper.clone(), other],
            ..Snapshot::default()
        });
        let row = app.selected().unwrap();
        assert_eq!(
            (row.id, row.group, row.cpu, row.memory, row.threads),
            (browser.id, true, 6., 21, 4)
        );
        assert_eq!(row.workspace(), "5");
        assert_eq!(app.rows.len(), 2);
        app.toggle();
        assert_eq!(app.rows.len(), 4);
        app.navigate(2);
        assert_eq!(app.selected().unwrap().id, helper.id);
        app.sort("pid");
        assert_eq!(app.selected().unwrap().id, helper.id);
        app.filter = "11".into();
        app.rebuild();
        assert_eq!(app.rows.len(), 2);
        assert_eq!(app.snapshot.threads, 6);
    }
}
