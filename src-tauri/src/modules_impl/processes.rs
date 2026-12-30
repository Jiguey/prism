//! Processes: a task manager. Running processes with CPU and memory,
//! optionally grouped by the app responsible for them, with kill.
//!
//! A background thread refreshes `sysinfo::System`'s process table every
//! `interval_secs` and publishes a snapshot (`Vec<Proc>`) into a static.
//! Ownership checks and kill guards mirror `port_manager`: `/proc/<pid>/
//! status` Uid vs. our own uid, `kill -TERM|-KILL` through `system::run`,
//! and a refusal for pid ≤ 1 and for Prism itself.
//!
//! CPU: `sysinfo` reports per-process CPU as a sum over cores (a process
//! pinning two cores reads 200 %). We divide by the core count so 100 %
//! means the whole machine, matching the System module's global figure.
//! CPU needs two refreshes to be meaningful; the first snapshot is taken
//! only after a warm-up refresh.

use crate::modules::{Category, Module, ModuleCtx, ModuleManifest, Permission, PopoverWidget};
use crate::system::run;
use once_cell::sync::Lazy;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

pub static MANIFEST: ModuleManifest = ModuleManifest {
    id: "processes",
    name: "Processes",
    description: "Running processes with CPU and memory, grouped by app, with kill.",
    category: Category::Tools,
    version: "0.1.0",
    background: true,
    requires: &[],
    permissions: &[Permission::ProcessKill, Permission::FilesRead("/proc")],
    touches: &[],
    popover: Some(PopoverWidget { tab: Category::Tools, component: "processes" }),
    route: "processes",
};

// ── Settings ────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Group helper processes under the app responsible for them.
    pub group_related: bool,
    /// Refresh period in seconds (clamped to 1..=60 at use).
    pub interval_secs: u64,
}

impl Default for Settings {
    fn default() -> Self {
        Self { group_related: true, interval_secs: 2 }
    }
}

fn settings() -> Settings {
    crate::modules::state::settings_for::<Settings>(MANIFEST.id)
}

// ── Data ────────────────────────────────────────────────────────────────

/// One row of the process table. When grouping is on, only roots are
/// listed and `cpu_percent` / `mem_bytes` / `children` are aggregates.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Proc {
    pub pid: u32,
    pub parent: Option<u32>,
    pub name: String,
    /// Full executable path, if readable.
    pub exe: Option<String>,
    /// `exe` shortened to "…/last/two", at most 40 chars; falls back to
    /// `name` when the path is unknown.
    pub cmd_short: String,
    /// Percent of the whole machine (sum over cores / core count).
    pub cpu_percent: f32,
    pub mem_bytes: u64,
    pub user_owned: bool,
    /// Number of processes grouped under this one (0 unless grouped).
    pub children: u32,
    /// Unix seconds the process started at.
    pub start_secs: u64,
    /// Pids grouped under this root (excluding itself), children first in
    /// the order a group kill should use.
    pub grouped_pids: Vec<u32>,
    /// Resolved launcher icon file, if an installed app matched.
    pub icon_path: Option<String>,
}

/// What we read from `sysinfo` for one process before grouping. Kept
/// separate so the grouping logic is a pure function we can test.
#[derive(Debug, Clone, PartialEq)]
pub struct RawProc {
    pub pid: u32,
    pub parent: Option<u32>,
    pub name: String,
    pub exe: Option<String>,
    pub cpu_percent: f32,
    pub mem_bytes: u64,
    pub user_owned: bool,
    pub start_secs: u64,
}

/// Executables that merely launch other things; a process whose nearest
/// user-owned ancestor is one of these is grouped further up (or becomes
/// its own root).
const LAUNCHERS: &[&str] = &[
    "sh",
    "bash",
    "zsh",
    "fish",
    "dash",
    "systemd",
    "kdeinit",
    "kdeinit5",
    "kdeinit6",
    "plasmashell",
    "dbus-daemon",
    "dbus-broker",
    "dbus-broker-launch",
];

