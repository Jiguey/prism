//! Cleaner: pacman cache, orphans, journald, ~/.cache, leftover config dirs.
//!
//! `cleaner_scan` is read-only and tolerant: every sub-scan is independent
//! and a failure degrades to an empty list / zero, never an `Err`. The last
//! scan is cached so `popover_state` stays cheap. Every destructive action
//! re-validates its input (orphans are re-queried, paths are re-checked
//! against the allowed roots) rather than trusting the frontend.

use crate::modules::{which, Category, Module, ModuleManifest, Permission, PopoverWidget, Requirement};
use crate::system::{pkg, run, run_privileged};
use once_cell::sync::Lazy;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

pub static MANIFEST: ModuleManifest = ModuleManifest {
    id: "cleaner",
    name: "Cleaner",
    description: "Reclaim space: package cache, orphaned packages, old journal logs, user cache, leftover config dirs.",
    category: Category::Maintenance,
    version: "0.1.0",
    background: false,
    requires: &[Requirement::Binary("pacman"), Requirement::Binary("pkexec")],
    permissions: &[
        Permission::Privileged("paccache / pacman -Sc / pacman -Rns / journalctl --vacuum-size"),
        Permission::FilesRead("~/.cache, ~/.config, ~/.local/share (sizes and names only)"),
        Permission::FilesWrite("~/.cache, ~/.config, ~/.local/share (only entries you choose to trash)"),
    ],
    touches: &[],
    popover: Some(PopoverWidget { tab: Category::Maintenance, component: "cleaner" }),
    route: "cleaner",
};

/// Journal above this size counts as reclaimable in the popover summary;
/// matches the page's default `--vacuum-size`.
const JOURNAL_KEEP_BYTES: u64 = 200 * 1024 * 1024;
const USER_CACHE_TOP: usize = 25;
const PACCACHE_KEEP_HINT: &str = "paccache -rk2 keeps the 2 newest versions of each package";

// ── Types ───────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize)]
pub struct DirEntry {
    pub path: String,
    pub name: String,
    pub bytes: u64,
    /// "cache" | "config" | "data"
    pub kind: &'static str,
    pub hint: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Scan {
    pub pacman_cache_bytes: u64,
    pub pacman_cache_keep_hint: &'static str,
    pub paccache_available: bool,
    pub orphans: Vec<String>,
    pub journal_bytes: u64,
    pub user_cache: Vec<DirEntry>,
    pub user_cache_total: u64,
    pub leftovers: Vec<DirEntry>,
    /// Unix seconds when this scan finished.
    pub scanned_at: u64,
}

impl Scan {
    fn reclaimable_bytes(&self) -> u64 {
        self.pacman_cache_bytes + self.journal_bytes.saturating_sub(JOURNAL_KEEP_BYTES) + self.user_cache_total
    }
}

static LAST_SCAN: Lazy<Mutex<Option<Scan>>> = Lazy::new(|| Mutex::new(None));

fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Patch the cached scan in place after an action changed one facet, so
/// the popover stays truthful without a full rescan.
fn update_cached(f: impl FnOnce(&mut Scan)) {
    if let Ok(mut g) = LAST_SCAN.lock() {
        if let Some(s) = g.as_mut() {
            f(s);
        }
    }
}

// ── Roots ───────────────────────────────────────────────────────────────

struct Roots {
    home: PathBuf,
    cache: PathBuf,
    config: PathBuf,
    data: PathBuf,
}

fn roots() -> Option<Roots> {
    let home = dirs::home_dir()?;
    let cache = dirs::cache_dir().unwrap_or_else(|| home.join(".cache"));
    let config = dirs::config_dir().unwrap_or_else(|| home.join(".config"));
    let data = dirs::data_dir().unwrap_or_else(|| home.join(".local/share"));
    Some(Roots { home, cache, config, data })
}

// ── Journal ─────────────────────────────────────────────────────────────

/// Parse `journalctl --disk-usage`:
/// "Archived and active journals take up 1.2G in the file system."
fn parse_journal_usage(s: &str) -> Option<u64> {
    let rest = s.split("take up").nth(1)?;
    let tok = rest.split_whitespace().next()?;
    parse_size(tok)
}

fn parse_size(tok: &str) -> Option<u64> {
    let tok = tok.trim().trim_end_matches('.');
    let split = tok.find(|c: char| !(c.is_ascii_digit() || c == '.')).unwrap_or(tok.len());
    let (num, unit) = tok.split_at(split);
    let n: f64 = num.parse().ok()?;
    let mult: f64 = match unit.trim().to_ascii_uppercase().trim_end_matches('B') {
        "" => 1.0,
        "K" => 1024.0,
        "M" => 1024.0 * 1024.0,
        "G" => 1024.0 * 1024.0 * 1024.0,
        "T" => 1024.0 * 1024.0 * 1024.0 * 1024.0,
        _ => return None,
    };
    Some((n * mult).round() as u64)
}

fn journal_bytes() -> u64 {
    run("journalctl", &["--disk-usage"]).ok().and_then(|s| parse_journal_usage(&s)).unwrap_or(0)
}

// ── ~/.cache ────────────────────────────────────────────────────────────

fn entry_size(p: &Path) -> u64 {
    match std::fs::symlink_metadata(p) {
        Ok(md) if md.is_dir() => pkg::dir_size(p),
        Ok(md) if md.is_file() => md.len(),
        _ => 0,
    }
}

fn scan_user_cache(cache: &Path) -> (Vec<DirEntry>, u64) {
    let Ok(rd) = std::fs::read_dir(cache) else { return (vec![], 0) };
    let mut entries: Vec<DirEntry> = rd
        .flatten()
        .filter_map(|e| {
            let path = e.path();
            let name = e.file_name().to_string_lossy().into_owned();
            let bytes = entry_size(&path);
            Some(DirEntry { path: path.to_string_lossy().into_owned(), name, bytes, kind: "cache", hint: None })
        })
        .collect();
    let total = entries.iter().map(|e| e.bytes).sum();
    entries.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.name.cmp(&b.name)));
    entries.truncate(USER_CACHE_TOP);
    (entries, total)
}

