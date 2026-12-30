//! Window decoration button icon overrides — KDE's Aurorae SVG decoration
//! themes, entirely distinct from icon-theme app icons (`discovery.rs`/
//! `overrides.rs`). Every *installed* Aurorae theme is browsable and its
//! buttons overridable, not just whichever is currently active (mirrors
//! `icons::themes::list_icon_themes`'s browse-all-then-switch shape) —
//! `set_decoration_theme` lets the user activate one they're looking at.
//! Compiled decorations (Breeze, this system's default) never appear
//! here at all: they draw their own buttons in code and have no icon
//! files, so they simply aren't Aurorae themes to discover.
//!
//! Confirmed live (2026-08-27): `kwinrc [org.kde.kdecoration2] library`
//! holds the decoration plugin's id, matching its `.so` basename 1:1
//! (`library=org.kde.breeze` for `org.kde.breeze.so`, read straight off
//! this system) — Aurorae's own plugin is `org.kde.kwin.aurorae.so`, so
//! `library == AURORAE_LIBRARY` selects it. Its `theme` value then names
//! *which* Aurorae SVG theme, prefixed `__aurorae__svg__` (that literal
//! string is embedded in the plugin binary itself, confirmed via
//! `strings /usr/lib/qt6/plugins/org.kde.kdecoration3/org.kde.kwin.aurorae.so`)
//! — e.g. `__aurorae__svg__WhiteSur` names the theme folder `WhiteSur`.
//!
//! Each Aurorae theme is a fixed, self-contained folder — confirmed
//! against `~/.local/share/aurorae/themes/WhiteSur`, an installed theme
//! on this system — not resolved by icon-theme name lookup like app
//! icons. `BUTTON_FILES` is the fixed set of button svgs a theme *may*
//! provide; a theme isn't required to ship all of them (Aurorae falls
//! back to its own default look for any that are missing), so only files
//! that actually exist are listed.
//!
//! **Pristine baseline, not the shared filename-keyed `backups::`
//! tree.** Same reasoning as `kde::panel_theme`'s `pristine_baseline_path`
//! (see its doc comment for the bug that pattern fixed): button filenames
//! like `close.svg` are identical across every Aurorae theme, so a
//! filename-only backup lookup could restore a *different* theme's
//! original close button. Keyed by theme name *and* button id here
//! instead.

use crate::backups;
use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};

const THEME_PREFIX: &str = "__aurorae__svg__";
const AURORAE_LIBRARY: &str = "org.kde.kwin.aurorae";

/// Order matches how they're shown in the UI. The frame/titlebar
/// background (`decoration.svg`) is deliberately excluded — spec's ask
/// was decoration *icons* (the buttons), not the frame artwork itself.
const BUTTON_FILES: &[&str] =
    &["close", "maximize", "minimize", "restore", "keepabove", "keepbelow", "alldesktops"];

#[derive(Debug, Clone, Serialize)]
pub struct DecorationButton {
    pub id: String,
    pub name: String,
    pub resolved_path: Option<String>,
    pub overridden: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct DecorationTheme {
    /// Directory/technical name — what `theme` (after `THEME_PREFIX`) and
    /// `override_decoration_button`/`set_decoration_theme` use.
    pub name: String,
    /// The theme's own self-declared `Name=` from `metadata.desktop`, for
    /// display — falls back to the directory name if absent.
    pub display_name: String,
    /// Whether this is what `kwinrc` currently has active — mirrors
    /// `icons::themes::IconTheme.is_active`. Every installed theme is
    /// listed and its buttons are browsable/overridable regardless of
    /// this — only the *displayed effect on your actual windows* depends
    /// on which one is active (spec: user asked to see every theme, not
    /// just whichever happens to be active right now).
    pub is_active: bool,
    pub buttons: Vec<DecorationButton>,
}

fn button_display_name(id: &str) -> &'static str {
    match id {
        "close" => "Close",
        "maximize" => "Maximize",
        "minimize" => "Minimize",
        "restore" => "Restore",
        "keepabove" => "Keep Above",
        "keepbelow" => "Keep Below",
        "alldesktops" => "All Desktops",
        _ => "Unknown",
    }
}

fn local_aurorae_root() -> Option<PathBuf> {
    Some(dirs::data_dir()?.join("aurorae").join("themes"))
}

fn system_aurorae_root() -> PathBuf {
    PathBuf::from("/usr/share/aurorae/themes")
}

fn active_aurorae_theme_name() -> Option<String> {
    let library = crate::kde::config::read("kwinrc", "org.kde.kdecoration2", "library")?;
    if library != AURORAE_LIBRARY {
        return None;
    }
    let theme = crate::kde::config::read("kwinrc", "org.kde.kdecoration2", "theme")?;
    theme.strip_prefix(THEME_PREFIX).map(|s| s.to_string())
}