const CMD_SHORT_MAX: usize = 40;
const ICON_REFRESH: Duration = Duration::from_secs(60);

fn basename(path: &str) -> &str {
    Path::new(path).file_name().and_then(|s| s.to_str()).unwrap_or(path)
}

/// `/usr/lib/firefox/firefox` → `…/firefox/firefox`, capped at
/// `CMD_SHORT_MAX` chars (from the right).
pub fn shorten_exe(exe: &str) -> String {
    let parts: Vec<&str> = exe.split('/').filter(|s| !s.is_empty()).collect();
    let short = if parts.len() <= 2 {
        exe.to_string()
    } else {
        format!("…/{}/{}", parts[parts.len() - 2], parts[parts.len() - 1])
    };
    let n = short.chars().count();
    if n <= CMD_SHORT_MAX {
        short
    } else {
        let tail: String = short.chars().skip(n - (CMD_SHORT_MAX - 1)).collect();
        format!("…{tail}")
    }
}

/// The kernel's `comm` is cut at 15 bytes (`gitstatusd-linu`); when the
/// executable's basename extends it, show that instead.
pub fn display_name(comm: &str, exe: Option<&str>) -> String {
    if comm.len() >= 15 {
        if let Some(base) = exe.map(basename) {
            if base.len() > comm.len() && base.starts_with(comm) {
                return base.to_string();
            }
        }
    }
    comm.to_string()
}

fn is_launcher(raw: &RawProc) -> bool {
    let exe_base = raw.exe.as_deref().map(basename);
    let key = exe_base.unwrap_or(&raw.name);
    LAUNCHERS.contains(&key) || LAUNCHERS.contains(&raw.name.as_str())
}

/// Group processes under the app responsible for them.
///
/// For a user-owned process, its *group parent* is the nearest ancestor
/// that is user-owned and not a shell/launcher; the walk stops (no group
/// parent → the process is its own root) at pid 0/1, at a non-user-owned
/// ancestor, or at an ancestor we have no record of. Launcher ancestors
/// (shells, systemd --user, plasmashell, dbus) are skipped over, so an app
/// started from a shell is still a root, while a build started *inside* a
/// terminal's shell groups under the terminal. The root of a process is
/// the root of its group parent, so chains collapse into one row.
///
/// Non-user-owned processes are never grouped: each is its own row.
pub fn group(raw: Vec<RawProc>) -> Vec<Proc> {
    let by_pid: HashMap<u32, &RawProc> = raw.iter().map(|r| (r.pid, r)).collect();

    // Nearest grouping ancestor for each pid, memoised.
    let mut group_parent: HashMap<u32, Option<u32>> = HashMap::with_capacity(raw.len());
    for r in &raw {
        if !r.user_owned {
            group_parent.insert(r.pid, None);
            continue;
        }
        let mut cur = r.parent;
        let mut seen: HashSet<u32> = HashSet::new();
        let mut found = None;
        while let Some(p) = cur {
            if p <= 1 || !seen.insert(p) {
                break;
            }
            let Some(anc) = by_pid.get(&p) else { break };
            if !anc.user_owned {
                break;
            }
            if is_launcher(anc) {
                cur = anc.parent;
                continue;
            }
            found = Some(p);
            break;
        }
        group_parent.insert(r.pid, found);
    }

    // Collapse chains: root(p) = root(group_parent(p)).
    let mut root_of: HashMap<u32, u32> = HashMap::with_capacity(raw.len());
    for r in &raw {
        let mut cur = r.pid;
        let mut path = vec![cur];
        let mut guard = 0;
        while let Some(Some(gp)) = group_parent.get(&cur) {
            if let Some(&known) = root_of.get(gp) {
                cur = known;
                break;
            }
            cur = *gp;
            path.push(cur);
            guard += 1;
            if guard > 256 {
                break;
            }
        }
        for p in path {
            root_of.insert(p, cur);
        }
    }

    let mut roots: HashMap<u32, Proc> = HashMap::new();
    let mut order: Vec<u32> = Vec::new();
    for r in &raw {
        if root_of.get(&r.pid).copied().unwrap_or(r.pid) == r.pid {
            roots.insert(r.pid, to_proc(r));
            order.push(r.pid);
        }
    }
    for r in &raw {
        let root = root_of.get(&r.pid).copied().unwrap_or(r.pid);
        if root == r.pid {
            continue;
        }
        let Some(root_proc) = roots.get_mut(&root) else { continue };
        root_proc.cpu_percent += r.cpu_percent;
        root_proc.mem_bytes += r.mem_bytes;
        root_proc.children += 1;
        root_proc.grouped_pids.push(r.pid);
    }
    // Deepest descendants first so a group kill tears down leaves before
    // the things that would respawn or wait on them.
    for p in roots.values_mut() {
        let depth = |pid: u32| -> usize {
            let mut d = 0;
            let mut cur = by_pid.get(&pid).and_then(|r| r.parent);
            let mut guard = 0;
            while let Some(pp) = cur {
                if pp == p.pid || guard > 256 {
                    break;
                }
                d += 1;
                guard += 1;
                cur = by_pid.get(&pp).and_then(|r| r.parent);
            }
            d
        };
        p.grouped_pids.sort_by_key(|&pid| std::cmp::Reverse(depth(pid)));
    }

    order.into_iter().filter_map(|pid| roots.remove(&pid)).collect()
}