// ── Leftovers ───────────────────────────────────────────────────────────

/// Names that belong to the desktop / toolchain and never count as
/// leftovers. A trailing `*` is a prefix match. Deliberately broad: this
/// is a "possibly unused" hint list and false negatives are the safe side.
const ALLOWLIST: &[&str] = &[
    "kde*", "plasma*", "k*", "qt*", "gtk*", "fontconfig", "dconf", "pulse", "pipewire", "wireplumber",
    "systemd", "user-dirs*", "mime*", "icons", "fonts", "Trash", "applications", "flatpak", "prism",
    "nvim", "vim", "zsh", "fish", "bash", "git", "ssh", "gnupg", "autostart", "environment.d",
    "xdg-desktop-portal*", "baloo*", "akonadi*", "kwalletd", "sddm", "dolphin*", "konsole*",
    "okular*", "gwenview*",
    // A few more desktop-infrastructure names that are never app leftovers.
    "session", "menus", "ibus*", "dbus*", "glib*", "gvfs*", "xorg", "color-schemes", "wallpapers",
    "sounds", "themes", "desktop-directories", "recently-used.xbel", "keyrings", "nano", "tmux", "pnpm",
    "npm", "node_modules", "cargo", "rustup", "go", "pip", "python*", "Electron", "libreoffice",
    "mozilla", "RecentDocuments", "man", "libk*", "webkitgtk*", "AppImage", "gh", "claude",
];

fn allowlisted(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    ALLOWLIST.iter().any(|pat| {
        let p = pat.to_ascii_lowercase();
        match p.strip_suffix('*') {
            Some(prefix) => lower.starts_with(prefix),
            None => lower == p,
        }
    })
}

/// Lowercase, strip everything that isn't a letter or digit: `Code - OSS`,
/// `code-oss` and `code_oss` compare equal.
fn norm(s: &str) -> String {
    s.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_ascii_lowercase()
}

struct Known {
    /// Normalised package names, desktop ids, id tails and app names.
    exact: HashSet<String>,
    /// Lowercased package names, for the `<dir>-*` / `<pkg>*` prefix rules.
    packages: Vec<String>,
}

fn known_names() -> Known {
    let mut exact = HashSet::new();
    let mut packages = Vec::new();
    if let Ok(pkgs) = pkg::installed() {
        for p in pkgs {
            exact.insert(norm(&p.name));
            packages.push(p.name.to_ascii_lowercase());
        }
    }
    for app in crate::applications::list_installed_apps() {
        exact.insert(norm(&app.id));
        if let Some(tail) = app.id.rsplit('.').next() {
            exact.insert(norm(tail));
        }
        exact.insert(norm(&app.name));
        if let Some(p) = &app.package {
            exact.insert(norm(p));
        }
    }
    Known { exact, packages }
}

