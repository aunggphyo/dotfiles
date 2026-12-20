mod cache;
mod clipboard;
mod dependency_dirs;
mod manager;
mod menu;
pub(crate) use menu::print_sizes;
mod package_caches;
mod shell;
mod storage;

use crate::common::{Result, fail, home};
use crate::workflows::runtime::{env_path, lock, popup_command};
use std::{
    io::{self, IsTerminal},
    path::PathBuf,
};

const HELP: &str = "Usage: arch clean [CATEGORIES] [OPTIONS]

Run arch clean in a terminal to choose cleanup targets.
Space toggles, Tab selects all, Enter previews, Esc goes back.
The menu removes duplicate shell commands only. Type yes to confirm cleanup.
Without a terminal, arch clean prints this help.
Categories: --clipboard --emoji --launcher --search --notifications
            --wallpaper --ssh --shell --cache --all
Maintenance and package caches:
  --backups          Delete Arch-generated user backups
  --build            Run cargo clean in the Arch checkout
  --package-caches   Scan all supported package cache categories
  --go-cache --cargo-cache (alias --rust-cache) --bun-cache
  --npm-cache --pnpm-cache --yarn-cache
  --node-modules     Scan project dependency directories
  --root PATH        Replace configured project roots (repeatable)
Additional categories:
  --bun-downloads --npm-downloads --pnpm-unused --yarn-downloads --go-modules
  --cargo-old --pacman-old --aur-cache --go-build --go-test --go-fuzz --cargo-targets
  --next-cache --turbo-cache --vite-cache --project-dependencies --thumbnails
Options:
  --confirm-projects Confirm project-wide build/dependency cleanup with --yes
  --dry-run          Scan and report without modifying anything
  --yes              Confirm selected cleanup in a non-interactive session
  --confirm-shell    Additionally confirm shell history with --yes
  --shell-type NAME  Select zsh, bash, or fish instead of the login shell
  --shell-mode MODE  Select duplicates or all (CLI default: all)
  --clear-clipboard  Also clear active clipboard and primary selection
  --include-pinned   Include pins if the backend has them (Cliphist has none)
  --help             Show this help

A dry run without categories scans all desktop, cache, and project categories. Shell cleanup only affects the selected shell's history file.
When using flags, select --build and --backups separately from other categories. --all selects desktop categories only.";

#[derive(Debug, Copy, Clone, Eq, PartialEq, Ord, PartialOrd, Hash)]
enum Category {
    Clipboard,
    Emoji,
    Launcher,
    Search,
    Notifications,
    Wallpaper,
    Ssh,
    Shell,
    Cache,
    BunCache,
    NpmCache,
    PnpmCache,
    YarnCache,
    GoModules,
    CargoOld,
    PacmanOld,
    AurCache,
    GoTest,
    GoBuild,
    GoFuzz,
    CargoTargets,
    NextBuild,
    TurboBuild,
    ViteBuild,
    NodeModules,
    Thumbnails,
}

const CATEGORIES: [Category; 9] = [
    Category::Clipboard,
    Category::Emoji,
    Category::Launcher,
    Category::Search,
    Category::Notifications,
    Category::Wallpaper,
    Category::Ssh,
    Category::Shell,
    Category::Cache,
];

const PACKAGE_CACHES: &[Category] = &[
    Category::BunCache,
    Category::NpmCache,
    Category::PnpmCache,
    Category::YarnCache,
    Category::GoModules,
    Category::CargoOld,
    Category::PacmanOld,
    Category::AurCache,
];

const OTHER_CACHES: &[Category] = &[
    Category::GoTest,
    Category::GoBuild,
    Category::GoFuzz,
    Category::CargoTargets,
    Category::NextBuild,
    Category::TurboBuild,
    Category::ViteBuild,
    Category::NodeModules,
    Category::Thumbnails,
];

fn manager_categories() -> impl Iterator<Item = Category> {
    PACKAGE_CACHES.iter().chain(OTHER_CACHES).copied()
}

impl Category {
    fn project(self) -> bool {
        matches!(
            self,
            Self::CargoTargets
                | Self::NextBuild
                | Self::TurboBuild
                | Self::ViteBuild
                | Self::NodeModules
        )
    }

