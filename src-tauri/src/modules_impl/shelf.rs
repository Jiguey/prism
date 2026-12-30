//! Shelf: a temporary drop bin for files and folders. Dropping paths onto
//! the shelf only *records* them (nothing is copied or moved); "Move all" /
//! "Copy all" later transfer them into a folder the user picks, never
//! overwriting (a clash gets " (2)", " (3)"…).
//!
//! The list lives in memory and in `<data_dir>/shelf.json`, so it survives a
//! restart. The floating window (label `shelf`, title `Prism Shelf`, route
//! `/shelf`) is only created when the user asks for it, visible and with an
//! opaque background (Wayland paints hidden-then-shown windows black), on a
//! helper thread that waits for a previous instance to be destroyed, and is
//! placed bottom-right with a KWin forced-position rule. Closing = `close()`.

use crate::modules::{journal, Category, Module, ModuleCtx, ModuleManifest, PopoverWidget, Permission};
use crate::popover;
use once_cell::sync::Lazy;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::window::Color;
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder};

pub static MANIFEST: ModuleManifest = ModuleManifest {
    id: "shelf",
    name: "Shelf",
    description: "A drop bin for files and folders: collect things from anywhere, then move or copy them all to one place.",
    category: Category::Tools,
    version: "0.1.0",
    background: false,
    requires: &[],
    permissions: &[
        Permission::FilesRead("paths you drop onto the shelf"),
        Permission::FilesWrite("only when you press Move or Copy, into the folder you choose"),
    ],
    touches: &[],
    popover: Some(PopoverWidget { tab: Category::Tools, component: "shelf" }),
    route: "shelf",
};

pub const LABEL: &str = "shelf";
pub const TITLE: &str = "Prism Shelf";
pub const CHANGED_EVENT: &str = "module:shelf:changed";
const RULE_GROUP: &str = "prism-shelf";
const WIN_W: i32 = 320;
const WIN_H: i32 = 420;

// ── Model ───────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Item {
    pub id: String,
    pub path: String,
    pub name: String,
    /// "file" or "dir".
    pub kind: String,
    pub size: Option<u64>,
    pub added_at: u64,
    #[serde(default)]
    pub exists: bool,
}

#[derive(Debug, Clone, Serialize, Default, PartialEq)]
pub struct Done {
    pub name: String,
    pub to: String,
}

#[derive(Debug, Clone, Serialize, Default, PartialEq)]
pub struct Failed {
    pub name: String,
    pub error: String,
}

#[derive(Debug, Clone, Serialize, Default, PartialEq)]
pub struct Report {
    pub done: Vec<Done>,
    pub failed: Vec<Failed>,
}

fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn canon(p: &Path) -> PathBuf {
    fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf())
}

fn describe(p: &Path) -> (String, Option<u64>, bool) {
    match fs::metadata(p) {
        Ok(m) if m.is_dir() => ("dir".into(), None, true),
        Ok(m) => ("file".into(), Some(m.len()), true),
        Err(_) => ("file".into(), None, false),
    }
}

// ── Store (pure, testable) ──────────────────────────────────────────────

pub struct Store {
    file: PathBuf,
    /// Paths under this directory are never added (the shelf's own data).
    ignore: Option<PathBuf>,
    pub items: Vec<Item>,
    seq: u64,
}

impl Store {
    pub fn open(file: PathBuf, ignore: Option<PathBuf>) -> Self {
        let items: Vec<Item> = fs::read_to_string(&file)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        let ignore = ignore.map(|d| canon(&d));
        Self { file, ignore, items, seq: 0 }
    }

