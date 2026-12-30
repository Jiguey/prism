//! Third-party (extension) modules: declarative, script-backed.
//!
//! An extension is a folder under `~/.local/share/prism/extensions/<id>/`
//! containing a `module.toml`. It declares metadata, permissions, an optional
//! `[state]` command (polled, prints JSON that Prism renders declaratively)
//! and `[[actions]]` (buttons/toggles that run a command). No Rust or Svelte
//! is needed by the author. See `docs/extensions.md`.
//!
//! # Security model (enforced in this file)
//! * Nothing is installed or enabled just because a folder exists
//!   (`scan` only builds descriptors; the Host never starts a module that is
//!   not installed+enabled in `modules.toml`).
//! * A command runs only if its `argv[0]` (a) is listed under a `run:`
//!   permission ([`ExtSpec::authorize`]) and (b) resolves, after
//!   `canonicalize`, to a regular file *inside* the extension folder
//!   ([`resolve_exec`]); `..`, absolute paths elsewhere and symlinks that
//!   leave the folder are rejected. There is no PATH lookup.
//! * No shell: [`run_command`] execs argv directly. `{value}` is substituted
//!   into individual argv elements by [`substitute`] and never split.
//! * The environment is cleared and only [`ExtSpec::env`]'s whitelist is set.
//! * Children run in their own process group and are killed on timeout
//!   (state 3 s, actions 10 s); output is capped at 256 KiB.
//!
//! # Memory
//! `ModuleManifest` is all `&'static`, so manifests are built with
//! `Box::leak`. Leaks are cached by a hash of the `module.toml` text + folder
//! path (`LEAK_CACHE`), so a rescan only leaks entries whose manifest changed
//! (a few hundred bytes each).

use super::{Category, Module, ModuleCtx, ModuleManifest, Permission, PopoverWidget};
use once_cell::sync::Lazy;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::fs;
use std::hash::{Hash, Hasher};
use std::io::Read;
use std::os::unix::process::CommandExt;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const STATE_TIMEOUT: Duration = Duration::from_secs(3);
pub const ACTION_TIMEOUT: Duration = Duration::from_secs(10);
pub const MAX_OUTPUT: usize = 256 * 1024;
pub const MAX_ROWS: usize = 50;
pub const MAX_STR: usize = 200;
const ENV_WHITELIST: &[&str] =
    &["PATH", "HOME", "LANG", "XDG_RUNTIME_DIR", "DBUS_SESSION_BUS_ADDRESS", "WAYLAND_DISPLAY"];

// ── Locations ───────────────────────────────────────────────────────────

pub fn extensions_dir() -> Option<PathBuf> {
    Some(dirs::data_dir()?.join("prism").join("extensions"))
}

/// Parent of the per-module data dirs (`PRISM_DATA_DIR = <this>/<id>`);
/// the same place built-in modules keep their data.
pub fn data_root() -> Option<PathBuf> {
    Some(dirs::data_dir()?.join("prism").join("modules"))
}

// ── module.toml ─────────────────────────────────────────────────────────

#[derive(Debug, Deserialize)]
struct RawManifest {
    id: String,
    name: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    version: String,
    category: String,
    #[serde(default)]
    author: Option<String>,
    #[serde(default)]
    permissions: Vec<String>,
    #[serde(default)]
    state: Option<RawState>,
    #[serde(default)]
    actions: Vec<RawAction>,
}

#[derive(Debug, Deserialize)]
struct RawState {
    command: Vec<String>,
    #[serde(default)]
    interval_secs: Option<u64>,
}

#[derive(Debug, Deserialize)]
struct RawAction {
    id: String,
    command: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct StateSpec {
    pub command: Vec<String>,
    pub interval_secs: u64,
}

#[derive(Debug, Clone)]
pub struct ActionSpec {
    pub id: String,
    pub command: Vec<String>,
}

/// Everything needed to run an extension's commands.
#[derive(Debug, Clone)]
pub struct ExtSpec {
    pub id: String,
    /// Canonical extension folder.
    pub dir: PathBuf,
    pub data_dir: PathBuf,
    /// Allowed argv[0] values (normalised), from `run:` permissions.
    pub run: Vec<String>,
    pub state: Option<StateSpec>,
    pub actions: Vec<ActionSpec>,
}

#[derive(Debug, Clone)]
pub struct Parsed {
    pub spec: ExtSpec,
    pub name: String,
    pub description: String,
    pub version: String,
    pub category: Category,
    pub author: Option<String>,
    pub permissions: Vec<String>,
    pub fingerprint: u64,
}

pub fn parse_category(s: &str) -> Option<Category> {
    Some(match s {
        "system" => Category::System,
        "tools" => Category::Tools,
        "clipboard" => Category::Clipboard,
        "maintenance" => Category::Maintenance,
        "launcher" => Category::Launcher,
        "input" => Category::Input,
        "windows" => Category::Windows,
        "sound" => Category::Sound,
        _ => return None,
    })
}

pub fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 40 && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn valid_action_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}

/// Strip a leading `./` so `./a.sh` and `a.sh` are the same command.
fn normalise_cmd(s: &str) -> String {
    let mut s = s.trim();
    while let Some(r) = s.strip_prefix("./") {
        s = r;
    }
    s.to_string()
}

/// Parsed `run:` entries from the permission strings.
pub fn run_list(perms: &[String]) -> Vec<String> {
    perms
        .iter()
        .filter_map(|p| p.strip_prefix("run:"))
        .flat_map(|v| v.split(',').map(normalise_cmd).collect::<Vec<_>>())
        .filter(|s| !s.is_empty())
        .collect()
}

