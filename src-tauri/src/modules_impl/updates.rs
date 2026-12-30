//! Updates: pacman + AUR helper + Flatpak, one combined list, one button.
//!
//! Background module. A worker thread checks for pending updates on start
//! and then every `check_interval_mins`, storing the latest [`Report`] and
//! emitting `module:updates:report` to the UI. Checks are read-only:
//! `checkupdates` (pacman-contrib) syncs a *temporary* copy of the sync DB
//! as the user, `<helper> -Qua` only queries the AUR, and
//! `flatpak remote-ls --updates` only reads remote metadata.
//!
//! Upgrades are deliberately *not* run through `pkexec` / `run_privileged`:
//! `pacman -Syu` asks questions (provider choices, conflicts, "Proceed?"),
//! AUR helpers show PKGBUILD diffs and prompt per package, and all of them
//! print output the user needs to see (news, `.pacnew` notices, failures).
//! A non-interactive privileged run would either hang on the first prompt or
//! have to answer everything blindly. So [`updates_run_upgrade`] opens the
//! user's terminal emulator with the upgrade command, where `sudo` prompts
//! for the password and the whole transaction is visible and interruptible.

use crate::modules::{
    which, Category, Module, ModuleCtx, ModuleManifest, Permission, PopoverWidget, Requirement,
};
use crate::system::pkg;
use once_cell::sync::Lazy;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub static MANIFEST: ModuleManifest = ModuleManifest {
    id: "updates",
    name: "Updates",
    description: "One list of pending pacman, AUR and Flatpak updates, with a badge in the tray.",
    category: Category::Maintenance,
    version: "0.1.0",
    background: true,
    requires: &[Requirement::Binary("pacman")],
    permissions: &[
        Permission::Network("refreshing package databases and querying the AUR / Flatpak remotes"),
        // Upgrades run as `sudo pacman -Syu` (or the AUR helper's -Syu) in a
        // visible terminal, not via pkexec; see the module doc comment.
        Permission::Privileged("pacman -Syu (in a terminal, via sudo)"),
    ],
    touches: &[],
    popover: Some(PopoverWidget { tab: Category::Maintenance, component: "updates" }),
    route: "updates",
};

pub const EVENT: &str = "module:updates:report";

// ── Settings ────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub check_interval_mins: u64,
    pub include_aur: bool,
    pub include_flatpak: bool,
    /// Terminal emulator binary for upgrades; empty = auto-detect.
    pub terminal: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self { check_interval_mins: 60, include_aur: true, include_flatpak: true, terminal: String::new() }
    }
}

fn settings() -> Settings {
    crate::modules::state::settings_for::<Settings>(MANIFEST.id)
}

// ── Report ──────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize)]
pub struct Upd {
    pub name: String,
    pub old: String,
    pub new: String,
    /// "pacman" | "aur" | "flatpak"
    pub source: &'static str,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct Report {
    /// Unix seconds when the check finished.
    pub checked_at: u64,
    pub pacman: Vec<Upd>,
    pub aur: Vec<Upd>,
    pub flatpak: Vec<Upd>,
    pub errors: Vec<String>,
}

impl Report {
    pub fn total(&self) -> usize {
        self.pacman.len() + self.aur.len() + self.flatpak.len()
    }
}

fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Parse `name old -> new` lines (checkupdates, paru/yay -Qua, pacman -Qu).
fn parse_arrow_lines(out: &str, source: &'static str) -> Vec<Upd> {
    out.lines()
        .filter_map(|l| {
            let mut it = l.split_whitespace();
            let name = it.next()?;
            let old = it.next()?;
            if it.next()? != "->" {
                return None;
            }
            let new = it.next()?;
            Some(Upd { name: name.into(), old: old.into(), new: new.into(), source })
        })
        .collect()
}

/// Run a command capturing stdout/stderr and the exit code (`run()` in
/// `system` discards the code, which we need for `checkupdates`).
fn capture(cmd: &str, args: &[&str]) -> Result<(Option<i32>, String, String), String> {
    let out = Command::new(cmd).args(args).output().map_err(|e| format!("{cmd}: {e}"))?;
    Ok((
        out.status.code(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).trim().to_string(),
    ))
}

fn check_pacman(report: &mut Report) {
    if which("checkupdates") {
        // checkupdates: 0 = updates listed, 2 = none pending, 1 = error.
        match capture("checkupdates", &[]) {
            Ok((Some(0), out, _)) => report.pacman = parse_arrow_lines(&out, "pacman"),
            Ok((Some(2), _, _)) => {}
            Ok((code, _, err)) => report.errors.push(format!(
                "checkupdates failed (exit {}): {}",
                code.map(|c| c.to_string()).unwrap_or_else(|| "signal".into()),
                if err.is_empty() { "no output" } else { &err }
            )),
            Err(e) => report.errors.push(e),
        }
    } else {
        report.pacman = pkg::pacman_updates()
            .into_iter()
            .map(|(name, old, new)| Upd { name, old, new, source: "pacman" })
            .collect();
        report.errors.push(
            "`checkupdates` (package pacman-contrib) is not installed; the pacman list comes from \
             the sync database as last refreshed and may be stale."
                .into(),
        );
    }
}