fn to_proc(r: &RawProc) -> Proc {
    Proc {
        pid: r.pid,
        parent: r.parent,
        name: r.name.clone(),
        exe: r.exe.clone(),
        cmd_short: r.exe.as_deref().map(shorten_exe).unwrap_or_else(|| r.name.clone()),
        cpu_percent: r.cpu_percent,
        mem_bytes: r.mem_bytes,
        user_owned: r.user_owned,
        children: 0,
        start_secs: r.start_secs,
        grouped_pids: Vec::new(),
        icon_path: None,
    }
}

/// Ungrouped: one row per process, in input order.
pub fn flat(raw: Vec<RawProc>) -> Vec<Proc> {
    raw.iter().map(to_proc).collect()
}

// ── Ownership / kill (same approach as port_manager) ────────────────────

fn current_uid() -> Option<u32> {
    fs::metadata("/proc/self").ok().map(|m| m.uid())
}

/// Real uid of a process from `/proc/<pid>/status`.
fn process_uid(pid: u32) -> Option<u32> {
    let status = fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
    let line = status.lines().find(|l| l.starts_with("Uid:"))?;
    line.split_whitespace().nth(1)?.parse().ok()
}

fn is_user_owned(pid: u32, uid: Option<u32>) -> bool {
    match (uid, process_uid(pid)) {
        (Some(me), Some(them)) => me == them,
        _ => false,
    }
}

fn kill_one(pid: u32, force: bool) -> Result<(), String> {
    if pid <= 1 {
        return Err("refusing to signal pid 0/1".into());
    }
    if pid == std::process::id() {
        return Err("refusing to kill Prism itself".into());
    }
    if process_uid(pid).is_none() {
        return Err(format!("process {pid} no longer exists"));
    }
    if !is_user_owned(pid, current_uid()) {
        return Err(format!("process {pid} is not owned by you"));
    }
    let sig = if force { "-KILL" } else { "-TERM" };
    run("kill", &[sig, &pid.to_string()]).map(|_| ())
}

/// Kill `pid`, and with `group` every process grouped under it in the
/// latest snapshot (children first). Children that already went away or
/// that we don't own are skipped; the result reflects the root kill.
fn kill(pid: u32, force: bool, group: bool) -> Result<(), String> {
    if group {
        let children: Vec<u32> = SHARED
            .latest
            .lock()
            .unwrap()
            .iter()
            .find(|p| p.pid == pid)
            .map(|p| p.grouped_pids.clone())
            .unwrap_or_default();
        for c in children {
            // Best effort; the root kill below is what we report on.
            let _ = kill_one(c, force);
        }
    }
    kill_one(pid, force)
}

