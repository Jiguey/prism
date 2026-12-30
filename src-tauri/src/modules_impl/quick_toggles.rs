//! Quick toggles: a grid of one-click switches (dark mode, night light, do
//! not disturb, mute microphone, focus follows mouse).
//!
//! Mechanisms (each verified read-only on Plasma 6 Wayland):
//!
//! * Dark mode: `kreadconfig6 --file kdeglobals --group General --key
//!   ColorScheme` names the current scheme; darkness is decided by the name
//!   (contains "dark") and otherwise by the luminance of `[Colors:Window]
//!   BackgroundNormal` in `<name>.colors` under `color-schemes` (user dir
//!   first, then `/usr/share`). Setting = `plasma-apply-colorscheme <name>`
//!   with the configured light/dark pair.
//! * Night light: `org.kde.KWin` `/org/kde/KWin/NightLight`
//!   `org.kde.KWin.NightLight` properties `available` and `enabled`. There is
//!   no setter, so we write kwinrc `[NightColor] Active` and ask KWin to
//!   `reconfigure`.
//! * Do not disturb: `org.freedesktop.Notifications` `Inhibited` (read) and
//!   `Inhibit(s, s, a{sv}) -> u` / `UnInhibit(u)` (write). The inhibition is
//!   bound to a dedicated connection that we hold while it is on.
//! * Mute microphone: `pactl get-source-mute @DEFAULT_SOURCE@` /
//!   `pactl set-source-mute @DEFAULT_SOURCE@ 0|1`.
//! * Focus follows mouse: kwinrc `[Windows] FocusPolicy`
//!   (0 click, 1 follows mouse, 2 under mouse, 3 strictly under mouse),
//!   then KWin `reconfigure`.

use crate::kde::{config, reload};
use crate::modules::{Category, Module, ModuleManifest, Permission, PopoverWidget};
use crate::system::run;
use once_cell::sync::Lazy;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use zbus::blocking::{Connection, Proxy};

pub static MANIFEST: ModuleManifest = ModuleManifest {
    id: "quick-toggles",
    name: "Quick toggles",
    description: "One-click switches: dark mode, night light, do not disturb, mute microphone, hide desktop icons and more.",
    category: Category::Tools,
    version: "0.1.0",
    background: false,
    requires: &[],
    permissions: &[
        Permission::SessionDBus("org.kde.KWin, org.freedesktop.Notifications"),
        Permission::FilesWrite(
            "kdeglobals / kwinrc / plasmanotifyrc keys the toggles flip (previous values are not journaled — toggles are reversible by flipping back)",
        ),
    ],
    touches: &[],
    popover: Some(PopoverWidget { tab: Category::Tools, component: "quick-toggles" }),
    route: "quick-toggles",
};

const CACHE_TTL: Duration = Duration::from_millis(1500);

// ── Settings ────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Settings {
    pub light_scheme: String,
    pub dark_scheme: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self { light_scheme: "BreezeLight".into(), dark_scheme: "BreezeDark".into() }
    }
}

fn settings() -> Settings {
    let mut s: Settings = crate::modules::state::settings_for(MANIFEST.id);
    let d = Settings::default();
    if s.light_scheme.trim().is_empty() {
        s.light_scheme = d.light_scheme;
    }
    if s.dark_scheme.trim().is_empty() {
        s.dark_scheme = d.dark_scheme;
    }
    s
}

// ── Tiles ───────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Tile {
    pub id: String,
    pub label: String,
    pub icon: String,
    pub on: Option<bool>,
    pub unavailable: Option<String>,
}

/// Fixed order of the tiles: (id, label, icon).
const TILES: [(&str, &str, &str); 5] = [
    ("dark-mode", "Dark mode", "moon"),
    ("night-light", "Night light", "palette"),
    ("dnd", "Do not disturb", "alerts"),
    ("mic-mute", "Mute microphone", "mic"),
    ("focus-follows-mouse", "Focus follows mouse", "window"),
];

