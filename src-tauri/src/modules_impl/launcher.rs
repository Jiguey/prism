//! Launcher: a KRunner plugin (D-Bus runner) so Prism results — saved
//! commands, notes, module toggles, Prism pages — appear inside the real
//! KRunner.
//!
//! How it works (spec §6.1 option 1, after the M0 finding that KRunner's own
//! D-Bus API returns no results): KRunner loads third-party *D-Bus runners*
//! from `krunner/dbusplugins/*.desktop`. Each one names a bus service and an
//! object path implementing `org.kde.krunner1` (see
//! `/usr/share/dbus-1/interfaces/kf6_org.kde.krunner1.xml`). On install Prism
//! journals such a file; while the module is enabled Prism owns
//! `org.prism.Runner` and answers `Match`/`Run` in-process.
//!
//! Saved commands are *copied* to the clipboard, never executed.

use crate::modules::{
    self, journal::Journal, Category, Module, ModuleCtx, ModuleManifest, Permission, Requirement,
    Touch, HOST,
};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use zbus::zvariant::{OwnedValue, Value as ZValue};

pub static MANIFEST: ModuleManifest = ModuleManifest {
    id: "launcher",
    name: "Launcher",
    description: "Adds Prism results to KRunner: saved commands, notes, module quick toggles.",
    category: Category::Launcher,
    version: "0.1.0",
    background: true,
    // KRunner is D-Bus-activated and not always running, so the binary (not
    // the bus name) is the right availability test.
    requires: &[Requirement::Binary("krunner")],
    permissions: &[
        Permission::SessionDBus("org.kde.krunner"),
        Permission::FilesRead("~/.local/share/prism/modules/notes"),
    ],
    touches: &[
        Touch::File("~/.local/share/krunner/dbusplugins/prism.desktop"),
        Touch::DBusName("org.prism.Runner"),
    ],
    popover: None,
    route: "launcher",
};

pub const SERVICE_NAME: &str = "org.prism.Runner";
pub const OBJECT_PATH: &str = "/runner";
const KRUNNER_NAME: &str = "org.kde.krunner";
const MAX_RESULTS: usize = 8;
/// `KRunner::QueryMatch` category relevance ints carried in the `Type` slot
/// of a remote match (KF6 `CategoryRelevance::Highest` / `High`; same values
/// as KF5 `ExactMatch` / `PossibleMatch`).
const TYPE_EXACT: i32 = 100;
const TYPE_POSSIBLE: i32 = 70;

type EmitFn = Arc<dyn Fn(&str, Value) + Send + Sync>;

// ── Plugin registration ─────────────────────────────────────────────────

/// Where KRunner looks for user D-Bus runner plugins.
pub fn plugin_path() -> Option<PathBuf> {
    dirs::data_dir().map(|d| plugin_path_in(&d))
}

fn plugin_path_in(data_dir: &Path) -> PathBuf {
    data_dir.join("krunner").join("dbusplugins").join("prism.desktop")
}

/// The `.desktop` file that registers Prism as a KRunner D-Bus runner.
/// Keys follow the shipped Plasma 6 plugins in `/usr/share/krunner/dbusplugins`.
pub fn plugin_desktop_contents() -> String {
    let lines = [
        "[Desktop Entry]",
        "Type=Service",
        "Name=Prism",
        "Comment=Saved commands, notes and quick toggles from Prism",
        "Icon=applications-graphics",
        "X-KDE-PluginInfo-Name=prism",
        "X-KDE-PluginInfo-Author=Prism",
        "X-KDE-PluginInfo-Version=0.1",
        "X-KDE-PluginInfo-EnabledByDefault=true",
        "X-KDE-ServiceTypes=Plasma/Runner",
        "X-Plasma-API=DBus",
        "X-Plasma-DBusRunner-Service=org.prism.Runner",
        "X-Plasma-DBusRunner-Path=/runner",
        "X-Plasma-Request-Actions-Once=true",
        "X-Plasma-Runner-Min-Letter-Count=2",
        "X-Plasma-Runner-Syntaxes=cmd :q:,prism :q:,prism enable :q:,prism disable :q:,:q:",
        "X-Plasma-Runner-Syntax-Descriptions=Finds a saved command and copies it to the clipboard,Opens the Prism page or module named :q:,Enables the Prism module named :q:,Disables the Prism module named :q:,Finds saved commands and notes whose name contains :q:",
    ];
    let mut s = lines.join("\n");
    s.push('\n');
    s
}

