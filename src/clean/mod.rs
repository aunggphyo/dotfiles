mod cache;
mod clipboard;
mod dependency_dirs;
mod package_caches;
mod shell;
mod storage;

use crate::common::{Result, fail, home};
use crate::workflows::runtime::{config, env_path, lock, popup_command};
use gio::glib::variant::ToVariant;
use serde::{Deserialize, Serialize};
use std::{
    env,
    io::{self, BufRead, IsTerminal, Write},
    path::PathBuf,
    process::{Command, Stdio},
};

const HELP: &str = "Usage: arch clean [CATEGORIES] [OPTIONS]

With no arguments, open Cleanup Manager.
Categories: --clipboard --emoji --launcher --search --notifications
            --wallpaper --ssh --shell --cache --all
Maintenance (explicit CLI scopes):
  --backups          Delete Arch-generated user backups
  --build            Run cargo clean in the Arch checkout
  --package-caches   Clean Go, Cargo, Bun, npm, pnpm, and Yarn caches
  --go-cache --cargo-cache (alias --rust-cache) --bun-cache
  --npm-cache --pnpm-cache --yarn-cache
  --node-modules     Remove project node_modules under your home directory
  --root PATH        With --node-modules, replace home with this scan root (repeatable)
Options:
  --dry-run          Scan and report without modifying anything
  --yes              Confirm selected cleanup in a non-interactive session
  --confirm-shell    Additionally confirm shell history with --yes
  --shell-type NAME  Select zsh, bash, or fish instead of the login shell
  --shell-mode MODE  Select duplicates or all (CLI default: all)
  --clear-clipboard  Also clear active clipboard and primary selection
  --include-pinned   Include pins if the backend has them (Cliphist has none)
  --help             Show this help

A dry run without categories scans desktop categories. Shell cleanup only affects the selected shell's history file.
Select maintenance scopes separately from history and cache categories. --all selects desktop categories only.";

#[derive(Debug, Copy, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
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