fn tile(id: &str, read: Result<bool, String>) -> Tile {
    let (_, label, icon) = TILES.iter().find(|t| t.0 == id).copied().unwrap_or((id, id, "dot"));
    let (on, unavailable) = match read {
        Ok(v) => (Some(v), None),
        Err(e) => (None, Some(e)),
    };
    Tile { id: id.into(), label: label.into(), icon: icon.into(), on, unavailable }
}

// ── Pure helpers ────────────────────────────────────────────────────────

/// Name-based dark detection.
pub fn name_is_dark(name: &str) -> bool {
    name.to_ascii_lowercase().contains("dark")
}

/// Relative luminance (0..1) of `[Colors:Window] BackgroundNormal` in the
/// contents of a `.colors` file.
pub fn window_luminance(colors_file: &str) -> Option<f64> {
    let mut in_window = false;
    for line in colors_file.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_window = line == "[Colors:Window]";
            continue;
        }
        if in_window {
            if let Some(v) = line.strip_prefix("BackgroundNormal=") {
                let c: Vec<f64> = v.split(',').filter_map(|p| p.trim().parse::<f64>().ok()).collect();
                if c.len() >= 3 {
                    return Some((0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]) / 255.0);
                }
            }
        }
    }
    None
}

/// Dark by name, else by window background; `file` is the scheme file text
/// when it could be found.
pub fn classify_scheme(name: &str, file: Option<&str>) -> bool {
    if name_is_dark(name) {
        return true;
    }
    file.and_then(window_luminance).map(|l| l < 0.45).unwrap_or(false)
}

fn scheme_file(name: &str) -> Option<String> {
    if name.is_empty() || name.contains('/') {
        return None;
    }
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Some(d) = dirs::data_dir() {
        dirs.push(d.join("color-schemes"));
    }
    dirs.push(PathBuf::from("/usr/share/color-schemes"));
    dirs.iter().find_map(|d| std::fs::read_to_string(d.join(format!("{name}.colors"))).ok())
}

pub fn scheme_is_dark(name: &str) -> bool {
    if name_is_dark(name) {
        return true;
    }
    classify_scheme(name, scheme_file(name).as_deref())
}

/// Parse `plasma-apply-colorscheme --list-schemes` (" * Name" lines, the
/// current one suffixed with "(current color scheme)").
pub fn parse_scheme_list(out: &str) -> Vec<String> {
    out.lines()
        .filter_map(|l| l.trim().strip_prefix("* "))
        .map(|n| n.trim().trim_end_matches("(current color scheme)").trim().to_string())
        .filter(|n| !n.is_empty())
        .collect()
}

pub fn schemes() -> Vec<String> {
    run("plasma-apply-colorscheme", &["--list-schemes"]).map(|o| parse_scheme_list(&o)).unwrap_or_default()
}

/// kwinrc `[NightColor] Active` value.
pub fn night_active_value(on: bool) -> &'static str {
    if on { "true" } else { "false" }
}

/// kwinrc `[Windows] FocusPolicy` value written for the toggle.
pub fn focus_policy_value(on: bool) -> &'static str {
    if on { "1" } else { "0" }
}

/// Empty / unset = 0 = click to focus; anything else is a pointer policy.
pub fn focus_policy_is_on(raw: Option<&str>) -> bool {
    matches!(raw.map(str::trim).and_then(|s| s.parse::<u32>().ok()), Some(1..=3))
}

pub fn mic_set_args(muted: bool) -> [&'static str; 3] {
    ["set-source-mute", "@DEFAULT_SOURCE@", if muted { "1" } else { "0" }]
}

pub fn parse_mute(out: &str) -> Option<bool> {
    match out.trim().to_ascii_lowercase().strip_prefix("mute:")?.trim() {
        "yes" => Some(true),
        "no" => Some(false),
        _ => None,
    }
}

// ── Readers ─────────────────────────────────────────────────────────────