// ── Saved commands (Commands.md) ────────────────────────────────────────

/// One entry of the Notes module's `Commands.md`. Parsed independently here
/// so the launcher keeps working even if the Notes module changes shape.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SavedCommand {
    pub title: String,
    pub slug: String,
    pub tags: Vec<String>,
    pub description: String,
    pub command: String,
}

impl SavedCommand {
    pub fn has_placeholders(&self) -> bool {
        self.command.contains("{{") && self.command.contains("}}")
    }
}

/// Tolerant parser for the fixed format:
///
/// ````text
/// ## Title
/// tags: a, b            (optional)
/// one-line description  (optional)
/// ```sh
/// command (may span lines, may contain {{placeholders}})
/// ```
/// ````
///
/// Anything before the first `## ` heading is ignored. Only the first fenced
/// block of an entry is the command; entries without a command are dropped.
pub fn parse_commands_md(src: &str) -> Vec<SavedCommand> {
    let mut out: Vec<SavedCommand> = Vec::new();
    let mut cur: Option<SavedCommand> = None;
    let mut in_fence = false;
    let mut fences_seen = 0usize;

    fn finish(c: Option<SavedCommand>, out: &mut Vec<SavedCommand>) {
        if let Some(c) = c {
            if !c.command.trim().is_empty() {
                out.push(c);
            }
        }
    }

    for raw in src.lines() {
        let line = raw.trim_end();
        if in_fence {
            if line.trim_start().starts_with("```") {
                in_fence = false;
                continue;
            }
            if fences_seen == 1 {
                if let Some(c) = cur.as_mut() {
                    if !c.command.is_empty() {
                        c.command.push('\n');
                    }
                    c.command.push_str(line);
                }
            }
            continue;
        }
        if let Some(title) = line.strip_prefix("## ") {
            finish(cur.take(), &mut out);
            fences_seen = 0;
            cur = Some(SavedCommand { title: title.trim().to_string(), ..Default::default() });
            continue;
        }
        if line.trim_start().starts_with("```") {
            in_fence = true;
            fences_seen += 1;
            continue;
        }
        let Some(c) = cur.as_mut() else { continue };
        let t = line.trim();
        if t.is_empty() {
            continue;
        }
        let lower = t.to_lowercase();
        if let Some(tags) = lower.strip_prefix("tags:") {
            c.tags = tags.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
        } else if c.description.is_empty() && fences_seen == 0 {
            c.description = t.to_string();
        }
    }
    finish(cur.take(), &mut out);

    // Stable, unique slugs so a match id survives until the file changes.
    let mut seen: HashMap<String, usize> = HashMap::new();
    for c in &mut out {
        let base = slugify(&c.title);
        let n = seen.entry(base.clone()).or_insert(0);
        *n += 1;
        c.slug = if *n == 1 { base } else { format!("{base}-{n}") };
    }
    out
}

pub fn slugify(s: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for ch in s.chars() {
        if ch.is_alphanumeric() {
            out.extend(ch.to_lowercase());
            dash = false;
        } else if !dash && !out.is_empty() {
            out.push('-');
            dash = true;
        }
    }
    let out = out.trim_end_matches('-').to_string();
    if out.is_empty() { "untitled".into() } else { out }
}

// ── Match sources ───────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteRef {
    /// File stem (`Commands` for `Commands.md`).
    pub name: String,
    pub path: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModRef {
    pub id: String,
    pub name: String,
    pub enabled: bool,
}

/// Prism pages reachable with `prism <page>`.
pub const PAGES: &[(&str, &str)] = &[
    ("general", "/general"),
    ("appearance", "/appearance"),
    ("applications", "/applications"),
    ("modules", "/modules"),
    ("permissions", "/permissions"),
    ("icons", "/icons"),
    ("themes", "/themes"),
    ("sounds", "/sounds"),
    ("settings", "/settings"),
];

