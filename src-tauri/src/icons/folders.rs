//! Folder icon overrides — the icon theme's "places" category (spec:
//! "the folders being used in our system, the different types... git
//! folder or regular empty folder"). A theme-wide category browser, the
//! same shape as `discovery::discover_system_settings_icons` and
//! `decorations::list_decoration_themes`: fixed, well-known icon *names*
//! (not a filesystem scan of actual folders — a folder's on-disk icon is
//! either the theme's `folder`/`folder-git`/etc. default or a per-folder
//! `.directory` override, and the latter is a separate, unbuilt feature;
//! this covers the former, which is what changes how *every* folder of a
//! given kind looks system-wide).
//!
//! `FOLDER_ICON_SLOTS`' names were confirmed against an actually-installed
//! theme on this system (`WhiteSur-dark`, under `places/scalable/`) rather
//! than guessed — including the git-hosting ones (`folder-git`,
//! `folder-github`, `folder-gitlab`) the spec request specifically named,
//! and `user-desktop` (not `folder-desktop`) for the Desktop slot, matching
//! what KDE itself already writes into `~/Desktop/.directory` on this
//! system (`Icon=user-desktop`, confirmed live).
//!
//! Reuses `overrides.rs`'s Rule-1 (icon-theme-name) machinery directly —
//! these are pure theme-name lookups, no `.desktop`/app-id involved at
//! all, so there's no Rule 2 case here the way app icons have one.

use super::overrides::{override_theme_slot, prism_theme_dir, reset_theme_slot};
use serde::Serialize;
use std::path::Path;

const SUBDIR: &str = "places";

/// (icon-theme name, display label) — order matches the UI. Generic
/// `folder`/`folder-open` first (a regular folder's two states — added
/// 2026-08-27 alongside the closed one per request), then XDG
/// special-purpose folders, then version-control-hosting folders last
/// (the "git folder" the request specifically called out).
const FOLDER_ICON_SLOTS: &[(&str, &str)] = &[
    ("folder", "Folder"),
    ("folder-open", "Folder (Open)"),
    ("folder-documents", "Documents"),
    ("folder-download", "Downloads"),
    ("folder-music", "Music"),
    ("folder-pictures", "Pictures"),
    ("folder-videos", "Videos"),
    ("folder-templates", "Templates"),
    ("folder-publicshare", "Public Share"),
    ("user-desktop", "Desktop"),
    ("folder-git", "Git Repository"),
    ("folder-github", "GitHub Repository"),
    ("folder-gitlab", "GitLab Repository"),
];

#[derive(Debug, Clone, Serialize)]
pub struct FolderIcon {
    /// The raw icon-theme name — what `override_folder_icon`/
    /// `reset_folder_icon` key off.
    pub name: String,
    pub label: String,
    pub resolved_path: Option<String>,
    pub overridden: bool,
}

pub fn discover_folder_icons() -> Vec<FolderIcon> {
    let names: Vec<&str> = FOLDER_ICON_SLOTS.iter().map(|(n, _)| *n).collect();
    let resolved = super::discovery::resolve_theme_icons_parallel(&names);
    let prism_dir = prism_theme_dir();

    FOLDER_ICON_SLOTS
        .iter()
        .map(|(name, label)| {
            let resolved_path = resolved.get(*name).cloned();
            let overridden = match (&resolved_path, &prism_dir) {
                (Some(path), Some(dir)) => Path::new(path).starts_with(dir),
                _ => false,
            };
            FolderIcon {
                name: name.to_string(),
                label: label.to_string(),
                resolved_path,
                overridden,
            }
        })
        .collect()
}

/// Overrides one folder-icon slot, theme-wide — identical shape to Rule 1
/// in `overrides::override_application_icon`, just without an app-id or
/// `.desktop` file involved (these are pure icon-theme names).
pub fn override_folder_icon(name: &str, source: &Path) -> Result<(), String> {
    if !FOLDER_ICON_SLOTS.iter().any(|(n, _)| *n == name) {
        return Err(format!("unknown folder icon slot: {name}"));
    }
    override_theme_slot(SUBDIR, name, source)
}

pub fn reset_folder_icon(name: &str) -> Result<(), String> {
    reset_theme_slot(SUBDIR, name);
    Ok(())
}