// ── Icons ───────────────────────────────────────────────────────────────

/// Lowercased lookup keys → resolved icon path, built from the launcher
/// catalogue. Keys: the desktop id, its last `.`-segment, that segment's
/// last `-`-segment, and the display name.
struct IconIndex {
    map: HashMap<String, String>,
    built: Instant,
}

impl IconIndex {
    fn build() -> Self {
        let mut map: HashMap<String, String> = HashMap::new();
        for app in crate::icons::discovery::discover_applications() {
            let Some(path) = app.resolved_path else { continue };
            let id = app.id.to_lowercase();
            let tail = id.rsplit('.').next().unwrap_or(&id).to_string();
            let dash_tail = tail.rsplit('-').next().unwrap_or(&tail).to_string();
            for key in [id.clone(), tail, dash_tail, app.name.to_lowercase()] {
                if !key.is_empty() {
                    map.entry(key).or_insert_with(|| path.clone());
                }
            }
        }
        Self { map, built: Instant::now() }
    }

    fn lookup(&self, p: &Proc) -> Option<String> {
        let exe_base = p.exe.as_deref().map(basename).map(|s| s.to_lowercase());
        let name = p.name.to_lowercase();
        if let Some(hit) = exe_base.as_deref().and_then(|k| self.map.get(k)).or_else(|| self.map.get(&name)) {
            return Some(hit.clone());
        }
        // `wezterm-gui` → `wezterm`, `code-oss` → `code`: drop trailing
        // `-segments` until something matches.
        for key in [exe_base.as_deref(), Some(name.as_str())].into_iter().flatten() {
            let mut k = key;
            while let Some(i) = k.rfind('-') {
                k = &k[..i];
                if let Some(hit) = self.map.get(k) {
                    return Some(hit.clone());
                }
            }
        }
        None
    }
}

// ── Worker ──────────────────────────────────────────────────────────────

#[derive(Default)]
struct Shared {
    latest: Mutex<Vec<Proc>>,
    /// Bumped after every published snapshot; `refresh_now` waits on it.
    generation: AtomicU64,
    /// Set to ask the worker for an early refresh.
    wake: AtomicBool,
    running: AtomicBool,
}

static SHARED: Lazy<Shared> = Lazy::new(Shared::default);

struct Worker {
    stop: Arc<AtomicBool>,
    handle: JoinHandle<()>,
}

#[derive(Default)]
pub struct Processes {
    worker: Mutex<Option<Worker>>,
}

struct Sampler {
    sys: System,
    uid: Option<u32>,
    icons: Option<IconIndex>,
}

fn refresh_kind() -> ProcessRefreshKind {
    ProcessRefreshKind::nothing()
        .with_cpu()
        .with_memory()
        .with_exe(UpdateKind::OnlyIfNotSet)
        .with_user(UpdateKind::OnlyIfNotSet)
}

impl Sampler {
    fn new() -> Self {
        let mut sys = System::new();
        // `System::new()` has no CPU list until asked; we need the count.
        sys.refresh_cpu_list(sysinfo::CpuRefreshKind::nothing());
        // Warm-up refresh: CPU % is a delta between two readings.
        sys.refresh_processes_specifics(ProcessesToUpdate::All, true, refresh_kind());
        std::thread::sleep(sysinfo::MINIMUM_CPU_UPDATE_INTERVAL);
        Self { sys, uid: current_uid(), icons: None }
    }

