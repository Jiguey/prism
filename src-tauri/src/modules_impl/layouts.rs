//! Window layouts: snap the active window to halves, thirds, quarters or
//! user-defined zones with global shortcuts.
//!
//! How it works: Prism generates ONE KWin script (`<data_dir>/layouts.js`)
//! from the user's settings and loads it through
//! `org.kde.kwin.Scripting.loadScript`. The script registers one
//! `registerShortcut("Prism: <zone>", ...)` per enabled zone, so the keys
//! appear (and can be rebound) in System Settings → Shortcuts → KWin. After
//! each apply the script calls back `org.prism.Layouts.applied` so the page
//! can show "last applied". The script lives only in KWin's memory: it is
//! (re)loaded on `start` and unloaded on `stop`.

use crate::modules::{
    journal, Category, Module, ModuleCtx, ModuleManifest, Permission, Requirement,
};
use once_cell::sync::Lazy;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

pub static MANIFEST: ModuleManifest = ModuleManifest {
    id: "layouts",
    name: "Window layout",
    description: "Snap the active window to halves, thirds, quarters or your own zones with keyboard shortcuts.",
    category: Category::Windows,
    version: "0.1.0",
    background: true,
    requires: &[Requirement::Binary("qdbus6"), Requirement::DBus("org.kde.KWin")],
    permissions: &[
        Permission::KWinScript,
        Permission::GlobalShortcut,
        Permission::SessionDBus("org.kde.KWin"),
    ],
    touches: &[],
    popover: None,
    route: "layouts",
};

pub const SERVICE_NAME: &str = "org.prism.Layouts";
pub const OBJECT_PATH: &str = "/layouts";
const PLUGIN_NAME: &str = "prism-layouts";
const EVENT_APPLIED: &str = "module:layouts:applied";

// ── Settings ────────────────────────────────────────────────────────────

fn t() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Zone {
    pub id: String,
    pub name: String,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    /// Default key sequence in Qt syntax, e.g. `Meta+Ctrl+Left`.
    #[serde(default)]
    pub key: String,
    #[serde(default = "t")]
    pub enabled: bool,
    #[serde(default)]
    pub builtin: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Settings {
    pub gap: u32,
    pub zones: Vec<Zone>,
    pub exclude_classes: Vec<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { gap: 0, zones: default_zones(), exclude_classes: vec![] }
    }
}

/// The zone id that moves the window to the next output instead of a rect.
pub const NEXT_SCREEN_ID: &str = "next-screen";

fn z(id: &str, name: &str, r: [f64; 4], key: &str) -> Zone {
    Zone {
        id: id.into(),
        name: name.into(),
        x: r[0],
        y: r[1],
        w: r[2],
        h: r[3],
        key: key.into(),
        enabled: true,
        builtin: true,
    }
}

pub fn default_zones() -> Vec<Zone> {
    let third = 1.0 / 3.0;
    vec![
        z("left-half", "Left half", [0.0, 0.0, 0.5, 1.0], "Meta+Ctrl+Left"),
        z("right-half", "Right half", [0.5, 0.0, 0.5, 1.0], "Meta+Ctrl+Right"),
        z("top-half", "Top half", [0.0, 0.0, 1.0, 0.5], "Meta+Ctrl+Up"),
        z("bottom-half", "Bottom half", [0.0, 0.5, 1.0, 0.5], "Meta+Ctrl+Down"),
        z("maximize", "Maximize / restore", [0.0, 0.0, 1.0, 1.0], "Meta+Ctrl+Return"),
        z("left-third", "Left third", [0.0, 0.0, third, 1.0], "Meta+Ctrl+1"),
        z("center-third", "Center third", [third, 0.0, third, 1.0], "Meta+Ctrl+2"),
        z("right-third", "Right third", [2.0 * third, 0.0, third, 1.0], "Meta+Ctrl+3"),
        z("top-left", "Top-left quarter", [0.0, 0.0, 0.5, 0.5], "Meta+Ctrl+U"),
        z("top-right", "Top-right quarter", [0.5, 0.0, 0.5, 0.5], "Meta+Ctrl+I"),
        z("bottom-left", "Bottom-left quarter", [0.0, 0.5, 0.5, 0.5], "Meta+Ctrl+J"),
        z("bottom-right", "Bottom-right quarter", [0.5, 0.5, 0.5, 0.5], "Meta+Ctrl+K"),
        z("center-60", "Center 60%", [0.2, 0.2, 0.6, 0.6], "Meta+Ctrl+C"),
        z(NEXT_SCREEN_ID, "Next screen", [0.0, 0.0, 1.0, 1.0], "Meta+Ctrl+Tab"),
    ]
}