fn session() -> Result<Connection, String> {
    Connection::session().map_err(|e| format!("session bus: {e}"))
}

fn dbus_bool(dest: &str, path: &str, iface: &str, prop: &str) -> Result<bool, String> {
    let conn = session()?;
    let proxy = Proxy::new(&conn, dest.to_string(), path.to_string(), iface.to_string()).map_err(|e| e.to_string())?;
    proxy.get_property::<bool>(prop).map_err(|e| format!("{iface}.{prop}: {e}"))
}

const NL: (&str, &str, &str) = ("org.kde.KWin", "/org/kde/KWin/NightLight", "org.kde.KWin.NightLight");
const NOTIF: (&str, &str, &str) =
    ("org.freedesktop.Notifications", "/org/freedesktop/Notifications", "org.freedesktop.Notifications");

fn read_dark() -> Result<bool, String> {
    if !crate::modules::which("plasma-apply-colorscheme") {
        return Err("plasma-apply-colorscheme is not installed".into());
    }
    let cur = config::read("kdeglobals", "General", "ColorScheme").ok_or("No colour scheme is set")?;
    Ok(scheme_is_dark(&cur))
}

fn read_night() -> Result<bool, String> {
    let available = dbus_bool(NL.0, NL.1, NL.2, "available").map_err(|_| "KWin night light is not reachable".to_string())?;
    if !available {
        return Err("Night light is not available on this display".into());
    }
    dbus_bool(NL.0, NL.1, NL.2, "enabled")
}

fn read_dnd() -> Result<bool, String> {
    dbus_bool(NOTIF.0, NOTIF.1, NOTIF.2, "Inhibited").map_err(|_| "The notification service is not reachable".to_string())
}

fn read_mic() -> Result<bool, String> {
    let out = run("pactl", &["get-source-mute", "@DEFAULT_SOURCE@"]).map_err(|_| "No microphone or audio server".to_string())?;
    parse_mute(&out).ok_or_else(|| "Unexpected pactl output".to_string())
}

fn read_focus() -> Result<bool, String> {
    if !crate::modules::which("kreadconfig6") {
        return Err("kreadconfig6 is not installed".into());
    }
    Ok(focus_policy_is_on(config::read("kwinrc", "Windows", "FocusPolicy").as_deref()))
}

fn read_tiles() -> Vec<Tile> {
    vec![
        tile("dark-mode", read_dark()),
        tile("night-light", read_night()),
        tile("dnd", read_dnd()),
        // The tile shows "on" when the microphone is MUTED.
        tile("mic-mute", read_mic()),
        tile("focus-follows-mouse", read_focus()),
    ]
}

static CACHE: Lazy<Mutex<Option<(Instant, Vec<Tile>)>>> = Lazy::new(|| Mutex::new(None));

fn tiles_cached() -> Vec<Tile> {
    if let Some((at, t)) = CACHE.lock().unwrap().as_ref() {
        if at.elapsed() < CACHE_TTL {
            return t.clone();
        }
    }
    let t = read_tiles();
    *CACHE.lock().unwrap() = Some((Instant::now(), t.clone()));
    t
}

fn tiles_fresh() -> Vec<Tile> {
    *CACHE.lock().unwrap() = None;
    tiles_cached()
}

// ── Setters ─────────────────────────────────────────────────────────────

/// Held while do-not-disturb is on: the inhibition dies with the connection.
struct DndHold {
    conn: Connection,
    cookie: u32,
}

static DND: Lazy<Mutex<Option<DndHold>>> = Lazy::new(|| Mutex::new(None));

fn release_dnd() {
    let hold = DND.lock().unwrap().take();
    if let Some(h) = hold {
        if let Ok(p) = Proxy::new(&h.conn, NOTIF.0, NOTIF.1, NOTIF.2) {
            let _ = p.call_method("UnInhibit", &(h.cookie,));
        }
    }
}

