//! Dock-only icon overrides.
//!
//! A pinned launcher normally points at `applications:<id>.desktop`, so its
//! icon *is* the application's icon and changing it changes the app menu, the
//! task switcher and so on. To change only the dock, Prism pins a private
//! copy of the launcher instead: `file://~/.local/share/prism/dock-launchers/
//! <id>.desktop`, identical to the original except `Icon=` is an absolute path
//! to the chosen image. The copy keeps the same file name (so Plasma's task
//! manager still matches running windows by desktop-file id) and the system
//! `.desktop` file and icon theme are never touched.
//!
//! The pinned list is changed through plasmashell's scripting interface so
//! the running dock updates and plasmashell doesn't overwrite our edit later;
//! if that fails we fall back to editing the config file (needs a shell
//! restart to show). Originals are remembered in `dock_overrides.json` so
//! Reset restores the exact previous entry.

use crate::kde::{config, panels};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Saved {
    /// The launcher entry before Prism replaced it (`applications:x.desktop`).
    original: String,
}

fn data_dir() -> Option<PathBuf> {
    Some(dirs::data_dir()?.join("prism"))
}
fn launchers_dir() -> Option<PathBuf> {
    Some(data_dir()?.join("dock-launchers"))
}
fn icons_dir() -> Option<PathBuf> {
    Some(data_dir()?.join("dock-icons"))
}
fn state_path() -> Option<PathBuf> {
    Some(dirs::config_dir()?.join("prism").join("dock_overrides.json"))
}

fn load_state() -> BTreeMap<String, Saved> {
    state_path()
        .and_then(|p| fs::read_to_string(p).ok())
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_state(m: &BTreeMap<String, Saved>) -> Result<(), String> {
    let p = state_path().ok_or("no config dir")?;
    fs::create_dir_all(p.parent().unwrap()).map_err(|e| e.to_string())?;
    fs::write(p, serde_json::to_string_pretty(m).map_err(|e| e.to_string())?).map_err(|e| e.to_string())
}

/// App ids must be plain desktop-file ids: they become file names.
fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() < 200 && id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '+'))
}

/// `Some(app_id)` if `raw` is one of Prism's private dock launchers.
pub fn private_launcher_id(raw: &str) -> Option<String> {
    let dir = launchers_dir()?;
    let path = raw.strip_prefix("file://")?;
    let p = Path::new(path);
    (p.parent()? == dir).then(|| p.file_stem()?.to_str().map(str::to_string))?
}

/// Custom icon file for a dock-overridden app, if any.
pub fn dock_icon_path(app_id: &str) -> Option<String> {
    let dir = icons_dir()?;
    for ext in ["svg", "png"] {
        let p = dir.join(format!("{app_id}.{ext}"));
        if p.is_file() {
            return Some(p.to_string_lossy().into_owned());
        }
    }
    None
}

fn find_desktop_file(app_id: &str) -> Option<PathBuf> {
    let home = dirs::data_dir()?;
    [
        home.join("applications"),
        home.join("flatpak/exports/share/applications"),
        PathBuf::from("/var/lib/flatpak/exports/share/applications"),
        PathBuf::from("/usr/local/share/applications"),
        PathBuf::from("/usr/share/applications"),
    ]
    .into_iter()
    .map(|d| d.join(format!("{app_id}.desktop")))
    .find(|p| p.is_file())
}

/// Replace `Icon=` inside `[Desktop Entry]` only (other groups, such as
/// `[Desktop Action ...]`, may have their own `Icon=`).
fn with_icon(contents: &str, icon: &str) -> String {
    let mut in_entry = false;
    let mut seen = false;
    let mut out = String::with_capacity(contents.len() + 64);
    for line in contents.lines() {
        let t = line.trim();
        if t.starts_with('[') {
            if in_entry && !seen {
                out.push_str(&format!("Icon={icon}\n"));
                seen = true;
            }
            in_entry = t == "[Desktop Entry]";
        }
        if in_entry && t.starts_with("Icon=") {
            out.push_str(&format!("Icon={icon}\n"));
            seen = true;
        } else {
            out.push_str(line);
            out.push('\n');
        }
    }
    if in_entry && !seen {
        out.push_str(&format!("Icon={icon}\n"));
    }
    out
}

/// Swap `from` for `to` in a comma-separated launchers value; `None` if absent.
fn swap_entry(list: &str, from: &str, to: &str) -> Option<String> {
    let mut hit = false;
    let v: Vec<&str> = list
        .split(',')
        .map(|e| {
            if e == from {
                hit = true;
                to
            } else {
                e
            }
        })
        .collect();
    hit.then(|| v.join(","))
}

fn js_str(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into())
}