    fn details(self) -> (&'static str, &'static str) {
        match self {
            Self::Clipboard => (
                "Clipboard history",
                "Pinned records in other tools and unrelated clipboard stores",
            ),
            Self::Emoji => (
                "Emoji history",
                "Emoji artwork, Unicode data, and favorites outside usage history",
            ),
            Self::Launcher => (
                "Application history",
                "Desktop entries, installed apps, and pinned favorites",
            ),
            Self::Search => (
                "Search history",
                "Search providers and browser or external application history",
            ),
            Self::Notifications => (
                "Notification history",
                "Do Not Disturb, notification settings, and transient OSDs",
            ),
            Self::Wallpaper => (
                "Wallpaper history",
                "Wallpaper files, current wallpaper, effects, and monitor settings",
            ),
            Self::Ssh => (
                "SSH history",
                "Saved hosts, credentials, keys, known hosts, and the encrypted vault",
            ),
            Self::Shell => (
                "Shell history",
                "Shell startup files, aliases, plugins, and other shells' history",
            ),
            Self::Cache => (
                "Application cache",
                "Other caches, active wallpaper, icons, fonts, and application data",
            ),
            Self::BunCache => (
                "Bun cache",
                "Source files, configuration, and installed system packages",
            ),
            Self::NpmCache => (
                "npm cache",
                "Source files, configuration, and installed system packages",
            ),
            Self::PnpmCache => (
                "pnpm unused store",
                "Source files, configuration, and installed system packages",
            ),
            Self::YarnCache => (
                "Yarn cache",
                "Source files, configuration, and installed system packages",
            ),
            Self::GoModules => (
                "Go module cache",
                "Source files, configuration, and installed system packages",
            ),
            Self::CargoOld => (
                "Cargo old versions",
                "Source files, configuration, and installed system packages",
            ),
            Self::PacmanOld => (
                "Pacman old versions",
                "Source files, configuration, and installed system packages",
            ),
            Self::AurCache => (
                "AUR cache",
                "Source files, configuration, and installed system packages",
            ),
            Self::GoTest => (
                "Go test cache",
                "Source files, configuration, and installed system packages",
            ),
            Self::GoFuzz => ("Go fuzz cache", "Fuzz inputs stored in project testdata"),
            Self::GoBuild => (
                "Go build cache",
                "Source files, configuration, and installed system packages",
            ),
            Self::CargoTargets => (
                "Cargo target directories",
                "Source files, configuration, and installed system packages",
            ),
            Self::NextBuild => (
                "Next.js build cache",
                "Source files, configuration, and installed system packages",
            ),
            Self::TurboBuild => (
                "Turborepo cache",
                "Source files, configuration, and installed system packages",
            ),
            Self::ViteBuild => (
                "Vite cache",
                "Source files, configuration, and installed system packages",
            ),
            Self::NodeModules => (
                "node_modules",
                "Source files, configuration, and installed system packages",
            ),
            Self::Thumbnails => (
                "Thumbnail cache",
                "Source files, configuration, and installed system packages",
            ),
        }
    }

    fn flag(self) -> &'static str {
        match self {
            Self::Clipboard => "--clipboard",
            Self::Emoji => "--emoji",
            Self::Launcher => "--launcher",
            Self::Search => "--search",
            Self::Notifications => "--notifications",
            Self::Wallpaper => "--wallpaper",
            Self::Ssh => "--ssh",
            Self::Shell => "--shell",
            Self::Cache => "--cache",
            Self::BunCache => "--bun-downloads",
            Self::NpmCache => "--npm-downloads",
            Self::PnpmCache => "--pnpm-unused",
            Self::YarnCache => "--yarn-downloads",
            Self::GoModules => "--go-modules",
            Self::CargoOld => "--cargo-old",
            Self::PacmanOld => "--pacman-old",
            Self::AurCache => "--aur-cache",
            Self::GoTest => "--go-test",
            Self::GoBuild => "--go-build",
            Self::GoFuzz => "--go-fuzz",
            Self::CargoTargets => "--cargo-targets",
            Self::NextBuild => "--next-cache",
            Self::TurboBuild => "--turbo-cache",
            Self::ViteBuild => "--vite-cache",
            Self::NodeModules => "--project-dependencies",
            Self::Thumbnails => "--thumbnails",
        }
    }

    fn no_store(self) -> Option<&'static str> {
        match self {
            Self::Launcher => Some(
                "The launcher uses default alphabetical ordering and stores no launch history.",
            ),
            Self::Search => {
                Some("Arch searches use the configured provider and have no saved queries.")
            }
            Self::Wallpaper => {
                Some("Arch keeps current wallpaper settings, with no separate selection history.")
            }
            Self::Ssh => {
                Some("Arch stores host definitions and vault data, with no connection history.")
            }
            _ => None,
        }
    }
}