    fn raw(&mut self) -> Vec<RawProc> {
        self.sys.refresh_processes_specifics(ProcessesToUpdate::All, true, refresh_kind());
        let cores = self.sys.cpus().len().max(1) as f32;
        let mut out: Vec<RawProc> = self
            .sys
            .processes()
            .iter()
            // sysinfo lists threads (`/proc/<pid>/task/*`) as processes too;
            // a task manager wants only thread-group leaders.
            .filter(|(_, p)| p.thread_kind().is_none())
            .map(|(pid, p)| {
                let pid = pid.as_u32();
                let owned = match (self.uid, p.user_id()) {
                    (Some(me), Some(them)) => me == **them,
                    _ => false,
                };
                let exe = p.exe().map(|e| e.to_string_lossy().into_owned());
                RawProc {
                    pid,
                    parent: p.parent().map(|pp| pp.as_u32()),
                    name: display_name(&p.name().to_string_lossy(), exe.as_deref()),
                    exe,
                    cpu_percent: p.cpu_usage() / cores,
                    mem_bytes: p.memory(),
                    user_owned: owned,
                    start_secs: p.start_time(),
                }
            })
            .collect();
        out.sort_by_key(|r| r.pid);
        out
    }

    fn sample(&mut self, grouped: bool) -> Vec<Proc> {
        let raw = self.raw();
        let mut procs = if grouped { group(raw) } else { flat(raw) };
        let stale = self.icons.as_ref().map(|i| i.built.elapsed() >= ICON_REFRESH).unwrap_or(true);
        if stale {
            self.icons = Some(IconIndex::build());
        }
        if let Some(idx) = &self.icons {
            for p in &mut procs {
                p.icon_path = idx.lookup(p);
            }
        }
        procs
    }
}

fn publish(snap: Vec<Proc>) {
    *SHARED.latest.lock().unwrap() = snap;
    SHARED.generation.fetch_add(1, Ordering::SeqCst);
}

// ── Module ──────────────────────────────────────────────────────────────

impl Module for Processes {
    fn manifest(&self) -> &'static ModuleManifest {
        &MANIFEST
    }

    fn start(&self, _ctx: &ModuleCtx) -> Result<(), String> {
        self.stop();
        let cfg = settings();
        let interval = Duration::from_secs(cfg.interval_secs.clamp(1, 60));
        let grouped = cfg.group_related;
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let handle = std::thread::Builder::new()
            .name("prism-processes".into())
            .spawn(move || {
                SHARED.running.store(true, Ordering::SeqCst);
                let mut s = Sampler::new();
                while !flag.load(Ordering::Relaxed) {
                    publish(s.sample(grouped));
                    SHARED.wake.store(false, Ordering::SeqCst);
                    let mut slept = Duration::ZERO;
                    while slept < interval && !flag.load(Ordering::Relaxed) && !SHARED.wake.load(Ordering::SeqCst) {
                        std::thread::sleep(Duration::from_millis(100));
                        slept += Duration::from_millis(100);
                    }
                    if SHARED.wake.load(Ordering::SeqCst) {
                        // Give the kernel a beat so a just-killed process is
                        // gone and CPU deltas are over a non-zero window.
                        std::thread::sleep(sysinfo::MINIMUM_CPU_UPDATE_INTERVAL);
                    }
                }
                SHARED.running.store(false, Ordering::SeqCst);
            })
            .map_err(|e| e.to_string())?;
        *self.worker.lock().unwrap() = Some(Worker { stop, handle });
        Ok(())
    }

    fn stop(&self) {
        if let Some(w) = self.worker.lock().unwrap().take() {
            w.stop.store(true, Ordering::Relaxed);
            let _ = w.handle.join();
        }
    }

    fn popover_state(&self) -> Value {
        let latest = SHARED.latest.lock().unwrap();
        let mut top: Vec<&Proc> = latest.iter().collect();
        top.sort_by(|a, b| b.cpu_percent.partial_cmp(&a.cpu_percent).unwrap_or(std::cmp::Ordering::Equal));
        let top: Vec<Value> = top
            .iter()
            .take(6)
            .map(|p| {
                json!({
                    "pid": p.pid,
                    "name": p.name,
                    "cpu_percent": p.cpu_percent,
                    "mem_bytes": p.mem_bytes,
                    "user_owned": p.user_owned,
                })
            })
            .collect();
        json!({ "count": latest.len(), "top": top })
    }
}