fn check_argv(what: &str, argv: &[String]) -> Result<(), String> {
    if argv.is_empty() || argv.len() > 16 {
        return Err(format!("{what}: command must have 1..=16 elements"));
    }
    if argv.iter().any(|a| a.len() > MAX_STR || a.contains('\0')) {
        return Err(format!("{what}: command element too long or contains NUL"));
    }
    if argv[0].contains("{value}") {
        return Err(format!("{what}: `{{value}}` is not allowed in the program (first element)"));
    }
    if Path::new(&argv[0]).components().any(|c| c == Component::ParentDir) {
        return Err(format!("{what}: `{}` contains `..`", argv[0]));
    }
    Ok(())
}

/// Parse and validate `<dir>/module.toml`. `builtin_ids` are ids an
/// extension may not take; `data_root` is where `PRISM_DATA_DIR` lives.
pub fn parse_dir(dir: &Path, builtin_ids: &[&str], data_root: &Path) -> Result<Parsed, String> {
    let toml_path = dir.join("module.toml");
    let text = fs::read_to_string(&toml_path).map_err(|e| format!("cannot read module.toml: {e}"))?;
    if text.len() > 64 * 1024 {
        return Err("module.toml is larger than 64 KiB".into());
    }
    let raw: RawManifest = toml::from_str(&text).map_err(|e| format!("module.toml: {}", e.message()))?;

    if !valid_id(&raw.id) {
        return Err(format!("invalid id `{}`: use 1-40 characters of a-z, 0-9 and -", raw.id));
    }
    if builtin_ids.contains(&raw.id.as_str()) {
        return Err(format!("id `{}` collides with a built-in module", raw.id));
    }
    if raw.name.trim().is_empty() || raw.name.len() > 60 {
        return Err("name must be 1..=60 characters".into());
    }
    if raw.description.len() > 300 || raw.version.len() > 32 || raw.author.as_ref().is_some_and(|a| a.len() > 100) {
        return Err("description (300), version (32) or author (100) too long".into());
    }
    let category = parse_category(&raw.category).ok_or_else(|| format!("unknown category `{}`", raw.category))?;
    if raw.permissions.len() > 30 || raw.permissions.iter().any(|p| p.trim().is_empty() || p.len() > 300) {
        return Err("permissions: at most 30 entries of 1..=300 characters".into());
    }

    let run = run_list(&raw.permissions);
    let covered = |what: &str, argv: &[String]| -> Result<(), String> {
        check_argv(what, argv)?;
        if run.contains(&normalise_cmd(&argv[0])) {
            Ok(())
        } else {
            Err(format!("{what}: `{}` is not listed in a `run:` permission", argv[0]))
        }
    };

    let state = match raw.state {
        Some(s) => {
            covered("[state]", &s.command)?;
            let interval = s.interval_secs.unwrap_or(5);
            if !(2..=3600).contains(&interval) {
                return Err("[state] interval_secs must be 2..=3600".into());
            }
            Some(StateSpec { command: s.command, interval_secs: interval })
        }
        None => None,
    };
    if raw.actions.len() > 50 {
        return Err("at most 50 actions".into());
    }
    let mut actions: Vec<ActionSpec> = Vec::new();
    for a in raw.actions {
        if !valid_action_id(&a.id) {
            return Err(format!("invalid action id `{}`", a.id));
        }
        if actions.iter().any(|x| x.id == a.id) {
            return Err(format!("duplicate action id `{}`", a.id));
        }
        covered(&format!("action `{}`", a.id), &a.command)?;
        actions.push(ActionSpec { id: a.id, command: a.command });
    }

    let canon = dir.canonicalize().map_err(|e| format!("cannot resolve folder: {e}"))?;
    let mut h = DefaultHasher::new();
    text.hash(&mut h);
    canon.hash(&mut h);
    Ok(Parsed {
        spec: ExtSpec {
            id: raw.id.clone(),
            dir: canon,
            data_dir: data_root.join(&raw.id),
            run,
            state,
            actions,
        },
        name: raw.name,
        description: raw.description,
        version: if raw.version.is_empty() { "0.0.0".into() } else { raw.version },
        category,
        author: raw.author.filter(|a| !a.trim().is_empty()),
        permissions: raw.permissions,
        fingerprint: h.finish(),
    })
}

// ── Permissions ─────────────────────────────────────────────────────────

fn leak(s: impl Into<String>) -> &'static str {
    Box::leak(s.into().into_boxed_str())
}

/// Map a manifest permission string onto the shared [`Permission`] enum.
/// Leaks its strings: call only when building a (cached) manifest.
pub fn map_permission(s: &str) -> Permission {
    let s = s.trim();
    let (k, v) = match s.split_once(':') {
        Some((k, v)) => (k.trim(), v.trim()),
        None => (s, ""),
    };
    match k {
        "notifications" if v.is_empty() => Permission::Notifications,
        "process_kill" if v.is_empty() => Permission::ProcessKill,
        "files_read" if !v.is_empty() => Permission::FilesRead(leak(v)),
        "files_write" if !v.is_empty() => Permission::FilesWrite(leak(v)),
        "network" => Permission::Network(leak(if v.is_empty() { "unspecified" } else { v })),
        "run" if !v.is_empty() => Permission::Custom(leak(format!("Runs: {v}"))),
        _ => Permission::Custom(leak(s)),
    }
}

// ── Manifest leaking (cached) ───────────────────────────────────────────

static LEAK_CACHE: Lazy<Mutex<HashMap<u64, &'static ModuleManifest>>> = Lazy::new(|| Mutex::new(HashMap::new()));