#[derive(Default)]
struct Options {
    categories: Vec<Category>,
    clear_clipboard: bool,
    include_pinned: bool,
    confirm_shell: bool,
    confirm_projects: bool,
    roots: Vec<PathBuf>,
    shell_type: Option<String>,
    shell_mode: Option<shell::Mode>,
}

impl Options {
    fn validate(&self) -> Result<()> {
        if self.categories.is_empty() {
            return fail("Select at least one cleanup category");
        }
        if (self.clear_clipboard || self.include_pinned)
            && !self.categories.contains(&Category::Clipboard)
        {
            return fail("Clipboard options require --clipboard or --all");
        }
        if (self.shell_type.is_some() || self.shell_mode.is_some() || self.confirm_shell)
            && !self.categories.contains(&Category::Shell)
        {
            return fail("Shell options require --shell or --all");
        }
        if self.confirm_projects && !self.categories.iter().any(|category| category.project()) {
            return fail("Project confirmation requires a project cleanup category");
        }
        if !self.roots.is_empty()
            && !self
                .categories
                .iter()
                .any(|category| category.project() || *category == Category::CargoOld)
        {
            return fail("Project roots require a project cleanup or Cargo retention scope");
        }
        if self
            .shell_type
            .as_deref()
            .is_some_and(|name| !matches!(name, "zsh" | "bash" | "fish"))
        {
            return fail("Shell type must be zsh, bash, or fish");
        }
        Ok(())
    }
}

struct Stats {
    entries: Option<usize>,
    bytes: Option<u64>,
    note: String,
    error: Option<String>,
    paths: Vec<PathBuf>,
    targets: Vec<TargetResult>,
}

#[derive(Clone)]
struct TargetResult {
    path: PathBuf,
    status: Status,
    error: Option<String>,
}

impl Stats {
    fn new(entries: Option<usize>, bytes: Option<u64>, note: impl Into<String>) -> Self {
        Self {
            entries,
            bytes,
            note: note.into(),
            error: None,
            paths: Vec::new(),
            targets: Vec::new(),
        }
    }
    fn at(mut self, path: PathBuf) -> Self {
        self.paths.push(path);
        self
    }

    fn empty(note: impl Into<String>) -> Self {
        Self::new(Some(0), Some(0), note)
    }
}

#[derive(Clone, PartialEq, Eq)]
enum Status {
    Ready,
    Empty,
    Unavailable,
    Done,
    Failed,
}

#[derive(Clone)]
struct Row {
    id: Category,
    label: &'static str,
    protected: &'static str,
    status: Status,
    entries: Option<usize>,
    bytes: Option<u64>,
    note: String,
    error: Option<String>,
    paths: Vec<PathBuf>,
    targets: Vec<TargetResult>,
}

struct Report {
    rows: Vec<Row>,
    known_bytes: u64,
    unknown_bytes: bool,
    executed: bool,
}

impl Report {
    fn failed(&self) -> bool {
        self.rows
            .iter()
            .any(|row| matches!(row.status, Status::Failed))
    }
    fn ready(&self) -> bool {
        self.rows
            .iter()
            .any(|row| matches!(row.status, Status::Ready))
    }
}

type Plans = std::collections::BTreeMap<Category, manager::Plan>;

fn categories(options: &Options) -> impl Iterator<Item = Category> {
    CATEGORIES
        .into_iter()
        .chain(manager_categories())
        .filter(|category| options.categories.contains(category))
}

fn scan(
    options: &Options,
    cancelled: &impl Fn() -> bool,
) -> (Vec<Row>, Plans, manager::Measurements) {
    let mut rows = Vec::new();
    let mut plans = Plans::new();
    let mut measurements = manager::Measurements::default();
    let mut projects = None;
    for id in categories(options) {
        if cancelled() {
            break;
        }
        let row = if !CATEGORIES.contains(&id) {
            match manager::discover(id, options, &mut projects, cancelled) {
                Ok(Some(plan)) => {
                    let stats = plan.preview(&mut measurements, id, cancelled);
                    let status = if stats.error.is_some() && stats.entries == Some(0) {
                        Status::Failed
                    } else if plan.read_only() {
                        Status::Unavailable
                    } else if stats.entries == Some(0) {
                        Status::Empty
                    } else {
                        Status::Ready
                    };
                    let result = row(id, status, stats, plan.paths());
                    plans.insert(id, plan);
                    result
                }
                Ok(None) => row(
                    id,
                    Status::Unavailable,
                    Stats::empty("Required package-manager tools are unavailable."),
                    Vec::new(),
                ),
                Err(error) => failed_row(id, error),
            }
        } else {
            run_category(id, options, false)
        };
        rows.push(row);
    }
    (rows, plans, measurements)
}