/// Tiny INI-section-scoped `Name=` lookup out of a theme's
/// `metadata.desktop` `[Desktop Entry]` section — same minimal-parser
/// approach `icons::themes::ini_value` uses for `index.theme`, just for
/// the one key this needs.
fn metadata_display_name(dir: &Path, fallback: &str) -> String {
    let Ok(contents) = fs::read_to_string(dir.join("metadata.desktop")) else {
        return fallback.to_string();
    };
    let mut in_section = false;
    for line in contents.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            in_section = trimmed == "[Desktop Entry]";
            continue;
        }
        if in_section {
            if let Some(name) = trimmed.strip_prefix("Name=") {
                return name.to_string();
            }
        }
    }
    fallback.to_string()
}

fn theme_dir(theme_name: &str) -> Option<PathBuf> {
    if let Some(root) = local_aurorae_root() {
        let candidate = root.join(theme_name);
        if candidate.is_dir() {
            return Some(candidate);
        }
    }
    let candidate = system_aurorae_root().join(theme_name);
    candidate.is_dir().then_some(candidate)
}

fn safe_name(name: &str) -> String {
    name.chars()
        .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') { c } else { '_' })
        .collect()
}

fn pristine_path(theme_name: &str, button_id: &str) -> Option<PathBuf> {
    Some(
        dirs::config_dir()?
            .join("prism")
            .join("cache")
            .join("decoration_pristine")
            .join(safe_name(theme_name))
            .join(format!("{button_id}.svg")),
    )
}

fn buttons_for(theme_name: &str, dir: &Path) -> Vec<DecorationButton> {
    BUTTON_FILES
        .iter()
        .filter_map(|id| {
            let svg = dir.join(format!("{id}.svg"));
            if !svg.is_file() {
                return None;
            }
            let overridden = pristine_path(theme_name, id).map(|p| p.is_file()).unwrap_or(false);
            Some(DecorationButton {
                id: id.to_string(),
                name: button_display_name(id).to_string(),
                // Canonicalized for the same reason every other absolute
                // path resolution in this codebase now is — see
                // `discovery::canonicalize_or_self`'s doc comment.
                resolved_path: Some(crate::icons::discovery::canonicalize_or_self(
                    &svg.to_string_lossy(),
                )),
                overridden,
            })
        })
        .collect()
}

/// Every installed Aurorae decoration theme, deduplicated across the user
/// (`~/.local/share/aurorae/themes`) and system (`/usr/share/aurorae/themes`)
/// search paths — user wins on name collision, same precedence
/// `icons::themes::list_icon_themes` uses. Each theme's buttons are
/// listed and overridable regardless of whether it's the currently active
/// decoration — browsing isn't gated on activation (spec: user asked to
/// see every theme, not just whichever happens to be active).
pub fn list_decoration_themes() -> Vec<DecorationTheme> {
    let active = active_aurorae_theme_name();

    let mut seen = std::collections::HashSet::new();
    let mut themes = Vec::new();

    let mut roots = Vec::new();
    if let Some(local) = local_aurorae_root() {
        roots.push(local);
    }
    roots.push(system_aurorae_root());

    for root in roots {
        let Ok(entries) = fs::read_dir(&root) else {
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
            if name.is_empty() || !seen.insert(name.clone()) {
                continue;
            }
            let buttons = buttons_for(&name, &path);
            if buttons.is_empty() {
                continue; // not a real Aurorae theme dir (no button svgs at all)
            }
            let display_name = metadata_display_name(&path, &name);
            themes.push(DecorationTheme {
                is_active: active.as_deref() == Some(name.as_str()),
                name,
                display_name,
                buttons,
            });
        }
    }

    themes.sort_by(|a, b| a.display_name.to_lowercase().cmp(&b.display_name.to_lowercase()));
    themes
}

/// Activates an installed Aurorae theme as the current window decoration —
/// mirrors `icons::themes::set_base_theme`'s shape. Backs up the previous
/// `library`/`theme` values first (spec §23).
pub fn set_decoration_theme(theme_name: &str) -> Result<(), String> {
    if theme_dir(theme_name).is_none() {
        return Err(format!("'{theme_name}' is not a recognized installed Aurorae theme"));
    }

    backups::snapshot_config_key("kwinrc", "org.kde.kdecoration2", "library");
    backups::snapshot_config_key("kwinrc", "org.kde.kdecoration2", "theme");

    if !crate::kde::config::write("kwinrc", "org.kde.kdecoration2", "library", AURORAE_LIBRARY) {
        return Err("kwriteconfig6 failed writing decoration library".to_string());
    }
    let theme_value = format!("{THEME_PREFIX}{theme_name}");
    if !crate::kde::config::write("kwinrc", "org.kde.kdecoration2", "theme", &theme_value) {
        return Err("kwriteconfig6 failed writing decoration theme".to_string());
    }

    invalidate();
    Ok(())
}