/// Everything a match session can answer from. Loaded fresh per `Match`
/// call: the files are tiny and this avoids any watcher/cache invalidation.
#[derive(Debug, Clone, Default)]
pub struct Sources {
    pub commands: Vec<SavedCommand>,
    pub notes: Vec<NoteRef>,
    pub modules: Vec<ModRef>,
}

fn notes_dir() -> Option<PathBuf> {
    modules::journal::data_dir("notes")
}

impl Sources {
    pub fn load() -> Self {
        let mut s = Sources::default();
        if let Some(dir) = notes_dir() {
            s.commands = fs::read_to_string(dir.join("Commands.md"))
                .map(|t| parse_commands_md(&t))
                .unwrap_or_default();
            if let Ok(rd) = fs::read_dir(&dir) {
                for e in rd.flatten() {
                    let p = e.path();
                    if p.extension().and_then(|x| x.to_str()) != Some("md") {
                        continue;
                    }
                    if let Some(stem) = p.file_stem().and_then(|x| x.to_str()) {
                        s.notes.push(NoteRef { name: stem.to_string(), path: p.clone() });
                    }
                }
                s.notes.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
            }
        }
        let st = modules::state::load();
        s.modules = HOST
            .manifests()
            .into_iter()
            .filter(|m| st.is_installed(m.id))
            .map(|m| ModRef { id: m.id.to_string(), name: m.name.to_string(), enabled: st.is_enabled(m.id) })
            .collect();
        s
    }
}

// ── Matching ────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Hit {
    pub id: String,
    pub text: String,
    pub icon: String,
    /// `TYPE_EXACT` or `TYPE_POSSIBLE`.
    pub kind: i32,
    pub relevance: f64,
    pub subtext: String,
    /// Secondary action ids KRunner should offer for this match.
    pub actions: Vec<String>,
}

/// `"cmd"` → `Some("")`, `"cmd foo"` → `Some("foo")`, `"cmdx"` → `None`.
fn strip_trigger<'a>(q: &'a str, word: &str) -> Option<&'a str> {
    if q == word {
        return Some("");
    }
    q.strip_prefix(word).and_then(|r| r.strip_prefix(' ')).map(str::trim)
}

/// Score a name against a needle: exact / prefix hits are `TYPE_EXACT`,
/// substring hits `TYPE_POSSIBLE`, otherwise `None`.
fn score(name: &str, needle: &str) -> Option<(i32, f64)> {
    let n = name.to_lowercase();
    if needle.is_empty() {
        Some((TYPE_POSSIBLE, 0.5))
    } else if n == needle {
        Some((TYPE_EXACT, 1.0))
    } else if n.starts_with(needle) {
        Some((TYPE_EXACT, 0.9))
    } else if n.contains(needle) {
        Some((TYPE_POSSIBLE, 0.7))
    } else {
        None
    }
}

fn first_line(s: &str) -> &str {
    s.lines().next().unwrap_or("").trim()
}

fn match_commands(s: &Sources, needle: &str, explicit: bool) -> Vec<Hit> {
    let mut hits = Vec::new();
    for c in &s.commands {
        let sc = score(&c.title, needle).or_else(|| {
            if needle.is_empty() {
                return None;
            }
            if c.tags.iter().any(|t| t.to_lowercase().contains(needle)) {
                Some((TYPE_POSSIBLE, 0.6))
            } else if c.command.to_lowercase().contains(needle)
                || c.description.to_lowercase().contains(needle)
            {
                Some((TYPE_POSSIBLE, 0.5))
            } else {
                None
            }
        });
        let Some((kind, rel)) = sc else { continue };
        // Implicit (untriggered) matches rank a notch below explicit ones so
        // KRunner's own results keep the top spot for plain words.
        let rel = if explicit { rel } else { rel - 0.1 };
        let mut subtext = first_line(&c.command).to_string();
        if c.command.lines().count() > 1 {
            subtext.push_str(" …");
        }
        if c.has_placeholders() {
            subtext.push_str("  · has placeholders");
        }
        hits.push(Hit {
            id: format!("cmd:{}", c.slug),
            text: c.title.clone(),
            icon: "utilities-terminal".into(),
            kind,
            relevance: rel,
            subtext,
            actions: vec!["copy".into()],
        });
    }
    hits
}

