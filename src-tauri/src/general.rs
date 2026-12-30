//! General settings (the Essentials → General page): launch at login,
//! Prism's own window theme. Stored under `settings.general` in
//! `modules.toml`; the autostart entry is a real `.desktop` file in
//! `~/.config/autostart` so it works like any other Plasma autostart item.

use crate::modules::state;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use tauri::{AppHandle, Manager, Theme};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct GeneralSettings {
    pub launch_at_login: bool,
    /// "system" | "light" | "dark" — applies to Prism's windows only.
    pub theme: String,
    /// Start hidden to the tray when launched at login.
    pub start_hidden: bool,
}

impl Default for GeneralSettings {
    fn default() -> Self {
        Self { launch_at_login: false, theme: "system".into(), start_hidden: true }
    }
}

pub fn autostart_path() -> Option<PathBuf> {
    Some(dirs::config_dir()?.join("autostart").join("prism.desktop"))
}

fn write_autostart(start_hidden: bool) -> Result<(), String> {
    let path = autostart_path().ok_or("no config dir")?;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let exec = format!("{}{}", exe.display(), if start_hidden { " --hidden" } else { "" });
    let body = format!(
        "[Desktop Entry]\nType=Application\nName=Prism\nComment=Prism desktop toolkit\nExec={exec}\nIcon=preferences-desktop-theme\nTerminal=false\nX-GNOME-Autostart-enabled=true\nX-KDE-autostart-after=panel\nOnlyShowIn=KDE;\n"
    );
    if let Some(p) = path.parent() {
        fs::create_dir_all(p).map_err(|e| e.to_string())?;
    }
    fs::write(&path, body).map_err(|e| e.to_string())
}

fn remove_autostart() {
    if let Some(p) = autostart_path() {
        let _ = fs::remove_file(p);
    }
}

pub fn load() -> GeneralSettings {
    let mut g: GeneralSettings = state::settings_for("general");
    // The file on disk is the truth for autostart (the user may have
    // removed it from System Settings → Autostart).
    g.launch_at_login = autostart_path().map(|p| p.is_file()).unwrap_or(false);
    g
}

pub fn apply_theme(app: &AppHandle, theme: &str) {
    let t = match theme {
        "light" => Some(Theme::Light),
        "dark" => Some(Theme::Dark),
        _ => None,
    };
    for w in app.webview_windows().values() {
        let _ = w.set_theme(t);
    }
}

#[tauri::command]
pub fn general_get() -> GeneralSettings {
    load()
}

#[tauri::command]
pub fn general_set(app: AppHandle, settings: GeneralSettings) -> Result<GeneralSettings, String> {
    if settings.launch_at_login {
        write_autostart(settings.start_hidden)?;
    } else {
        remove_autostart();
    }
    apply_theme(&app, &settings.theme);
    let mut st = state::load();
    st.set_settings("general", serde_json::to_value(&settings).map_err(|e| e.to_string())?);
    state::save(&st)?;
    Ok(load())
}

#[tauri::command]
pub fn app_version() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}

// ── Desktop icons toggle ─────────────────────────────────────────────────

const APPLETS_RC: &str = "plasma-org.kde.plasma.desktop-appletsrc";

/// Returns `true` unless every desktop's icon view hides all files.
///
/// On Plasma 6 the desktop itself is the `org.kde.plasma.folder` containment
/// (not an applet inside it), so "hide the icons" is a file filter on it:
/// mode 2 ("hide files matching") with the default pattern `*` hides everything
/// and mode 0 shows everything again. Nothing else about the desktop changes.
#[tauri::command]
pub fn general_desktop_icons_get() -> bool {
    let Some(path) = dirs::config_dir().map(|d| d.join(APPLETS_RC)) else { return true };
    let Ok(text) = fs::read_to_string(path) else { return true };
    !all_desktops_hidden(&text)
}

fn all_desktops_hidden(rc: &str) -> bool {
    // (is a desktop folder view, filterMode, filterPattern) per containment.
    let mut seen: std::collections::BTreeMap<String, (bool, Option<i32>, Option<String>)> = Default::default();
    let mut section = String::new();
    for line in rc.lines() {
        let line = line.trim();
        if let Some(h) = line.strip_prefix('[') {
            section = h.trim_end_matches(']').to_string();
            continue;
        }
        let parts: Vec<&str> = section.split("][").collect();
        let Some(id) = parts.first().and_then(|_| parts.get(1)) else { continue };
        if parts[0] != "Containments" {
            continue;
        }
        let entry = seen.entry(id.to_string()).or_default();
        if parts.len() == 2 && line == "plugin=org.kde.plasma.folder" {
            entry.0 = true;
        } else if parts.len() == 3 && parts[2] == "General" {
            if let Some(v) = line.strip_prefix("filterMode=") {
                entry.1 = v.parse().ok();
            } else if let Some(v) = line.strip_prefix("filterPattern=") {
                entry.2 = Some(v.to_string());
            }
        }
    }
    let desktops: Vec<_> = seen.values().filter(|e| e.0).collect();
    !desktops.is_empty()
        && desktops
            .iter()
            .all(|e| e.1 == Some(2) && e.2.as_deref().unwrap_or("*") == "*")
}

/// Shows or hides files and folders on every desktop, live, through the
/// PlasmaShell scripting API.
#[tauri::command]
pub fn general_desktop_icons_set(show: bool) -> Result<(), String> {
    let mode = if show { 0 } else { 2 };
    let script = format!(
        "var d=desktops();for(var i=0;i<d.length;i++){{d[i].currentConfigGroup=[\"General\"];d[i].writeConfig(\"filterMode\",{mode});d[i].writeConfig(\"filterPattern\",\"*\");}}"
    );

    // Try qdbus6 first (Plasma 6), fall back to qdbus (Plasma 5).
    let ok = ["qdbus6", "qdbus"].iter().any(|cmd| {
        Command::new(cmd)
            .args(["org.kde.plasmashell", "/PlasmaShell", "org.kde.PlasmaShell.evaluateScript", &script])
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    });

    if ok { Ok(()) } else { Err("Could not reach PlasmaShell via D-Bus (qdbus6/qdbus). Is Plasma running?".into()) }
}

#[cfg(test)]
mod tests {
    use super::all_desktops_hidden;

    const SHOWN: &str = "[Containments][1]\nplugin=org.kde.plasma.folder\n[Containments][2]\nplugin=org.kde.panel\n";
    const HIDDEN: &str = "[Containments][1]\nplugin=org.kde.plasma.folder\n[Containments][1][General]\nfilterMode=2\nfilterPattern=*\n[Containments][2]\nplugin=org.kde.panel\n";

    #[test]
    fn untouched_desktop_shows_icons() {
        assert!(!all_desktops_hidden(SHOWN));
    }
    #[test]
    fn filter_hides_icons_and_panels_dont_count() {
        assert!(all_desktops_hidden(HIDDEN));
    }
    #[test]
    fn one_visible_desktop_means_shown() {
        let rc = format!("{HIDDEN}[Containments][3]\nplugin=org.kde.plasma.folder\n");
        assert!(!all_desktops_hidden(&rc));
    }
}