    fn save(&self) -> Result<(), String> {
        if let Some(dir) = self.file.parent() {
            fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let tmp = self.file.with_extension("json.tmp");
        let json = serde_json::to_string_pretty(&self.items).map_err(|e| e.to_string())?;
        fs::write(&tmp, json).map_err(|e| e.to_string())?;
        fs::rename(&tmp, &self.file).map_err(|e| e.to_string())
    }

    pub fn refresh(&mut self) {
        for it in &mut self.items {
            let (kind, size, exists) = describe(Path::new(&it.path));
            it.exists = exists;
            if exists {
                it.kind = kind;
                it.size = size;
            }
        }
    }

    /// Add absolute paths; returns how many were new.
    pub fn add(&mut self, paths: Vec<String>) -> Result<usize, String> {
        let mut added = 0;
        for raw in paths {
            let p = PathBuf::from(&raw);
            if !p.is_absolute() {
                continue;
            }
            let c = canon(&p);
            if self.ignore.as_ref().is_some_and(|d| c.starts_with(d)) {
                continue;
            }
            if self.items.iter().any(|i| canon(Path::new(&i.path)) == c) {
                continue;
            }
            let Some(name) = p.file_name().map(|n| n.to_string_lossy().into_owned()) else { continue };
            let (kind, size, exists) = describe(&p);
            if !exists {
                continue;
            }
            self.seq += 1;
            self.items.push(Item {
                id: format!("{:x}-{:x}", SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0), self.seq),
                path: p.to_string_lossy().into_owned(),
                name,
                kind,
                size,
                added_at: now_secs(),
                exists,
            });
            added += 1;
        }
        if added > 0 {
            self.save()?;
        }
        Ok(added)
    }

    pub fn remove(&mut self, id: &str) -> Result<(), String> {
        self.items.retain(|i| i.id != id);
        self.save()
    }

    pub fn clear(&mut self) -> Result<(), String> {
        self.items.clear();
        self.save()
    }

    /// Move (`mv`) or copy every existing item into `dest`.
    pub fn transfer_all(&mut self, dest: &Path, mv: bool) -> Result<Report, String> {
        if !dest.is_absolute() || !dest.is_dir() {
            return Err("The destination is not an existing folder".into());
        }
        let mut report = Report::default();
        let mut gone: Vec<String> = Vec::new();
        for it in &self.items {
            let src = Path::new(&it.path);
            if fs::symlink_metadata(src).is_err() {
                report.failed.push(Failed { name: it.name.clone(), error: "no longer exists".into() });
                continue;
            }
            match transfer_one(src, dest, mv) {
                Ok(to) => {
                    report.done.push(Done { name: it.name.clone(), to: to.to_string_lossy().into_owned() });
                    if mv {
                        gone.push(it.id.clone());
                    }
                }
                Err(TransferError::Partial(to, e)) => {
                    // Copied and verified but the source could not be removed:
                    // the data is safe in both places; keep it on the shelf.
                    report.failed.push(Failed {
                        name: it.name.clone(),
                        error: format!("copied to {} but the original could not be removed: {e}", to.display()),
                    });
                }
                Err(TransferError::Failed(e)) => report.failed.push(Failed { name: it.name.clone(), error: e }),
            }
        }
        if !gone.is_empty() {
            self.items.retain(|i| !gone.contains(&i.id));
            self.save()?;
        }
        Ok(report)
    }
}

// ── File operations ─────────────────────────────────────────────────────

enum TransferError {
    Failed(String),
    /// Copy verified, source removal failed.
    Partial(PathBuf, String),
}

/// `dir/name`, or `dir/stem (2).ext`, `(3)`… when taken.
pub fn unique_dest(dir: &Path, name: &str) -> PathBuf {
    let first = dir.join(name);
    if fs::symlink_metadata(&first).is_err() {
        return first;
    }
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    };
    (2..)
        .map(|n| dir.join(format!("{stem} ({n}){ext}")))
        .find(|p| fs::symlink_metadata(p).is_err())
        .expect("infinite range")
}

/// (entries, bytes of regular files) of a tree, not following symlinks.
fn tree_stats(p: &Path) -> std::io::Result<(u64, u64)> {
    let m = fs::symlink_metadata(p)?;
    if m.is_dir() {
        let (mut n, mut b) = (1, 0);
        for e in fs::read_dir(p)? {
            let (en, eb) = tree_stats(&e?.path())?;
            n += en;
            b += eb;
        }
        Ok((n, b))
    } else {
        Ok((1, if m.is_file() { m.len() } else { 0 }))
    }
}