fn match_notes(s: &Sources, needle: &str) -> Vec<Hit> {
    s.notes
        .iter()
        .filter_map(|n| {
            let (kind, rel) = score(&n.name, needle)?;
            Some(Hit {
                id: format!("note:{}", n.name),
                text: n.name.clone(),
                icon: "text-markdown".into(),
                kind,
                relevance: rel - 0.05,
                subtext: "Open in Prism Notes".into(),
                actions: vec!["copy".into()],
            })
        })
        .collect()
}

/// `want`: `Some(true)` = only "Enable …", `Some(false)` = only "Disable …",
/// `None` = whichever toggle applies to the module's current state.
fn match_modules(s: &Sources, needle: &str, want: Option<bool>) -> Vec<Hit> {
    let mut hits = Vec::new();
    for m in &s.modules {
        let Some((kind, rel)) = score(&m.name, needle) else { continue };
        let enable = match want {
            Some(w) => {
                if w == m.enabled {
                    continue;
                }
                w
            }
            None => !m.enabled,
        };
        let verb = if enable { "Enable" } else { "Disable" };
        hits.push(Hit {
            id: format!("mod:{}:{}", m.id, if enable { "on" } else { "off" }),
            text: format!("{verb} {}", m.name),
            icon: if enable { "list-add".into() } else { "list-remove".into() },
            kind,
            relevance: if want.is_some() { rel } else { rel - 0.15 },
            subtext: format!("Prism module · currently {}", if m.enabled { "enabled" } else { "disabled" }),
            actions: vec![],
        });
    }
    hits
}

fn match_pages(needle: &str) -> Vec<Hit> {
    PAGES
        .iter()
        .filter_map(|(name, route)| {
            let (kind, rel) = score(name, needle)?;
            let mut title = name.to_string();
            if let Some(f) = title.get_mut(0..1) {
                f.make_ascii_uppercase();
            }
            Some(Hit {
                id: format!("page:{name}"),
                text: format!("Open Prism › {title}"),
                icon: "applications-graphics".into(),
                kind,
                relevance: rel,
                subtext: route.to_string(),
                actions: vec![],
            })
        })
        .collect()
}

/// The whole matcher. Pure: everything it needs is in `sources`.
pub fn match_query(sources: &Sources, query: &str) -> Vec<Hit> {
    let q = query.trim();
    if q.chars().count() < 2 {
        return Vec::new();
    }
    let ql = q.to_lowercase();
    let mut hits = Vec::new();

    if let Some(rest) = strip_trigger(&ql, "cmd") {
        hits.extend(match_commands(sources, rest, true));
    } else if let Some(rest) = strip_trigger(&ql, "prism") {
        if let Some(name) = strip_trigger(rest, "enable") {
            hits.extend(match_modules(sources, name, Some(true)));
        } else if let Some(name) = strip_trigger(rest, "disable") {
            hits.extend(match_modules(sources, name, Some(false)));
        } else {
            hits.extend(match_pages(rest));
            hits.extend(match_modules(sources, rest, None));
        }
    } else {
        hits.extend(match_commands(sources, &ql, false));
        hits.extend(match_notes(sources, &ql));
        hits.extend(match_modules(sources, &ql, None));
    }

    hits.sort_by(|a, b| {
        b.kind
            .cmp(&a.kind)
            .then(b.relevance.partial_cmp(&a.relevance).unwrap_or(std::cmp::Ordering::Equal))
            .then(a.text.cmp(&b.text))
    });
    hits.truncate(MAX_RESULTS);
    hits
}

// ── Running a match ─────────────────────────────────────────────────────

fn copy_to_clipboard(text: &str) -> Result<(), String> {
    let mut child = Command::new("wl-copy")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("wl-copy: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(text.as_bytes()).map_err(|e| format!("wl-copy: {e}"))?;
    }
    // wl-copy forks a background server and the parent exits at once.
    let _ = child.wait();
    Ok(())
}

