//! Uninstaller: remove a package with its unneeded deps, find leftovers in
//! ~/.config and ~/.local, and reinstall apps from the pacman repos.
//!
//! Read-only queries go through `system::pkg`; the only system changes are
//! `pacman -Rns` / `pacman -S` (via pkexec), `flatpak uninstall`, and
//! trashing leftover directories the user explicitly ticked.

use crate::modules::{which, Category, Module, ModuleManifest, Permission, Requirement};
use crate::system::{pkg, run, run_privileged};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

pub static MANIFEST: ModuleManifest = ModuleManifest {
    id: "uninstaller",
    name: "Uninstaller",
    description: "Remove apps cleanly (pacman -Rns / flatpak uninstall), find config leftovers, and reinstall from the pacman repos.",
    category: Category::Maintenance,
    version: "0.1.0",
    background: false,
    requires: &[Requirement::Binary("pacman"), Requirement::Binary("pkexec")],
    permissions: &[
        Permission::Privileged("pacman"),
        Permission::FilesRead("~/.config, ~/.local, ~/.cache, ~/.var/app"),
        Permission::FilesWrite("~/.config, ~/.local, ~/.cache, ~/.var/app (only leftovers you tick; moved to trash)"),
    ],
    touches: &[],
    popover: None,
    route: "uninstaller",
};

#[derive(Default)]
pub struct Uninstaller;

impl Module for Uninstaller {
    fn manifest(&self) -> &'static ModuleManifest {
        &MANIFEST
    }
}