fn report(rows: Vec<Row>, measurements: &manager::Measurements, executed: bool) -> Report {
    let (known_bytes, unknown_bytes) = if executed {
        (
            rows.iter()
                .filter(|row| matches!(row.status, Status::Done | Status::Failed))
                .filter_map(|row| row.bytes)
                .sum(),
            rows.iter().any(|row| {
                row.status == Status::Failed || row.status == Status::Done && row.bytes.is_none()
            }),
        )
    } else {
        measurements.estimate(&rows.iter().collect::<Vec<_>>())
    };
    Report {
        rows,
        known_bytes,
        unknown_bytes,
        executed,
    }
}

fn row(id: Category, status: Status, stats: Stats, mut paths: Vec<PathBuf>) -> Row {
    paths.extend(stats.paths);
    paths.sort();
    paths.dedup();
    let (label, protected) = id.details();
    Row {
        id,
        label,
        protected,
        status,
        entries: stats.entries,
        bytes: stats.bytes,
        note: stats.note,
        error: stats.error,
        paths,
        targets: stats.targets,
    }
}

fn failed_row(id: Category, error: impl std::fmt::Display) -> Row {
    let mut stats = Stats::new(None, None, "");
    stats.error = Some(error.to_string());
    row(id, Status::Failed, stats, Vec::new())
}

fn run_category(id: Category, options: &Options, execute: bool) -> Row {
    let base = |status, stats| row(id, status, stats, Vec::new());
    if let Some(note) = id.no_store() {
        return base(Status::Unavailable, Stats::empty(note));
    }
    if id == Category::Notifications && !execute {
        let stats = match notification_count() {
            Ok(count) => Stats::new(
                Some(count),
                Some(0),
                "Notification history is held in memory.",
            ),
            Err(_) => {
                return base(
                    Status::Unavailable,
                    Stats::new(
                        None,
                        None,
                        "The running Arch notification daemon does not expose history cleanup.",
                    ),
                );
            }
        };
        return base(
            if stats.entries == Some(0) {
                Status::Empty
            } else {
                Status::Ready
            },
            stats,
        );
    }
    let result = match id {
        Category::Clipboard => clipboard::history(options, execute),
        Category::Emoji => emoji(execute),
        Category::Notifications => notifications(),
        Category::Shell => shell::history(
            options.shell_type.as_deref(),
            options.shell_mode.unwrap_or_default(),
            execute,
        ),
        Category::Cache => cache::cleanup(execute),
        _ => unreachable!(),
    };
    match result {
        Ok(stats) => {
            let has_targets = stats.entries.unwrap_or(0) > 0
                || stats.bytes.unwrap_or(0) > 0
                || (id == Category::Clipboard && options.clear_clipboard)
                || (id == Category::Shell && stats.entries.is_none() && !stats.paths.is_empty());
            let status = if stats.error.is_some() {
                Status::Failed
            } else if !has_targets {
                Status::Empty
            } else if execute {
                Status::Done
            } else {
                Status::Ready
            };
            base(status, stats)
        }
        Err(error) => {
            let mut stats = Stats::new(None, None, "");
            stats.error = Some(error.to_string());
            base(Status::Failed, stats)
        }
    }
}