fn percent_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Perform the default (or `copy`) action for a match id. Pure apart from
/// the side effect itself, so the D-Bus handler and tests share it.
pub fn run_match(sources: &Sources, emit: &EmitFn, match_id: &str, action_id: &str) -> Result<(), String> {
    let copy = action_id == "copy";
    if let Some(slug) = match_id.strip_prefix("cmd:") {
        let c = sources.commands.iter().find(|c| c.slug == slug).ok_or("unknown command")?;
        // Copy only — never execute.
        return copy_to_clipboard(&c.command);
    }
    if let Some(name) = match_id.strip_prefix("note:") {
        let n = sources.notes.iter().find(|n| n.name == name).ok_or("unknown note")?;
        if copy {
            let body = fs::read_to_string(&n.path).map_err(|e| e.to_string())?;
            return copy_to_clipboard(&body);
        }
        emit("prism:open", json!({ "route": format!("/modules/notes?note={}", percent_encode(&n.name)) }));
        return Ok(());
    }
    if let Some(rest) = match_id.strip_prefix("mod:") {
        let (id, state) = rest.rsplit_once(':').ok_or("bad module match id")?;
        let enable = match state {
            "on" => true,
            "off" => false,
            _ => return Err("bad module match id".into()),
        };
        return HOST.set_enabled(id, enable);
    }
    if let Some(name) = match_id.strip_prefix("page:") {
        let (_, route) = PAGES.iter().find(|(n, _)| *n == name).ok_or("unknown page")?;
        emit("prism:open", json!({ "route": route }));
        return Ok(());
    }
    Err(format!("unknown match id {match_id}"))
}

// ── org.kde.krunner1 service ────────────────────────────────────────────

type RemoteMatch = (String, String, String, i32, f64, HashMap<String, OwnedValue>);

fn owned(v: ZValue<'_>) -> Option<OwnedValue> {
    OwnedValue::try_from(v).ok()
}

fn to_remote(h: Hit) -> RemoteMatch {
    let mut props = HashMap::new();
    if let Some(v) = owned(ZValue::from(h.subtext)) {
        props.insert("subtext".to_string(), v);
    }
    if let Some(v) = owned(ZValue::from(h.actions)) {
        props.insert("actions".to_string(), v);
    }
    (h.id, h.text, h.icon, h.kind, h.relevance, props)
}

struct Runner {
    emit: EmitFn,
}

#[zbus::interface(name = "org.kde.krunner1")]
impl Runner {
    /// Constant list of secondary actions: (id, text, icon).
    fn actions(&self) -> Vec<(String, String, String)> {
        vec![("copy".into(), "Copy to clipboard".into(), "edit-copy".into())]
    }

    /// Only consulted by KRunner for `X-Plasma-API=DBus2`; harmless here and
    /// keeps the plugin correct if the API key is ever bumped.
    fn config(&self) -> HashMap<String, OwnedValue> {
        let mut m = HashMap::new();
        if let Some(v) = owned(ZValue::from(2i32)) {
            m.insert("MinLetterCount".to_string(), v);
        }
        m
    }

    fn teardown(&self) {}

    fn set_activation_token(&self, _token: &str) {}

    #[zbus(name = "Match")]
    fn match_query(&self, query: &str) -> Vec<RemoteMatch> {
        let sources = Sources::load();
        match_query(&sources, query).into_iter().map(to_remote).collect()
    }

    fn run(&self, match_id: &str, action_id: &str) {
        // Off the bus executor: a toggle may stop *this* module (dropping the
        // connection we are being called on), and wl-copy blocks briefly.
        let emit = self.emit.clone();
        let (id, action) = (match_id.to_string(), action_id.to_string());
        std::thread::spawn(move || {
            let sources = Sources::load();
            if let Err(e) = run_match(&sources, &emit, &id, &action) {
                eprintln!("[launcher] run {id}/{action}: {e}");
            }
        });
    }
}