fn is_known(name: &str, known: &Known) -> bool {
    if allowlisted(name) {
        return true;
    }
    let n = norm(name);
    if n.is_empty() || known.exact.contains(&n) {
        return true;
    }
    // Reverse-domain dirs (`com.example.prism`): judge the last segment too.
    if let Some(tail) = name.rsplit('.').next().filter(|t| *t != name) {
        if allowlisted(tail) || known.exact.contains(&norm(tail)) {
            return true;
        }
    }
    let lower = name.to_ascii_lowercase();
    known.packages.iter().any(|p| {
        // `google-chrome` dir vs `google-chrome-stable` package.
        p.starts_with(&lower) && p[lower.len()..].starts_with('-')
            // `codeoss` dir vs `code` package: a package name that is a
            // meaningful prefix (≥ 4 chars) of the directory name.
            || (p.len() >= 4 && n.starts_with(&norm(p)))
    })
}

fn scan_leftovers(root: &Path, kind: &'static str, known: &Known) -> Vec<DirEntry> {
    let Ok(rd) = std::fs::read_dir(root) else { return vec![] };
    rd.flatten()
        .filter(|e| e.file_type().map(|t| t.is_dir()).unwrap_or(false))
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') || is_known(&name, known) {
                return None;
            }
            let path = e.path();
            Some(DirEntry {
                bytes: pkg::dir_size(&path),
                path: path.to_string_lossy().into_owned(),
                name,
                kind,
                hint: Some("No installed package or launcher matches this name — possibly unused".into()),
            })
        })
        .collect()
}

// ── Scan ────────────────────────────────────────────────────────────────

fn do_scan() -> Scan {
    let r = roots();
    let (user_cache, user_cache_total) = r.as_ref().map(|r| scan_user_cache(&r.cache)).unwrap_or_default();
    let leftovers = match &r {
        Some(r) => {
            let known = known_names();
            let mut v = scan_leftovers(&r.config, "config", &known);
            v.extend(scan_leftovers(&r.data, "data", &known));
            v.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.name.cmp(&b.name)));
            v
        }
        None => vec![],
    };
    Scan {
        pacman_cache_bytes: pkg::cache_size(),
        pacman_cache_keep_hint: PACCACHE_KEEP_HINT,
        paccache_available: which("paccache"),
        orphans: pkg::orphans(),
        journal_bytes: journal_bytes(),
        user_cache,
        user_cache_total,
        leftovers,
        scanned_at: now_secs(),
    }
}

// ── Module ──────────────────────────────────────────────────────────────

#[derive(Default)]
pub struct Cleaner;

impl Module for Cleaner {
    fn manifest(&self) -> &'static ModuleManifest {
        &MANIFEST
    }

    /// Cheap: reads the cached scan only; never scans here.
    fn popover_state(&self) -> Value {
        let guard = LAST_SCAN.lock().ok();
        match guard.as_ref().and_then(|g| g.as_ref()) {
            Some(s) => json!({
                "reclaimable_bytes": s.reclaimable_bytes(),
                "orphans": s.orphans.len(),
                "last_scan": s.scanned_at,
            }),
            None => json!({ "reclaimable_bytes": null, "orphans": null, "last_scan": null }),
        }
    }
}

// ── Tauri commands ──────────────────────────────────────────────────────

#[tauri::command]
pub fn cleaner_scan() -> Result<Scan, String> {
    let scan = do_scan();
    if let Ok(mut g) = LAST_SCAN.lock() {
        *g = Some(scan.clone());
    }
    Ok(scan)
}

#[tauri::command]
pub fn cleaner_clean_pacman_cache(keep: u32) -> Result<String, String> {
    let out = if which("paccache") {
        let arg = format!("-rk{keep}");
        run_privileged("paccache", &[&arg])?
    } else {
        run_privileged("pacman", &["-Sc", "--noconfirm"])?
    };
    let after = pkg::cache_size();
    update_cached(|s| s.pacman_cache_bytes = after);
    Ok(format!("{}\nPackage cache is now {} bytes.", out.trim(), after))
}

#[tauri::command]
pub fn cleaner_remove_orphans() -> Result<String, String> {
    let orphans = pkg::orphans();
    if orphans.is_empty() {
        update_cached(|s| s.orphans.clear());
        return Err("No orphaned packages to remove.".into());
    }
    let mut args: Vec<&str> = vec!["-Rns", "--noconfirm"];
    args.extend(orphans.iter().map(String::as_str));
    let out = run_privileged("pacman", &args)?;
    let remaining = pkg::orphans();
    update_cached(|s| s.orphans = remaining.clone());
    Ok(format!("Removed: {}\n{}", orphans.join(" "), out.trim()))
}