fn emoji(execute: bool) -> Result<Stats> {
    let _lock = if execute {
        Some(lock("emoji-usage")?)
    } else {
        None
    };
    let path = env_path("XDG_STATE_HOME")
        .unwrap_or(home()?.join(".local/state"))
        .join("rofi-emoji/usage");
    let note = "Only the emoji usage counters and recent ordering are cleared.";
    let Some(mut file) = storage::regular(&path, execute)? else {
        return Ok(Stats::empty(note));
    };
    let content = storage::text(&mut file, 8 * 1024 * 1024)?;
    let mut keys = std::collections::HashSet::new();
    for line in content.lines().filter(|line| !line.is_empty()) {
        let Some((emoji, count)) = line.split_once('\t') else {
            return fail("Unrecognized emoji usage format");
        };
        if emoji.is_empty()
            || emoji.is_ascii()
            || emoji.chars().any(char::is_whitespace)
            || count.parse::<u64>().is_err()
        {
            return fail("Unrecognized emoji usage record");
        }
        keys.insert(emoji);
    }
    let before = storage::allocated(&file.metadata()?);
    let bytes = if execute && !content.is_empty() {
        storage::verify(&file.metadata()?)?;
        file.set_len(0)?;
        before.saturating_sub(storage::allocated(&file.metadata()?))
    } else {
        before
    };
    Ok(Stats::new(Some(keys.len()), Some(bytes), note).at(path))
}

fn notify_call(method: &str) -> Result<usize> {
    use crate::notify::dbus::{CTRL_BUS, CTRL_IFACE, CTRL_PATH};
    let bus = crate::bus::connect(gio::BusType::Session)?;
    let response = bus.call_sync(
        Some(CTRL_BUS),
        CTRL_PATH,
        CTRL_IFACE,
        method,
        None,
        None,
        gio::DBusCallFlags::NO_AUTO_START,
        1500,
        gio::Cancellable::NONE,
    )?;
    Ok(response
        .get::<(u32,)>()
        .ok_or("Invalid notification daemon response")?
        .0 as usize)
}

fn notification_count() -> Result<usize> {
    notify_call("HistoryCleanupCount")
}

fn notifications() -> Result<Stats> {
    match notify_call("ClearHistory") {
        Ok(count) => Ok(Stats::new(
            Some(count),
            Some(0),
            "Cleared the in-memory notification history.",
        )),
        Err(_) => fail("The running Arch notification daemon does not expose history cleanup"),
    }
}

fn execute(
    options: &Options,
    reviewed: &Plans,
    reviewed_rows: &[Row],
    cancelled: &impl Fn() -> bool,
) -> Result<Report> {
    options.validate()?;
    if rustix::process::geteuid().is_root() {
        return fail("Run desktop cleanup as the session user");
    }
    if options.categories.contains(&Category::Shell) && !options.confirm_shell {
        return fail("Shell history requires additional confirmation");
    }
    let _lock = lock("history-cleanup")?;
    if options.categories.iter().any(|id| id.project()) && !options.confirm_projects {
        return fail("Confirm project-wide build and dependency cleanup explicitly");
    }
    let mut rows = Vec::new();
    let mut projects = None;
    let mut claimed = Vec::<PathBuf>::new();
    let mut ids: Vec<_> = categories(options).collect();
    // This also covers any Vite cache inside node_modules.
    ids.sort_by_key(|id| *id != Category::NodeModules);
    for id in ids {
        let result = (|| -> Result<Row> {
            if cancelled() {
                return fail("Cleanup cancelled");
            }
            let Some(previous_row) = reviewed_rows.iter().find(|row| row.id == id) else {
                return fail("Category was not included in review");
            };
            if previous_row.status != Status::Ready {
                return Ok(previous_row.clone());
            }
            if CATEGORIES.contains(&id) {
                let current = run_category(id, options, false);
                if current.paths != previous_row.paths || current.status == Status::Failed {
                    return fail("History or cache targets changed after review");
                }
                return Ok(run_category(id, options, true));
            }
            let Some(previous) = reviewed.get(&id) else {
                return fail("Cleanup target was unavailable at review");
            };
            let Some(mut plan) = manager::discover(id, options, &mut projects, cancelled)? else {
                return fail("Cleanup target is no longer available");
            };
            plan.exclude_covered(&claimed);
            if !plan.same_remaining_scope(previous, &claimed) {
                return fail("Cleanup targets changed since review. Review the selection again.");
            }
            plan.validate_scope(&claimed)?;
            let stats = plan.execute(id, cancelled)?;
            let status = if stats.error.is_some() {
                Status::Failed
            } else if stats.entries == Some(0) {
                Status::Empty
            } else {
                Status::Done
            };
            if id != Category::GoTest {
                claimed.extend(
                    stats
                        .targets
                        .iter()
                        .filter(|target| target.status == Status::Done)
                        .map(|target| target.path.clone()),
                );
            }
            Ok(row(id, status, stats, plan.paths()))
        })();
        rows.push(result.unwrap_or_else(|error| failed_row(id, error)));
    }
    let result = report(rows, &manager::Measurements::default(), true);
    for row in &result.rows {
        if matches!(row.id, Category::Clipboard | Category::Emoji)
            && row.entries.is_some_and(|n| n > 0)
        {
            let kind = if row.id == Category::Clipboard {
                "clipboard"
            } else {
                "emoji"
            };
            let _ = popup_command("spotlightMenus", serde_json::json!(["refresh", kind]));
        }
    }
    Ok(result)
}