fn manifest_for(p: &Parsed) -> &'static ModuleManifest {
    let mut cache = LEAK_CACHE.lock().unwrap();
    if let Some(m) = cache.get(&p.fingerprint) {
        return m;
    }
    let perms: Vec<Permission> = p.permissions.iter().map(|s| map_permission(s)).collect();
    let m: &'static ModuleManifest = Box::leak(Box::new(ModuleManifest {
        id: leak(p.spec.id.clone()),
        name: leak(p.name.clone()),
        description: leak(p.description.clone()),
        category: p.category,
        version: leak(p.version.clone()),
        background: true,
        requires: &[],
        permissions: Box::leak(perms.into_boxed_slice()),
        touches: &[],
        popover: Some(PopoverWidget { tab: p.category, component: "external" }),
        route: leak(format!("extension/{}", p.spec.id)),
    }));
    cache.insert(p.fingerprint, m);
    m
}

// ── Command execution ───────────────────────────────────────────────────

/// Resolve `argv0` to a regular file inside `dir`. Pure path check, no
/// allow-list (see [`ExtSpec::authorize`] for that).
pub fn resolve_exec(dir: &Path, argv0: &str) -> Result<PathBuf, String> {
    if argv0.is_empty() {
        return Err("empty command".into());
    }
    let p = Path::new(argv0);
    if p.components().any(|c| c == Component::ParentDir) {
        return Err(format!("`{argv0}` contains `..`"));
    }
    let root = dir.canonicalize().map_err(|e| format!("extension folder: {e}"))?;
    let joined = if p.is_absolute() { p.to_path_buf() } else { root.join(p) };
    let canon = joined.canonicalize().map_err(|e| format!("cannot resolve `{argv0}`: {e}"))?;
    if !canon.starts_with(&root) {
        return Err(format!("`{argv0}` is outside the extension folder"));
    }
    if !canon.is_file() {
        return Err(format!("`{argv0}` is not a file"));
    }
    Ok(canon)
}

/// Replace `{value}` inside each argv element. Elements are never split or
/// re-parsed, so the value is always exactly one argument fragment.
pub fn substitute(argv: &[String], value: Option<&str>) -> Vec<String> {
    let v = value.unwrap_or("");
    argv.iter().map(|a| a.replace("{value}", v)).collect()
}

impl ExtSpec {
    /// The only environment children receive.
    pub fn env(&self) -> Vec<(String, String)> {
        let mut e: Vec<(String, String)> =
            ENV_WHITELIST.iter().filter_map(|k| std::env::var(k).ok().map(|v| (k.to_string(), v))).collect();
        e.push(("PRISM_EXTENSION_DIR".into(), self.dir.to_string_lossy().into_owned()));
        e.push(("PRISM_DATA_DIR".into(), self.data_dir.to_string_lossy().into_owned()));
        e
    }

    /// argv[0] must be in the `run:` list AND resolve inside the folder.
    pub fn authorize(&self, argv0: &str) -> Result<PathBuf, String> {
        if !self.run.contains(&normalise_cmd(argv0)) {
            return Err(format!("`{argv0}` is not listed in a `run:` permission"));
        }
        resolve_exec(&self.dir, argv0)
    }

    pub fn run_state(&self, timeout: Duration) -> Result<ExtState, String> {
        let st = self.state.as_ref().ok_or("module has no [state]")?;
        let out = run_command(self, &st.command, timeout)?;
        let ids: Vec<&str> = self.actions.iter().map(|a| a.id.as_str()).collect();
        parse_state(&out, &ids)
    }

    pub fn run_action(&self, action: &str, value: Option<&str>, timeout: Duration) -> Result<(), String> {
        let a = self.actions.iter().find(|a| a.id == action).ok_or_else(|| format!("unknown action `{action}`"))?;
        if let Some(v) = value {
            if v.chars().count() > MAX_STR || v.contains('\0') {
                return Err("value too long or contains NUL".into());
            }
        }
        run_command(self, &substitute(&a.command, value), timeout).map(|_| ())
    }
}

/// Read up to `MAX_OUTPUT` bytes; flags `overflow` and stops if exceeded.
fn read_capped<R: Read + Send + 'static>(mut r: R, overflow: Arc<AtomicBool>) -> mpsc::Receiver<Vec<u8>> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        let mut chunk = [0u8; 8192];
        loop {
            match r.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    buf.extend_from_slice(&chunk[..n]);
                    if buf.len() > MAX_OUTPUT {
                        overflow.store(true, Ordering::SeqCst);
                        break;
                    }
                }
            }
        }
        let _ = tx.send(buf);
    });
    rx
}

fn kill_tree(child: &mut std::process::Child) {
    // The child leads its own process group (process_group(0)), so a negative
    // pid takes its descendants (e.g. `sleep` under a shell script) with it.
    let _ = Command::new("kill")
        .args(["-KILL", "--", &format!("-{}", child.id())])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    let _ = child.kill();
    let _ = child.wait();
}