/// Copies the whole system theme locally the first time Prism touches a
/// system-installed (not already-local) theme, so XDG/KPackage precedence
/// shadows it without ever writing to `/usr/share` (spec §29) — and so
/// buttons Prism doesn't touch keep resolving to the original theme's own
/// files rather than silently falling back to Aurorae's built-in default
/// look for anything that would otherwise be "missing" from a
/// partial local copy.
fn ensure_local_theme_dir(theme_name: &str) -> Result<PathBuf, String> {
    let local_dir = local_aurorae_root()
        .ok_or("could not resolve local aurorae themes directory")?
        .join(theme_name);
    if local_dir.is_dir() {
        return Ok(local_dir);
    }
    let system_dir = system_aurorae_root().join(theme_name);
    if !system_dir.is_dir() {
        return Err(format!("could not find Aurorae theme '{theme_name}' locally or system-wide"));
    }
    fs::create_dir_all(&local_dir).map_err(|e| e.to_string())?;
    for entry in fs::read_dir(&system_dir).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        if entry.path().is_file() {
            fs::copy(entry.path(), local_dir.join(entry.file_name())).map_err(|e| e.to_string())?;
        }
    }
    Ok(local_dir)
}

fn looks_like_svg(contents: &str) -> bool {
    let head = &contents[..contents.len().min(1024)];
    head.contains("<svg")
}

/// Overrides one button icon of the given theme. `theme_name`/`button_id`
/// come straight from `DecorationStatus`, not user-typed input, so the
/// `BUTTON_FILES` membership check is a sanity guard, not real validation.
pub fn override_decoration_button(theme_name: &str, button_id: &str, source: &Path) -> Result<(), String> {
    if !BUTTON_FILES.contains(&button_id) {
        return Err(format!("unknown decoration button id: {button_id}"));
    }
    let contents = fs::read_to_string(source).map_err(|e| e.to_string())?;
    if !looks_like_svg(&contents) {
        return Err("selected file doesn't look like a valid SVG".to_string());
    }

    let dir = ensure_local_theme_dir(theme_name)?;
    let dest = dir.join(format!("{button_id}.svg"));

    let baseline_path =
        pristine_path(theme_name, button_id).ok_or("could not resolve pristine-baseline cache path")?;
    if !baseline_path.is_file() {
        if let Some(parent) = baseline_path.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        if dest.is_file() {
            fs::copy(&dest, &baseline_path).map_err(|e| e.to_string())?;
        }
        // Also goes through the normal spec §23 backup path for the
        // general undo audit trail, same as panel_theme does alongside
        // its own dedicated pristine cache.
        backups::snapshot_file(&dest);
    }

    fs::copy(source, &dest).map_err(|e| e.to_string())?;
    invalidate();
    Ok(())
}

/// Restores a button icon to its pristine original, if Prism ever
/// overrode it (no-ops otherwise — matches `panel_theme::reset_panel_opacity`'s
/// "nothing to undo" behavior for an untouched value).
pub fn reset_decoration_button(theme_name: &str, button_id: &str) -> Result<(), String> {
    let Some(baseline_path) = pristine_path(theme_name, button_id) else {
        return Ok(());
    };
    if !baseline_path.is_file() {
        return Ok(());
    }
    let Some(dir) = theme_dir(theme_name) else {
        return Ok(());
    };
    let dest = dir.join(format!("{button_id}.svg"));
    fs::copy(&baseline_path, &dest).map_err(|e| e.to_string())?;
    let _ = fs::remove_file(&baseline_path);
    invalidate();
    Ok(())
}

/// Two distinct steps, same reasoning as `panel_theme::set_panel_opacity`'s
/// own cache-clearing block: `rebuild_desktop_cache` (only strictly needed
/// the first time `ensure_local_theme_dir` creates a new local copy of a
/// system theme) is cheap and idempotent, so it's just always run rather
/// than tracked conditionally; `KWinReconfigure` is what makes the
/// *running* KWin process actually re-read the changed SVG.
fn invalidate() {
    crate::kde::reload::rebuild_desktop_cache();
    crate::kde::reload::trigger(crate::kde::reload::ReloadTarget::KWinReconfigure);
}