fn copy_tree(src: &Path, dst: &Path) -> std::io::Result<()> {
    let m = fs::symlink_metadata(src)?;
    if m.file_type().is_symlink() {
        std::os::unix::fs::symlink(fs::read_link(src)?, dst)
    } else if m.is_dir() {
        fs::create_dir(dst)?;
        for e in fs::read_dir(src)? {
            let e = e?;
            copy_tree(&e.path(), &dst.join(e.file_name()))?;
        }
        fs::set_permissions(dst, m.permissions())
    } else {
        fs::copy(src, dst).map(|_| ())
    }
}

fn remove_tree(p: &Path) -> std::io::Result<()> {
    if fs::symlink_metadata(p)?.is_dir() {
        fs::remove_dir_all(p)
    } else {
        fs::remove_file(p)
    }
}

fn copy_verified(src: &Path, to: &Path) -> Result<(), String> {
    let result = copy_tree(src, to).map_err(|e| e.to_string()).and_then(|_| {
        let a = tree_stats(src).map_err(|e| e.to_string())?;
        let b = tree_stats(to).map_err(|e| e.to_string())?;
        if a == b { Ok(()) } else { Err("the copy did not match the original".to_string()) }
    });
    if result.is_err() {
        let _ = remove_tree(to); // our own partial copy, at a name we just chose
    }
    result
}

fn transfer_one(src: &Path, dest_dir: &Path, mv: bool) -> Result<PathBuf, TransferError> {
    let name = src
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .ok_or_else(|| TransferError::Failed("no file name".into()))?;
    let csrc = canon(src);
    let cdest = canon(dest_dir);
    if fs::symlink_metadata(src).map(|m| m.is_dir()).unwrap_or(false) && cdest.starts_with(&csrc) {
        return Err(TransferError::Failed("cannot put a folder inside itself".into()));
    }
    if mv && csrc.parent() == Some(cdest.as_path()) {
        return Err(TransferError::Failed("already in that folder".into()));
    }
    let to = unique_dest(dest_dir, &name);
    if !mv {
        copy_verified(src, &to).map_err(TransferError::Failed)?;
        return Ok(to);
    }
    match fs::rename(src, &to) {
        Ok(()) => Ok(to),
        // EXDEV: different filesystems; copy, verify, then remove.
        Err(e) if e.raw_os_error() == Some(18) => {
            copy_verified(src, &to).map_err(TransferError::Failed)?;
            remove_tree(src).map_err(|e| TransferError::Partial(to.clone(), e.to_string()))?;
            Ok(to)
        }
        Err(e) => Err(TransferError::Failed(e.to_string())),
    }
}

// ── Runtime ─────────────────────────────────────────────────────────────

struct Shared {
    store: Mutex<Store>,
    ctx: Mutex<Option<ModuleCtx>>,
    running: AtomicBool,
    generation: AtomicU64,
}

static SHARED: Lazy<Shared> = Lazy::new(|| {
    let dir = journal::data_dir(MANIFEST.id).unwrap_or_else(|| std::env::temp_dir().join("prism-shelf"));
    Shared {
        store: Mutex::new(Store::open(dir.join("shelf.json"), Some(dir))),
        ctx: Mutex::new(None),
        running: AtomicBool::new(false),
        generation: AtomicU64::new(0),
    }
});

fn app_handle() -> Option<AppHandle> {
    SHARED.ctx.lock().unwrap().as_ref().and_then(|c| c.app.clone())
}

fn notify_changed() {
    let ctx = SHARED.ctx.lock().unwrap().clone();
    if let Some(ctx) = ctx {
        (ctx.emit)(CHANGED_EVENT, Value::Null);
    }
}