/// Run `argv` (already substituted) as `spec`'s extension, with the rules
/// from the module docs. Returns stdout on exit status 0.
pub fn run_command(spec: &ExtSpec, argv: &[String], timeout: Duration) -> Result<String, String> {
    let first = argv.first().ok_or("empty command")?;
    let exe = spec.authorize(first)?;
    let _ = fs::create_dir_all(&spec.data_dir);
    let mut child = Command::new(&exe)
        .args(&argv[1..])
        .current_dir(&spec.dir)
        .env_clear()
        .envs(spec.env())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0)
        .spawn()
        .map_err(|e| format!("cannot run `{first}`: {e} (is it executable? chmod +x)"))?;
    let overflow = Arc::new(AtomicBool::new(false));
    let out_rx = read_capped(child.stdout.take().unwrap(), overflow.clone());
    let err_rx = read_capped(child.stderr.take().unwrap(), overflow.clone());
    let start = Instant::now();
    let status = loop {
        if overflow.load(Ordering::SeqCst) {
            kill_tree(&mut child);
            return Err(format!("output exceeds {} KiB", MAX_OUTPUT / 1024));
        }
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) => {
                if start.elapsed() >= timeout {
                    kill_tree(&mut child);
                    return Err(format!("timed out after {:.1}s and was killed", timeout.as_secs_f32()));
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(e) => return Err(e.to_string()),
        }
    };
    // A grandchild may still hold the pipe; don't wait forever for EOF.
    let out = out_rx.recv_timeout(Duration::from_millis(500)).unwrap_or_default();
    let err = err_rx.recv_timeout(Duration::from_millis(500)).unwrap_or_default();
    if overflow.load(Ordering::SeqCst) {
        return Err(format!("output exceeds {} KiB", MAX_OUTPUT / 1024));
    }
    if !status.success() {
        let msg: String = String::from_utf8_lossy(&err).trim().chars().take(200).collect();
        return Err(format!("exited with {status}{}", if msg.is_empty() { String::new() } else { format!(": {msg}") }));
    }
    String::from_utf8(out).map_err(|_| "output is not valid UTF-8".into())
}