// ── Tauri commands ──────────────────────────────────────────────────────

#[tauri::command]
pub fn processes_list() -> Vec<Proc> {
    SHARED.latest.lock().unwrap().clone()
}

#[tauri::command]
pub fn processes_count() -> usize {
    SHARED.latest.lock().unwrap().len()
}

#[tauri::command]
pub fn processes_kill(pid: u32, force: bool, group: bool) -> Result<(), String> {
    kill(pid, force, group)?;
    // Ask for a fresh snapshot so the next list reflects the kill.
    SHARED.wake.store(true, Ordering::SeqCst);
    Ok(())
}

/// Ask the worker for an immediate refresh and wait (≤ 3 s) for it.
#[tauri::command]
pub fn processes_refresh_now() -> Result<(), String> {
    if !SHARED.running.load(Ordering::SeqCst) {
        return Err("Processes module is not running".into());
    }
    let before = SHARED.generation.load(Ordering::SeqCst);
    SHARED.wake.store(true, Ordering::SeqCst);
    let deadline = Instant::now() + Duration::from_secs(3);
    while SHARED.generation.load(Ordering::SeqCst) == before {
        if Instant::now() > deadline {
            return Err("refresh timed out".into());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rp(pid: u32, parent: u32, name: &str, exe: &str, owned: bool, cpu: f32, mem: u64) -> RawProc {
        RawProc {
            pid,
            parent: Some(parent),
            name: name.into(),
            exe: if exe.is_empty() { None } else { Some(exe.into()) },
            cpu_percent: cpu,
            mem_bytes: mem,
            user_owned: owned,
            start_secs: 0,
        }
    }

    fn sample() -> Vec<RawProc> {
        vec![
            rp(1, 0, "systemd", "/usr/lib/systemd/systemd", false, 0.0, 10),
            rp(900, 1, "systemd", "/usr/lib/systemd/systemd", true, 0.0, 5), // systemd --user
            rp(901, 900, "plasmashell", "/usr/bin/plasmashell", true, 1.0, 300),
            rp(902, 901, "firefox", "/usr/lib/firefox/firefox", true, 5.0, 1000),
            rp(903, 902, "Isolated Web Co", "/usr/lib/firefox/firefox", true, 2.0, 400),
            rp(904, 903, "Isolated Web Co", "/usr/lib/firefox/firefox", true, 1.0, 200),
            rp(910, 900, "konsole", "/usr/bin/konsole", true, 0.5, 100),
            rp(911, 910, "zsh", "/usr/bin/zsh", true, 0.0, 10),
            rp(912, 911, "cargo", "/usr/bin/cargo", true, 10.0, 50),
            rp(913, 912, "rustc", "/usr/bin/rustc", true, 40.0, 500),
            rp(920, 1, "sshd", "/usr/bin/sshd", false, 0.0, 8),
            rp(921, 920, "sshd", "/usr/bin/sshd", true, 0.0, 6),
            rp(922, 921, "bash", "/usr/bin/bash", true, 0.0, 4),
            rp(923, 922, "htop", "/usr/bin/htop", true, 0.3, 12),
        ]
    }

    #[test]
    fn groups_under_app_roots() {
        let g = group(sample());
        let by: HashMap<u32, &Proc> = g.iter().map(|p| (p.pid, p)).collect();
        // Launchers and non-owned processes are their own rows.
        assert!(by.contains_key(&1));
        assert!(by.contains_key(&900));
        assert!(by.contains_key(&901));
        assert!(by.contains_key(&920));
        // Firefox collapses to one root with 2 children and summed usage.
        let ff = by[&902];
        assert_eq!(ff.children, 2);
        assert_eq!(ff.grouped_pids.len(), 2);
        assert!((ff.cpu_percent - 8.0).abs() < 1e-5);
        assert_eq!(ff.mem_bytes, 1600);
        assert!(!by.contains_key(&903) && !by.contains_key(&904));
        // konsole → zsh (skipped) → cargo → rustc all collapse into konsole.
        let k = by[&910];
        assert_eq!(k.children, 3);
        assert_eq!(k.grouped_pids[0], 913, "deepest descendant first");
        assert!((k.cpu_percent - 50.5).abs() < 1e-4);
        // The user's sshd session: 921's parent is root-owned → own root;
        // bash skipped; htop groups under 921.
        let s = by[&921];
        assert_eq!(s.children, 2);
        assert!(!by.contains_key(&923));
        // The app launched from plasmashell is a root, not under plasmashell.
        assert_eq!(by[&901].children, 0);
    }

    #[test]
    fn flat_keeps_every_process() {
        let f = flat(sample());
        assert_eq!(f.len(), 14);
        assert!(f.iter().all(|p| p.children == 0 && p.grouped_pids.is_empty()));
    }

    #[test]
    fn handles_missing_and_cyclic_parents() {
        let mut v = sample();
        v.push(rp(950, 4242, "orphan", "/usr/bin/orphan", true, 1.0, 1));
        // A bogus cycle must not hang.
        v.push(rp(960, 961, "a", "/usr/bin/a", true, 0.0, 1));
        v.push(rp(961, 960, "b", "/usr/bin/b", true, 0.0, 1));
        let g = group(v);
        assert!(g.iter().any(|p| p.pid == 950 && p.children == 0));
        assert!(g.iter().any(|p| p.pid == 960 || p.pid == 961));
    }

    #[test]
    fn shortens_paths() {
        assert_eq!(shorten_exe("/usr/lib/firefox/firefox"), "…/firefox/firefox");
        assert_eq!(shorten_exe("/usr/bin/konsole"), "…/bin/konsole");
        assert_eq!(shorten_exe("/bin/sh"), "/bin/sh");
        let long = shorten_exe("/opt/some/very-long-directory-name-indeed/another-very-long-binary-name");
        assert!(long.chars().count() <= CMD_SHORT_MAX);
        assert!(long.starts_with('…'));
        assert!(long.ends_with("binary-name"));
    }

    #[test]
    fn display_names_untruncate_comm() {
        assert_eq!(display_name("gitstatusd-linu", Some("/x/gitstatusd-linux-x86_64")), "gitstatusd-linux-x86_64");
        assert_eq!(display_name("Isolated Web Co", Some("/usr/lib/firefox/firefox")), "Isolated Web Co");
        assert_eq!(display_name("konsole", Some("/usr/bin/konsole")), "konsole");
        assert_eq!(display_name("xdg-document-po", None), "xdg-document-po");
    }

    #[test]
    fn kill_guards() {
        assert!(kill_one(0, false).is_err());
        assert!(kill_one(1, true).is_err());
        assert!(kill_one(std::process::id(), false).is_err());
        assert!(kill_one(u32::MAX - 7, false).is_err());
    }

    /// Read-only smoke test against the live process table; `--ignored`.
    #[test]
    #[ignore]
    fn samples_live_processes() {
        let mut s = Sampler::new();
        std::thread::sleep(Duration::from_millis(300));
        let procs = s.sample(true);
        assert!(!procs.is_empty());
        let me = std::process::id();
        assert!(procs.iter().any(|p| p.pid == me || p.grouped_pids.contains(&me)));
        assert!(procs.iter().any(|p| p.user_owned));
        let mut owned: Vec<&Proc> = procs.iter().filter(|p| p.user_owned).collect();
        owned.sort_by_key(|p| std::cmp::Reverse(p.children));
        for p in owned.iter().take(12) {
            println!(
                "{:>6} {:<20} {:>5.1}% {:>8} KiB x{:<3} {:<28} {:?}",
                p.pid,
                p.name,
                p.cpu_percent,
                p.mem_bytes / 1024,
                p.children,
                p.cmd_short,
                p.icon_path.as_deref().map(basename)
            );
        }
    }
}