/// Clamp rects into 0..1, drop empty names, make ids unique, and make sure
/// every built-in zone exists (built-ins can be disabled but not deleted).
pub fn normalize(mut s: Settings) -> Settings {
    s.gap = s.gap.min(200);
    let mut seen: Vec<String> = Vec::new();
    let mut out: Vec<Zone> = Vec::new();
    for mut zn in s.zones.drain(..) {
        zn.name = zn.name.trim().to_string();
        if zn.name.is_empty() {
            continue;
        }
        let fin = |v: f64| if v.is_finite() { v } else { 0.0 };
        zn.x = fin(zn.x).clamp(0.0, 1.0);
        zn.y = fin(zn.y).clamp(0.0, 1.0);
        zn.w = fin(zn.w).clamp(0.01, 1.0 - zn.x).max(0.01);
        zn.h = fin(zn.h).clamp(0.01, 1.0 - zn.y).max(0.01);
        zn.key = zn.key.trim().to_string();
        let base = if zn.id.trim().is_empty() { slug(&zn.name) } else { slug(&zn.id) };
        let mut id = base.clone();
        let mut n = 2;
        while seen.contains(&id) {
            id = format!("{base}-{n}");
            n += 1;
        }
        seen.push(id.clone());
        zn.id = id;
        out.push(zn);
    }
    for d in default_zones() {
        if !out.iter().any(|zn| zn.id == d.id) {
            out.push(d);
        }
    }
    // The flag is authoritative from the defaults, never from the file.
    let builtin_ids: Vec<String> = default_zones().into_iter().map(|d| d.id).collect();
    for zn in &mut out {
        zn.builtin = builtin_ids.contains(&zn.id);
    }
    s.zones = out;
    s.exclude_classes = s
        .exclude_classes
        .into_iter()
        .map(|c| c.trim().to_string())
        .filter(|c| !c.is_empty())
        .collect();
    s
}

fn slug(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    let out = out.trim_matches('-').to_string();
    if out.is_empty() { "zone".into() } else { out }
}

fn load_settings() -> Settings {
    normalize(crate::modules::state::settings_for::<Settings>(MANIFEST.id))
}