#[tauri::command]
pub fn cleaner_vacuum_journal(max_size_mb: u32) -> Result<String, String> {
    let arg = format!("--vacuum-size={max_size_mb}M");
    let out = run_privileged("journalctl", &[&arg])?;
    let after = journal_bytes();
    update_cached(|s| s.journal_bytes = after);
    Ok(format!("journalctl {arg}\n{}\nJournal is now {} bytes.", out.trim(), after))
}

/// A path may be trashed only if it is absolute, contains no `..`, lives
/// under `$HOME`, and is a strict child of ~/.cache, ~/.config or
/// ~/.local/share (the roots themselves are never removable).
fn validate_trash_path(p: &str, r: &Roots) -> Result<PathBuf, String> {
    let path = PathBuf::from(p);
    if !path.is_absolute() {
        return Err("not an absolute path".into());
    }
    if path.components().any(|c| matches!(c, Component::ParentDir | Component::CurDir)) {
        return Err("path must not contain `.` or `..`".into());
    }
    if !path.starts_with(&r.home) {
        return Err("outside your home directory".into());
    }
    let inside = [&r.cache, &r.config, &r.data].iter().any(|root| path.starts_with(root) && path != **root);
    if !inside {
        return Err("not inside ~/.cache, ~/.config or ~/.local/share".into());
    }
    if std::fs::symlink_metadata(&path).is_err() {
        return Err("does not exist".into());
    }
    Ok(path)
}

#[tauri::command]
pub fn cleaner_trash_paths(paths: Vec<String>) -> Result<String, String> {
    if paths.is_empty() {
        return Err("Nothing selected.".into());
    }
    let r = roots().ok_or("cannot resolve home directory")?;
    let use_gio = which("gio");
    let mut log = Vec::with_capacity(paths.len());
    let mut done: Vec<PathBuf> = Vec::new();
    for p in &paths {
        let path = match validate_trash_path(p, &r) {
            Ok(path) => path,
            Err(e) => {
                log.push(format!("SKIP {p}: {e}"));
                continue;
            }
        };
        let res = if use_gio {
            run("gio", &["trash", "--", &path.to_string_lossy()]).map(|_| "moved to trash")
        } else {
            let is_dir = std::fs::symlink_metadata(&path).map(|m| m.is_dir()).unwrap_or(false);
            let r = if is_dir { std::fs::remove_dir_all(&path) } else { std::fs::remove_file(&path) };
            r.map(|_| "deleted (no `gio` on PATH, so not recoverable)").map_err(|e| e.to_string())
        };
        match res {
            Ok(what) => {
                log.push(format!("OK   {p}: {what}"));
                done.push(path);
            }
            Err(e) => log.push(format!("FAIL {p}: {e}")),
        }
    }
    if !done.is_empty() {
        update_cached(|s| {
            let gone = |e: &DirEntry| done.iter().any(|d| d.to_string_lossy() == e.path);
            let removed_cache: u64 = s.user_cache.iter().filter(|e| gone(e)).map(|e| e.bytes).sum();
            s.user_cache.retain(|e| !gone(e));
            s.user_cache_total = s.user_cache_total.saturating_sub(removed_cache);
            s.leftovers.retain(|e| !gone(e));
        });
    }
    Ok(log.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_journal_usage() {
        assert_eq!(
            parse_journal_usage("Archived and active journals take up 1.2G in the file system."),
            Some((1.2f64 * 1024.0 * 1024.0 * 1024.0).round() as u64)
        );
        assert_eq!(parse_journal_usage("… take up 490.1M in the file system."), Some(513_907_098));
        assert_eq!(parse_journal_usage("… take up 8.0K …"), Some(8192));
        assert_eq!(parse_journal_usage("… take up 512B …"), Some(512));
        assert_eq!(parse_journal_usage("nothing useful"), None);
    }

    #[test]
    fn reverse_domain_tail_is_checked() {
        let known = Known { exact: HashSet::from([norm("dolphin")]), packages: vec![] };
        assert!(is_known("com.example.prism", &known)); // allowlisted tail
        assert!(is_known("org.kde.dolphin", &known)); // known tail
        assert!(!is_known("dev.someone.unknownapp", &known));
    }

    #[test]
    fn allowlist_prefixes() {
        assert!(allowlisted("kdeconnect"));
        assert!(allowlisted("KDE"));
        assert!(allowlisted("xdg-desktop-portal-kde"));
        assert!(!allowlisted("SomeRandomApp"));
    }
}