fn spawn_create_window(app: AppHandle, generation: u64) {
    let spawned = std::thread::Builder::new().name("prism-shelf-window".into()).spawn(move || {
        for _ in 0..60 {
            if app.get_webview_window(LABEL).is_none() {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        if SHARED.generation.load(Ordering::Relaxed) != generation {
            return;
        }
        if app.get_webview_window(LABEL).is_some() {
            return;
        }
        let (sw, sh) = popover::screen_size(&app);
        popover::force_window_position(RULE_GROUP, TITLE, (sw - WIN_W - 24).max(0), (sh - WIN_H - 72).max(0));
        let built = WebviewWindowBuilder::new(&app, LABEL, WebviewUrl::App("/shelf".into()))
            .title(TITLE)
            .inner_size(f64::from(WIN_W), f64::from(WIN_H))
            .decorations(false)
            .resizable(false)
            .always_on_top(true)
            .skip_taskbar(true)
            .background_color(Color(22, 25, 32, 255))
            .build();
        if let Err(e) = built {
            eprintln!("[shelf] could not create window: {e}");
        }
    });
    if let Err(e) = spawned {
        eprintln!("[shelf] could not spawn window thread: {e}");
    }
}

fn close_window() {
    if let Some(win) = app_handle().and_then(|a| a.get_webview_window(LABEL)) {
        let _ = win.close();
    }
}

#[derive(Default)]
pub struct Shelf;

impl Module for Shelf {
    fn manifest(&self) -> &'static ModuleManifest {
        &MANIFEST
    }

    fn start(&self, ctx: &ModuleCtx) -> Result<(), String> {
        *SHARED.ctx.lock().unwrap() = Some(ctx.clone());
        SHARED.generation.fetch_add(1, Ordering::Relaxed);
        SHARED.running.store(true, Ordering::Relaxed);
        Ok(())
    }

    fn stop(&self) {
        SHARED.generation.fetch_add(1, Ordering::Relaxed);
        SHARED.running.store(false, Ordering::Relaxed);
        close_window();
    }

    fn popover_state(&self) -> Value {
        let mut s = SHARED.store.lock().unwrap();
        s.refresh();
        let names: Vec<&str> = s.items.iter().take(4).map(|i| i.name.as_str()).collect();
        json!({
            "count": s.items.len(),
            "missing": s.items.iter().filter(|i| !i.exists).count(),
            "names": names,
            "window": app_handle().is_some_and(|a| a.get_webview_window(LABEL).is_some()),
        })
    }
}

// ── Commands ────────────────────────────────────────────────────────────

#[tauri::command]
pub fn shelf_list() -> Vec<Item> {
    let mut s = SHARED.store.lock().unwrap();
    s.refresh();
    s.items.clone()
}

#[tauri::command]
pub fn shelf_add(paths: Vec<String>) -> Result<Vec<Item>, String> {
    let list = {
        let mut s = SHARED.store.lock().unwrap();
        s.add(paths)?;
        s.refresh();
        s.items.clone()
    };
    notify_changed();
    Ok(list)
}

#[tauri::command]
pub fn shelf_remove(id: String) -> Result<(), String> {
    SHARED.store.lock().unwrap().remove(&id)?;
    notify_changed();
    Ok(())
}

#[tauri::command]
pub fn shelf_clear() -> Result<(), String> {
    SHARED.store.lock().unwrap().clear()?;
    notify_changed();
    Ok(())
}

#[tauri::command(async)]
pub fn shelf_move_all(dest: String) -> Result<Report, String> {
    let r = SHARED.store.lock().unwrap().transfer_all(Path::new(&dest), true);
    notify_changed();
    r
}

#[tauri::command(async)]
pub fn shelf_copy_all(dest: String) -> Result<Report, String> {
    let r = SHARED.store.lock().unwrap().transfer_all(Path::new(&dest), false);
    notify_changed();
    r
}

fn find(id: &str) -> Result<Item, String> {
    SHARED.store.lock().unwrap().items.iter().find(|i| i.id == id).cloned().ok_or_else(|| "item not found".to_string())
}

fn xdg_open(target: &Path) -> Result<(), String> {
    use std::process::{Command, Stdio};
    Command::new("xdg-open")
        .arg(target)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("xdg-open failed: {e}"))
}

#[tauri::command]
pub fn shelf_reveal(id: String) -> Result<(), String> {
    let it = find(&id)?;
    let parent = Path::new(&it.path).parent().ok_or("no parent folder")?.to_path_buf();
    xdg_open(&parent)
}