fn check_aur(report: &mut Report) {
    let Some(helper) = pkg::aur_helper() else { return };
    match capture(helper, &["-Qua"]) {
        Ok((_, out, err)) => {
            // Helpers exit non-zero when nothing is pending (like pacman -Qu),
            // so trust stdout and only surface stderr when there is no list.
            report.aur = parse_arrow_lines(&out, "aur");
            if report.aur.is_empty() && !err.is_empty() && out.trim().is_empty() {
                report.errors.push(format!("{helper} -Qua: {err}"));
            }
        }
        Err(e) => report.errors.push(e),
    }
}

fn check_flatpak(report: &mut Report) {
    if !which("flatpak") {
        return;
    }
    // remote-ls lists the same ref once per branch/arch; keep one row per id+version.
    let mut seen = std::collections::HashSet::new();
    report.flatpak = pkg::flatpak_updates()
        .into_iter()
        .filter(|(id, ver)| seen.insert(format!("{id}\0{ver}")))
        .map(|(name, new)| Upd { name, old: String::new(), new, source: "flatpak" })
        .collect();
}

/// Run every enabled check. Read-only; may take a few seconds on the network.
pub fn check(settings: &Settings) -> Report {
    let mut report = Report::default();
    check_pacman(&mut report);
    if settings.include_aur {
        check_aur(&mut report);
    }
    if settings.include_flatpak {
        check_flatpak(&mut report);
    }
    report.checked_at = now_secs();
    report
}

// ── Module ──────────────────────────────────────────────────────────────

/// Latest report, shared by the worker thread, the commands and the popover.
static LATEST: Lazy<Mutex<Option<Report>>> = Lazy::new(|| Mutex::new(None));
/// Event sink captured on `start`, so `updates_check_now` can broadcast too.
static CTX: Lazy<Mutex<Option<ModuleCtx>>> = Lazy::new(|| Mutex::new(None));

fn publish(report: Report) {
    let payload = serde_json::to_value(&report).unwrap_or(Value::Null);
    *LATEST.lock().unwrap() = Some(report);
    if let Some(ctx) = CTX.lock().unwrap().as_ref() {
        (ctx.emit)(EVENT, payload);
    }
}

struct Worker {
    stop: Arc<AtomicBool>,
    handle: JoinHandle<()>,
}

#[derive(Default)]
pub struct Updates {
    worker: Mutex<Option<Worker>>,
}

impl Module for Updates {
    fn manifest(&self) -> &'static ModuleManifest {
        &MANIFEST
    }

    fn start(&self, ctx: &ModuleCtx) -> Result<(), String> {
        self.stop();
        *CTX.lock().unwrap() = Some(ctx.clone());
        let settings = settings();
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let handle = std::thread::Builder::new()
            .name("prism-updates".into())
            .spawn(move || {
                let interval = Duration::from_secs(settings.check_interval_mins.max(1) * 60);
                loop {
                    let report = check(&settings);
                    // A check can take seconds; if we were stopped meanwhile
                    // (settings change, disable) this result belongs to a
                    // stale configuration and must not be published.
                    if flag.load(Ordering::Relaxed) {
                        return;
                    }
                    publish(report);
                    let mut slept = Duration::ZERO;
                    while slept < interval {
                        if flag.load(Ordering::Relaxed) {
                            return;
                        }
                        std::thread::sleep(Duration::from_secs(1));
                        slept += Duration::from_secs(1);
                    }
                }
            })
            .map_err(|e| format!("spawn updates worker: {e}"))?;
        *self.worker.lock().unwrap() = Some(Worker { stop, handle });
        Ok(())
    }

    fn stop(&self) {
        if let Some(w) = self.worker.lock().unwrap().take() {
            w.stop.store(true, Ordering::Relaxed);
            // Join only if the thread is already done: it may be in the middle
            // of a network check and the host calls stop() from a UI command
            // (settings save), which must not block for that long. A running
            // thread sees the flag after its check and exits on its own.
            if w.handle.is_finished() {
                let _ = w.handle.join();
            }
        }
    }

    fn popover_state(&self) -> Value {
        match LATEST.lock().unwrap().as_ref() {
            Some(r) => json!({
                "total": r.total(),
                "pacman": r.pacman.len(),
                "aur": r.aur.len(),
                "flatpak": r.flatpak.len(),
                "checked_at": r.checked_at,
                "top": r.pacman.iter().chain(&r.aur).chain(&r.flatpak).take(5).map(|u| u.name.clone()).collect::<Vec<_>>(),
                "errors": r.errors,
            }),
            None => json!({
                "total": 0, "pacman": 0, "aur": 0, "flatpak": 0,
                "checked_at": Value::Null, "top": [], "errors": [],
            }),
        }
    }
}

