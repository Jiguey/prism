//! Panel and dock discovery (spec §10, §11, §18).
//!
//! Parses `plasma-org.kde.plasma.desktop-appletsrc` directly — there's no
//! CLI/DBus equivalent of `kreadconfig6` for enumerating containments and
//! applets, so this is a small hand-rolled KConfig reader rather than a
//! fallback. Structure verified against a live two-panel setup: a top panel
//! (kickoff/systray/clock, no task manager) and a separate bottom panel
//! running `org.kde.plasma.icontasks` (spec §11's "Dock" — a plasma panel
//! + Icons-Only Task Manager, not a distinct dock implementation).

use std::collections::HashMap;
use std::fs;

use serde::Serialize;

/// `Plasma::Types::Location` enum values, confirmed against
/// plasma-framework's `plasma.h` (Floating=0 .. RightEdge=6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PanelLocation {
    Floating,
    Desktop,
    FullScreen,
    Top,
    Bottom,
    Left,
    Right,
    Unknown,
}

impl PanelLocation {
    fn from_value(v: &str) -> Self {
        match v {
            "0" => Self::Floating,
            "1" => Self::Desktop,
            "2" => Self::FullScreen,
            "3" => Self::Top,
            "4" => Self::Bottom,
            "5" => Self::Left,
            "6" => Self::Right,
            _ => Self::Unknown,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct PanelApplet {
    pub id: String,
    pub plugin: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Panel {
    pub id: String,
    pub location: PanelLocation,
    pub screen: Option<i32>,
    pub applets: Vec<PanelApplet>,
    /// `Some(applet_id)` if this panel hosts an Icons-Only Task Manager —
    /// spec §11's definition of "Dock".
    pub icontasks_applet_id: Option<String>,
}

/// A pinned/launcher entry from an Icons-Only Task Manager's `launchers=`
/// config — either a real `.desktop` reference or a `preferred://` runtime
/// placeholder (e.g. the system default file manager), which has no
/// `.desktop` id to resolve an icon from.
#[derive(Debug, Clone, Serialize)]
pub struct DockLauncher {
    pub raw: String,
    /// `None` for a `preferred://<scheme>` entry whose scheme isn't one of
    /// the handful `preferred_scheme_mimetype` knows how to resolve, or
    /// whose `xdg-mime` query came back empty (no default set at all) —
    /// the frontend should show the raw string as a placeholder, not fail.
    pub app_id: Option<String>,
}

type ConfigMap = HashMap<Vec<String>, HashMap<String, String>>;

fn config_path() -> Option<std::path::PathBuf> {
    Some(
        dirs::config_dir()?
            .join("plasma-org.kde.plasma.desktop-appletsrc"),
    )
}

fn parse_kconfig(contents: &str) -> ConfigMap {
    let mut map: ConfigMap = HashMap::new();
    let mut current_path: Vec<String> = Vec::new();

    for raw_line in contents.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            current_path = line
                .trim_start_matches('[')
                .trim_end_matches(']')
                .split("][")
                .map(str::to_string)
                .collect();
            continue;
        }
        if let Some((key, value)) = line.split_once('=') {
            map.entry(current_path.clone())
                .or_default()
                .insert(key.to_string(), value.to_string());
        }
    }

    map
}

/// Discovers every panel containment and its applets. Read-only — spec §18
/// scoping for this increment is "expose what's there", not override it yet.
pub fn discover_panels() -> Vec<Panel> {
    let Some(path) = config_path() else {
        return Vec::new();
    };
    let Ok(contents) = fs::read_to_string(path) else {
        return Vec::new();
    };
    let config = parse_kconfig(&contents);

    let mut panels = Vec::new();

    for (group_path, keys) in &config {
        // A panel containment: ["Containments", "<id>"] with plugin=org.kde.panel.
        if group_path.len() != 2 || group_path[0] != "Containments" {
            continue;
        }
        if keys.get("plugin").map(String::as_str) != Some("org.kde.panel") {
            continue;
        }

        let containment_id = &group_path[1];
        let location = keys
            .get("location")
            .map(|v| PanelLocation::from_value(v))
            .unwrap_or(PanelLocation::Unknown);
        let screen = keys.get("lastScreen").and_then(|v| v.parse().ok());

        let mut applets = Vec::new();
        let mut icontasks_applet_id = None;

        for (applet_path, applet_keys) in &config {
            // A direct child applet: ["Containments", "<id>", "Applets", "<applet_id>"].
            if applet_path.len() != 4
                || applet_path[0] != "Containments"
                || &applet_path[1] != containment_id
                || applet_path[2] != "Applets"
            {
                continue;
            }
            let Some(plugin) = applet_keys.get("plugin") else {
                continue;
            };
            let applet_id = applet_path[3].clone();
            if plugin == "org.kde.plasma.icontasks" {
                icontasks_applet_id = Some(applet_id.clone());
            }
            applets.push(PanelApplet {
                id: applet_id,
                plugin: plugin.clone(),
            });
        }

        panels.push(Panel {
            id: containment_id.clone(),
            location,
            screen,
            applets,
            icontasks_applet_id,
        });
    }

    // Stable, readable order: by screen edge (matches how a user would
    // scan their own desktop — top panels before bottom ones, etc.).
    panels.sort_by_key(|p| format!("{:?}-{}", p.location, p.id));
    panels
}

/// Maps a `preferred://<scheme>` launcher to the standard freedesktop.org
/// MIME type its "default application" concept corresponds to — confirmed
/// live via `xdg-mime query default <mimetype>` for each of these (not an
/// exhaustive guess at every scheme Plasma's own C++ `KApplicationTrader`
/// resolution might recognize, just the ones actually verified to
/// resolve against a real default app on this system).
fn preferred_scheme_mimetype(scheme: &str) -> Option<&'static str> {
    match scheme {
        "filemanager" => Some("inode/directory"),
        "browser" => Some("x-scheme-handler/http"),
        "mailer" => Some("x-scheme-handler/mailto"),
        _ => None,
    }
}

/// Resolves a `preferred://<scheme>` launcher to a real `.desktop` id via
/// `xdg-mime query default` — the same standard mechanism KDE's own
/// default-application selection is built on (spec §26: prefer official/
/// standard tools). Confirmed live: `preferred://filemanager` (the one
/// actually pinned in this dock) resolves to `org.kde.dolphin.desktop`.
/// Returns `None` gracefully for an unmapped scheme or when no default is
/// set at all — callers already treat `app_id: None` as "show the raw
/// string," so this doesn't need its own separate failure path.
fn resolve_preferred_app_id(scheme: &str) -> Option<String> {
    let mimetype = preferred_scheme_mimetype(scheme)?;
    let output = std::process::Command::new("xdg-mime")
        .args(["query", "default", mimetype])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let desktop_file = String::from_utf8_lossy(&output.stdout).trim().to_string();
    desktop_file.strip_suffix(".desktop").map(str::to_string).filter(|s| !s.is_empty())
}

/// Pinned launchers for a specific Icons-Only Task Manager applet.
pub fn dock_launchers(containment_id: &str, applet_id: &str) -> Vec<DockLauncher> {
    let Some(path) = config_path() else {
        return Vec::new();
    };
    let Ok(contents) = fs::read_to_string(path) else {
        return Vec::new();
    };
    let config = parse_kconfig(&contents);

    let group = vec![
        "Containments".to_string(),
        containment_id.to_string(),
        "Applets".to_string(),
        applet_id.to_string(),
        "Configuration".to_string(),
        "General".to_string(),
    ];

    let Some(keys) = config.get(&group) else {
        return Vec::new();
    };
    let Some(launchers) = keys.get("launchers") else {
        return Vec::new();
    };

    launchers
        .split(',')
        .filter(|s| !s.is_empty())
        .map(|entry| {
            let app_id = entry
                .strip_prefix("applications:")
                .and_then(|s| s.strip_suffix(".desktop"))
                .map(str::to_string)
                // Prism's own dock-only launcher copy (see icons::dock_override).
                .or_else(|| crate::icons::dock_override::private_launcher_id(entry))
                .or_else(|| {
                    entry
                        .strip_prefix("preferred://")
                        .and_then(resolve_preferred_app_id)
                });
            DockLauncher {
                raw: entry.to_string(),
                app_id,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_preferred_schemes_map_to_real_mimetypes() {
        assert_eq!(preferred_scheme_mimetype("filemanager"), Some("inode/directory"));
        assert_eq!(preferred_scheme_mimetype("browser"), Some("x-scheme-handler/http"));
        assert_eq!(preferred_scheme_mimetype("mailer"), Some("x-scheme-handler/mailto"));
    }

    #[test]
    fn unknown_preferred_scheme_resolves_to_nothing() {
        // Must not guess at schemes never confirmed against a real
        // xdg-mime query — `resolve_preferred_app_id` should fall through
        // to the raw-string display, not fail or panic.
        assert_eq!(preferred_scheme_mimetype("calendar"), None);
        assert_eq!(resolve_preferred_app_id("not-a-real-scheme"), None);
    }
}
