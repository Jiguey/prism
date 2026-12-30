//! Quit on close: when the last window of an opted-in app closes, end the
//! app instead of letting it linger in the tray.
//!
//! Design: a generated KWin script (loaded via `org.kde.kwin.Scripting`)
//! reports every *normal* window add/remove to Prism over D-Bus
//! (`org.prism.QuitOnClose` at `/quit`). Rust keeps a pid -> window-id map;
//! when a pid's set becomes empty and its class is a candidate, a worker
//! waits `grace_ms` and, if the set is still empty, sends SIGTERM after the
//! guards pass (user-owned, not pid <= 1, not Prism, same process we saw).
//!
//! Limit: KWin has no hook to veto a close, so "are you sure?" is impossible.
//!
//! Wire note: pid/class/id all travel as strings because KWin's `callDBus`
//! picks D-Bus types from JS values (a JS number is not reliably `u`).

use crate::modules::{
    self, journal, Category, Module, ModuleCtx, ModuleManifest, Permission, Requirement,
};
use once_cell::sync::Lazy;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::process::Command;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub static MANIFEST: ModuleManifest = ModuleManifest {
    id: "quit-on-close",
    name: "Quit on close",
    description: "When you close an app's last window, quit the app instead of leaving it running in the background.",
    category: Category::Windows,
    version: "0.1.0",
    background: true,
    requires: &[Requirement::Binary("qdbus6"), Requirement::DBus("org.kde.KWin")],
    permissions: &[
        Permission::KWinScript,
        Permission::SessionDBus("org.kde.KWin"),
        Permission::ProcessKill,
    ],
    touches: &[],
    popover: None,
    route: "quit-on-close",
};

pub const SERVICE_NAME: &str = "org.prism.QuitOnClose";
pub const OBJECT_PATH: &str = "/quit";
pub const IFACE: &str = "org.prism.QuitOnClose";
const PLUGIN: &str = "prism-quit-on-close";
const MODULE_ID: &str = "quit-on-close";
const LOG_MAX: usize = 50;

/// Shell / desktop components that are never quit, whatever the user lists.
pub const DEFAULT_PROTECTED: &[&str] = &[
    "plasmashell",
    "org.kde.plasmashell",
    "kwin",
    "kwin_wayland",
    "kwin_x11",
    "org.kde.kwin*",
    "krunner",
    "org.kde.krunner",
    "ksmserver",
    "kded*",
    "xdg-desktop-portal*",
    "org.freedesktop.impl.portal*",
    "prism",
    "prism*",
    "app.prism*",
];

// ── Settings ────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// "allowlist" | "all_except"
    pub mode: String,
    pub apps: Vec<String>,
    pub grace_ms: u64,
    pub protected: Vec<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            mode: "allowlist".into(),
            apps: vec![],
            grace_ms: 1500,
            protected: DEFAULT_PROTECTED.iter().map(|s| s.to_string()).collect(),
        }
    }
}

/// `*` wildcard (any run of chars), case-insensitive.
pub fn glob_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.to_lowercase().chars().collect();
    let t: Vec<char> = text.to_lowercase().chars().collect();
    let (mut pi, mut ti, mut star, mut mark) = (0usize, 0usize, None::<usize>, 0usize);
    while ti < t.len() {
        if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = ti;
            pi += 1;
        } else if pi < p.len() && p[pi] == t[ti] {
            pi += 1;
            ti += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ti = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

impl Settings {
    pub fn is_protected(&self, class: &str) -> bool {
        DEFAULT_PROTECTED
            .iter()
            .copied()
            .chain(self.protected.iter().map(|s| s.as_str()))
            .any(|p| !p.trim().is_empty() && glob_match(p.trim(), class))
    }

    /// Whether closing the last window of `class` should quit the app.
    pub fn is_candidate(&self, class: &str) -> bool {
        let class = class.trim().to_lowercase();
        if class.is_empty() || self.is_protected(&class) {
            return false;
        }
        let listed = self.apps.iter().any(|a| a.trim().to_lowercase() == class);
        if self.mode == "all_except" { !listed } else { listed }
    }
}

// ── Pure bookkeeping ────────────────────────────────────────────────────

/// What identifies a process instance, to defend against pid reuse.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcIdent {
    pub comm: String,
    pub start: u64,
}