impl Category {
    fn details(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::Clipboard => (
                "Clipboard history",
                "clipboard",
                "Pinned records in other tools and unrelated clipboard stores",
            ),
            Self::Emoji => (
                "Emoji history",
                "smile",
                "Emoji artwork, Unicode data, and favorites outside usage history",
            ),
            Self::Launcher => (
                "Application history",
                "list-video",
                "Desktop entries, installed apps, and pinned favorites",
            ),
            Self::Search => (
                "Search history",
                "search",
                "Search providers and browser or external application history",
            ),
            Self::Notifications => (
                "Notification history",
                "bell",
                "Do Not Disturb, notification settings, and transient OSDs",
            ),
            Self::Wallpaper => (
                "Wallpaper history",
                "image",
                "Wallpaper files, current wallpaper, effects, and monitor settings",
            ),
            Self::Ssh => (
                "SSH history",
                "terminal",
                "Saved hosts, credentials, keys, known hosts, and the encrypted vault",
            ),
            Self::Shell => (
                "Shell history",
                "clock",
                "Shell startup files, aliases, plugins, and other shells' history",
            ),
            Self::Cache => (
                "Cache",
                "server",
                "Other caches, active wallpaper, icons, fonts, and application data",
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

#[derive(Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Options {
    categories: Vec<Category>,
    clear_clipboard: bool,
    include_pinned: bool,
    confirm_shell: bool,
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
}

impl Stats {
    fn new(entries: Option<usize>, bytes: Option<u64>, note: impl Into<String>) -> Self {
        Self {
            entries,
            bytes,
            note: note.into(),
            error: None,
        }
    }
    fn empty(note: impl Into<String>) -> Self {
        Self::new(Some(0), Some(0), note)
    }
}

#[derive(Serialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
enum Status {
    Ready,
    Empty,
    Unavailable,
    Done,
    Failed,
}

#[derive(Serialize)]
struct Row {
    id: Category,
    label: &'static str,
    icon: &'static str,
    protected: &'static str,
    status: Status,
    entries: Option<usize>,
    bytes: Option<u64>,
    note: String,
    error: Option<String>,
}

#[derive(Serialize)]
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

fn report(options: &Options, execute: bool) -> Report {
    let rows: Vec<_> = CATEGORIES
        .into_iter()
        .filter(|c| options.categories.contains(c))
        .map(|category| run_category(category, options, execute))
        .collect();
    let known_bytes = rows.iter().filter_map(|row| row.bytes).sum();
    let unknown_bytes = rows.iter().any(|row| {
        row.bytes.is_none() && !matches!(row.status, Status::Unavailable | Status::Empty)
    });
    Report {
        rows,
        known_bytes,
        unknown_bytes,
        executed: execute,
    }
}

fn run_category(id: Category, options: &Options, execute: bool) -> Row {
    let (label, icon, protected) = id.details();
    let base = |status, stats: Stats| Row {
        id,
        label,
        icon,
        protected,
        status,
        entries: stats.entries,
        bytes: stats.bytes,
        note: stats.note,
        error: stats.error,
    };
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
                || (id == Category::Clipboard && options.clear_clipboard);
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
    Ok(Stats::new(Some(keys.len()), Some(bytes), note))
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

fn execute(options: &Options) -> Result<Report> {
    options.validate()?;
    if rustix::process::geteuid().is_root() {
        return fail("Run desktop cleanup as the session user");
    }
    if options.categories.contains(&Category::Shell) && !options.confirm_shell {
        return fail("Shell history requires additional confirmation");
    }
    let _lock = lock("history-cleanup")?;
    let result = report(options, true);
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
    let (title, body) = if result.failed() {
        (
            "Cleanup finished with errors",
            "Review Cleanup Manager or the CLI output for details.",
        )
    } else if result.rows.iter().any(|row| row.status == Status::Done) {
        (
            "Cleanup complete",
            "Selected Arch history and cache cleanup finished.",
        )
    } else {
        (
            "Cleanup finished",
            "No removable entries were found in the selected categories.",
        )
    };
    if !crate::notify::client::notify(
        title,
        body,
        "",
        std::collections::HashMap::from([("transient", true.to_variant())]),
    ) {
        let _ = Command::new("notify-send")
            .args(["--transient", "-a", "Arch", title, body])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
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
            "--dry-run" => dry_run = true,
            "--yes" => yes = true,
            "--confirm-shell" => options.confirm_shell = true,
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
                    .find(|c| c.flag() == flag)
                    .ok_or("Unknown cleanup option. Use arch clean --help")?,
            ),
        }
    }
    if all || (options.categories.is_empty() && dry_run) {
        options.categories = CATEGORIES.to_vec();
    }
    options.validate()?;
    Ok((options, dry_run, yes))
}

pub fn main(args: &[String]) -> Result<()> {
    if args == ["--help"] || args == ["-h"] {
        println!("{HELP}");
        return Ok(());
    }
    if args.is_empty() {
        return open();
    }
    if args.iter().any(|arg| {
        matches!(
            arg.as_str(),
            "--backups" | "--build" | "--package-caches" | "--node-modules"
        ) || package_caches::Cache::from_flag(arg).is_some()
    }) {
        return maintenance(args);
    }
    let (mut options, dry, yes) = parse(args)?;
    let preview = report(&options, false);
    print_report(&preview);
    if dry {
        return if preview.failed() {
            fail("Some cleanup targets could not be inspected")
        } else {
            Ok(())
        };
    }
    if !preview.ready() {
        return if preview.failed() {
            fail("Some cleanup targets could not be inspected")
        } else {
            Ok(())
        };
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
    let result = execute(&options)?;
    print_report(&result);
    if result.failed() {
        fail("Cleanup finished with category errors")
    } else {
        Ok(())
    }
}

fn maintenance(args: &[String]) -> Result<()> {
    let mut scopes = Vec::new();
    let mut explicit_caches = Vec::new();
    let mut all_caches = false;
    let mut node_modules = false;
    let mut roots = Vec::new();
    let mut dry_run = false;
    let mut yes = false;
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--backups" | "--build" => scopes.push(arg.clone()),
            "--package-caches" => all_caches = true,
            "--node-modules" => node_modules = true,
            "--root" => {
                let root = args.next().filter(|value| !value.starts_with("--"))
                    .ok_or("--root requires a directory path")?;
                roots.push(PathBuf::from(root));
            }
            "--dry-run" => dry_run = true,
            "--yes" => yes = true,
            flag => explicit_caches.push(package_caches::Cache::from_flag(flag).ok_or_else(|| {
                format!("Unknown maintenance option {flag:?}. Select desktop categories in a separate invocation.")
            })?),
        }
    }
    if !node_modules && !roots.is_empty() {
        return fail("--root requires --node-modules");
    }
    if !dry_run && rustix::process::geteuid().is_root() {
        return fail("Run Arch maintenance as your normal user");
    }
    let mut failed = false;
    let mut arch_ready = false;
    if !scopes.is_empty() {
        let mut preview = scopes.clone();
        preview.push("--dry-run".into());
        match crate::install::clean_user_artifacts(&preview) {
            Ok(()) => arch_ready = true,
            Err(error) => {
                eprintln!("Could not preview Arch maintenance: {error}");
                failed = true;
            }
        }
    }
    let mut actions = Vec::new();
    for cache in package_caches::ALL {
        let explicit = explicit_caches.contains(&cache);
        if all_caches || explicit {
            match cache.preview(explicit) {
                Ok(action) => actions.extend(action),
                Err(error) => {
                    eprintln!("{error}");
                    failed = true;
                }
            }
        }
    }
    let mut modules = None;
    if node_modules {
        match dependency_dirs::NodeModules::preview(roots) {
            Ok(plan) => {
                failed |= plan.had_errors();
                modules = Some(plan);
            }
            Err(error) => {
                eprintln!("Could not preview node_modules cleanup: {error}");
                failed = true;
            }
        }
    }
    if dry_run {
        return if failed {
            fail("Some maintenance targets could not be inspected")
        } else {
            Ok(())
        };
    }
    if !arch_ready && actions.is_empty() && modules.is_none() {
        return if failed {
            fail("No maintenance targets could be inspected")
        } else {
            Ok(())
        };
    }
    if !yes {
        if !io::stdin().is_terminal() {
            return fail("Use --yes to explicitly authorize cleanup in a non-interactive session");
        }
        if !confirm("Run the maintenance shown above? Type yes to confirm.")? {
            println!("Cleanup cancelled.");
            return Ok(());
        }
    }
    let _lock = lock("history-cleanup")?;
    if arch_ready && let Err(error) = crate::install::clean_user_artifacts(&scopes) {
        eprintln!("Arch maintenance failed: {error}");
        failed = true;
    }
    if let Some(plan) = modules {
        failed |= plan.execute();
    }
    for action in actions {
        failed |= action.execute();
    }
    if failed {
        return fail("Maintenance finished with errors");
    }
    Ok(())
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
        if !report.executed {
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

fn open() -> Result<()> {
    let _lock = lock("cleanup-popup")?;
    if popup_command("cleanup", serde_json::json!([]))?.is_some() {
        return Ok(());
    }
    let shell = config()?.join("quickshell/spotlight_menus/Cleanup.qml");
    if !shell.is_file() {
        return fail("Cleanup Manager QML is missing. Deploy the Arch configuration");
    }
    let status = Command::new("qs")
        .args(["-d", "-n", "-p"])
        .arg(shell)
        .env("ARCH_CLEAN_EXECUTABLE", env::current_exe()?)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?;
    if status.success() {
        Ok(())
    } else {
        fail("Quickshell could not open Cleanup Manager")
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    action: String,
    options: Options,
    #[serde(default)]
    confirmed: bool,
    #[serde(default)]
    request_id: u64,
}

pub fn serve() -> Result<()> {
    let mut output = io::stdout().lock();
    let mut reviewed = None;
    for line in io::stdin().lock().lines() {
        let line = line?;
        let mut request_id = 0;
        let response = (|| -> Result<Report> {
            let request: Request = serde_json::from_str(&line)?;
            request_id = request.request_id;
            request.options.validate()?;
            match request.action.as_str() {
                "preview" => {
                    let result = report(&request.options, false);
                    reviewed = result.ready().then_some(request.options);
                    Ok(result)
                }
                "execute" => {
                    let mut scope = request.options.clone();
                    scope.confirm_shell = false;
                    if !request.confirmed || reviewed.take().as_ref() != Some(&scope) {
                        return fail("Confirm the same cleanup scope shown in the preview");
                    }
                    execute(&request.options)
                }
                _ => fail("Invalid cleanup request"),
            }
        })();
        let mut message = match response {
            Ok(report) => serde_json::to_value(report)?,
            Err(error) => serde_json::json!({"error":error.to_string()}),
        };
        message["request_id"] = request_id.into();
        serde_json::to_writer(&mut output, &message)?;
        writeln!(output)?;
        output.flush()?;
    }
    Ok(())
}