fn set_dnd(on: bool) -> Result<(), String> {
    if on {
        if DND.lock().unwrap().is_some() {
            return Ok(());
        }
        let conn = session()?;
        let proxy = Proxy::new(&conn, NOTIF.0, NOTIF.1, NOTIF.2).map_err(|e| e.to_string())?;
        let hints: std::collections::HashMap<&str, zbus::zvariant::Value> = Default::default();
        let cookie: u32 = proxy
            .call("Inhibit", &("Prism", "Do not disturb is on", hints))
            .map_err(|e| format!("Notifications.Inhibit: {e}"))?;
        drop(proxy);
        *DND.lock().unwrap() = Some(DndHold { conn, cookie });
        Ok(())
    } else if DND.lock().unwrap().is_some() {
        release_dnd();
        Ok(())
    } else if read_dnd().unwrap_or(false) {
        Err("Do not disturb was turned on from Plasma itself; turn it off there".into())
    } else {
        Ok(())
    }
}

fn set_dark(on: bool) -> Result<(), String> {
    let s = settings();
    let name = if on { s.dark_scheme } else { s.light_scheme };
    run("plasma-apply-colorscheme", &[name.as_str()]).map(|_| ())
}

fn kwin_write(group: &str, key: &str, value: &str) -> Result<(), String> {
    if !config::write("kwinrc", group, key, value) {
        return Err(format!("Could not write kwinrc [{group}] {key}"));
    }
    if !reload::trigger(reload::ReloadTarget::KWinReconfigure) {
        return Err("KWin reconfigure failed".into());
    }
    Ok(())
}

fn set_tile(id: &str, on: bool) -> Result<(), String> {
    match id {
        "dark-mode" => set_dark(on),
        "night-light" => {
            kwin_write("NightColor", "Active", night_active_value(on))?;
            // KWin applies the new config asynchronously; wait briefly so the
            // returned state is the new one.
            for _ in 0..8 {
                std::thread::sleep(Duration::from_millis(100));
                if read_night() == Ok(on) {
                    break;
                }
            }
            Ok(())
        }
        "dnd" => set_dnd(on),
        "mic-mute" => run("pactl", &mic_set_args(on)).map(|_| ()),
        "focus-follows-mouse" => kwin_write("Windows", "FocusPolicy", focus_policy_value(on)),
        _ => Err(format!("Unknown toggle: {id}")),
    }
}

// ── Module ──────────────────────────────────────────────────────────────

#[derive(Default)]
pub struct QuickToggles;

impl Module for QuickToggles {
    fn manifest(&self) -> &'static ModuleManifest {
        &MANIFEST
    }

    /// Disabling the module drops a held do-not-disturb inhibition.
    fn stop(&self) {
        release_dnd();
    }

    fn popover_state(&self) -> Value {
        serde_json::to_value(tiles_cached()).unwrap_or(Value::Null)
    }
}

// ── Tauri commands ──────────────────────────────────────────────────────

#[tauri::command]
pub fn quick_toggles_state() -> Vec<Tile> {
    tiles_cached()
}

#[tauri::command]
pub fn quick_toggles_set(id: String, on: bool) -> Result<Vec<Tile>, String> {
    let result = set_tile(&id, on);
    let tiles = tiles_fresh();
    result.map(|_| tiles)
}

#[tauri::command]
pub fn quick_toggles_get_settings() -> Settings {
    settings()
}

#[tauri::command]
pub fn quick_toggles_set_settings(settings: Settings) -> Result<Settings, String> {
    let s = Settings {
        light_scheme: settings.light_scheme.trim().to_string(),
        dark_scheme: settings.dark_scheme.trim().to_string(),
    };
    if s.light_scheme.is_empty() || s.dark_scheme.is_empty() {
        return Err("Pick a scheme for both light and dark".into());
    }
    let mut st = crate::modules::state::load();
    st.set_settings(MANIFEST.id, serde_json::to_value(&s).map_err(|e| e.to_string())?);
    crate::modules::state::save(&st)?;
    Ok(s)
}