/// Set the dock's pinned list live via plasmashell scripting.
fn set_launchers_live(applet_id: &str, value: &str) -> bool {
    let script = format!(
        "var id={};var v={};panels().forEach(function(p){{p.widgets().forEach(function(w){{if(String(w.id)===id){{w.currentConfigGroup=['General'];w.writeConfig('launchers',v);w.reloadConfig();}}}});}});",
        js_str(applet_id),
        js_str(value)
    );
    Command::new("qdbus6")
        .args(["org.kde.plasmashell", "/PlasmaShell", "org.kde.PlasmaShell.evaluateScript", &script])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

/// Returns true if applied live, false if only written to the config file.
fn set_launchers(containment: &str, applet: &str, value: &str) -> Result<bool, String> {
    if set_launchers_live(applet, value) {
        return Ok(true);
    }
    let groups = ["Containments", containment, "Applets", applet, "Configuration", "General"];
    if config::write_nested("plasma-org.kde.plasma.desktop-appletsrc", &groups, "launchers", value) {
        Ok(false)
    } else {
        Err("could not update the dock's pinned launchers".into())
    }
}

fn dock() -> Result<(String, String, Vec<String>), String> {
    let panel = panels::discover_panels()
        .into_iter()
        .find(|p| p.icontasks_applet_id.is_some())
        .ok_or("no Icons-Only Task Manager (dock) found")?;
    let applet = panel.icontasks_applet_id.clone().unwrap();
    let raw: Vec<String> = panels::dock_launchers(&panel.id, &applet).into_iter().map(|l| l.raw).collect();
    Ok((panel.id, applet, raw))
}

/// Give `app_id`'s pinned launcher its own icon. Returns whether the running
/// dock updated live (otherwise restart the desktop shell).
pub fn override_dock_icon(app_id: &str, source: &Path) -> Result<bool, String> {
    if !valid_id(app_id) {
        return Err("invalid app id".into());
    }
    let ext = source.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).unwrap_or_default();
    if ext != "svg" && ext != "png" {
        return Err("choose an SVG or PNG".into());
    }
    if !source.is_file() {
        return Err("source file does not exist".into());
    }
    let (containment, applet, raw) = dock()?;
    let original = format!("applications:{app_id}.desktop");
    let private = format!("file://{}", launchers_dir().ok_or("no data dir")?.join(format!("{app_id}.desktop")).display());
    let mut state = load_state();
    // Re-overriding: the pinned entry is already our private one.
    let current_entry = if raw.contains(&private) { private.clone() } else { original.clone() };
    if !raw.contains(&current_entry) {
        return Err("this app is not pinned to the dock".into());
    }

    // Always start from the real original so repeated changes don't compound.
    let desktop = find_desktop_file(app_id).ok_or_else(|| format!("could not find {app_id}.desktop"))?;
    let contents = fs::read_to_string(&desktop).map_err(|e| e.to_string())?;

    let icons = icons_dir().ok_or("no data dir")?;
    fs::create_dir_all(&icons).map_err(|e| e.to_string())?;
    for e in ["svg", "png"] {
        let _ = fs::remove_file(icons.join(format!("{app_id}.{e}")));
    }
    let icon_file = icons.join(format!("{app_id}.{ext}"));
    fs::copy(source, &icon_file).map_err(|e| e.to_string())?;

    let ldir = launchers_dir().ok_or("no data dir")?;
    fs::create_dir_all(&ldir).map_err(|e| e.to_string())?;
    fs::write(ldir.join(format!("{app_id}.desktop")), with_icon(&contents, &icon_file.to_string_lossy()))
        .map_err(|e| e.to_string())?;

    if current_entry == private {
        return Ok(true); // same pinned entry; the dock re-reads the file
    }
    let joined = raw.join(",");
    let swapped = swap_entry(&joined, &original, &private).ok_or("pinned entry vanished")?;
    if let Some(cfg) = dirs::config_dir() {
        crate::backups::snapshot_file(&cfg.join("plasma-org.kde.plasma.desktop-appletsrc"));
    }
    let live = set_launchers(&containment, &applet, &swapped)?;
    state.insert(app_id.to_string(), Saved { original });
    save_state(&state)?;
    Ok(live)
}

/// Restore the original pinned entry and delete the private copy and icon.
pub fn reset_dock_icon(app_id: &str) -> Result<bool, String> {
    if !valid_id(app_id) {
        return Err("invalid app id".into());
    }
    let mut state = load_state();
    let original = state
        .get(app_id)
        .map(|s| s.original.clone())
        .unwrap_or_else(|| format!("applications:{app_id}.desktop"));
    let private = format!("file://{}", launchers_dir().ok_or("no data dir")?.join(format!("{app_id}.desktop")).display());
    let mut live = true;
    if let Ok((containment, applet, raw)) = dock() {
        if let Some(swapped) = swap_entry(&raw.join(","), &private, &original) {
            live = set_launchers(&containment, &applet, &swapped)?;
        }
    }
    if let Some(d) = launchers_dir() {
        let _ = fs::remove_file(d.join(format!("{app_id}.desktop")));
    }
    if let Some(d) = icons_dir() {
        for e in ["svg", "png"] {
            let _ = fs::remove_file(d.join(format!("{app_id}.{e}")));
        }
    }
    state.remove(app_id);
    save_state(&state)?;
    Ok(live)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_line_only_in_desktop_entry() {
        let d = "[Desktop Entry]\nName=X\nIcon=old\nExec=x\n\n[Desktop Action a]\nIcon=keep\n";
        let o = with_icon(d, "/p/new.svg");
        assert!(o.contains("[Desktop Entry]\nName=X\nIcon=/p/new.svg\nExec=x"));
        assert!(o.contains("[Desktop Action a]\nIcon=keep"));
        assert_eq!(o.matches("Icon=/p/new.svg").count(), 1);
    }

    #[test]
    fn icon_line_added_when_missing() {
        let o = with_icon("[Desktop Entry]\nName=X\n[Desktop Action a]\nName=Y\n", "/i.png");
        assert!(o.contains("Name=X\nIcon=/i.png\n[Desktop Action a]"));
    }

    #[test]
    fn swaps_exactly_one_entry() {
        let l = "applications:a.desktop,preferred://filemanager,applications:b.desktop";
        assert_eq!(
            swap_entry(l, "applications:b.desktop", "file:///x/b.desktop").unwrap(),
            "applications:a.desktop,preferred://filemanager,file:///x/b.desktop"
        );
        assert!(swap_entry(l, "applications:c.desktop", "z").is_none());
    }

    #[test]
    fn ids_are_filename_safe() {
        assert!(valid_id("app.zen_browser.zen"));
        assert!(!valid_id("../evil"));
        assert!(!valid_id("a b"));
    }
}