fn parse(args: &[String]) -> Result<(Options, bool, bool)> {
    let mut options = Options::default();
    let (mut all, mut dry_run, mut yes) = (false, false, false);
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--all" => all = true,
            "--package-caches" => options.categories.extend(PACKAGE_CACHES),
            "--go-cache" => options.categories.extend([
                Category::GoModules,
                Category::GoTest,
                Category::GoBuild,
                Category::GoFuzz,
            ]),
            "--cargo-cache" | "--rust-cache" => options.categories.push(Category::CargoOld),
            "--bun-cache" => options.categories.push(Category::BunCache),
            "--npm-cache" => options.categories.push(Category::NpmCache),
            "--pnpm-cache" => options.categories.push(Category::PnpmCache),
            "--yarn-cache" => options.categories.push(Category::YarnCache),
            "--node-modules" => options.categories.push(Category::NodeModules),

            "--dry-run" => dry_run = true,
            "--yes" => yes = true,
            "--confirm-shell" => options.confirm_shell = true,
            "--confirm-projects" => options.confirm_projects = true,
            "--root" => options.roots.push(PathBuf::from(
                args.next().ok_or("--root requires a directory path")?,
            )),
            "--clear-clipboard" => options.clear_clipboard = true,
            "--include-pinned" => options.include_pinned = true,
            "--shell-type" => {
                options.shell_type = Some(args.next().ok_or("--shell-type needs a value")?.clone())
            }
            "--shell-mode" => {
                options.shell_mode = Some(match args.next().map(String::as_str) {
                    Some("duplicates") => shell::Mode::Duplicates,
                    Some("all") => shell::Mode::All,
                    _ => return fail("Shell mode must be duplicates or all"),
                })
            }
            flag => options.categories.push(
                CATEGORIES
                    .into_iter()
                    .chain(manager_categories())
                    .find(|c| c.flag() == flag)
                    .ok_or("Unknown cleanup option. Use arch clean --help")?,
            ),
        }
    }
    if all || (options.categories.is_empty() && dry_run) {
        options.categories.extend(CATEGORIES);
        if !all {
            options.categories.extend(manager_categories());
        }
    }
    options.validate()?;
    Ok((options, dry_run, yes))
}