/// Own `name` on the session bus and serve the runner at `/runner`. zbus
/// drives the object server on its internal executor thread, so the returned
/// handle is all that keeps the service alive: drop it to release the name.
fn serve(name: &str, emit: EmitFn) -> Result<zbus::blocking::Connection, String> {
    let err = |e: zbus::Error| e.to_string();
    zbus::blocking::connection::Builder::session()
        .map_err(err)?
        .name(name)
        .map_err(err)?
        .serve_at(OBJECT_PATH, Runner { emit })
        .map_err(err)?
        .build()
        .map_err(err)
}

// ── Module ──────────────────────────────────────────────────────────────

#[derive(Default)]
pub struct Launcher {
    conn: Mutex<Option<zbus::blocking::Connection>>,
}

impl Module for Launcher {
    fn manifest(&self) -> &'static ModuleManifest {
        &MANIFEST
    }

    fn install(&self, j: &mut Journal) -> Result<(), String> {
        let path = plugin_path().ok_or("no XDG data dir")?;
        j.write_file(&path, plugin_desktop_contents().as_bytes())
    }

    fn start(&self, ctx: &ModuleCtx) -> Result<(), String> {
        let mut guard = self.conn.lock().unwrap();
        if guard.is_some() {
            return Ok(());
        }
        *guard = Some(serve(SERVICE_NAME, ctx.emit.clone())?);
        Ok(())
    }

    fn stop(&self) {
        let conn = self.conn.lock().unwrap().take();
        drop(conn);
    }
}

// ── Tauri commands ──────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize)]
pub struct Status {
    pub plugin_installed: bool,
    pub plugin_path: String,
    pub service_running: bool,
    pub krunner_running: bool,
}

#[tauri::command]
pub fn launcher_status() -> Status {
    let path = plugin_path();
    Status {
        plugin_installed: path.as_ref().map(|p| p.is_file()).unwrap_or(false),
        plugin_path: path.map(|p| p.to_string_lossy().into_owned()).unwrap_or_default(),
        service_running: crate::system::dbus::name_has_owner(SERVICE_NAME),
        krunner_running: crate::system::dbus::name_has_owner(KRUNNER_NAME),
    }
}

/// Quit KRunner so it re-reads its plugin list; KRunner is D-Bus-activated
/// and comes back on its shortcut. Needed once after install (or uninstall).
#[tauri::command]
pub fn launcher_restart_krunner() -> Result<(), String> {
    if modules::which("kquitapp6") {
        let out = Command::new("kquitapp6")
            .arg("krunner")
            .stdin(Stdio::null())
            .output()
            .map_err(|e| format!("kquitapp6: {e}"))?;
        if !out.status.success() && crate::system::dbus::name_has_owner(KRUNNER_NAME) {
            return Err(format!("kquitapp6 failed: {}", String::from_utf8_lossy(&out.stderr).trim()));
        }
        return Ok(());
    }
    if modules::which("krunner") {
        Command::new("krunner")
            .arg("--replace")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("krunner --replace: {e}"))?;
        return Ok(());
    }
    Err("neither kquitapp6 nor krunner is on PATH".into())
}

#[derive(Debug, Clone, Serialize)]
pub struct MatchPreview {
    pub id: String,
    pub text: String,
    pub subtext: String,
    pub icon: String,
}

/// Run the matcher in-process so the settings page can show what KRunner
/// would receive for a query.
#[tauri::command]
pub fn launcher_test_match(query: String) -> Vec<MatchPreview> {
    match_query(&Sources::load(), &query)
        .into_iter()
        .map(|h| MatchPreview { id: h.id, text: h.text, subtext: h.subtext, icon: h.icon })
        .collect()
}