// ── Types ───────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize)]
pub struct Removable {
    /// pacman package name or Flatpak application id.
    pub id: String,
    pub name: String,
    pub version: String,
    /// "pacman" | "aur" | "flatpak"
    pub source: String,
    /// pacman: explicitly installed (`pacman -Qe`). Flatpak apps are always explicit.
    pub explicit: bool,
    /// Installed size in bytes, when known.
    pub size: Option<u64>,
    /// Desktop ids of launcher entries this package provides.
    pub desktop_ids: Vec<String>,
    /// Human names of those launcher entries.
    pub app_names: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Leftover {
    pub path: String,
    pub size: u64,
    /// "config" | "data" | "state" | "cache" | "launcher"
    pub kind: String,
}

/// What a dropped/chosen path turned out to be (see `uninstaller_identify`).
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Identified {
    /// "package" | "flatpak" | "appimage" | "unknown"
    pub kind: String,
    /// pacman package name or Flatpak application id; the AppImage path for
    /// `appimage`; `None` for `unknown`.
    pub id: Option<String>,
    pub name: String,
    /// The path that was identified (for AppImages: the `.AppImage` itself,
    /// even when a launcher pointing at it was dropped).
    pub path: String,
    /// File size in bytes, for AppImages.
    pub size: Option<u64>,
    /// Lowercased tokens to scan leftovers with.
    pub leftovers_hint: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct RepoHit {
    pub name: String,
    pub version: String,
    pub description: String,
    pub installed: bool,
}

// ── Helpers ─────────────────────────────────────────────────────────────

/// Packages that must never go through `pacman -Rns` from a GUI button.
const PROTECTED: &[&str] = &[
    "base", "filesystem", "linux", "linux-firmware", "glibc", "systemd", "pacman", "bash",
    "coreutils", "util-linux", "sudo", "polkit", "dbus", "plasma-desktop", "kwin", "sddm",
];

/// Parse pacman's "12.34 MiB" / "512.00 KiB" / "42 B" into bytes.
fn parse_pacman_size(s: &str) -> Option<u64> {
    let mut it = s.split_whitespace();
    let num: f64 = it.next()?.parse().ok()?;
    let mult = match it.next().unwrap_or("B") {
        "B" => 1.0,
        "KiB" => 1024.0,
        "MiB" => 1024.0 * 1024.0,
        "GiB" => 1024.0 * 1024.0 * 1024.0,
        "TiB" => 1024.0 * 1024.0 * 1024.0 * 1024.0,
        _ => return None,
    };
    Some((num * mult).round() as u64)
}

/// Parse flatpak's "420.7 MB" / "1.2 GB" / "35.5 kB" (decimal units) into bytes.
fn parse_flatpak_size(s: &str) -> Option<u64> {
    let mut it = s.split_whitespace();
    let num: f64 = it.next()?.parse().ok()?;
    let mult = match it.next().unwrap_or("bytes") {
        "bytes" | "B" => 1.0,
        "kB" | "KB" => 1e3,
        "MB" => 1e6,
        "GB" => 1e9,
        "TB" => 1e12,
        _ => return None,
    };
    Some((num * mult).round() as u64)
}

/// Installed size of every pacman package in one `pacman -Qi` call (same
/// format as `pkg::info`, but one process instead of one per package).
fn pacman_sizes() -> HashMap<String, u64> {
    let mut map = HashMap::new();
    let Ok(out) = run("pacman", &["-Qi"]) else { return map };
    let mut name: Option<String> = None;
    for line in out.lines() {
        if line.trim().is_empty() {
            name = None;
            continue;
        }
        let Some((k, v)) = line.split_once(" : ") else { continue };
        match k.trim() {
            "Name" => name = Some(v.trim().to_string()),
            "Installed Size" => {
                if let (Some(n), Some(bytes)) = (&name, parse_pacman_size(v.trim())) {
                    map.insert(n.clone(), bytes);
                }
            }
            _ => {}
        }
    }
    map
}

/// `pacman -Qqe`: explicitly installed packages.
fn pacman_explicit() -> HashSet<String> {
    run("pacman", &["-Qqe"]).map(|s| s.lines().map(String::from).collect()).unwrap_or_default()
}

/// Flatpak app id → installed size in bytes.
fn flatpak_sizes() -> HashMap<String, u64> {
    if !which("flatpak") {
        return HashMap::new();
    }
    run("flatpak", &["list", "--app", "--columns=application,size"])
        .map(|s| {
            s.lines()
                .filter_map(|l| {
                    let (id, size) = l.split_once('\t')?;
                    Some((id.trim().to_string(), parse_flatpak_size(size.trim())?))
                })
                .collect()
        })
        .unwrap_or_default()
}

fn home() -> Result<PathBuf, String> {
    dirs::home_dir().ok_or_else(|| "cannot determine home directory".to_string())
}

/// The scan roots with their leftover kind.
fn scan_roots(home: &Path) -> Vec<(PathBuf, &'static str)> {
    vec![
        (home.join(".config"), "config"),
        (home.join(".local/share"), "data"),
        (home.join(".local/state"), "state"),
        (home.join(".cache"), "cache"),
        (home.join(".var/app"), "data"),
    ]
}

/// Lowercased match tokens for a removable: the package/app id itself plus
/// the last segment of each desktop id (`org.kde.konsole` → `konsole`).
/// Tokens shorter than 4 characters are dropped to avoid matching everything.
fn match_tokens(id: &str, desktop_ids: &[String]) -> Vec<String> {
    let mut tokens: Vec<String> = Vec::new();
    let mut push = |t: &str| {
        let t = t.trim().to_lowercase();
        if t.len() >= 4 && !tokens.contains(&t) {
            tokens.push(t);
        }
    };
    push(id);
    if let Some(last) = id.rsplit('.').next() {
        push(last);
    }
    for d in desktop_ids {
        push(d);
        if let Some(last) = d.rsplit('.').next() {
            push(last);
        }
    }
    tokens
}

/// Desktop ids that belong to a removable, from the Applications inventory:
/// launcher entries owned by pacman package `id`, or the Flatpak export
/// whose desktop id *is* `id`.
fn desktop_ids_for(id: &str) -> Vec<String> {
    crate::applications::list_installed_apps()
        .into_iter()
        .filter(|a| a.package.as_deref() == Some(id) || a.id == id)
        .map(|a| a.id)
        .collect()
}

fn leftover_at(path: PathBuf, kind: &str) -> Leftover {
    let size = match std::fs::metadata(&path) {
        Ok(m) if m.is_dir() => pkg::dir_size(&path),
        Ok(m) => m.len(),
        Err(_) => 0,
    };
    Leftover { path: path.to_string_lossy().into_owned(), size, kind: kind.to_string() }
}

/// Core leftover scan over `scan_roots`. `tokens` are matched as lowercase
/// substrings of entry names; `~/.var/app` entries match only when equal to
/// `flatpak_exact` (or, with `None`, to one of the tokens). With `launchers`
/// the user's `~/.local/share/applications` is also searched for `.desktop`
/// files whose name or `Exec=` line mentions a token.
fn scan_tokens(tokens: &[String], flatpak_exact: Option<&str>, launchers: bool) -> Result<Vec<Leftover>, String> {
    let home = home()?;
    if tokens.is_empty() {
        return Ok(vec![]);
    }
    let exact = flatpak_exact.map(str::to_lowercase);
    let mut found = Vec::new();
    for (root, kind) in scan_roots(&home) {
        let Ok(rd) = std::fs::read_dir(&root) else { continue };
        for entry in rd.flatten() {
            let name = entry.file_name().to_string_lossy().to_lowercase();
            let hit = if kind == "data" && root.ends_with(".var/app") {
                match &exact {
                    Some(id) => name == *id,
                    None => tokens.iter().any(|t| name == *t),
                }
            } else {
                tokens.iter().any(|t| name.contains(t.as_str()))
            };
            if hit {
                found.push(leftover_at(entry.path(), kind));
            }
        }
    }
    if launchers {
        let dir = home.join(".local/share/applications");
        if let Ok(rd) = std::fs::read_dir(&dir) {
            for entry in rd.flatten() {
                let path = entry.path();
                if path.extension().and_then(|e| e.to_str()) != Some("desktop") {
                    continue;
                }
                let name = entry.file_name().to_string_lossy().to_lowercase();
                let exec = desktop_entry(&path).map(|d| d.exec.to_lowercase()).unwrap_or_default();
                if tokens.iter().any(|t| name.contains(t.as_str()) || exec.contains(t.as_str())) {
                    found.push(leftover_at(path, "launcher"));
                }
            }
        }
    }
    found.sort_by(|a, b| a.path.cmp(&b.path));
    found.dedup_by(|a, b| a.path == b.path);
    Ok(found)
}

fn scan_leftovers(id: &str, desktop_ids: &[String]) -> Result<Vec<Leftover>, String> {
    scan_tokens(&match_tokens(id, desktop_ids), Some(id), false)
}

/// Normalise caller-supplied tokens the same way `match_tokens` does:
/// lowercase, trimmed, at least 4 chars, unique, at most 12 of them.
fn sanitize_tokens(tokens: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for t in tokens {
        let t = t.trim().to_lowercase();
        if t.chars().count() >= 4 && !t.contains('/') && !out.contains(&t) {
            out.push(t);
        }
        if out.len() >= 12 {
            break;
        }
    }
    out
}

// ── Identify a dropped path ─────────────────────────────────────────────

struct DesktopEntry {
    name: Option<String>,
    exec: String,
}

/// `Name=` and `Exec=` from the `[Desktop Entry]` group of a `.desktop` file.
fn desktop_entry(path: &Path) -> Option<DesktopEntry> {
    let contents = std::fs::read_to_string(path).ok()?;
    let mut in_entry = false;
    let mut d = DesktopEntry { name: None, exec: String::new() };
    for line in contents.lines().map(str::trim) {
        if line.starts_with('[') {
            in_entry = line == "[Desktop Entry]";
            continue;
        }
        if !in_entry {
            continue;
        }
        if let Some(v) = line.strip_prefix("Name=") {
            if d.name.is_none() {
                d.name = Some(v.to_string());
            }
        } else if let Some(v) = line.strip_prefix("Exec=") {
            d.exec = v.to_string();
        }
    }
    Some(d)
}

/// The program an `Exec=` line runs: the first word, skipping `env` and
/// `VAR=value` prefixes and unwrapping a double-quoted path.
fn exec_program(exec: &str) -> Option<String> {
    let mut rest = exec.trim();
    loop {
        if rest.is_empty() {
            return None;
        }
        let (tok, tail) = if let Some(stripped) = rest.strip_prefix('"') {
            let end = stripped.find('"')?;
            (stripped[..end].to_string(), stripped[end + 1..].trim_start())
        } else {
            let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
            (rest[..end].to_string(), rest[end..].trim_start())
        };
        if tok == "env" || (tok.contains('=') && !tok.starts_with('/')) {
            rest = tail;
            continue;
        }
        return Some(tok);
    }
}

/// The Flatpak app id named by an `Exec=flatpak run … <id>` line.
fn exec_flatpak_id(exec: &str) -> Option<String> {
    let words: Vec<&str> = exec.split_whitespace().collect();
    let run = words.iter().position(|w| w.ends_with("flatpak"))?;
    if words.get(run + 1) != Some(&"run") {
        return None;
    }
    words[run + 2..]
        .iter()
        .find(|w| !w.starts_with('-') && !w.starts_with('%') && w.matches('.').count() >= 2)
        .map(|w| w.to_string())
}

fn resolve_program(prog: &str) -> Option<PathBuf> {
    let p = Path::new(prog);
    if p.is_absolute() {
        return p.exists().then(|| p.to_path_buf());
    }
    if prog.contains('/') {
        return None;
    }
    std::env::var_os("PATH")?
        .to_string_lossy()
        .split(':')
        .map(|d| Path::new(d).join(prog))
        .find(|c| c.is_file())
}

/// `pacman -Qo <path>` → owning package, if any.
fn pacman_owner(path: &Path) -> Option<String> {
    let out = run("pacman", &["-Qo", &path.to_string_lossy()]).ok()?;
    let line = out.lines().find(|l| l.contains(" is owned by "))?;
    let (_, rest) = line.split_once(" is owned by ")?;
    rest.split_whitespace().next().map(String::from)
}

fn is_appimage(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).map(|e| e.eq_ignore_ascii_case("appimage")).unwrap_or(false)
}

fn is_flatpak_export(path: &Path) -> bool {
    path.to_string_lossy().contains("/flatpak/exports/")
}

const ARCH_WORDS: &[&str] = &["x86_64", "x86", "x64", "amd64", "arm64", "aarch64", "linux", "appimage"];

/// Leftover tokens for an AppImage file stem: the whole stem plus each
/// leading name segment before a version or architecture suffix
/// (`Obsidian-1.5.12` → `obsidian-1.5.12`, `obsidian`).
fn appimage_tokens(stem: &str) -> Vec<String> {
    let mut tokens: Vec<String> = Vec::new();
    let mut push = |t: &str| {
        let t = t.trim().to_lowercase();
        if t.chars().count() >= 4 && !tokens.contains(&t) {
            tokens.push(t);
        }
    };
    push(stem);
    for seg in stem.split(['-', '_', ' ']) {
        if seg.starts_with(|c: char| c.is_ascii_digit()) || seg.starts_with('v') && seg[1..].starts_with(|c: char| c.is_ascii_digit()) {
            break;
        }
        if ARCH_WORDS.contains(&seg.to_lowercase().as_str()) {
            break;
        }
        push(seg);
    }
    tokens
}

fn stem_of(path: &Path) -> String {
    path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
}

fn identified_appimage(path: &Path, name: Option<String>) -> Identified {
    let stem = stem_of(path);
    let mut hint = appimage_tokens(&stem);
    if let Some(n) = &name {
        for t in appimage_tokens(n) {
            if !hint.contains(&t) {
                hint.push(t);
            }
        }
    }
    Identified {
        kind: "appimage".into(),
        id: Some(path.to_string_lossy().into_owned()),
        name: name.unwrap_or(stem),
        path: path.to_string_lossy().into_owned(),
        size: std::fs::metadata(path).ok().map(|m| m.len()),
        leftovers_hint: hint,
    }
}

fn identified_package(pkg: &str, path: &Path, desktop_id: Option<&str>) -> Identified {
    let desktop_ids: Vec<String> = desktop_id.map(|d| vec![d.to_string()]).unwrap_or_default();
    Identified {
        kind: "package".into(),
        id: Some(pkg.to_string()),
        name: pkg.to_string(),
        path: path.to_string_lossy().into_owned(),
        size: None,
        leftovers_hint: match_tokens(pkg, &desktop_ids),
    }
}

fn identified_flatpak(app_id: &str, path: &Path, name: Option<String>) -> Identified {
    Identified {
        kind: "flatpak".into(),
        id: Some(app_id.to_string()),
        name: name.unwrap_or_else(|| app_id.to_string()),
        path: path.to_string_lossy().into_owned(),
        size: None,
        leftovers_hint: match_tokens(app_id, &[app_id.to_string()]),
    }
}

fn identified_unknown(path: &Path, name: Option<String>) -> Identified {
    let stem = stem_of(path);
    let name = name.unwrap_or_else(|| stem.clone());
    let mut hint = appimage_tokens(&stem);
    for t in appimage_tokens(&name) {
        if !hint.contains(&t) {
            hint.push(t);
        }
    }
    Identified {
        kind: "unknown".into(),
        id: None,
        name,
        path: path.to_string_lossy().into_owned(),
        size: None,
        leftovers_hint: hint,
    }
}

fn identify(raw: &str) -> Result<Identified, String> {
    let raw = raw.trim();
    let path = Path::new(raw);
    if raw.is_empty() || !path.is_absolute() {
        return Err("expected an absolute path".into());
    }
    let md = std::fs::metadata(path).map_err(|e| format!("{raw}: {e}"))?;

    if md.is_file() && is_appimage(path) {
        return Ok(identified_appimage(path, None));
    }

    if md.is_file() && path.extension().and_then(|e| e.to_str()) == Some("desktop") {
        let entry = desktop_entry(path).ok_or_else(|| format!("{raw}: not a readable .desktop file"))?;
        let stem = stem_of(path);
        let name = entry.name.clone();

        if is_flatpak_export(path) {
            return Ok(identified_flatpak(&stem, path, name));
        }
        if let Some(id) = exec_flatpak_id(&entry.exec) {
            return Ok(identified_flatpak(&id, path, name));
        }
        if let Some(pkg) = pacman_owner(path) {
            return Ok(identified_package(&pkg, path, Some(&stem)));
        }
        if let Some(prog) = exec_program(&entry.exec) {
            if let Some(resolved) = resolve_program(&prog) {
                if is_appimage(&resolved) {
                    return Ok(identified_appimage(&resolved, name));
                }
                if let Some(pkg) = pacman_owner(&resolved) {
                    return Ok(identified_package(&pkg, path, Some(&stem)));
                }
            }
        }
        return Ok(identified_unknown(path, name));
    }

    // Plain executable or directory (e.g. something under /opt).
    if let Some(pkg) = pacman_owner(path) {
        return Ok(identified_package(&pkg, path, None));
    }
    if md.is_dir() {
        // A folder holding a single AppImage is that AppImage.
        let mut images: Vec<PathBuf> = std::fs::read_dir(path)
            .map(|rd| rd.flatten().map(|e| e.path()).filter(|p| p.is_file() && is_appimage(p)).collect())
            .unwrap_or_default();
        if images.len() == 1 {
            return Ok(identified_appimage(&images.remove(0), None));
        }
    }
    Ok(identified_unknown(path, None))
}

/// Token-based leftover scan (launchers included) for things that are not
/// in the package list, such as AppImages. With `appimage`, user launchers
/// that reference that file by full path are included whatever their name.
fn leftovers_for(tokens: &[String], appimage: Option<&Path>) -> Result<Vec<Leftover>, String> {
    let tokens = sanitize_tokens(tokens);
    let mut found = scan_tokens(&tokens, None, true)?;
    let Some(path) = appimage else { return Ok(found) };
    let home = home()?;
    let needle = path.to_string_lossy().to_lowercase();
    if let Ok(rd) = std::fs::read_dir(home.join(".local/share/applications")) {
        for entry in rd.flatten() {
            let p = entry.path();
            if p.extension().and_then(|e| e.to_str()) != Some("desktop") {
                continue;
            }
            if found.iter().any(|l| Path::new(&l.path) == p) {
                continue;
            }
            if desktop_entry(&p).map(|d| d.exec.to_lowercase().contains(&needle)).unwrap_or(false) {
                found.push(leftover_at(p, "launcher"));
            }
        }
    }
    found.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(found)
}

fn list_removables() -> Result<Vec<Removable>, String> {
    let apps = crate::applications::list_installed_apps();
    let mut by_package: HashMap<String, (Vec<String>, Vec<String>)> = HashMap::new();
    let mut by_desktop_id: HashMap<String, String> = HashMap::new();
    for a in &apps {
        if let Some(p) = &a.package {
            let e = by_package.entry(p.clone()).or_default();
            e.0.push(a.id.clone());
            e.1.push(a.name.clone());
        } else {
            by_desktop_id.insert(a.id.clone(), a.name.clone());
        }
    }

    let foreign = pkg::foreign();
    let explicit = pacman_explicit();
    let sizes = pacman_sizes();

    let mut out: Vec<Removable> = pkg::installed()?
        .into_iter()
        .map(|p| {
            let (desktop_ids, app_names) = by_package.remove(&p.name).unwrap_or_default();
            Removable {
                source: if foreign.contains(&p.name) { "aur".into() } else { "pacman".into() },
                explicit: explicit.contains(&p.name),
                size: sizes.get(&p.name).copied(),
                id: p.name.clone(),
                name: p.name,
                version: p.version,
                desktop_ids,
                app_names,
            }
        })
        .collect();

    let fp_sizes = flatpak_sizes();
    for (app_id, name, version) in pkg::flatpak_installed() {
        let (desktop_ids, app_names) = match by_desktop_id.get(&app_id) {
            Some(n) => (vec![app_id.clone()], vec![n.clone()]),
            None => (vec![], vec![]),
        };
        out.push(Removable {
            name: if name.is_empty() { app_id.clone() } else { name },
            version,
            source: "flatpak".into(),
            explicit: true,
            size: fp_sizes.get(&app_id).copied(),
            id: app_id,
            desktop_ids,
            app_names,
        });
    }

    out.sort_by_key(|r| r.name.to_lowercase());
    Ok(out)
}

/// Move a validated leftover to the trash (`gio trash`), falling back to a
/// plain delete when `gio` is missing.
fn trash(path: &Path) -> Result<String, String> {
    let p = path.to_string_lossy();
    if which("gio") {
        run("gio", &["trash", &p])?;
        return Ok(format!("trashed {p}"));
    }
    let md = std::fs::symlink_metadata(path).map_err(|e| format!("{p}: {e}"))?;
    if md.is_dir() {
        std::fs::remove_dir_all(path).map_err(|e| format!("{p}: {e}"))?;
    } else {
        std::fs::remove_file(path).map_err(|e| format!("{p}: {e}"))?;
    }
    Ok(format!("deleted {p}"))
}

// ── Tauri commands ──────────────────────────────────────────────────────

/// Every pacman package and Flatpak app, with the launcher entries each one provides.
#[tauri::command]
pub fn uninstaller_list() -> Result<Vec<Removable>, String> {
    list_removables()
}

/// Candidate leftover directories/files in the user's home for a package or Flatpak app.
#[tauri::command]
pub fn uninstaller_leftovers(id: String) -> Result<Vec<Leftover>, String> {
    scan_leftovers(&id, &desktop_ids_for(&id))
}

/// Remove a package (`pacman -Rns` through pkexec) or Flatpak app, then trash
/// the chosen leftovers. Leftover paths are re-validated against a fresh scan
/// so that only paths this module itself reported can be touched.
#[tauri::command]
pub fn uninstaller_remove(id: String, source: String, remove_leftovers: Vec<String>) -> Result<String, String> {
    if id.trim().is_empty() || id.starts_with('-') {
        return Err("invalid package id".into());
    }
    let mut log = String::new();

    // Scan before removal: the package's desktop ids are only known while it
    // is still installed.
    let allowed: HashSet<String> = if remove_leftovers.is_empty() {
        HashSet::new()
    } else {
        scan_leftovers(&id, &desktop_ids_for(&id))?.into_iter().map(|l| l.path).collect()
    };

    match source.as_str() {
        "pacman" | "aur" => {
            if PROTECTED.contains(&id.as_str()) {
                return Err(format!("Refusing to remove essential package `{id}`."));
            }
            log.push_str(&format!("$ pkexec pacman -Rns --noconfirm {id}\n"));
            let out = run_privileged("pacman", &["-Rns", "--noconfirm", &id])?;
            log.push_str(out.trim_end());
            log.push('\n');
        }
        "flatpak" => {
            log.push_str(&format!("$ flatpak uninstall -y {id}\n"));
            let out = run("flatpak", &["uninstall", "-y", &id])?;
            log.push_str(out.trim_end());
            log.push('\n');
        }
        other => return Err(format!("unknown source `{other}`")),
    }

    if !remove_leftovers.is_empty() {
        let home = home()?;
        for p in &remove_leftovers {
            let path = Path::new(p);
            if !path.starts_with(&home) || !allowed.contains(p) {
                log.push_str(&format!("skipped {p}: not a leftover reported for {id}\n"));
                continue;
            }
            match trash(path) {
                Ok(msg) => log.push_str(&format!("{msg}\n")),
                Err(e) => log.push_str(&format!("failed: {e}\n")),
            }
        }
    }

    Ok(log)
}

/// Work out what a dropped or chosen path is: a `.desktop` launcher, an
/// executable, a directory (e.g. under /opt) or an `.AppImage`. Read-only.
#[tauri::command]
pub fn uninstaller_identify(path: String) -> Result<Identified, String> {
    identify(&path)
}

/// Leftover candidates for arbitrary name tokens (used for AppImages and
/// other things that are not in the package list). `appimage` additionally
/// pulls in user launchers that point at that file.
#[tauri::command]
pub fn uninstaller_leftovers_for_tokens(tokens: Vec<String>, appimage: Option<String>) -> Result<Vec<Leftover>, String> {
    leftovers_for(&tokens, appimage.as_deref().map(Path::new))
}

/// Trash an AppImage file, then the chosen leftovers. Leftover paths are
/// re-validated against a fresh scan with the same tokens, so only paths
/// this module itself reported can be touched.
#[tauri::command]
pub fn uninstaller_delete_appimage(path: String, tokens: Vec<String>, remove_leftovers: Vec<String>) -> Result<String, String> {
    let file = Path::new(path.trim());
    if !file.is_absolute() || !is_appimage(file) {
        return Err("not an .AppImage path".into());
    }
    let md = std::fs::symlink_metadata(file).map_err(|e| format!("{}: {e}", file.display()))?;
    if !md.is_file() {
        return Err("not a regular file".into());
    }
    let allowed: HashSet<String> = if remove_leftovers.is_empty() {
        HashSet::new()
    } else {
        leftovers_for(&tokens, Some(file))?.into_iter().map(|l| l.path).collect()
    };

    let mut log = String::new();
    log.push_str(&format!("{}\n", trash(file)?));

    if !remove_leftovers.is_empty() {
        let home = home()?;
        for p in &remove_leftovers {
            let lp = Path::new(p);
            if !lp.starts_with(&home) || !allowed.contains(p) {
                log.push_str(&format!("skipped {p}: not a leftover reported for this AppImage\n"));
                continue;
            }
            match trash(lp) {
                Ok(msg) => log.push_str(&format!("{msg}\n")),
                Err(e) => log.push_str(&format!("failed: {e}\n")),
            }
        }
    }
    Ok(log)
}

/// Search the sync repos for a package to install in place of a Flatpak/AppImage/manual app.
#[tauri::command]
pub fn uninstaller_find_in_repos(term: String) -> Result<Vec<RepoHit>, String> {
    let term = term.trim();
    if term.is_empty() {
        return Ok(vec![]);
    }
    let installed: HashSet<String> = pkg::installed()?.into_iter().map(|p| p.name).collect();
    Ok(pkg::search_repos(term)
        .into_iter()
        .map(|(name, version, description)| RepoHit {
            installed: installed.contains(&name),
            name,
            version,
            description,
        })
        .collect())
}

/// Install (or reinstall) a package from the sync repos through pkexec.
#[tauri::command]
pub fn uninstaller_reinstall(package: String) -> Result<String, String> {
    let package = package.trim().to_string();
    if package.is_empty() || package.starts_with('-') || package.contains(char::is_whitespace) {
        return Err("invalid package name".into());
    }
    let out = run_privileged("pacman", &["-S", "--noconfirm", &package])?;
    Ok(format!("$ pkexec pacman -S --noconfirm {package}\n{}", out.trim_end()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes() {
        assert_eq!(parse_pacman_size("10.17 MiB"), Some(10_664_018));
        assert_eq!(parse_pacman_size("512.00 KiB"), Some(524_288));
        assert_eq!(parse_pacman_size("42 B"), Some(42));
        assert_eq!(parse_flatpak_size("420.7 MB"), Some(420_700_000));
    }

    /// Read-only smoke test against the live system (pacman/flatpak queries,
    /// home-folder scan). Never removes anything.
    #[test]
    #[ignore]
    fn smoke_readonly() {
        let list = uninstaller_list().expect("list");
        assert!(!list.is_empty());
        let with_apps: Vec<_> = list.iter().filter(|r| !r.desktop_ids.is_empty()).collect();
        eprintln!("{} removables, {} with launcher entries", list.len(), with_apps.len());
        for r in with_apps.iter().take(5) {
            eprintln!("  {} {} [{}] explicit={} size={:?} apps={:?}", r.id, r.version, r.source, r.explicit, r.size, r.app_names);
        }
        if let Some(fp) = list.iter().find(|r| r.source == "flatpak") {
            eprintln!("flatpak: {} {} size={:?} apps={:?}", fp.id, fp.name, fp.size, fp.app_names);
            let l = uninstaller_leftovers(fp.id.clone()).expect("leftovers");
            for x in &l { eprintln!("  leftover [{}] {} {}", x.kind, x.path, x.size); }
        }
        if let Some(k) = list.iter().find(|r| r.id == "konsole") {
            let l = uninstaller_leftovers(k.id.clone()).expect("leftovers");
            eprintln!("konsole desktop_ids={:?}", k.desktop_ids);
            for x in &l { eprintln!("  leftover [{}] {} {}", x.kind, x.path, x.size); }
        }
        let hits = uninstaller_find_in_repos("konsole".into()).expect("search");
        eprintln!("search konsole: {} hits; first={:?}", hits.len(), hits.first().map(|h| (&h.name, &h.version, h.installed)));
        assert!(uninstaller_find_in_repos("".into()).unwrap().is_empty());
        assert!(uninstaller_reinstall("-Rns".into()).is_err());
        assert!(uninstaller_remove("linux".into(), "pacman".into(), vec![]).is_err());
    }

    #[test]
    fn tokens() {
        let t = match_tokens("konsole", &["org.kde.konsole".into()]);
        assert_eq!(t, vec!["konsole".to_string(), "org.kde.konsole".to_string()]);
        let t = match_tokens("vim", &[]);
        assert!(t.is_empty());
    }

    #[test]
    fn appimage_token_derivation() {
        assert_eq!(appimage_tokens("Obsidian-1.5.12"), vec!["obsidian-1.5.12", "obsidian"]);
        assert_eq!(appimage_tokens("Bitwarden-2024.1.0-x86_64"), vec!["bitwarden-2024.1.0-x86_64", "bitwarden"]);
        assert_eq!(appimage_tokens("LM_Studio-0.3.5"), vec!["lm_studio-0.3.5", "studio"]);
        assert_eq!(appimage_tokens("appimagetool-x86_64"), vec!["appimagetool-x86_64", "appimagetool"]);
        assert_eq!(appimage_tokens("Cursor-v0.42"), vec!["cursor-v0.42", "cursor"]);
        assert!(appimage_tokens("abc").is_empty());
        assert_eq!(sanitize_tokens(&["  Obsidian ".into(), "obsidian".into(), "foo".into(), "a/b/cd".into()]), vec!["obsidian"]);
    }

    #[test]
    fn exec_parsing() {
        assert_eq!(exec_program("konsole %u").as_deref(), Some("konsole"));
        assert_eq!(exec_program("env FOO=1 /usr/bin/code --wait %F").as_deref(), Some("/usr/bin/code"));
        assert_eq!(exec_program("\"/home/me/Apps/My App.AppImage\" %U").as_deref(), Some("/home/me/Apps/My App.AppImage"));
        assert_eq!(exec_program("").as_deref(), None);
        assert_eq!(
            exec_flatpak_id("/usr/bin/flatpak run --branch=stable --arch=x86_64 --command=obsidian --file-forwarding md.obsidian.Obsidian @@u %U @@").as_deref(),
            Some("md.obsidian.Obsidian"),
        );
        assert_eq!(exec_flatpak_id("flatpak list"), None);
        assert!(is_appimage(Path::new("/opt/x/Foo.AppImage")));
        assert!(is_appimage(Path::new("/opt/x/foo.appimage")));
        assert!(!is_appimage(Path::new("/opt/x/foo")));
        assert!(is_flatpak_export(Path::new("/var/lib/flatpak/exports/share/applications/md.obsidian.Obsidian.desktop")));
    }

    #[test]
    fn identify_appimage_and_launcher() {
        let dir = std::env::temp_dir().join(format!("prism-uninst-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let img = dir.join("Obsidian-1.5.12.AppImage");
        std::fs::write(&img, b"not really an appimage").unwrap();

        let id = identify(img.to_str().unwrap()).unwrap();
        assert_eq!(id.kind, "appimage");
        assert_eq!(id.name, "Obsidian-1.5.12");
        assert_eq!(id.size, Some(22));
        assert_eq!(id.path, img.to_string_lossy());
        assert_eq!(id.leftovers_hint, vec!["obsidian-1.5.12", "obsidian"]);

        // A hand-written launcher whose Exec points at the AppImage.
        let desktop = dir.join("obsidian.desktop");
        std::fs::write(
            &desktop,
            format!("[Desktop Entry]\nType=Application\nName=Obsidian\nExec=\"{}\" %U\nIcon=obsidian\n", img.display()),
        )
        .unwrap();
        let id = identify(desktop.to_str().unwrap()).unwrap();
        assert_eq!(id.kind, "appimage");
        assert_eq!(id.name, "Obsidian");
        assert_eq!(id.path, img.to_string_lossy());

        // A folder holding exactly one AppImage resolves to it.
        let id = identify(dir.to_str().unwrap()).unwrap();
        assert_eq!(id.kind, "appimage");
        assert_eq!(id.path, img.to_string_lossy());

        // Launcher for a Flatpak.
        let fp = dir.join("md.obsidian.Obsidian.desktop");
        std::fs::write(&fp, "[Desktop Entry]\nType=Application\nName=Obsidian\nExec=/usr/bin/flatpak run --command=obsidian md.obsidian.Obsidian %U\n").unwrap();
        let id = identify(fp.to_str().unwrap()).unwrap();
        assert_eq!(id.kind, "flatpak");
        assert_eq!(id.id.as_deref(), Some("md.obsidian.Obsidian"));

        assert!(identify("relative/path").is_err());
        assert!(identify(dir.join("missing").to_str().unwrap()).is_err());
        assert!(uninstaller_delete_appimage(desktop.to_string_lossy().into_owned(), vec![], vec![]).is_err());

        std::fs::remove_dir_all(&dir).unwrap();
    }
}