#[tauri::command]
pub fn shelf_open(id: String) -> Result<(), String> {
    xdg_open(Path::new(&find(&id)?.path))
}

/// Open (create) or close the floating Shelf window.
#[tauri::command(async)]
pub fn shelf_show_window(visible: bool) -> Result<bool, String> {
    if !SHARED.running.load(Ordering::Relaxed) {
        return Err("Shelf module is not running".into());
    }
    let Some(app) = app_handle() else { return Ok(false) };
    if visible {
        if app.get_webview_window(LABEL).is_none() {
            spawn_create_window(app.clone(), SHARED.generation.load(Ordering::Relaxed));
            for _ in 0..30 {
                std::thread::sleep(Duration::from_millis(50));
                if app.get_webview_window(LABEL).is_some() {
                    break;
                }
            }
        }
    } else {
        close_window();
    }
    notify_changed();
    Ok(app.get_webview_window(LABEL).is_some())
}

/// Whether the floating window currently exists.
#[tauri::command]
pub fn shelf_window_open() -> bool {
    app_handle().is_some_and(|a| a.get_webview_window(LABEL).is_some())
}

// ── Tests (temp dirs only) ──────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("prism-shelf-test-{tag}-{}-{}", std::process::id(), now_secs()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn s(p: &Path) -> String {
        p.to_string_lossy().into_owned()
    }

    fn tree(root: &Path) -> PathBuf {
        let src = root.join("src");
        fs::create_dir_all(src.join("proj/sub")).unwrap();
        fs::write(src.join("a.txt"), "hello").unwrap();
        fs::write(src.join("proj/b.bin"), [1u8; 100]).unwrap();
        fs::write(src.join("proj/sub/c.txt"), "deep").unwrap();
        src
    }

    #[test]
    fn add_dedupe_persist_roundtrip() {
        let root = tmp("add");
        let src = tree(&root);
        let file = root.join("data/shelf.json");
        let mut st = Store::open(file.clone(), Some(root.join("data")));
        let paths = vec![s(&src.join("a.txt")), s(&src.join("proj")), s(&src.join("a.txt")), "relative/x".into(), s(&src.join("nope"))];
        assert_eq!(st.add(paths).unwrap(), 2);
        // Same file via a non-canonical spelling is a duplicate.
        assert_eq!(st.add(vec![s(&src.join("proj/../a.txt"))]).unwrap(), 0);
        // The shelf's own data dir is ignored.
        fs::create_dir_all(root.join("data")).unwrap();
        assert_eq!(st.add(vec![s(&file)]).unwrap(), 0);
        assert_eq!(st.items[0].kind, "file");
        assert_eq!(st.items[0].size, Some(5));
        assert_eq!(st.items[1].kind, "dir");
        assert_eq!(st.items[1].size, None);

        let again = Store::open(file, None);
        assert_eq!(again.items, st.items);
        let id = st.items[0].id.clone();
        st.remove(&id).unwrap();
        assert_eq!(st.items.len(), 1);
        st.clear().unwrap();
        assert!(st.items.is_empty());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn clash_renaming() {
        let root = tmp("clash");
        fs::write(root.join("a.txt"), "1").unwrap();
        fs::create_dir(root.join("d")).unwrap();
        assert_eq!(unique_dest(&root, "new.txt"), root.join("new.txt"));
        assert_eq!(unique_dest(&root, "a.txt"), root.join("a (2).txt"));
        fs::write(root.join("a (2).txt"), "2").unwrap();
        assert_eq!(unique_dest(&root, "a.txt"), root.join("a (3).txt"));
        assert_eq!(unique_dest(&root, "d"), root.join("d (2)"));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn copy_keeps_sources_and_never_overwrites() {
        let root = tmp("copy");
        let src = tree(&root);
        let dest = root.join("dest");
        fs::create_dir(&dest).unwrap();
        fs::write(dest.join("a.txt"), "precious").unwrap();
        let mut st = Store::open(root.join("shelf.json"), None);
        st.add(vec![s(&src.join("a.txt")), s(&src.join("proj"))]).unwrap();
        let r = st.transfer_all(&dest, false).unwrap();
        assert_eq!(r.done.len(), 2);
        assert!(r.failed.is_empty());
        assert_eq!(fs::read_to_string(dest.join("a.txt")).unwrap(), "precious");
        assert_eq!(fs::read_to_string(dest.join("a (2).txt")).unwrap(), "hello");
        assert_eq!(fs::read_to_string(dest.join("proj/sub/c.txt")).unwrap(), "deep");
        assert!(src.join("a.txt").exists() && src.join("proj/sub/c.txt").exists());
        assert_eq!(st.items.len(), 2);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn move_leaves_the_shelf_and_handles_nesting() {
        let root = tmp("move");
        let src = tree(&root);
        let dest = root.join("dest");
        fs::create_dir(&dest).unwrap();
        let mut st = Store::open(root.join("shelf.json"), None);
        st.add(vec![s(&src.join("a.txt")), s(&src.join("proj"))]).unwrap();
        let r = st.transfer_all(&dest, true).unwrap();
        assert_eq!(r.done.len(), 2, "{r:?}");
        assert!(st.items.is_empty());
        assert!(!src.join("a.txt").exists() && !src.join("proj").exists());
        assert_eq!(fs::read(dest.join("proj/b.bin")).unwrap().len(), 100);
        assert_eq!(fs::read_to_string(dest.join("proj/sub/c.txt")).unwrap(), "deep");
        // Persisted as empty.
        assert!(Store::open(root.join("shelf.json"), None).items.is_empty());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn cross_device_fallback_copy_verifies_and_removes() {
        // EXDEV can't be forced in a temp dir; exercise the fallback pieces.
        let root = tmp("xdev");
        let src = tree(&root);
        let to = root.join("copied");
        copy_verified(&src.join("proj"), &to).unwrap();
        assert_eq!(tree_stats(&src.join("proj")).unwrap(), tree_stats(&to).unwrap());
        remove_tree(&src.join("proj")).unwrap();
        assert!(!src.join("proj").exists() && to.join("sub/c.txt").exists());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn destination_validation_and_self_nesting() {
        let root = tmp("dest");
        let src = tree(&root);
        let mut st = Store::open(root.join("shelf.json"), None);
        st.add(vec![s(&src.join("proj")), s(&src.join("a.txt"))]).unwrap();
        assert!(st.transfer_all(&root.join("missing"), true).is_err());
        assert!(st.transfer_all(&src.join("a.txt"), false).is_err()); // a file, not a dir
        assert!(st.transfer_all(Path::new("relative"), false).is_err());
        // A folder cannot go into itself; a move into its own folder is refused.
        let r = st.transfer_all(&src.join("proj/sub"), true).unwrap();
        assert_eq!(r.failed.len(), 1);
        assert_eq!(r.done.len(), 1); // a.txt moved
        let r = st.transfer_all(&src, true).unwrap();
        assert_eq!(r.failed[0].error, "already in that folder");
        assert!(src.join("proj/sub/c.txt").exists());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn missing_items_are_flagged_and_reported() {
        let root = tmp("missing");
        let src = tree(&root);
        let dest = root.join("dest");
        fs::create_dir(&dest).unwrap();
        let mut st = Store::open(root.join("shelf.json"), None);
        st.add(vec![s(&src.join("a.txt")), s(&src.join("proj"))]).unwrap();
        fs::remove_file(src.join("a.txt")).unwrap();
        st.refresh();
        assert!(!st.items[0].exists);
        assert!(st.items[1].exists);
        let r = st.transfer_all(&dest, true).unwrap();
        assert_eq!(r.done.len(), 1);
        assert_eq!(r.failed.len(), 1);
        assert_eq!(r.failed[0].name, "a.txt");
        // The missing item stays so the user can remove it.
        assert_eq!(st.items.len(), 1);
        assert_eq!(st.items[0].name, "a.txt");
        let _ = fs::remove_dir_all(root);
    }
}