// ── State JSON ──────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tone {
    Ok,
    Warn,
    Danger,
    Neutral,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Row {
    Text { label: String, #[serde(default)] value: Option<Value>, #[serde(default)] tone: Option<Tone> },
    Toggle { label: String, value: bool, action: String },
    Button { label: String, action: String },
    Progress { label: String, value: f64, #[serde(default)] tone: Option<Tone> },
    Chips { label: String, options: Vec<String>, #[serde(default)] value: Option<String>, action: String },
    Input { label: String, #[serde(default)] value: Option<String>, action: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExtState {
    #[serde(default)]
    pub summary: Option<String>,
    #[serde(default)]
    pub rows: Vec<Row>,
}

fn chk(what: &str, s: &str) -> Result<(), String> {
    if s.chars().count() > MAX_STR {
        Err(format!("{what} longer than {MAX_STR} characters"))
    } else {
        Ok(())
    }
}

/// Strictly validate the state command's stdout. Unknown fields are
/// ignored; unknown row types, bad tones, oversize strings/rows and actions
/// not in `known_actions` are errors. Text values are normalised to strings.
pub fn parse_state(stdout: &str, known_actions: &[&str]) -> Result<ExtState, String> {
    let mut st: ExtState = serde_json::from_str(stdout.trim()).map_err(|e| format!("invalid state JSON: {e}"))?;
    if st.rows.len() > MAX_ROWS {
        return Err(format!("more than {MAX_ROWS} rows"));
    }
    if let Some(s) = &st.summary {
        chk("summary", s)?;
    }
    for r in &mut st.rows {
        let act = |a: &str| -> Result<(), String> {
            if known_actions.contains(&a) { Ok(()) } else { Err(format!("row references unknown action `{a}`")) }
        };
        match r {
            Row::Text { label, value, .. } => {
                chk("label", label)?;
                let s = match value.take() {
                    None | Some(Value::Null) => String::new(),
                    Some(Value::String(s)) => s,
                    Some(v @ (Value::Number(_) | Value::Bool(_))) => v.to_string(),
                    Some(_) => return Err("text value must be a string, number or bool".into()),
                };
                chk("value", &s)?;
                *value = Some(Value::String(s));
            }
            Row::Toggle { label, action, .. } | Row::Button { label, action } => {
                chk("label", label)?;
                act(action)?;
            }
            Row::Progress { label, value, .. } => {
                chk("label", label)?;
                if !value.is_finite() || !(0.0..=1.0).contains(value) {
                    return Err("progress value must be between 0 and 1".into());
                }
            }
            Row::Chips { label, options, value, action } => {
                chk("label", label)?;
                if options.is_empty() || options.len() > 12 {
                    return Err("chips need 1..=12 options".into());
                }
                for o in options.iter() {
                    chk("option", o)?;
                }
                if let Some(v) = value {
                    chk("value", v)?;
                }
                act(action)?;
            }
            Row::Input { label, value, action } => {
                chk("label", label)?;
                if let Some(v) = value {
                    chk("value", v)?;
                }
                act(action)?;
            }
        }
    }
    Ok(st)
}

// ── Runtime module ──────────────────────────────────────────────────────

#[derive(Default)]
struct Cached {
    state: Option<ExtState>,
    error: Option<String>,
    updated_at: Option<u64>,
}

#[derive(Default)]
struct Ctl {
    stop: bool,
    refresh: bool,
}

struct Worker {
    ctl: Arc<(Mutex<Ctl>, Condvar)>,
    handle: JoinHandle<()>,
}

pub struct ExtensionModule {
    manifest: &'static ModuleManifest,
    pub spec: Arc<ExtSpec>,
    pub author: Option<String>,
    pub fingerprint: u64,
    cached: Arc<Mutex<Cached>>,
    worker: Mutex<Option<Worker>>,
}

fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

impl ExtensionModule {
    pub fn new(p: Parsed) -> Self {
        Self {
            manifest: manifest_for(&p),
            spec: Arc::new(p.spec),
            author: p.author,
            fingerprint: p.fingerprint,
            cached: Arc::new(Mutex::new(Cached::default())),
            worker: Mutex::new(None),
        }
    }

    /// Ask the poll thread for an immediate state refresh.
    pub fn refresh(&self) {
        if let Some(w) = self.worker.lock().unwrap().as_ref() {
            let (m, cv) = &*w.ctl;
            m.lock().unwrap().refresh = true;
            cv.notify_all();
        }
    }

    pub fn run_action(&self, action: &str, value: Option<&str>) -> Result<(), String> {
        let r = self.spec.run_action(action, value, ACTION_TIMEOUT);
        self.refresh();
        r
    }

    pub fn commands(&self) -> Vec<CommandInfo> {
        let mut v = Vec::new();
        if let Some(s) = &self.spec.state {
            v.push(CommandInfo { kind: "state", id: None, argv: s.command.clone() });
        }
        for a in &self.spec.actions {
            v.push(CommandInfo { kind: "action", id: Some(a.id.clone()), argv: a.command.clone() });
        }
        v
    }
}

fn poll_loop(spec: Arc<ExtSpec>, cached: Arc<Mutex<Cached>>, ctl: Arc<(Mutex<Ctl>, Condvar)>) {
    let interval = Duration::from_secs(spec.state.as_ref().map(|s| s.interval_secs).unwrap_or(5));
    loop {
        let res = spec.run_state(STATE_TIMEOUT);
        {
            let mut c = cached.lock().unwrap();
            match res {
                Ok(s) => {
                    c.state = Some(s);
                    c.error = None;
                }
                Err(e) => c.error = Some(e),
            }
            c.updated_at = Some(now_secs());
        }
        let (m, cv) = &*ctl;
        let mut g = m.lock().unwrap();
        if g.stop {
            return;
        }
        if !g.refresh {
            g = cv.wait_timeout_while(g, interval, |c| !c.stop && !c.refresh).unwrap().0;
        }
        if g.stop {
            return;
        }
        g.refresh = false;
    }
}

impl Module for ExtensionModule {
    fn manifest(&self) -> &'static ModuleManifest {
        self.manifest
    }

    fn start(&self, _ctx: &ModuleCtx) -> Result<(), String> {
        let mut w = self.worker.lock().unwrap();
        if w.is_some() || self.spec.state.is_none() {
            return Ok(());
        }
        let ctl = Arc::new((Mutex::new(Ctl::default()), Condvar::new()));
        let (spec, cached, c2) = (self.spec.clone(), self.cached.clone(), ctl.clone());
        let handle = std::thread::Builder::new()
            .name(format!("ext-{}", self.spec.id))
            .spawn(move || poll_loop(spec, cached, c2))
            .map_err(|e| e.to_string())?;
        *w = Some(Worker { ctl, handle });
        Ok(())
    }

    fn stop(&self) {
        if let Some(w) = self.worker.lock().unwrap().take() {
            {
                let (m, cv) = &*w.ctl;
                m.lock().unwrap().stop = true;
                cv.notify_all();
            }
            let _ = w.handle.join();
        }
    }

    fn popover_state(&self) -> Value {
        let c = self.cached.lock().unwrap();
        json!({
            "summary": c.state.as_ref().and_then(|s| s.summary.clone()),
            "rows": c.state.as_ref().map(|s| s.rows.clone()).unwrap_or_default(),
            "error": c.error,
            "updated_at": c.updated_at,
        })
    }

    fn as_extension(&self) -> Option<&ExtensionModule> {
        Some(self)
    }
}

// ── Scanning ────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize)]
pub struct CommandInfo {
    /// "state" or "action".
    pub kind: &'static str,
    pub id: Option<String>,
    pub argv: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ExtensionInfo {
    /// Module id (the folder name for invalid folders).
    pub id: String,
    pub name: String,
    pub description: String,
    pub version: String,
    pub author: Option<String>,
    pub category: Option<Category>,
    pub dir: String,
    pub valid: bool,
    pub error: Option<String>,
    pub permissions: Vec<Permission>,
    pub commands: Vec<CommandInfo>,
    pub installed: bool,
}

/// Last scan result, for `extensions_list`.
static INFOS: Lazy<Mutex<Vec<ExtensionInfo>>> = Lazy::new(|| Mutex::new(Vec::new()));

/// Scan `root` for extension folders. Returns descriptors for every folder
/// (valid or not) and a module per valid one. Runs nothing.
pub fn scan_dir(root: &Path, builtin_ids: &[&str], data_root: &Path) -> (Vec<ExtensionInfo>, Vec<Arc<ExtensionModule>>) {
    let mut infos = Vec::new();
    let mut mods: Vec<Arc<ExtensionModule>> = Vec::new();
    let mut entries: Vec<PathBuf> = fs::read_dir(root)
        .map(|rd| rd.flatten().map(|e| e.path()).filter(|p| p.is_dir() && p.join("module.toml").is_file()).collect())
        .unwrap_or_default();
    entries.sort();
    for dir in entries {
        let folder = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let dir_s = dir.to_string_lossy().into_owned();
        let bad = |error: String| ExtensionInfo {
            id: folder.clone(),
            name: folder.clone(),
            description: String::new(),
            version: String::new(),
            author: None,
            category: None,
            dir: dir_s.clone(),
            valid: false,
            error: Some(error),
            permissions: vec![],
            commands: vec![],
            installed: false,
        };
        match parse_dir(&dir, builtin_ids, data_root) {
            Err(e) => infos.push(bad(e)),
            Ok(p) => {
                if mods.iter().any(|m| m.spec.id == p.spec.id) {
                    infos.push(bad(format!("duplicate id `{}`", p.spec.id)));
                    continue;
                }
                let m = Arc::new(ExtensionModule::new(p));
                let man = m.manifest();
                infos.push(ExtensionInfo {
                    id: man.id.to_string(),
                    name: man.name.to_string(),
                    description: man.description.to_string(),
                    version: man.version.to_string(),
                    author: m.author.clone(),
                    category: Some(man.category),
                    dir: dir_s,
                    valid: true,
                    error: None,
                    permissions: man.permissions.to_vec(),
                    commands: m.commands(),
                    installed: false,
                });
                mods.push(m);
            }
        }
    }
    (infos, mods)
}

/// Scan the real extensions directory (used by the Host).
pub fn scan(builtin_ids: &[&str]) -> Vec<Arc<ExtensionModule>> {
    let (Some(root), Some(data)) = (extensions_dir(), data_root()) else { return vec![] };
    let (infos, mods) = scan_dir(&root, builtin_ids, &data);
    *INFOS.lock().unwrap() = infos;
    mods
}

// ── Tauri commands ──────────────────────────────────────────────────────

#[tauri::command]
pub fn extensions_list() -> Vec<ExtensionInfo> {
    let st = super::state::load();
    let mut v = INFOS.lock().unwrap().clone();
    for i in &mut v {
        i.installed = i.valid && st.is_installed(&i.id);
    }
    v
}

#[tauri::command]
pub fn extensions_rescan() -> Vec<ExtensionInfo> {
    super::HOST.rescan_extensions();
    extensions_list()
}

#[tauri::command]
pub fn extensions_run_action(id: String, action: String, value: Option<String>) -> Result<(), String> {
    let st = super::state::load();
    if !st.is_enabled(&id) {
        return Err("module is not installed and enabled".into());
    }
    let m = super::HOST.module(&id).ok_or("unknown module")?;
    let e = m.as_extension().ok_or("not an extension")?;
    e.run_action(&action, value.as_deref())
}

const README: &str = "Prism extensions\n\
================\n\n\
Each sub-folder here that contains a module.toml is a third-party module.\n\
It appears in Prism -> Features -> Third-party, where you review its permissions\n\
and commands before installing it. Nothing runs until you install it.\n\n\
Minimal module.toml:\n\n\
  id = \"my-module\"\n\
  name = \"My module\"\n\
  description = \"What it does\"\n\
  version = \"0.1.0\"\n\
  category = \"tools\"\n\
  permissions = [\"run:./state.sh\"]\n\
  [state]\n\
  command = [\"./state.sh\"]   # prints JSON: {\"summary\":\"hi\",\"rows\":[{\"type\":\"text\",\"label\":\"A\",\"value\":\"B\"}]}\n\n\
Every command must be inside the folder and listed under run:. Full format,\n\
row types and the security model: docs/extensions.md in the Prism repository.\n";

#[tauri::command]
pub fn extensions_open_dir() -> Result<(), String> {
    let root = extensions_dir().ok_or("no data directory")?;
    fs::create_dir_all(&root).map_err(|e| e.to_string())?;
    let readme = root.join("README.txt");
    if !readme.exists() {
        fs::write(&readme, README).map_err(|e| e.to_string())?;
    }
    Command::new("xdg-open").arg(&root).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map_err(|e| format!("xdg-open: {e}"))?;
    Ok(())
}

/// Uninstall an extension module (its folder stays). Settings are dropped.
#[tauri::command]
pub fn extensions_remove(id: String) -> Result<(), String> {
    super::HOST.uninstall(&id, false)
}

/// Move an extension's folder to the trash (`gio trash`). The module must be
/// uninstalled first; the folder must be a direct child of the extensions dir.
#[tauri::command]
pub fn extensions_delete_files(id: String) -> Result<(), String> {
    let root = extensions_dir().ok_or("no data directory")?.canonicalize().map_err(|e| e.to_string())?;
    let info = INFOS.lock().unwrap().iter().find(|i| i.id == id).cloned().ok_or("unknown extension")?;
    if super::state::load().is_installed(&id) {
        return Err("uninstall the module first".into());
    }
    let dir = PathBuf::from(&info.dir).canonicalize().map_err(|e| e.to_string())?;
    if dir.parent() != Some(root.as_path()) {
        return Err("folder is not inside the extensions directory".into());
    }
    if !super::which("gio") {
        return Err("`gio` is not installed; delete the folder manually".into());
    }
    let st = Command::new("gio").arg("trash").arg(&dir).stdin(Stdio::null()).output().map_err(|e| e.to_string())?;
    if !st.status.success() {
        return Err(format!("gio trash failed: {}", String::from_utf8_lossy(&st.stderr).trim()));
    }
    super::HOST.rescan_extensions();
    Ok(())
}

// ── Tests ───────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::sync::atomic::AtomicUsize;

    static N: AtomicUsize = AtomicUsize::new(0);

    fn tmp() -> PathBuf {
        let d = std::env::temp_dir().join(format!("prism-ext-test-{}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn script(dir: &Path, name: &str, body: &str) {
        let p = dir.join(name);
        fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
        fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn write_toml(dir: &Path, text: &str) {
        fs::write(dir.join("module.toml"), text).unwrap();
    }

    const GOOD: &str = r#"
id = "demo"
name = "Demo"
description = "d"
version = "0.1.0"
category = "tools"
author = "me"
permissions = ["notifications", "network:weather", "files_read:~/Documents", "files_write:~/.cache/x", "process_kill", "run:./state.sh, ./act.sh", "dance"]
[state]
command = ["./state.sh"]
interval_secs = 2
[[actions]]
id = "toggle"
command = ["./act.sh", "{value}"]
"#;

    fn good_ext() -> (PathBuf, PathBuf) {
        let d = tmp();
        write_toml(&d, GOOD);
        script(&d, "state.sh", r#"echo '{"summary":"hi","rows":[{"type":"toggle","label":"T","value":true,"action":"toggle"}],"extra":1}'"#);
        script(&d, "act.sh", "echo \"$1\" > \"$PRISM_DATA_DIR/last\"");
        (d, tmp())
    }

    #[test]
    fn parses_good_manifest() {
        let (d, data) = good_ext();
        let p = parse_dir(&d, &["sysinfo"], &data).unwrap();
        assert_eq!(p.spec.id, "demo");
        assert_eq!(p.category, Category::Tools);
        assert_eq!(p.spec.state.as_ref().unwrap().interval_secs, 2);
        assert_eq!(p.spec.run, vec!["state.sh", "act.sh"]);
        assert_eq!(p.author.as_deref(), Some("me"));
    }

    #[test]
    fn rejects_bad_ids_and_collisions() {
        let data = tmp();
        for id in ["Bad", "has space", "../x", "", "a_b"] {
            let d = tmp();
            write_toml(&d, &GOOD.replace("id = \"demo\"", &format!("id = \"{id}\"")));
            assert!(parse_dir(&d, &[], &data).is_err(), "{id}");
        }
        let d = tmp();
        write_toml(&d, GOOD);
        let e = parse_dir(&d, &["demo"], &data).unwrap_err();
        assert!(e.contains("collides"), "{e}");
    }

    #[test]
    fn requires_run_coverage_and_sane_fields() {
        let data = tmp();
        let d = tmp();
        write_toml(&d, &GOOD.replace("run:./state.sh, ./act.sh", "run:./state.sh"));
        let e = parse_dir(&d, &[], &data).unwrap_err();
        assert!(e.contains("act.sh") && e.contains("run:"), "{e}");
        write_toml(&d, &GOOD.replace("interval_secs = 2", "interval_secs = 1"));
        assert!(parse_dir(&d, &[], &data).is_err());
        write_toml(&d, &GOOD.replace("category = \"tools\"", "category = \"nope\""));
        assert!(parse_dir(&d, &[], &data).is_err());
        write_toml(&d, &GOOD.replace("[\"./act.sh\", \"{value}\"]", "[\"{value}\"]"));
        assert!(parse_dir(&d, &[], &data).is_err());
        write_toml(&d, &GOOD.replace("[\"./state.sh\"]", "[\"../state.sh\"]"));
        assert!(parse_dir(&d, &[], &data).is_err());
    }

    #[test]
    fn permission_mapping() {
        assert!(matches!(map_permission("notifications"), Permission::Notifications));
        assert!(matches!(map_permission("process_kill"), Permission::ProcessKill));
        assert!(matches!(map_permission("files_read:~/Documents"), Permission::FilesRead("~/Documents")));
        assert!(matches!(map_permission("files_write:~/.cache/x"), Permission::FilesWrite("~/.cache/x")));
        assert!(matches!(map_permission("network:weather"), Permission::Network("weather")));
        assert!(matches!(map_permission("run:./a.sh"), Permission::Custom("Runs: ./a.sh")));
        assert!(matches!(map_permission("dance"), Permission::Custom("dance")));
        assert!(matches!(map_permission("files_read"), Permission::Custom("files_read")));
        assert_eq!(serde_json::to_value(map_permission("dance")).unwrap()["kind"], "custom");
    }

    #[test]
    fn manifest_leak_is_cached() {
        let (d, data) = good_ext();
        let a = ExtensionModule::new(parse_dir(&d, &[], &data).unwrap());
        let b = ExtensionModule::new(parse_dir(&d, &[], &data).unwrap());
        assert!(std::ptr::eq(a.manifest(), b.manifest()));
        assert_eq!(a.manifest().route, "extension/demo");
        assert_eq!(a.manifest().popover.unwrap().component, "external");
        assert_eq!(a.manifest().permissions.len(), 7);
    }

    #[test]
    fn path_escapes_rejected() {
        let (d, data) = good_ext();
        assert!(resolve_exec(&d, "./state.sh").is_ok());
        assert!(resolve_exec(&d, d.join("state.sh").to_str().unwrap()).is_ok());
        assert!(resolve_exec(&d, "../x").unwrap_err().contains(".."));
        assert!(resolve_exec(&d, "sub/../../x").is_err());
        assert!(resolve_exec(&d, "/bin/sh").unwrap_err().contains("outside"));
        assert!(resolve_exec(&d, "sh").is_err(), "no PATH lookup");
        // symlink leaving the folder
        std::os::unix::fs::symlink("/bin/sh", d.join("evil.sh")).unwrap();
        assert!(resolve_exec(&d, "./evil.sh").unwrap_err().contains("outside"));
        // allow-list: a real in-folder script not in run: is refused
        script(&d, "other.sh", "true");
        let p = parse_dir(&d, &[], &data).unwrap();
        assert!(p.spec.authorize("./other.sh").unwrap_err().contains("run:"));
        assert!(p.spec.authorize("./act.sh").is_ok());
        assert!(run_command(&p.spec, &["./other.sh".into()], STATE_TIMEOUT).is_err());
    }

    #[test]
    fn substitution_never_splits() {
        let argv: Vec<String> = vec!["./act.sh".into(), "{value}".into(), "--x={value}".into()];
        let out = substitute(&argv, Some("a b; rm -rf /"));
        assert_eq!(out, vec!["./act.sh", "a b; rm -rf /", "--x=a b; rm -rf /"]);
        assert_eq!(substitute(&argv, None)[1], "");
    }

    #[test]
    fn action_value_stays_one_argument() {
        let (d, data) = good_ext();
        script(&d, "act.sh", "echo \"$#|$1\" > \"$PRISM_DATA_DIR/last\"");
        let p = parse_dir(&d, &[], &data).unwrap();
        p.spec.run_action("toggle", Some("a b; rm -rf /"), ACTION_TIMEOUT).unwrap();
        assert_eq!(fs::read_to_string(data.join("demo/last")).unwrap().trim(), "1|a b; rm -rf /");
        assert!(p.spec.run_action("nope", None, ACTION_TIMEOUT).is_err());
    }

    #[test]
    fn state_validation() {
        let acts = ["toggle", "go"];
        let ok = r#"{"summary":"s","rows":[
          {"type":"text","label":"T","value":21,"tone":"ok","unknown":1},
          {"type":"toggle","label":"E","value":true,"action":"toggle"},
          {"type":"button","label":"B","action":"go"},
          {"type":"progress","label":"D","value":0.57},
          {"type":"chips","label":"M","options":["A","B"],"value":"A","action":"go"},
          {"type":"input","label":"N","value":"","action":"go"}],"future":true}"#;
        let st = parse_state(ok, &acts).unwrap();
        assert_eq!(st.rows.len(), 6);
        assert!(matches!(&st.rows[0], Row::Text { value: Some(Value::String(s)), .. } if s == "21"));
        let too_long = "x".repeat(201);
        assert!(parse_state(&format!(r#"{{"summary":"{too_long}"}}"#), &acts).is_err());
        assert!(parse_state(&format!(r#"{{"rows":[{{"type":"text","label":"{too_long}"}}]}}"#), &acts).is_err());
        let many = vec![r#"{"type":"text","label":"a"}"#; 51].join(",");
        assert!(parse_state(&format!(r#"{{"rows":[{many}]}}"#), &acts).is_err());
        assert!(parse_state(r#"{"rows":[{"type":"text","label":"a","tone":"purple"}]}"#, &acts).is_err());
        assert!(parse_state(r#"{"rows":[{"type":"marquee","label":"a"}]}"#, &acts).is_err());
        assert!(parse_state(r#"{"rows":[{"type":"button","label":"a","action":"rm"}]}"#, &acts).is_err());
        assert!(parse_state(r#"{"rows":[{"type":"progress","label":"a","value":1.5}]}"#, &acts).is_err());
        assert!(parse_state("not json", &acts).is_err());
    }

    #[test]
    fn timeout_kills_child_tree() {
        let (d, data) = good_ext();
        script(&d, "state.sh", "sleep 10");
        let p = parse_dir(&d, &[], &data).unwrap();
        let t = Instant::now();
        let e = run_command(&p.spec, &["./state.sh".into()], Duration::from_millis(300)).unwrap_err();
        assert!(e.contains("timed out"), "{e}");
        assert!(t.elapsed() < Duration::from_secs(3), "{:?}", t.elapsed());
    }

    #[test]
    fn output_cap() {
        let (d, data) = good_ext();
        script(&d, "state.sh", "yes aaaaaaaaaaaaaaaaaaaa");
        let p = parse_dir(&d, &[], &data).unwrap();
        let e = run_command(&p.spec, &["./state.sh".into()], Duration::from_secs(5)).unwrap_err();
        assert!(e.contains("exceeds"), "{e}");
    }

    #[test]
    fn env_is_whitelisted() {
        let (d, data) = good_ext();
        std::env::set_var("PRISM_TEST_SECRET", "leak");
        script(&d, "state.sh", "env");
        let p = parse_dir(&d, &[], &data).unwrap();
        let out = run_command(&p.spec, &["./state.sh".into()], Duration::from_secs(5)).unwrap();
        let mut allowed: Vec<&str> = ENV_WHITELIST.to_vec();
        allowed.extend(["PRISM_EXTENSION_DIR", "PRISM_DATA_DIR", "PWD", "SHLVL", "_", "OLDPWD"]);
        for line in out.lines() {
            let k = line.split('=').next().unwrap();
            assert!(allowed.contains(&k), "unexpected env var {k}");
        }
        assert!(out.contains("PRISM_EXTENSION_DIR="));
        assert!(out.contains(&format!("PRISM_DATA_DIR={}", data.join("demo").display())));
        assert!(!out.contains("PRISM_TEST_SECRET"));
    }

    #[test]
    fn full_poll_cycle() {
        let root = tmp();
        let d = root.join("demo");
        fs::create_dir_all(&d).unwrap();
        write_toml(&d, GOOD);
        script(&d, "state.sh", r#"echo '{"summary":"hi","rows":[{"type":"toggle","label":"T","value":true,"action":"toggle"}],"extra":1}'"#);
        script(&d, "act.sh", "echo \"$1\" > \"$PRISM_DATA_DIR/last\"");
        let data = tmp();
        let (infos, mods) = scan_dir(&root, &[], &data);
        let m = mods.iter().find(|m| m.spec.id == "demo").expect("scanned");
        assert!(infos.iter().any(|i| i.id == "demo" && i.valid && i.commands.len() == 2));
        let ctx = ModuleCtx { emit: Arc::new(|_, _| {}), app: None };
        m.start(&ctx).unwrap();
        let t = Instant::now();
        let v = loop {
            let v = m.popover_state();
            if v["updated_at"].is_u64() || t.elapsed() > Duration::from_secs(5) {
                break v;
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        assert_eq!(v["summary"], "hi");
        assert_eq!(v["rows"][0]["type"], "toggle");
        assert!(v["error"].is_null(), "{v}");
        // an action triggers an immediate refresh and stop joins the thread
        script(&d, "state.sh", r#"echo '{"summary":"second"}'"#);
        m.run_action("toggle", Some("1")).unwrap();
        let t = Instant::now();
        while m.popover_state()["summary"] != "second" && t.elapsed() < Duration::from_secs(1) {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(m.popover_state()["summary"], "second", "{}", m.popover_state());
        m.stop();
        assert!(m.worker.lock().unwrap().is_none());
    }

    #[test]
    fn scan_reports_invalid_folders() {
        let root = tmp();
        let bad = root.join("broken");
        fs::create_dir_all(&bad).unwrap();
        write_toml(&bad, "id = \"BAD\"\nname='x'\ncategory='tools'");
        let (infos, mods) = scan_dir(&root, &[], &tmp());
        assert!(mods.is_empty());
        assert_eq!(infos.len(), 1);
        assert!(!infos[0].valid && infos[0].error.is_some());
    }
}