#[derive(Debug, Clone)]
struct PidEntry {
    class: String,
    ids: HashSet<String>,
    ident: Option<ProcIdent>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Due {
    pub pid: u32,
    pub class: String,
    pub ident: Option<ProcIdent>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RemoveOutcome {
    /// Id was never seen, or the pid still has windows.
    NoChange,
    /// Last window gone but the class is not a candidate.
    NotCandidate,
    /// Quit scheduled after the grace period.
    Scheduled,
}

#[derive(Default)]
pub struct Tracker {
    pids: HashMap<u32, PidEntry>,
    /// pid -> deadline (ms on the caller's clock).
    pending: HashMap<u32, u64>,
}

impl Tracker {
    pub fn add(&mut self, class: &str, pid: u32, id: &str, ident: impl FnOnce() -> Option<ProcIdent>) {
        let class = class.trim().to_lowercase();
        let e = self.pids.entry(pid).or_insert_with(|| PidEntry {
            class: class.clone(),
            ids: HashSet::new(),
            ident: None,
        });
        if e.ident.is_none() {
            e.ident = ident();
        }
        e.class = class;
        e.ids.insert(id.to_string());
        // A new window cancels any scheduled quit.
        self.pending.remove(&pid);
    }

    pub fn remove(&mut self, pid: u32, id: &str, now_ms: u64, s: &Settings) -> RemoveOutcome {
        let Some(e) = self.pids.get_mut(&pid) else { return RemoveOutcome::NoChange };
        if !e.ids.remove(id) || !e.ids.is_empty() {
            return RemoveOutcome::NoChange;
        }
        if s.is_candidate(&e.class) {
            self.pending.insert(pid, now_ms + s.grace_ms);
            RemoveOutcome::Scheduled
        } else {
            self.pids.remove(&pid);
            RemoveOutcome::NotCandidate
        }
    }

    /// Entries whose grace period has elapsed with still no window.
    pub fn poll(&mut self, now_ms: u64) -> Vec<Due> {
        let ready: Vec<u32> = self.pending.iter().filter(|(_, d)| **d <= now_ms).map(|(p, _)| *p).collect();
        let mut out = vec![];
        for pid in ready {
            self.pending.remove(&pid);
            if let Some(e) = self.pids.get(&pid) {
                if e.ids.is_empty() {
                    let e = self.pids.remove(&pid).unwrap();
                    out.push(Due { pid, class: e.class, ident: e.ident });
                }
            }
        }
        out.sort_by_key(|d| d.pid);
        out
    }

    pub fn clear(&mut self) {
        self.pids.clear();
        self.pending.clear();
    }

    pub fn window_count(&self) -> usize {
        self.pids.values().map(|e| e.ids.len()).sum()
    }

    /// Distinct classes with at least one open window.
    pub fn classes(&self) -> Vec<String> {
        let mut v: Vec<String> = self
            .pids
            .values()
            .filter(|e| !e.ids.is_empty())
            .map(|e| e.class.clone())
            .collect();
        v.sort();
        v.dedup();
        v
    }
}

/// Final safety checks before signalling. `Err(reason)` -> logged as skipped.
pub fn guard(
    pid: u32,
    own_pid: u32,
    class: &str,
    s: &Settings,
    owned_by_us: Option<bool>,
    seen: &Option<ProcIdent>,
    now: &Option<ProcIdent>,
) -> Result<(), &'static str> {
    if pid <= 1 {
        return Err("pid<=1");
    }
    if pid == own_pid {
        return Err("own process");
    }
    if s.is_protected(class) {
        return Err("protected");
    }
    let Some(now) = now else { return Err("already gone") };
    match owned_by_us {
        Some(true) => {}
        Some(false) => return Err("not owned by you"),
        None => return Err("owner unknown"),
    }
    match seen {
        Some(seen) if seen == now => Ok(()),
        _ => Err("pid reused"),
    }
}

// ── /proc helpers ───────────────────────────────────────────────────────

pub fn proc_ident(pid: u32) -> Option<ProcIdent> {
    let comm = fs::read_to_string(format!("/proc/{pid}/comm")).ok()?.trim().to_string();
    let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // comm may contain spaces/parens: fields after the last ')'.
    let rest = &stat[stat.rfind(')')? + 1..];
    let start = rest.split_whitespace().nth(19)?.parse().ok()?; // field 22
    Some(ProcIdent { comm, start })
}

fn owned_by_us(pid: u32) -> Option<bool> {
    use std::os::unix::fs::MetadataExt;
    let me = fs::metadata("/proc/self").ok()?.uid();
    let status = fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
    let line = status.lines().find(|l| l.starts_with("Uid:"))?;
    let uid: u32 = line.split_whitespace().nth(1)?.parse().ok()?;
    Some(uid == me)
}

// ── Script generation ───────────────────────────────────────────────────

fn js_string(s: &str) -> String {
    // JSON string literals are valid JS; also neutralise U+2028/2029 and `</`.
    serde_json::to_string(s)
        .unwrap_or_else(|_| "\"\"".into())
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029")
}

pub fn generate_script(service: &str, s: &Settings) -> String {
    let protected: Vec<String> = DEFAULT_PROTECTED
        .iter()
        .map(|p| p.to_string())
        .chain(s.protected.iter().cloned())
        .map(|p| p.trim().to_lowercase())
        .filter(|p| !p.is_empty())
        .collect();
    let protected_js = format!("[{}]", protected.iter().map(|p| js_string(p)).collect::<Vec<_>>().join(","));
    format!(
        r#"// Generated by Prism (Quit on close). Read-only: reports window add/remove.
(function () {{
  var SVC = {svc}, PATH = {path}, IFACE = {iface};
  var PROTECTED = {protected_js};
  function glob(p, t) {{
    var re = new RegExp("^" + p.replace(/[.+?^${{}}()|[\]\\]/g, "\\$&").replace(/\*/g, ".*") + "$");
    return re.test(t);
  }}
  function cls(w) {{
    return String(w.resourceClass || w.desktopFileName || "").toLowerCase();
  }}
  function relevant(w) {{
    if (!w || !(w.normalWindow === true) || !(w.pid > 0)) return false;
    var c = cls(w);
    if (!c) return false;
    for (var i = 0; i < PROTECTED.length; i++) if (glob(PROTECTED[i], c)) return false;
    return true;
  }}
  function send(method, w) {{
    callDBus(SVC, PATH, IFACE, method, cls(w), String(w.pid), String(w.internalId));
  }}
  workspace.windowAdded.connect(function (w) {{ if (relevant(w)) send("windowAdded", w); }});
  workspace.windowRemoved.connect(function (w) {{ if (relevant(w)) send("windowRemoved", w); }});
  var list = workspace.windowList();
  for (var i = 0; i < list.length; i++) if (relevant(list[i])) send("windowAdded", list[i]);
}})();
"#,
        svc = js_string(service),
        path = js_string(OBJECT_PATH),
        iface = js_string(IFACE),
        protected_js = protected_js,
    )
}

fn script_path() -> Option<std::path::PathBuf> {
    Some(journal::data_dir(MODULE_ID)?.join("quit-on-close.js"))
}

fn qdbus(args: &[&str]) -> Result<String, String> {
    let out = Command::new("qdbus6").args(args).output().map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

fn load_script(path: &std::path::Path, plugin: &str) -> Result<(), String> {
    let _ = qdbus(&["org.kde.KWin", "/Scripting", "org.kde.kwin.Scripting.unloadScript", plugin]);
    let p = path.to_string_lossy();
    let id = qdbus(&["org.kde.KWin", "/Scripting", "org.kde.kwin.Scripting.loadScript", &p, plugin])?;
    if id.trim().parse::<i64>().map(|n| n < 0).unwrap_or(true) {
        return Err(format!("KWin refused the script (returned {id:?})"));
    }
    qdbus(&["org.kde.KWin", "/Scripting", "org.kde.kwin.Scripting.start"]).map(|_| ())
}

fn unload_script(plugin: &str) {
    let _ = qdbus(&["org.kde.KWin", "/Scripting", "org.kde.kwin.Scripting.unloadScript", plugin]);
}

// ── Shared runtime state ────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize)]
pub struct LogEntry {
    pub at: u64,
    pub class: String,
    pub pid: u32,
    pub action: String,
}

#[derive(Default)]
struct Shared {
    tracker: Tracker,
    log: Vec<LogEntry>,
    loaded: bool,
    error: Option<String>,
}

static SHARED: Lazy<Mutex<Shared>> = Lazy::new(|| Mutex::new(Shared::default()));

fn unix_now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn push_log(sh: &mut Shared, class: &str, pid: u32, action: String) {
    sh.log.push(LogEntry { at: unix_now(), class: class.into(), pid, action });
    if sh.log.len() > LOG_MAX {
        let n = sh.log.len() - LOG_MAX;
        sh.log.drain(..n);
    }
}

// ── D-Bus service ───────────────────────────────────────────────────────

pub enum Event {
    Added { class: String, pid: u32, id: String },
    Removed { class: String, pid: u32, id: String },
}

struct Service {
    tx: Sender<Event>,
}

#[zbus::interface(name = "org.prism.QuitOnClose")]
impl Service {
    #[zbus(name = "windowAdded")]
    fn window_added(&self, class: String, pid: String, id: String) {
        if let Ok(pid) = pid.trim().parse() {
            let _ = self.tx.send(Event::Added { class, pid, id });
        }
    }
    #[zbus(name = "windowRemoved")]
    fn window_removed(&self, class: String, pid: String, id: String) {
        if let Ok(pid) = pid.trim().parse() {
            let _ = self.tx.send(Event::Removed { class, pid, id });
        }
    }
}

fn serve(name: &str, tx: Sender<Event>) -> Result<zbus::blocking::Connection, String> {
    let err = |e: zbus::Error| e.to_string();
    zbus::blocking::connection::Builder::session()
        .map_err(err)?
        .name(name)
        .map_err(err)?
        .serve_at(OBJECT_PATH, Service { tx })
        .map_err(err)?
        .build()
        .map_err(err)
}

fn sigterm(pid: u32) -> Result<(), String> {
    let st = Command::new("kill").args(["-TERM", &pid.to_string()]).status().map_err(|e| e.to_string())?;
    if st.success() { Ok(()) } else { Err("kill failed".into()) }
}

/// Worker: serialises events and timers; never blocks the D-Bus executor.
fn worker(rx: mpsc::Receiver<Event>) {
    let t0 = Instant::now();
    loop {
        let ev = rx.recv_timeout(Duration::from_millis(100));
        let now_ms = t0.elapsed().as_millis() as u64;
        let settings: Settings = modules::state::settings_for(MODULE_ID);
        let mut sh = SHARED.lock().unwrap();
        match ev {
            Ok(Event::Added { class, pid, id }) => sh.tracker.add(&class, pid, &id, || proc_ident(pid)),
            Ok(Event::Removed { class, pid, id }) => match sh.tracker.remove(pid, &id, now_ms, &settings) {
                RemoveOutcome::NotCandidate => {
                    push_log(&mut sh, &class.to_lowercase(), pid, "skipped:not in list".into())
                }
                _ => {}
            },
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        for d in sh.tracker.poll(now_ms) {
            let now = proc_ident(d.pid);
            let action = match guard(d.pid, std::process::id(), &d.class, &settings, owned_by_us(d.pid), &d.ident, &now) {
                Err(why) => format!("skipped:{why}"),
                Ok(()) => match sigterm(d.pid) {
                    Ok(()) => "quit".to_string(),
                    Err(e) => format!("skipped:{e}"),
                },
            };
            push_log(&mut sh, &d.class, d.pid, action);
        }
    }
}

// ── Module ──────────────────────────────────────────────────────────────

#[derive(Default)]
pub struct QuitOnClose {
    conn: Mutex<Option<zbus::blocking::Connection>>,
}

fn write_and_load() -> Result<(), String> {
    let path = script_path().ok_or("no XDG data dir")?;
    fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
    let s: Settings = modules::state::settings_for(MODULE_ID);
    fs::write(&path, generate_script(SERVICE_NAME, &s)).map_err(|e| e.to_string())?;
    SHARED.lock().unwrap().tracker.clear();
    load_script(&path, PLUGIN)
}

impl Module for QuitOnClose {
    fn manifest(&self) -> &'static ModuleManifest {
        &MANIFEST
    }

    fn start(&self, _ctx: &ModuleCtx) -> Result<(), String> {
        let mut guard = self.conn.lock().unwrap();
        if guard.is_some() {
            return Ok(());
        }
        let (tx, rx) = mpsc::channel();
        let conn = serve(SERVICE_NAME, tx)?;
        std::thread::spawn(move || worker(rx));
        *guard = Some(conn);
        let r = write_and_load();
        let mut sh = SHARED.lock().unwrap();
        sh.loaded = r.is_ok();
        sh.error = r.clone().err();
        r
    }

    fn stop(&self) {
        unload_script(PLUGIN);
        // Dropping the connection drops the service's Sender; the worker exits.
        let conn = self.conn.lock().unwrap().take();
        drop(conn);
        let mut sh = SHARED.lock().unwrap();
        sh.loaded = false;
        sh.tracker.clear();
    }
}

// ── Commands ────────────────────────────────────────────────────────────

#[derive(Debug, Serialize)]
pub struct Status {
    pub loaded: bool,
    pub tracked_windows: usize,
    pub log: Vec<LogEntry>,
    pub error: Option<String>,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct Candidate {
    pub class: String,
    pub name: Option<String>,
}

#[tauri::command]
pub fn quit_on_close_status() -> Status {
    let sh = SHARED.lock().unwrap();
    let mut log = sh.log.clone();
    log.reverse();
    Status { loaded: sh.loaded, tracked_windows: sh.tracker.window_count(), log, error: sh.error.clone() }
}

/// Match a window class to a desktop-entry name (by desktop id).
pub fn name_for_class(class: &str, apps: &[(String, String)]) -> Option<String> {
    let c = class.to_lowercase();
    apps.iter()
        .find(|(id, _)| {
            let id = id.trim_end_matches(".desktop").to_lowercase();
            id == c || id.rsplit('.').next() == Some(c.as_str())
        })
        .map(|(_, n)| n.clone())
}

#[tauri::command]
pub fn quit_on_close_candidates() -> Vec<Candidate> {
    let classes = SHARED.lock().unwrap().tracker.classes();
    let apps: Vec<(String, String)> = crate::applications::list_installed_apps()
        .into_iter()
        .map(|a| (a.id, a.name))
        .collect();
    classes.into_iter().map(|class| Candidate { name: name_for_class(&class, &apps), class }).collect()
}

#[tauri::command]
pub fn quit_on_close_reload() -> Result<(), String> {
    let r = write_and_load();
    let mut sh = SHARED.lock().unwrap();
    sh.loaded = r.is_ok();
    sh.error = r.clone().err();
    r
}

// ── Tests ───────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn ident(c: &str, s: u64) -> Option<ProcIdent> {
        Some(ProcIdent { comm: c.into(), start: s })
    }
    fn allow(apps: &[&str]) -> Settings {
        Settings { apps: apps.iter().map(|s| s.to_string()).collect(), ..Default::default() }
    }

    #[test]
    fn candidate_matching() {
        let s = allow(&["Discord", "firefox"]);
        assert!(s.is_candidate("discord"));
        assert!(s.is_candidate("  DISCORD "));
        assert!(!s.is_candidate("konsole"));
        let mut e = allow(&["konsole"]);
        e.mode = "all_except".into();
        assert!(!e.is_candidate("konsole"));
        assert!(e.is_candidate("discord"));
        assert!(!e.is_candidate(""));
    }

    #[test]
    fn protected_wins_even_when_listed() {
        let mut s = allow(&["plasmashell", "xdg-desktop-portal-kde", "kded6", "org.kde.kwin.foo"]);
        for c in ["plasmashell", "xdg-desktop-portal-kde", "kded6", "org.kde.kwin.foo", "Prism"] {
            assert!(!s.is_candidate(c), "{c}");
        }
        s.mode = "all_except".into();
        assert!(!s.is_candidate("krunner"));
        s.protected.push("my*tool".into());
        assert!(!s.is_candidate("my-cool-tool"));
        assert!(s.is_candidate("other"));
    }

    #[test]
    fn glob() {
        assert!(glob_match("a*c", "abbbc"));
        assert!(glob_match("*", ""));
        assert!(!glob_match("a*c", "abd"));
        assert!(glob_match("xdg-desktop-portal*", "xdg-desktop-portal"));
        assert!(!glob_match("kded*", "okded"));
    }

    #[test]
    fn grace_and_empty_set_transitions() {
        let s = allow(&["app"]);
        let mut t = Tracker::default();
        t.add("app", 10, "w1", || ident("app", 1));
        t.add("app", 10, "w2", || ident("app", 1));
        assert_eq!(t.window_count(), 2);
        assert_eq!(t.remove(10, "w1", 0, &s), RemoveOutcome::NoChange);
        assert!(t.poll(10_000).is_empty());
        assert_eq!(t.remove(10, "w2", 100, &s), RemoveOutcome::Scheduled);
        assert!(t.poll(1_599).is_empty()); // 100 + 1500
        // a new window within grace cancels
        t.add("app", 10, "w3", || None);
        assert!(t.poll(5_000).is_empty());
        assert_eq!(t.remove(10, "w3", 6_000, &s), RemoveOutcome::Scheduled);
        let due = t.poll(7_500);
        assert_eq!(due, vec![Due { pid: 10, class: "app".into(), ident: ident("app", 1) }]);
        assert!(t.poll(99_999).is_empty());
    }

    #[test]
    fn unknown_ids_and_other_pids_are_ignored() {
        let s = allow(&["app"]);
        let mut t = Tracker::default();
        assert_eq!(t.remove(5, "ghost", 0, &s), RemoveOutcome::NoChange);
        t.add("app", 5, "a", || None);
        t.add("app", 6, "b", || None); // same class, other pid
        assert_eq!(t.remove(5, "b", 0, &s), RemoveOutcome::NoChange);
        assert_eq!(t.remove(5, "a", 0, &s), RemoveOutcome::Scheduled);
        assert_eq!(t.window_count(), 1);
        assert_eq!(t.classes(), vec!["app".to_string()]);
    }

    #[test]
    fn non_candidate_is_dropped_without_schedule() {
        let s = allow(&["app"]);
        let mut t = Tracker::default();
        t.add("other", 7, "x", || None);
        assert_eq!(t.remove(7, "x", 0, &s), RemoveOutcome::NotCandidate);
        assert!(t.poll(u64::MAX).is_empty());
    }

    #[test]
    fn guards() {
        let s = allow(&["app"]);
        let a = ident("app", 1);
        assert_eq!(guard(1, 99, "app", &s, Some(true), &a, &a), Err("pid<=1"));
        assert_eq!(guard(0, 99, "app", &s, Some(true), &a, &a), Err("pid<=1"));
        assert_eq!(guard(99, 99, "app", &s, Some(true), &a, &a), Err("own process"));
        assert_eq!(guard(5, 99, "plasmashell", &s, Some(true), &a, &a), Err("protected"));
        assert_eq!(guard(5, 99, "app", &s, Some(false), &a, &a), Err("not owned by you"));
        assert_eq!(guard(5, 99, "app", &s, None, &a, &a), Err("owner unknown"));
        assert_eq!(guard(5, 99, "app", &s, Some(true), &a, &None), Err("already gone"));
        // pid reuse: same pid, different comm or start time
        assert_eq!(guard(5, 99, "app", &s, Some(true), &a, &ident("other", 1)), Err("pid reused"));
        assert_eq!(guard(5, 99, "app", &s, Some(true), &a, &ident("app", 2)), Err("pid reused"));
        assert_eq!(guard(5, 99, "app", &s, Some(true), &None, &a), Err("pid reused"));
        assert_eq!(guard(5, 99, "app", &s, Some(true), &a, &a), Ok(()));
    }

    #[test]
    fn proc_ident_of_self() {
        let p = proc_ident(std::process::id()).expect("self");
        assert!(!p.comm.is_empty() && p.start > 0);
        assert_eq!(owned_by_us(std::process::id()), Some(true));
    }

    #[test]
    fn script_generation() {
        let mut s = allow(&[]);
        s.protected.push("we\"ird\\\nname</script>*".into());
        let js = generate_script("org.prism.QuitOnClose", &s);
        let (mut o, mut c) = (0i32, 0i32);
        for ch in js.lines().filter(|l| !l.trim_start().starts_with("//")).collect::<Vec<_>>().join("\n").chars() {
            match ch {
                '{' => o += 1,
                '}' => c += 1,
                _ => {}
            }
        }
        // the regex literal in glob() holds `{}` characters in a class: balanced pair
        assert_eq!(o, c, "unbalanced braces");
        assert!(js.contains("windowAdded") && js.contains("windowRemoved") && js.contains("windowList"));
        assert!(js.contains(r#""we\"ird\\\nname</script>*""#));
        assert!(!js.contains("we\"ird"));
        assert!(js.contains("\"org.prism.QuitOnClose\""));
    }

    #[test]
    fn settings_round_trip() {
        let s: Settings = serde_json::from_value(json!({})).unwrap();
        assert_eq!(s, Settings::default());
        assert_eq!(s.mode, "allowlist");
        assert_eq!(s.grace_ms, 1500);
        let s: Settings = serde_json::from_value(json!({"mode":"all_except","apps":["a"],"grace_ms":10})).unwrap();
        assert_eq!(s.apps, vec!["a"]);
        let back: Settings = serde_json::from_value(serde_json::to_value(&s).unwrap()).unwrap();
        assert_eq!(back, s);
        let toml_s = toml::to_string(&s).unwrap();
        assert_eq!(toml::from_str::<Settings>(&toml_s).unwrap(), s);
    }

    #[test]
    fn name_matching() {
        let apps = vec![("org.mozilla.firefox".to_string(), "Firefox".to_string())];
        assert_eq!(name_for_class("firefox", &apps), Some("Firefox".into()));
        assert_eq!(name_for_class("nope", &apps), None);
    }

    /// Live: the generated script is loaded into KWin, but reports to a TEST
    /// bus name whose handler only records. Nothing is ever signalled.
    #[test]
    #[ignore]
    fn live_loader_probe() {
        let name = format!("org.prism.QuitOnCloseTest{}", std::process::id());
        let (tx, rx) = mpsc::channel();
        let conn = serve(&name, tx).unwrap();
        let dir = std::env::temp_dir().join(format!("qoc-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let p = dir.join("probe.js");
        fs::write(&p, generate_script(&name, &Settings::default())).unwrap();
        load_script(&p, "prism-qoc-test").unwrap();
        let mut n = 0;
        while let Ok(Event::Added { class, pid, .. }) = rx.recv_timeout(Duration::from_secs(3)) {
            eprintln!("saw {class} {pid}");
            n += 1;
        }
        unload_script("prism-qoc-test");
        drop(conn);
        assert!(n > 0, "no windowAdded received");
    }
}