// ── Tests ───────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "# Commands\n\nIntro text that is not an entry.\n\n## List ports\ntags: net, ports\nShow listening sockets\n```sh\nss -tulpn\n```\n\n## Restart service\ntags: systemd\n```sh\nsystemctl --user restart {{unit}}\necho done\n```\n\n## No command here\njust prose\n\n## List ports\n```\nlsof -i\n```\n";

    #[test]
    fn parses_commands_md() {
        let cmds = parse_commands_md(SAMPLE);
        assert_eq!(cmds.len(), 3, "{cmds:#?}");
        assert_eq!(cmds[0].title, "List ports");
        assert_eq!(cmds[0].slug, "list-ports");
        assert_eq!(cmds[0].tags, vec!["net", "ports"]);
        assert_eq!(cmds[0].description, "Show listening sockets");
        assert_eq!(cmds[0].command, "ss -tulpn");
        assert_eq!(cmds[1].command, "systemctl --user restart {{unit}}\necho done");
        assert!(cmds[1].has_placeholders());
        assert_eq!(cmds[1].description, "");
        assert_eq!(cmds[2].slug, "list-ports-2");
        assert_eq!(cmds[2].command, "lsof -i");
    }

    /// The header comment + seed the Notes module writes to a fresh
    /// `Commands.md`: the indented example inside the HTML comment must not
    /// become an entry.
    #[test]
    fn parses_notes_module_seed() {
        let seed = "# Commands\n\n<!--\nSaved commands. Prism only ever COPIES these to the clipboard; it never runs them.\n\nOne entry per `## ` heading:\n\n  ## Title\n  tags: tag1, tag2             (optional, right after the title)\n  One-line description          (optional)\n  ```sh\n  the command                   (may span several lines)\n  ```\n\nWrite placeholders as {{name}}; Prism asks for each value before copying.\n-->\n\n## Listening ports\ntags: network\nWhich process owns each listening TCP port.\n```sh\nss -ltnp\n```\n\n## User service status\ntags: systemd\nStatus of one of your user-level services.\n```sh\nsystemctl --user status {{unit}}\n```\n";
        let cmds = parse_commands_md(seed);
        assert_eq!(cmds.len(), 2, "{cmds:#?}");
        assert_eq!(cmds[0].slug, "listening-ports");
        assert_eq!(cmds[0].command, "ss -ltnp");
        assert_eq!(cmds[0].description, "Which process owns each listening TCP port.");
        assert_eq!(cmds[1].tags, vec!["systemd"]);
        assert!(cmds[1].has_placeholders());
    }

    #[test]
    fn plugin_file_has_required_keys() {
        let c = plugin_desktop_contents();
        for key in [
            "[Desktop Entry]",
            "Type=Service",
            "X-KDE-ServiceTypes=Plasma/Runner",
            "X-Plasma-API=DBus",
            "X-Plasma-DBusRunner-Service=org.prism.Runner",
            "X-Plasma-DBusRunner-Path=/runner",
            "X-Plasma-Request-Actions-Once=true",
            "X-Plasma-Runner-Min-Letter-Count=2",
        ] {
            assert!(c.contains(key), "missing {key}");
        }
        let base = Path::new("/tmp/x");
        assert_eq!(plugin_path_in(base), Path::new("/tmp/x/krunner/dbusplugins/prism.desktop"));
    }

    #[test]
    fn plugin_file_round_trips_through_a_temp_dir() {
        let dir = std::env::temp_dir().join(format!("prism-launcher-test-{}", std::process::id()));
        let path = plugin_path_in(&dir);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, plugin_desktop_contents()).unwrap();
        let back = fs::read_to_string(&path).unwrap();
        assert_eq!(back, plugin_desktop_contents());
        let _ = fs::remove_dir_all(&dir);
    }

    fn sources() -> Sources {
        Sources {
            commands: parse_commands_md(SAMPLE),
            notes: vec![
                NoteRef { name: "Commands".into(), path: "/n/Commands.md".into() },
                NoteRef { name: "Todo list".into(), path: "/n/Todo list.md".into() },
            ],
            modules: vec![
                ModRef { id: "notes".into(), name: "Notes".into(), enabled: true },
                ModRef { id: "cleaner".into(), name: "Cleaner".into(), enabled: false },
            ],
        }
    }

    #[test]
    fn matching_rules() {
        let s = sources();
        assert!(match_query(&s, "").is_empty());
        assert!(match_query(&s, "   ").is_empty());
        assert!(match_query(&s, "p").is_empty());

        let r = match_query(&s, "cmd ports");
        assert_eq!(r.len(), 2);
        assert!(r.iter().all(|h| h.id.starts_with("cmd:")));
        assert_eq!(r[0].kind, TYPE_POSSIBLE);
        assert!(r[0].subtext.contains("ss -tulpn") || r[0].subtext.contains("lsof"));

        let r = match_query(&s, "cmd");
        assert_eq!(r.len(), 3, "bare trigger lists every command");

        let r = match_query(&s, "restart");
        assert_eq!(r[0].id, "cmd:restart-service");
        assert_eq!(r[0].kind, TYPE_EXACT);
        assert!(r[0].subtext.contains("has placeholders"));
        assert!(r[0].subtext.contains("…"));

        let r = match_query(&s, "todo");
        assert_eq!(r[0].id, "note:Todo list");

        let r = match_query(&s, "prism enable clean");
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].id, "mod:cleaner:on");
        assert!(match_query(&s, "prism enable notes").is_empty(), "already enabled");
        assert_eq!(match_query(&s, "prism disable notes")[0].id, "mod:notes:off");

        let r = match_query(&s, "notes");
        assert!(r.iter().any(|h| h.id == "mod:notes:off"));

        let r = match_query(&s, "prism app");
        assert_eq!(r[0].id, "page:appearance");
        assert_eq!(r[0].subtext, "/appearance");
        assert_eq!(r[1].id, "page:applications");

        assert!(match_query(&s, "prism").len() <= MAX_RESULTS);
        assert!(match_query(&s, "prism").iter().any(|h| h.id == "page:general"));
    }

    #[test]
    fn run_emits_open_events() {
        let s = sources();
        let seen: Arc<Mutex<Vec<(String, Value)>>> = Arc::new(Mutex::new(vec![]));
        let sink = seen.clone();
        let emit: EmitFn = Arc::new(move |n, v| sink.lock().unwrap().push((n.to_string(), v)));
        run_match(&s, &emit, "page:sounds", "").unwrap();
        run_match(&s, &emit, "note:Todo list", "").unwrap();
        assert!(run_match(&s, &emit, "nope:x", "").is_err());
        let ev = seen.lock().unwrap();
        assert_eq!(ev[0].0, "prism:open");
        assert_eq!(ev[0].1["route"], "/sounds");
        assert_eq!(ev[1].1["route"], "/modules/notes?note=Todo%20list");
    }

    /// Live zbus plumbing under a *test* bus name: KRunner never sees it.
    #[test]
    fn serves_krunner1_on_the_session_bus() {
        if std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_none() {
            eprintln!("no session bus; skipping");
            return;
        }
        let name = format!("org.prism.RunnerTest{}", std::process::id());
        let emit: EmitFn = Arc::new(|_, _| {});
        let conn = serve(&name, emit).expect("own test name");
        assert!(crate::system::dbus::name_has_owner(&name));

        let client = zbus::blocking::Connection::session().unwrap();
        let proxy = zbus::blocking::Proxy::new(&client, name.as_str(), OBJECT_PATH, "org.kde.krunner1").unwrap();
        let actions: Vec<(String, String, String)> = proxy.call("Actions", &()).unwrap();
        assert_eq!(actions[0].0, "copy");
        let cfg: HashMap<String, OwnedValue> = proxy.call("Config", &()).unwrap();
        assert!(cfg.contains_key("MinLetterCount"));
        let matches: Vec<RemoteMatch> = proxy.call("Match", &("prism",)).unwrap();
        assert!(matches.iter().any(|m| m.0 == "page:general"), "{matches:?}");
        let props = &matches[0].5;
        assert!(props.contains_key("subtext"));
        let none: Vec<RemoteMatch> = proxy.call("Match", &("",)).unwrap();
        assert!(none.is_empty());
        let () = proxy.call("Teardown", &()).unwrap();
        let () = proxy.call("SetActivationToken", &("tok",)).unwrap();

        // Introspection must advertise the interface KRunner looks for.
        let xml: String = zbus::blocking::Proxy::new(&client, name.as_str(), OBJECT_PATH, "org.freedesktop.DBus.Introspectable")
            .unwrap()
            .call("Introspect", &())
            .unwrap();
        assert!(xml.contains("org.kde.krunner1"));
        assert!(xml.contains("a(sssida{sv})"));

        drop(conn);
        let released = (0..50).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(50));
            !crate::system::dbus::name_has_owner(&name)
        });
        assert!(released, "dropping the connection must release the bus name");
    }
}
