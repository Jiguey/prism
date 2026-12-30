//! `~/.config/prism/modules.toml`: which modules are installed/enabled and
//! each module's settings (spec §3.4).

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct ModuleRecord {
    #[serde(default)]
    pub installed: bool,
    #[serde(default)]
    pub enabled: bool,
}

/// Tray popover preferences (spec §4.1: the user can reorder tabs and hide
/// sections). Module ids not in `order` are appended in catalog order.
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct PopoverPrefs {
    #[serde(default)]
    pub order: Vec<String>,
    #[serde(default)]
    pub hidden: Vec<String>,
    /// Freedesktop icon name shown in the system tray.
    #[serde(default)]
    pub tray_icon: Option<String>,
    /// Draw Prism's floating windows (popover, island) as opaque rectangles
    /// instead of transparent windows with rounded corners. Escape hatch for
    /// GPUs/compositors where transparent webviews paint black.
    #[serde(default)]
    pub square_corners: bool,
    /// Modules the user gave their own popover tab (normally they would sit
    /// under "Utilities").
    #[serde(default)]
    pub pinned: Vec<String>,
    /// Modules that normally have their own tab but the user moved under
    /// "Utilities" instead.
    #[serde(default)]
    pub unpinned: Vec<String>,
    /// The popover's icon bar may use two rows (up to 16 items) instead of
    /// one (up to 8).
    #[serde(default)]
    pub two_rows: bool,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct State {
    #[serde(default)]
    pub modules: BTreeMap<String, ModuleRecord>,
    #[serde(default)]
    pub settings: BTreeMap<String, toml::Value>,
    #[serde(default)]
    pub popover: PopoverPrefs,
    /// The default module set has been installed once (see `Host::seed_defaults`).
    #[serde(default)]
    pub defaults_seeded: bool,
}

pub fn path() -> Option<PathBuf> {
    Some(dirs::config_dir()?.join("prism").join("modules.toml"))
}

pub fn load() -> State {
    path()
        .and_then(|p| fs::read_to_string(p).ok())
        .and_then(|s| toml::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn save(st: &State) -> Result<(), String> {
    let p = path().ok_or("no config dir")?;
    if let Some(parent) = p.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let s = toml::to_string_pretty(st).map_err(|e| e.to_string())?;
    fs::write(&p, s).map_err(|e| e.to_string())
}

impl State {
    pub fn is_installed(&self, id: &str) -> bool {
        self.modules.get(id).map(|m| m.installed).unwrap_or(false)
    }
    pub fn is_enabled(&self, id: &str) -> bool {
        self.modules.get(id).map(|m| m.installed && m.enabled).unwrap_or(false)
    }
    pub fn set_installed(&mut self, id: &str, v: bool) {
        self.modules.entry(id.to_string()).or_default().installed = v;
    }
    pub fn set_enabled(&mut self, id: &str, v: bool) {
        self.modules.entry(id.to_string()).or_default().enabled = v;
    }
    pub fn settings(&self, id: &str) -> Value {
        self.settings
            .get(id)
            .and_then(|t| serde_json::to_value(t).ok())
            .unwrap_or(Value::Object(Default::default()))
    }
    pub fn set_settings(&mut self, id: &str, v: Value) {
        if let Ok(t) = toml::Value::try_from(v) {
            self.settings.insert(id.to_string(), t);
        }
    }
    pub fn clear_settings(&mut self, id: &str) {
        self.settings.remove(id);
    }
}

/// Convenience for modules: a typed view of their own settings with defaults.
pub fn settings_for<T: serde::de::DeserializeOwned + Default>(id: &str) -> T {
    serde_json::from_value(load().settings(id)).unwrap_or_default()
}