// ── Rect math (mirrored by the generated script) ────────────────────────

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Area {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// Relative zone → absolute `[x, y, w, h]` inside `area`, inset by `gap`
/// pixels on every side of the zone. Never smaller than 1x1.
pub fn zone_rect(area: Area, zn: &Zone, gap: i32) -> [i32; 4] {
    let x = (area.x + area.w * zn.x).round() as i32 + gap;
    let y = (area.y + area.h * zn.y).round() as i32 + gap;
    let w = ((area.w * zn.w).round() as i32 - 2 * gap).max(1);
    let h = ((area.h * zn.h).round() as i32 - 2 * gap).max(1);
    [x, y, w, h]
}

// ── Script generation ───────────────────────────────────────────────────

const TEMPLATE: &str = r#"// Generated by Prism (Window layout module). Edits are overwritten.
(function () {
  "use strict";
  var CFG = __CONFIG__;
  var GAP = CFG.gap | 0;
  var EXCLUDE = CFG.exclude_classes.map(function (s) { return String(s).toLowerCase(); });
  var memory = {};

  function rectOf(g) {
    return { x: Math.round(g.x), y: Math.round(g.y), width: Math.round(g.width), height: Math.round(g.height) };
  }
  function near(a, b) {
    return Math.abs(a.x - b.x) <= 2 && Math.abs(a.y - b.y) <= 2 &&
      Math.abs(a.width - b.width) <= 2 && Math.abs(a.height - b.height) <= 2;
  }
  function usable(win) {
    if (!win || !win.normalWindow || win.fullScreen) { return false; }
    return EXCLUDE.indexOf(String(win.resourceClass || "").toLowerCase()) < 0;
  }
  function areaFor(win, output) {
    return workspace.clientArea(KWin.MaximizeArea, output || win.output || workspace.activeScreen, workspace.currentDesktop);
  }
  function targetRect(area, zn) {
    return {
      x: Math.round(area.x + area.width * zn.x) + GAP,
      y: Math.round(area.y + area.height * zn.y) + GAP,
      width: Math.max(1, Math.round(area.width * zn.w) - 2 * GAP),
      height: Math.max(1, Math.round(area.height * zn.h) - 2 * GAP)
    };
  }
  function report(zn, win) {
    callDBus("org.prism.Layouts", "/layouts", "org.prism.Layouts", "applied", String(zn.name), String(win.resourceClass || ""));
  }
  function applyZone(zn) {
    var win = workspace.activeWindow;
    if (!usable(win)) { return; }
    var key = String(win.internalId);
    var cur = rectOf(win.frameGeometry);
    var mem = memory[key];
    var inZone = mem && near(cur, mem.target);
    if (inZone && mem.zone === zn.id) {
      win.frameGeometry = mem.prev;
      delete memory[key];
      report(zn, win);
      return;
    }
    var prev = inZone ? mem.prev : cur;
    win.frameGeometry = targetRect(areaFor(win), zn);
    memory[key] = { prev: prev, zone: zn.id, target: rectOf(win.frameGeometry) };
    report(zn, win);
  }
  function clamp01(v) { return Math.max(0, Math.min(1, v)); }
  function nextScreen(zn) {
    var win = workspace.activeWindow;
    if (!usable(win)) { return; }
    var outs = workspace.screens;
    if (!outs || outs.length < 2) { return; }
    var idx = 0;
    for (var i = 0; i < outs.length; i++) {
      if (win.output && outs[i].name === win.output.name) { idx = i; }
    }
    var dest = outs[(idx + 1) % outs.length];
    var a = areaFor(win);
    var g = win.frameGeometry;
    var rx = clamp01((g.x - a.x) / a.width), ry = clamp01((g.y - a.y) / a.height);
    var rw = clamp01(g.width / a.width), rh = clamp01(g.height / a.height);
    workspace.sendClientToScreen(win, dest);
    var b = areaFor(win, dest);
    win.frameGeometry = {
      x: Math.round(b.x + b.width * rx), y: Math.round(b.y + b.height * ry),
      width: Math.max(1, Math.round(b.width * rw)), height: Math.max(1, Math.round(b.height * rh))
    };
    delete memory[String(win.internalId)];
    report(zn, win);
  }
  function handler(zn) {
    return function () {
      try {
        if (zn.id === CFG.next_screen_id) { nextScreen(zn); } else { applyZone(zn); }
      } catch (e) {
        print("prism-layouts: " + zn.name + ": " + e);
      }
    };
  }
  CFG.zones.forEach(function (zn) {
    var title = "Prism: " + zn.name;
    registerShortcut(title, title, zn.key, handler(zn));
  });
  workspace.windowRemoved.connect(function (w) { delete memory[String(w.internalId)]; });
})();
"#;

/// The full script for `s`: only enabled zones are embedded.
pub fn generate_js(s: &Settings) -> String {
    let zones: Vec<&Zone> = s.zones.iter().filter(|zn| zn.enabled).collect();
    let cfg = json!({
        "gap": s.gap,
        "exclude_classes": s.exclude_classes,
        "next_screen_id": NEXT_SCREEN_ID,
        "zones": zones,
    });
    let mut json = serde_json::to_string(&cfg).unwrap_or_else(|_| "{}".into());
    // Valid JSON can still break older JS parsers on these separators.
    json = json.replace('\u{2028}', "\\u2028").replace('\u{2029}', "\\u2029");
    TEMPLATE.replace("__CONFIG__", &json)
}

// ── KWin loader ─────────────────────────────────────────────────────────

fn script_path() -> Option<PathBuf> {
    Some(journal::data_dir(MANIFEST.id)?.join("layouts.js"))
}

fn qdbus(args: &[&str]) -> Result<String, String> {
    let out = Command::new("qdbus6")
        .args(["org.kde.KWin", "/Scripting"])
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("qdbus6: {e}"))?;
    if !out.status.success() {
        return Err(format!("qdbus6 {}: {}", args.join(" "), String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn is_loaded() -> bool {
    qdbus(&["org.kde.kwin.Scripting.isScriptLoaded", PLUGIN_NAME])
        .map(|s| s == "true")
        .unwrap_or(false)
}

fn unload() {
    let _ = qdbus(&["org.kde.kwin.Scripting.unloadScript", PLUGIN_NAME]);
}

/// unload (stale) → write → load → start.
fn reload_script(s: &Settings) -> Result<(), String> {
    unload();
    let path = script_path().ok_or("no data dir")?;
    if let Some(p) = path.parent() {
        fs::create_dir_all(p).map_err(|e| e.to_string())?;
    }
    fs::write(&path, generate_js(s)).map_err(|e| format!("write {}: {e}", path.display()))?;
    let id = qdbus(&["org.kde.kwin.Scripting.loadScript", &path.to_string_lossy(), PLUGIN_NAME])?;
    if id.parse::<i64>().map(|n| n < 0).unwrap_or(true) {
        return Err(format!("KWin refused the script (loadScript returned `{id}`)"));
    }
    qdbus(&["org.kde.kwin.Scripting.start"])?;
    Ok(())
}

// ── Shared state + D-Bus callback ───────────────────────────────────────

#[derive(Debug, Clone, Serialize)]
pub struct LastApplied {
    pub zone: String,
    pub class: String,
    pub at: u64,
}

struct Shared {
    running: AtomicBool,
    last: Mutex<Option<LastApplied>>,
    error: Mutex<Option<String>>,
}

static SHARED: Lazy<Shared> = Lazy::new(|| Shared {
    running: AtomicBool::new(false),
    last: Mutex::new(None),
    error: Mutex::new(None),
});

type EmitFn = Arc<dyn Fn(&str, serde_json::Value) + Send + Sync>;

struct Callback {
    emit: EmitFn,
}

#[zbus::interface(name = "org.prism.Layouts")]
impl Callback {
    #[zbus(name = "applied")]
    fn applied(&self, zone: &str, class: &str) {
        let at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let la = LastApplied { zone: zone.chars().take(80).collect(), class: class.chars().take(120).collect(), at };
        *SHARED.last.lock().unwrap() = Some(la.clone());
        (self.emit)(EVENT_APPLIED, serde_json::to_value(&la).unwrap_or_default());
    }
}

fn serve(emit: EmitFn) -> Result<zbus::blocking::Connection, String> {
    let err = |e: zbus::Error| e.to_string();
    zbus::blocking::connection::Builder::session()
        .map_err(err)?
        .name(SERVICE_NAME)
        .map_err(err)?
        .serve_at(OBJECT_PATH, Callback { emit })
        .map_err(err)?
        .build()
        .map_err(err)
}

// ── Module ──────────────────────────────────────────────────────────────

#[derive(Default)]
pub struct Layouts {
    conn: Mutex<Option<zbus::blocking::Connection>>,
}

impl Module for Layouts {
    fn manifest(&self) -> &'static ModuleManifest {
        &MANIFEST
    }

    fn start(&self, ctx: &ModuleCtx) -> Result<(), String> {
        self.stop();
        let conn = serve(ctx.emit.clone())?;
        *self.conn.lock().unwrap() = Some(conn);
        match reload_script(&load_settings()) {
            Ok(()) => {
                *SHARED.error.lock().unwrap() = None;
                SHARED.running.store(true, Ordering::Relaxed);
                Ok(())
            }
            Err(e) => {
                *SHARED.error.lock().unwrap() = Some(e.clone());
                drop(self.conn.lock().unwrap().take());
                Err(e)
            }
        }
    }

    fn stop(&self) {
        SHARED.running.store(false, Ordering::Relaxed);
        unload();
        drop(self.conn.lock().unwrap().take());
    }
}

// ── Tauri commands ──────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize)]
pub struct Status {
    pub loaded: bool,
    pub script_path: String,
    pub last_applied: Option<LastApplied>,
    pub error: Option<String>,
}

#[tauri::command]
pub fn layouts_status() -> Status {
    Status {
        loaded: is_loaded(),
        script_path: script_path().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default(),
        last_applied: SHARED.last.lock().unwrap().clone(),
        error: SHARED.error.lock().unwrap().clone(),
    }
}

fn do_reload() -> Result<(), String> {
    let r = reload_script(&load_settings());
    *SHARED.error.lock().unwrap() = r.as_ref().err().cloned();
    r
}

#[tauri::command]
pub fn layouts_reload() -> Result<(), String> {
    if !SHARED.running.load(Ordering::Relaxed) {
        return Err("Window layout is not running".into());
    }
    do_reload()
}

#[tauri::command]
pub fn layouts_get_settings() -> Settings {
    load_settings()
}

/// Persist settings and, when the module is running, regenerate and reload
/// the script. Returns the normalized settings.
#[tauri::command]
pub fn layouts_set_settings(settings: Settings) -> Result<Settings, String> {
    let s = normalize(settings);
    let mut st = crate::modules::state::load();
    st.set_settings(MANIFEST.id, serde_json::to_value(&s).map_err(|e| e.to_string())?);
    crate::modules::state::save(&st)?;
    if SHARED.running.load(Ordering::Relaxed) {
        do_reload()?;
    }
    Ok(s)
}

#[tauri::command]
pub fn layouts_preview_js() -> String {
    generate_js(&load_settings())
}

// ── Tests ───────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    /// Brace/paren balance outside strings and `//` comments.
    fn balanced(js: &str) -> bool {
        let (mut depth, mut paren, mut brack) = (0i32, 0i32, 0i32);
        let mut chars = js.chars().peekable();
        let mut in_str: Option<char> = None;
        while let Some(c) = chars.next() {
            if let Some(q) = in_str {
                if c == '\\' {
                    chars.next();
                } else if c == q {
                    in_str = None;
                }
                continue;
            }
            match c {
                '"' | '\'' => in_str = Some(c),
                '/' if chars.peek() == Some(&'/') => {
                    for n in chars.by_ref() {
                        if n == '\n' {
                            break;
                        }
                    }
                }
                '{' => depth += 1,
                '}' => depth -= 1,
                '(' => paren += 1,
                ')' => paren -= 1,
                '[' => brack += 1,
                ']' => brack -= 1,
                _ => {}
            }
            if depth < 0 || paren < 0 || brack < 0 {
                return false;
            }
        }
        in_str.is_none() && depth == 0 && paren == 0 && brack == 0
    }

    #[test]
    fn defaults_are_sane() {
        let zs = default_zones();
        for zn in &zs {
            assert!(zn.x >= 0.0 && zn.y >= 0.0 && zn.w > 0.0 && zn.h > 0.0, "{}", zn.id);
            assert!(zn.x + zn.w <= 1.0 + 1e-9 && zn.y + zn.h <= 1.0 + 1e-9, "{}", zn.id);
            assert!(zn.builtin && zn.enabled);
        }
        let mut ids: Vec<_> = zs.iter().map(|zn| zn.id.clone()).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), zs.len());
        let mut keys: Vec<_> = zs.iter().map(|zn| zn.key.clone()).collect();
        keys.sort();
        keys.dedup();
        assert_eq!(keys.len(), zs.len());
        assert!(zs.iter().any(|zn| zn.id == NEXT_SCREEN_ID));
    }

    #[test]
    fn rect_math() {
        let area = Area { x: 0.0, y: 30.0, w: 1920.0, h: 1050.0 };
        let left = &default_zones()[0];
        assert_eq!(zone_rect(area, left, 0), [0, 30, 960, 1050]);
        assert_eq!(zone_rect(area, left, 10), [10, 40, 940, 1030]);
        let right = &default_zones()[1];
        assert_eq!(zone_rect(area, right, 0), [960, 30, 960, 1050]);
        let tiny = Zone { w: 0.001, h: 0.001, ..left.clone() };
        assert_eq!(zone_rect(area, &tiny, 50)[2..], [1, 1]);
    }

    #[test]
    fn js_contains_enabled_zones_and_is_balanced() {
        let s = Settings::default();
        let js = generate_js(&s);
        assert!(balanced(&js), "unbalanced");
        for zn in &s.zones {
            assert!(js.contains(&format!("\"key\":\"{}\"", zn.key)), "{}", zn.id);
        }
        assert!(js.contains("registerShortcut"));
        assert!(!js.contains("__CONFIG__"));
    }

    #[test]
    fn js_escapes_names_and_skips_disabled() {
        let mut s = Settings::default();
        s.zones[0].enabled = false;
        s.zones.push(Zone {
            id: "weird".into(),
            name: "My \"big\" } zone \\ ' \u{2028}".into(),
            x: 0.1,
            y: 0.1,
            w: 0.5,
            h: 0.5,
            key: "Meta+Ctrl+9".into(),
            enabled: true,
            builtin: false,
        });
        s.exclude_classes = vec!["a\"b".into()];
        let js = generate_js(&s);
        assert!(balanced(&js));
        assert!(js.contains(r#"My \"big\" } zone \\ ' \u2028"#));
        assert!(!js.contains("\"left-half\""));
        assert!(js.contains("Meta+Ctrl+9"));
        assert!(js.contains(r#"a\"b"#));
    }

    #[test]
    fn normalize_repairs() {
        let s = normalize(Settings {
            gap: 9999,
            zones: vec![
                Zone { id: "".into(), name: " A ".into(), x: -1.0, y: 0.9, w: 5.0, h: 5.0, key: "".into(), enabled: true, builtin: true },
                Zone { id: "".into(), name: "A".into(), x: 0.0, y: 0.0, w: 0.5, h: 0.5, key: "".into(), enabled: true, builtin: false },
                Zone { id: "x".into(), name: "  ".into(), x: 0.0, y: 0.0, w: 0.5, h: 0.5, key: "".into(), enabled: true, builtin: false },
            ],
            exclude_classes: vec![" ".into(), "foo".into()],
        });
        assert_eq!(s.gap, 200);
        let a: Vec<_> = s.zones.iter().filter(|zn| zn.name == "A").collect();
        assert_eq!(a.len(), 2);
        assert_ne!(a[0].id, a[1].id);
        assert!(!a[0].builtin);
        assert!(a[0].x == 0.0 && a[0].y + a[0].h <= 1.0);
        assert!(s.zones.iter().any(|zn| zn.id == "left-half"));
        assert_eq!(s.exclude_classes, vec!["foo"]);
    }

    #[test]
    fn settings_round_trip() {
        let mut s = Settings::default();
        s.gap = 8;
        s.exclude_classes = vec!["mpv".into()];
        let v = serde_json::to_value(&s).unwrap();
        let t = toml::Value::try_from(v.clone()).unwrap();
        let back: Settings = serde_json::from_value(serde_json::to_value(&t).unwrap()).unwrap();
        assert_eq!(normalize(back), normalize(s));
        let empty: Settings = serde_json::from_value(json!({})).unwrap();
        assert_eq!(empty.zones.len(), default_zones().len());
    }
}