pub fn main(args: &[String]) -> Result<()> {
    let interactive = args.is_empty()
        && io::stdin().is_terminal()
        && io::stdout().is_terminal()
        && io::stderr().is_terminal();
    let mut cached = None;
    let selected;
    let args = if interactive {
        (selected, cached) = menu::select()?;
        if selected.is_empty() {
            return Ok(());
        }
        &selected[..]
    } else if args.is_empty() || args == ["--help"] || args == ["-h"] {
        println!("{HELP}");
        return Ok(());
    } else {
        args
    };

    let (maintenance, other_args): (Vec<_>, Vec<_>) = args
        .iter()
        .cloned()
        .partition(|arg| matches!(arg.as_str(), "--backups" | "--build"));
    let (mut options, dry, yes) = if maintenance.is_empty() {
        parse(args)?
    } else {
        if !interactive
            && other_args
                .iter()
                .any(|arg| !matches!(arg.as_str(), "--dry-run" | "--yes"))
        {
            return fail(
                "Select Arch checkout maintenance separately from other cleanup categories",
            );
        }
        let mut preview = maintenance.clone();
        preview.push("--dry-run".into());
        crate::install::clean_user_artifacts(&preview)?;
        if other_args.iter().any(|arg| arg == "--dry-run") {
            return Ok(());
        }
        if interactive && !other_args.is_empty() {
            parse(&other_args)?
        } else {
            (
                Options::default(),
                false,
                other_args.iter().any(|arg| arg == "--yes"),
            )
        }
    };
    if interactive && options.categories.contains(&Category::Shell) {
        options.shell_mode = Some(shell::Mode::Duplicates);
    }
    let (rows, plans, measurements) = if let Some((mut rows, plans, measurements)) = cached {
        rows.retain(|row| options.categories.contains(&row.id));
        for id in
            categories(&options).filter(|id| CATEGORIES.contains(id) && *id != Category::Cache)
        {
            rows.push(run_category(id, &options, false));
        }
        (rows, plans, measurements)
    } else {
        scan(&options, &|| false)
    };
    let preview = report(rows, &measurements, false);
    if interactive && !options.categories.is_empty() {
        menu::preview(&preview);
    } else if !options.categories.is_empty() {
        print_report(&preview);
    }
    if dry || !preview.ready() {
        if preview.failed() {
            return fail("Some cleanup targets could not be inspected");
        }
        if dry || maintenance.is_empty() {
            return Ok(());
        }
    }
    if yes {
        if options.categories.contains(&Category::Shell) && !options.confirm_shell {
            return fail("Use --confirm-shell with --yes to authorize shell history cleanup");
        }
    } else {
        if !io::stdin().is_terminal() {
            return fail("Use --yes to explicitly authorize cleanup in a non-interactive session");
        }
        if !confirm("Continue with cleanup? Type yes to confirm.")? {
            println!("Cleanup cancelled.");
            return Ok(());
        }
        if options.categories.contains(&Category::Shell) {
            let prompt = match options.shell_mode.unwrap_or_default() {
                shell::Mode::Duplicates => {
                    "Remove duplicate shell commands and keep the newest copies? Open shells can restore old entries. Type yes again."
                }
                shell::Mode::All => {
                    "Clear all saved shell history? Open shells can restore it. Type yes again."
                }
            };
            options.confirm_shell = confirm(prompt)?;
            if !options.confirm_shell {
                println!("Cleanup cancelled.");
                return Ok(());
            }
        }
    }
    if !yes && options.categories.iter().any(|id| id.project()) {
        options.confirm_projects = confirm(
            "Clean generated build output or dependencies across the reviewed projects? Type yes.",
        )?;
        if !options.confirm_projects {
            return Ok(());
        }
    }
    if !maintenance.is_empty() {
        let _lock = lock("history-cleanup")?;
        crate::install::clean_user_artifacts(&maintenance)?;
    }
    if !preview.ready() {
        return Ok(());
    }
    let result = execute(&options, &plans, &preview.rows, &|| false)?;
    print_report(&result);
    if result.failed() {
        fail("Cleanup finished with category errors")
    } else {
        Ok(())
    }
}

fn confirm(prompt: &str) -> Result<bool> {
    eprintln!("{prompt}");
    let mut response = String::new();
    io::stdin().read_line(&mut response)?;
    Ok(response.trim() == "yes")
}

fn print_report(report: &Report) {
    println!(
        "{}",
        if report.executed {
            "Cleanup results"
        } else {
            "Cleanup preview"
        }
    );
    for row in &report.rows {
        let count = row.entries.map_or_else(
            || "entry count unavailable".into(),
            |n| format!("{n} entries"),
        );
        let bytes = row
            .bytes
            .map_or_else(|| "disk space unavailable".into(), |n| format!("{n} bytes"));
        let status = match row.status {
            Status::Ready => "eligible",
            Status::Empty => "empty",
            Status::Unavailable => "unavailable",
            Status::Done => "removed",
            Status::Failed => "error",
        };
        println!("{}  {status}  {count}  {bytes}", row.label);
        if !row.note.is_empty() {
            println!("  {}", row.note);
        }
        if let Some(error) = &row.error {
            println!("  {error}");
        }
        if report.executed {
            for target in &row.targets {
                println!(
                    "  {}  {}{}",
                    target.path.display(),
                    match target.status {
                        Status::Done => "removed",
                        Status::Empty => "skipped",
                        _ => "failed",
                    },
                    target
                        .error
                        .as_ref()
                        .map(|error| format!("  {error}"))
                        .unwrap_or_default()
                );
            }
        } else {
            for path in &row.paths {
                println!("  {}", path.display());
            }
            println!("  Protected: {}", row.protected);
        }
    }
    let description = if report.executed {
        "Total reclaimed"
    } else {
        "Estimated reclaimable"
    };
    let qualifier = if report.unknown_bytes {
        " (known amounts only)"
    } else {
        ""
    };
    println!("{description}: {} bytes{qualifier}", report.known_bytes);
}
