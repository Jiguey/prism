//! Icon theme browsing/switching (spec §16) — pick a whole installed icon
//! theme as Prism's base, distinct from per-icon overrides (`overrides.rs`).
//!
//! Prism's own meta-theme stays the active `kdeglobals` theme either way —
//! "switching theme" here means rewriting Prism's own `index.theme`
//! `Inherits=` line to point at a different real theme, not deactivating
//! Prism. That way any per-icon overrides a user has already made (via
//! `/icons/apps` or `/icons/dock`) keep applying no matter which base is
//! picked, instead of silently disappearing while a non-Prism theme is
//! active.

use super::overrides::{
    ensure_prism_theme, ensure_prism_theme_active, index_theme_contents, invalidate_caches,
    prism_theme_dir,
};
use crate::backups;
use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize)]
pub struct IconTheme {
    /// Directory/technical name — what goes in `Inherits=` and `kdeglobals`.
    pub name: String,
    /// The theme's own self-declared `Name=` from its `index.theme`, for
    /// display — falls back to the directory name if absent.
    pub display_name: String,
    /// The base theme Prism inherited from the very first time it ever ran
    /// (frozen, see `original_base_theme()`) — "Original" in the Themes UI,
    /// what Reset switches back to. Deliberately not called "current" —
    /// that reads as "currently active," which is `is_active` below, a
    /// naming confusion a live user hit before this was renamed.
    pub is_original: bool,
    /// Whether this is what Prism's `index.theme` inherits from right now.
    pub is_active: bool,
}

fn theme_search_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(d) = dirs::data_dir() {
        dirs.push(d.join("icons"));
    }
    dirs.push(PathBuf::from("/usr/share/icons"));
    dirs
}

/// Tiny INI-section-scoped value lookup — just enough to read `Name=`,
/// `Hidden=`, and `Directories=` out of an `[Icon Theme]` section without
/// pulling in a full INI parser for three keys.
fn ini_value(contents: &str, section: &str, key: &str) -> Option<String> {
    let mut in_section = false;
    for line in contents.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            in_section = trimmed == format!("[{section}]");
            continue;
        }
        if in_section {
            if let Some(value) = trimmed.strip_prefix(&format!("{key}=")) {
                return Some(value.to_string());
            }
        }
    }
    None
}

/// Excludes technical/non-selectable entries by name — cursor themes,
/// Prism's own meta-theme, and the `hicolor`/`default` fallback aliases
/// every system has, none of which make sense as a user-facing "pick a
/// theme" choice.
fn should_skip_theme_name(name: &str) -> bool {
    let lower = name.to_lowercase();
    lower == "hicolor"
        || lower == "prism"
        || lower == "default"
        || lower.contains("cursor")
}

fn is_selectable_theme(contents: &str) -> bool {
    if ini_value(contents, "Icon Theme", "Hidden").as_deref() == Some("true") {
        return false;
    }
    ini_value(contents, "Icon Theme", "Directories")
        .map(|d| !d.trim().is_empty())
        .unwrap_or(false)
}

/// The base theme currently in a theme dir's own `index.theme`
/// `Inherits=` line — first component before the `,hicolor` suffix.
pub(crate) fn current_base_theme(dir: &Path) -> Option<String> {
    let contents = fs::read_to_string(dir.join("index.theme")).ok()?;
    let inherits = ini_value(&contents, "Icon Theme", "Inherits")?;
    inherits.split(',').next().map(|s| s.trim().to_string())
}

fn original_theme_marker_path() -> Option<PathBuf> {
    Some(dirs::config_dir()?.join("prism").join("cache").join("original_icon_theme"))
}

/// The base theme Prism inherited from the very first time it ever ran,
/// captured once and frozen forever in a marker file — this is "Current" in
/// the Themes UI and what Reset switches back to, distinct from whatever
/// `index.theme`'s `Inherits=` says *right now* after any number of
/// switches. Created lazily on first read: `ensure_prism_theme()` already
/// guarantees `index.theme` exists with a genuine, real original
/// `Inherits=` the first time *any* Prism icon feature runs (icon override
/// or theme switch, whichever happens first) — this just freezes that
/// value permanently before anything can ever change it.
pub fn original_base_theme() -> Option<String> {
    let marker = original_theme_marker_path()?;
    if let Ok(existing) = fs::read_to_string(&marker) {
        let trimmed = existing.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }

    let dir = ensure_prism_theme().ok()?;
    let base = current_base_theme(&dir)?;
    if let Some(parent) = marker.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let _ = fs::write(&marker, &base);
    Some(base)
}

/// Every installed, user-selectable icon theme, deduplicated across the
/// user (`~/.local/share/icons`) and system (`/usr/share/icons`) search
/// paths — user wins on name collision, same precedence discovery.rs uses
/// for `.desktop` files.
pub fn list_icon_themes() -> Vec<IconTheme> {
    let original = original_base_theme();
    let active = prism_theme_dir().and_then(|d| current_base_theme(&d));

    let mut seen = std::collections::HashSet::new();
    let mut themes = Vec::new();

    for dir in theme_search_dirs() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let Some(name) = path.file_name().and_then(|n| n.to_str()).map(str::to_string) else {
                continue;
            };
            if name.is_empty() || should_skip_theme_name(&name) || !seen.insert(name.clone()) {
                continue;
            }
            let Ok(contents) = fs::read_to_string(path.join("index.theme")) else {
                continue;
            };
            if !is_selectable_theme(&contents) {
                continue;
            }
            let display_name =
                ini_value(&contents, "Icon Theme", "Name").unwrap_or_else(|| name.clone());

            themes.push(IconTheme {
                is_original: original.as_deref() == Some(name.as_str()),
                is_active: active.as_deref() == Some(name.as_str()),
                name,
                display_name,
            });
        }
    }

    themes.sort_by(|a, b| a.display_name.to_lowercase().cmp(&b.display_name.to_lowercase()));
    themes
}

/// Switches Prism's base theme to `theme_name` — rewrites Prism's own
/// `index.theme` `Inherits=` line (via the same `index_theme_contents()`
/// generator `ensure_prism_theme()` uses for the initial write; calling it
/// again here is a deliberate, explicit user action, not the accidental
/// self-inheriting regeneration that function's own doc comment warns
/// against) and makes sure Prism is still the active `kdeglobals` theme.
pub fn set_base_theme(theme_name: &str) -> Result<(), String> {
    if !list_icon_themes().iter().any(|t| t.name == theme_name) {
        return Err(format!(
            "'{theme_name}' is not a recognized installed icon theme"
        ));
    }

    let dir = ensure_prism_theme()?;
    let index_path = dir.join("index.theme");
    // Best-effort insurance on top of the primary undo path (switching back
    // to whichever theme is flagged `is_original`) — spec §23 backs up
    // before every write.
    backups::snapshot_file(&index_path);

    fs::write(&index_path, index_theme_contents(theme_name)).map_err(|e| e.to_string())?;
    ensure_prism_theme_active()?;
    invalidate_caches(false);
    Ok(())
}

/// Switches back to the theme Prism originally inherited from before any
/// switching ever happened — the "reset in case we break something" path.
pub fn reset_base_theme() -> Result<(), String> {
    let original = original_base_theme().ok_or("could not determine the original icon theme")?;
    set_base_theme(&original)
}

#[cfg(test)]
mod live_switch {
    /// Dev helper on a live session: `THEME=MacTahoe cargo test --lib live_switch -- --ignored`.
    #[test]
    #[ignore]
    fn switch_base_theme() {
        if let Ok(t) = std::env::var("THEME") {
            super::set_base_theme(&t).unwrap();
        }
    }
}