// ── Upgrades in a terminal ──────────────────────────────────────────────

const TERMINALS: &[&str] = &["konsole", "kitty", "wezterm", "alacritty", "foot", "xterm"];

fn pick_terminal(settings: &Settings) -> Result<String, String> {
    let t = settings.terminal.trim();
    if !t.is_empty() {
        if which(t) || std::path::Path::new(t).is_file() {
            return Ok(t.to_string());
        }
        return Err(format!("terminal `{t}` from settings is not on PATH"));
    }
    TERMINALS
        .iter()
        .find(|t| which(t))
        .map(|t| t.to_string())
        .ok_or_else(|| format!("no terminal emulator found (looked for {})", TERMINALS.join(", ")))
}

/// Shell command line for an upgrade target.
fn upgrade_command(what: &str, settings: &Settings) -> Result<String, String> {
    let helper = pkg::aur_helper().filter(|_| settings.include_aur);
    let has_flatpak = settings.include_flatpak && which("flatpak");
    let parts: Vec<String> = match what {
        "pacman" => vec!["sudo pacman -Syu".into()],
        "aur" => vec![format!("{} -Sua", helper.ok_or("no AUR helper (paru/yay/pikaur/trizen) found")?)],
        "flatpak" => {
            if !which("flatpak") {
                return Err("flatpak is not installed".into());
            }
            vec!["flatpak update".into()]
        }
        "all" => {
            let mut v = vec![match helper {
                // The helper wraps pacman: one -Syu does repos + AUR.
                Some(h) => format!("{h} -Syu"),
                None => "sudo pacman -Syu".into(),
            }];
            if has_flatpak {
                v.push("flatpak update".into());
            }
            v
        }
        other => return Err(format!("unknown upgrade target `{other}`")),
    };
    Ok(format!("{}; echo; read -p 'Press Enter to close'", parts.join(" && ")))
}

/// Terminal argv prefix before `sh -c <cmd>`.
fn terminal_args(term: &str) -> Vec<&'static str> {
    let base = std::path::Path::new(term).file_name().and_then(|n| n.to_str()).unwrap_or(term);
    match base {
        "konsole" | "alacritty" | "xterm" => vec!["-e"],
        "wezterm" => vec!["start", "--"],
        // kitty and foot take the command directly after their options.
        "kitty" | "foot" => vec![],
        // Unknown terminal from settings: `-e` is the de-facto convention.
        _ => vec!["-e"],
    }
}

fn spawn_in_terminal(term: &str, cmd: &str) -> Result<(), String> {
    let mut args: Vec<&str> = terminal_args(term);
    args.extend(["sh", "-c", cmd]);
    let mut child = Command::new(term)
        .args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("{term}: {e}"))?;
    // Reap the terminal when it closes so it never lingers as a zombie.
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

/// Run `cmd` (a shell line) in the user's terminal; shared with the Apps
/// feature so package installs are equally visible and interruptible.
pub fn open_in_terminal(cmd: &str) -> Result<(), String> {
    let term = pick_terminal(&settings())?;
    spawn_in_terminal(&term, cmd)
}

// ── Tauri commands ──────────────────────────────────────────────────────

/// Latest stored report, if a check has completed since start.
#[tauri::command]
pub fn updates_report() -> Option<Report> {
    LATEST.lock().unwrap().clone()
}

/// Run a check right now (synchronously, off the main thread), store and
/// broadcast the result.
#[tauri::command(async)]
pub fn updates_check_now() -> Result<Report, String> {
    let report = check(&settings());
    publish(report.clone());
    Ok(report)
}

/// Open a terminal running the upgrade for `what` ∈ all | pacman | aur |
/// flatpak. See the module doc comment for why this is a visible terminal
/// rather than pkexec.
#[tauri::command]
pub fn updates_run_upgrade(what: String) -> Result<(), String> {
    let settings = settings();
    let term = pick_terminal(&settings)?;
    let cmd = upgrade_command(&what, &settings)?;
    spawn_in_terminal(&term, &cmd)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_arrow_lines() {
        let out = "blipnet 1.2.0-1 -> 1.2.6-1\n:: warning\nfoo 1 -> 2\n";
        let v = parse_arrow_lines(out, "aur");
        assert_eq!(v.len(), 2);
        assert_eq!(v[0].name, "blipnet");
        assert_eq!(v[0].old, "1.2.0-1");
        assert_eq!(v[0].new, "1.2.6-1");
        assert_eq!(v[1].name, "foo");
    }

    #[test]
    fn upgrade_commands() {
        let s = Settings::default();
        assert!(upgrade_command("pacman", &s).unwrap().starts_with("sudo pacman -Syu; echo; read"));
        assert!(upgrade_command("bogus", &s).is_err());
    }
}