#[tauri::command]
pub fn quick_toggles_schemes() -> Vec<String> {
    schemes()
}

// ── Tests ───────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    const DARK_FILE: &str = "[Colors:Button]\nBackgroundNormal=250,250,250\n[Colors:Window]\nBackgroundNormal=45,57,63\nForegroundNormal=1,2,3\n";
    const LIGHT_FILE: &str = "[Colors:Window]\nBackgroundNormal=239,240,241\n";

    #[test]
    fn dark_by_name() {
        assert!(name_is_dark("KvAdaptaDark"));
        assert!(name_is_dark("BreezeDark"));
        assert!(name_is_dark("mydarkthing"));
        assert!(!name_is_dark("BreezeLight"));
    }

    #[test]
    fn dark_by_file() {
        assert!(window_luminance(DARK_FILE).unwrap() < 0.3);
        assert!(window_luminance(LIGHT_FILE).unwrap() > 0.85);
        assert_eq!(window_luminance("[Colors:Button]\nBackgroundNormal=1,2,3\n"), None);
        assert!(classify_scheme("Midnight", Some(DARK_FILE)));
        assert!(!classify_scheme("Daylight", Some(LIGHT_FILE)));
        assert!(!classify_scheme("Unknown", None));
        assert!(classify_scheme("XDark", None));
    }

    #[test]
    fn scheme_list_parse() {
        let out = "You have the following color schemes on your system:\n * BreezeDark\n * KvAdaptaDark (current color scheme)\n * BreezeLight\n";
        assert_eq!(parse_scheme_list(out), vec!["BreezeDark", "KvAdaptaDark", "BreezeLight"]);
    }

    #[test]
    fn kwinrc_mapping() {
        assert_eq!(night_active_value(true), "true");
        assert_eq!(night_active_value(false), "false");
        assert_eq!(focus_policy_value(true), "1");
        assert_eq!(focus_policy_value(false), "0");
        assert!(!focus_policy_is_on(None));
        assert!(!focus_policy_is_on(Some("0")));
        assert!(focus_policy_is_on(Some("1")));
        assert!(focus_policy_is_on(Some("2")));
        assert!(!focus_policy_is_on(Some("junk")));
    }

    #[test]
    fn command_args() {
        assert_eq!(mic_set_args(true), ["set-source-mute", "@DEFAULT_SOURCE@", "1"]);
        assert_eq!(mic_set_args(false), ["set-source-mute", "@DEFAULT_SOURCE@", "0"]);
        assert_eq!(parse_mute("Mute: yes\n"), Some(true));
        assert_eq!(parse_mute("Mute: no\n"), Some(false));
        assert_eq!(parse_mute("garbage"), None);
    }

    #[test]
    fn tile_shape() {
        let t = tile("dark-mode", Ok(true));
        let v = serde_json::to_value(&t).unwrap();
        assert_eq!(
            v,
            serde_json::json!({"id":"dark-mode","label":"Dark mode","icon":"moon","on":true,"unavailable":null})
        );
        let t = tile("mic-mute", Err("No microphone".into()));
        assert_eq!(t.on, None);
        assert_eq!(t.unavailable.as_deref(), Some("No microphone"));
        let ids: Vec<_> = TILES.iter().map(|t| t.0).collect();
        assert_eq!(ids, ["dark-mode", "night-light", "dnd", "mic-mute", "focus-follows-mouse"]);
    }

    #[test]
    fn settings_defaults() {
        let s: Settings = serde_json::from_value(serde_json::json!({})).unwrap();
        assert_eq!(s, Settings::default());
    }

    /// Read-only: prints the live tile states.
    #[test]
    #[ignore]
    fn live_read_only() {
        for t in read_tiles() {
            eprintln!("{:<22} on={:?} unavailable={:?}", t.id, t.on, t.unavailable);
        }
        eprintln!("schemes: {}", schemes().len());
    }
}
