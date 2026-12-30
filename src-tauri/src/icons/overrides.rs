//! Icon override layer (spec §15, §17).
//!
//! Two distinct mechanisms depending on how the original `.desktop` file
//! references its icon (spec §17.1 — described there as "the single most
//! common source of 'my icon didn't change' bugs"):
//!
//! - **Icon theme name** (`Icon=firefox`): copy the replacement into
//!   Prism's own icon theme directory under the same name, and make the
//!   "Prism" theme active (inheriting from whatever the user's theme was,
//!   so only overridden icons differ — everything else falls through).
//! - **Absolute path** (`Icon=/opt/app/icon.png`): the theme layer can't
//!   intercept this at all. Copy the `.desktop` file to
//!   `~/.local/share/applications/`, rewrite `Icon=` to a Prism theme name,
//!   and let the copied file's XDG precedence win over the original.
//!
//! Never overwrites the original icon or `.desktop` file (Rule 3, §17.1) —
//! copies only, and the original stays exactly where it was.

use crate::backups;
use crate::kde::config;
use std::fs;
use std::path::{Path, PathBuf};

pub(crate) const PRISM_THEME_NAME: &str = "Prism";

pub fn prism_theme_dir() -> Option<PathBuf> {
    Some(dirs::data_dir()?.join("icons").join(PRISM_THEME_NAME))
}

fn user_applications_dir() -> Option<PathBuf> {
    Some(dirs::data_dir()?.join("applications"))
}

fn active_icon_theme() -> Option<String> {
    config::read("kdeglobals", "Icons", "Theme")
}

pub(crate) fn index_theme_contents(base_theme: &str) -> String {
    format!(
        "[Icon Theme]\n\
         Name={PRISM_THEME_NAME}\n\
         Comment=Prism icon overrides — inherits everything else from {base_theme}\n\
         Inherits={base_theme},hicolor\n\
         Directories=apps/scalable,dock/scalable,tray/scalable,symbolic/scalable,places/scalable\n\
         \n\
         [apps/scalable]\n\
         Context=Applications\n\
         Size=64\n\
         MinSize=8\n\
         MaxSize=512\n\
         Type=Scalable\n\
         \n\
         [dock/scalable]\n\
         Context=Applications\n\
         Size=64\n\
         MinSize=8\n\
         MaxSize=512\n\
         Type=Scalable\n\
         \n\
         [tray/scalable]\n\
         Context=Status\n\
         Size=64\n\
         MinSize=8\n\
         MaxSize=512\n\
         Type=Scalable\n\
         \n\
         [symbolic/scalable]\n\
         Context=Actions\n\
         Size=64\n\
         MinSize=8\n\
         MaxSize=512\n\
         Type=Scalable\n\
         \n\
         [places/scalable]\n\
         Context=Places\n\
         Size=64\n\
         MinSize=8\n\
         MaxSize=512\n\
         Type=Scalable\n\
         \n\
         [mimetypes/scalable]\n\
         Context=MimeTypes\n\
         Size=64\n\
         MinSize=8\n\
         MaxSize=512\n\
         Type=Scalable\n"
    )
}

/// Appends a `<subdir>/scalable` category to an *existing* `index.theme`'s
/// `Directories=` line if it predates that category being added — added
/// 2026-08-27 for folder icon overrides (`icons::folders`), generalized
/// the same day for file-type icons (`icons::mimetypes`). Without this, a
/// Prism theme dir created before a given category existed would silently
/// never resolve any icon Prism writes there, since `Directories=` is
/// exactly what tells icon-theme consumers which subdirectories exist at
/// all. Idempotent — a no-op once the line already lists it, whether from
/// this migration or a fresh `index_theme_contents()` write.
fn migrate_index_theme_add_directory(index_path: &Path, subdir: &str, context: &str) {
    let category = format!("{subdir}/scalable");
    let Ok(contents) = fs::read_to_string(index_path) else { return };
    if contents.contains(&category) {
        return;
    }
    let mut out = String::with_capacity(contents.len() + 256);
    let mut migrated = false;
    for line in contents.lines() {
        if let Some(rest) = line.strip_prefix("Directories=") {
            out.push_str("Directories=");
            out.push_str(rest.trim_end());
            out.push(',');
            out.push_str(&category);
            out.push('\n');
            migrated = true;
        } else {
            out.push_str(line);
            out.push('\n');
        }
    }
    if migrated {
        out.push_str(&format!(
            "\n[{category}]\nContext={context}\nSize=64\nMinSize=8\nMaxSize=512\nType=Scalable\n"
        ));
        let _ = fs::write(index_path, out);
    }
}

/// Creates the Prism theme directory structure and `index.theme` if they
/// don't exist yet. Deliberately does **not** overwrite an existing
/// `index.theme` — its `Inherits=` line captures whatever the user's real
/// theme was the first time Prism ever ran, and regenerating it after
/// Prism itself becomes the active theme would self-referentially inherit
/// from "Prism" instead.
pub(crate) fn ensure_prism_theme() -> Result<PathBuf, String> {
    let dir = prism_theme_dir().ok_or("could not resolve icons directory")?;
    for sub in [
        "apps/scalable",
        "dock/scalable",
        "tray/scalable",
        "symbolic/scalable",
        "places/scalable",
        "mimetypes/scalable",
    ] {
        fs::create_dir_all(dir.join(sub)).map_err(|e| e.to_string())?;
    }

    let index_path = dir.join("index.theme");
    if !index_path.exists() {
        let base_theme = active_icon_theme()
            .filter(|t| t != PRISM_THEME_NAME)
            .unwrap_or_else(|| "breeze".to_string());
        fs::write(&index_path, index_theme_contents(&base_theme)).map_err(|e| e.to_string())?;
    } else {
        migrate_index_theme_add_directory(&index_path, "places", "Places");
        migrate_index_theme_add_directory(&index_path, "mimetypes", "MimeTypes");
    }

    Ok(dir)
}

/// Switches the active icon theme to Prism, if it isn't already — backed
/// up first (spec §23) so it can be restored exactly.
pub(crate) fn ensure_prism_theme_active() -> Result<(), String> {
    if active_icon_theme().as_deref() == Some(PRISM_THEME_NAME) {
        return Ok(());
    }
    backups::snapshot_config_key("kdeglobals", "Icons", "Theme")
        .ok_or("could not create backup, refusing to switch icon theme")?;
    if !config::write("kdeglobals", "Icons", "Theme", PRISM_THEME_NAME) {
        return Err("kwriteconfig6 failed switching icon theme".to_string());
    }
    Ok(())
}

/// Copies a source icon file into Prism's theme, preserving its extension
/// (SVG is preferred per spec §15, but PNG is accepted too — matches
/// what a KDE icon theme's scalable directory tolerates in practice).
pub(crate) fn copy_into_theme(source: &Path, dest_dir: &Path, base_name: &str) -> Result<PathBuf, String> {
    if !source.is_file() {
        return Err("source file does not exist".to_string());
    }
    let ext = source
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("svg");
    if ext.eq_ignore_ascii_case("svg") {
        let contents = fs::read_to_string(source).map_err(|e| e.to_string())?;
        if !looks_like_svg(&contents) {
            return Err("selected file doesn't look like a valid SVG".to_string());
        }
    }

    let dest = dest_dir.join(format!("{base_name}.{ext}"));
    fs::copy(source, &dest).map_err(|e| e.to_string())?;
    Ok(dest)
}

/// Generic Rule-1 override for a fixed, pre-declared icon-theme-name
/// category — shared by `icons::folders` ("places") and
/// `icons::mimetypes` ("mimetypes"), which differ only in which
/// subdirectory and which fixed list of valid names they use. Both are
/// pure theme-name lookups with no `.desktop`/app-id involved, so there's
/// no Rule 2 case to handle the way app icons have one.
pub(crate) fn override_theme_slot(subdir: &str, name: &str, source: &Path) -> Result<(), String> {
    let theme_dir = ensure_prism_theme()?;
    let dest_dir = theme_dir.join(subdir).join("scalable");
    copy_into_theme(source, &dest_dir, name)?;
    ensure_prism_theme_active()?;
    invalidate_caches(false);
    Ok(())
}

pub(crate) fn reset_theme_slot(subdir: &str, name: &str) {
    let Some(theme_dir) = prism_theme_dir() else { return };
    let dest_dir = theme_dir.join(subdir).join("scalable");
    for ext in ["svg", "png"] {
        let _ = fs::remove_file(dest_dir.join(format!("{name}.{ext}")));
    }
    invalidate_caches(false);
}

/// Minimal validity check (spec §15 "Detect invalid SVG") — not a full XML
/// parse, just enough to reject an obviously-wrong file (e.g. a PNG
/// renamed to `.svg`) before it lands in the theme directory.
fn looks_like_svg(contents: &str) -> bool {
    let head = &contents[..contents.len().min(1024)];
    head.contains("<svg")
}

fn find_system_desktop_file(app_id: &str) -> Option<PathBuf> {
    for dir in [
        dirs::data_dir().map(|d| d.join("applications")),
        Some(PathBuf::from("/usr/share/applications")),
    ]
    .into_iter()
    .flatten()
    {
        let candidate = dir.join(format!("{app_id}.desktop"));
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn rewrite_icon_line(contents: &str, new_icon_name: &str) -> String {
    let mut in_desktop_entry = false;
    let mut out = String::with_capacity(contents.len());
    for line in contents.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            in_desktop_entry = trimmed == "[Desktop Entry]";
            out.push_str(line);
            out.push('\n');
            continue;
        }
        if in_desktop_entry && trimmed.starts_with("Icon=") {
            out.push_str("Icon=");
            out.push_str(new_icon_name);
            out.push('\n');
        } else {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

/// Overrides an application's icon. `icon_ref` is the app's current raw
/// `Icon=` value (from `AppIcon.icon_ref`) — the caller decides nothing
/// about which mechanism to use, this does, per spec §17.1.
pub fn override_application_icon(app_id: &str, icon_ref: &str, source: &Path) -> Result<(), String> {
    let theme_dir = ensure_prism_theme()?;
    let apps_dir = theme_dir.join("apps").join("scalable");

    if icon_ref.starts_with('/') {
        // Rule 2: absolute path. The theme layer can't intercept this —
        // copy the .desktop file locally with a rewritten Icon=.
        let original = find_system_desktop_file(app_id)
            .ok_or_else(|| format!("could not find the original .desktop file for {app_id}"))?;
        let prism_icon_name = format!("prism-{app_id}");
        copy_into_theme(source, &apps_dir, &prism_icon_name)?;

        let user_apps = user_applications_dir().ok_or("could not resolve applications directory")?;
        fs::create_dir_all(&user_apps).map_err(|e| e.to_string())?;
        let dest_desktop = user_apps.join(format!("{app_id}.desktop"));

        // Back up whatever's currently at the destination (spec §23) — the
        // common case is nothing (snapshot_file no-ops on a missing file),
        // but if the user already had their own local override here before
        // Prism ever ran, this is what keeps Prism from silently erasing it.
        backups::snapshot_file(&dest_desktop);

        let contents = fs::read_to_string(&original).map_err(|e| e.to_string())?;
        let rewritten = rewrite_icon_line(&contents, &prism_icon_name);
        fs::write(&dest_desktop, rewritten).map_err(|e| e.to_string())?;

        ensure_prism_theme_active()?;
        invalidate_caches(true);
        Ok(())
    } else {
        // Rule 1: icon theme name.
        copy_into_theme(source, &apps_dir, icon_ref)?;
        ensure_prism_theme_active()?;
        invalidate_caches(false);
        Ok(())
    }
}

/// Removes an override, restoring the original icon.
pub fn reset_application_icon(app_id: &str, icon_ref: &str) -> Result<(), String> {
    let Some(theme_dir) = prism_theme_dir() else {
        return Ok(());
    };
    let apps_dir = theme_dir.join("apps").join("scalable");

    if icon_ref.starts_with('/') {
        let prism_icon_name = format!("prism-{app_id}");
        for ext in ["svg", "png"] {
            let _ = fs::remove_file(apps_dir.join(format!("{prism_icon_name}.{ext}")));
        }
        if let Some(user_apps) = user_applications_dir() {
            let _ = fs::remove_file(user_apps.join(format!("{app_id}.desktop")));
        }
    } else {
        for ext in ["svg", "png"] {
            let _ = fs::remove_file(apps_dir.join(format!("{icon_ref}.{ext}")));
        }
    }

    invalidate_caches(icon_ref.starts_with('/'));
    Ok(())
}

/// Cache invalidation (spec §17.3) — batch, then invalidate once (the
/// caller is one icon change per call here; a future "apply several at
/// once" flow should call this once after the whole batch, not per-icon).
pub(crate) fn invalidate_caches(desktop_files_changed: bool) {
    if desktop_files_changed {
        crate::kde::reload::rebuild_desktop_cache();
    }
    if let Some(dir) = prism_theme_dir() {
        // Touching the theme directory's mtime is what most icon-cache
        // watchers (including Qt's own) key off to notice a change.
        let _ = filetime_touch(&dir);
    }
    // Confirmed live (2026-08-20) to be the piece that makes an
    // already-running app (the KDE taskbar/launcher) redraw a stale icon
    // after Reset — without it the file/resolution is already correct but
    // nothing tells running apps to look again. Unconditional: this is
    // about icon-theme resolution refreshing elsewhere, not the
    // .desktop-cache rebuild above, so it applies to both override
    // mechanisms (theme-name and absolute-path) alike.
    crate::kde::reload::broadcast_icon_changed();
}

fn filetime_touch(dir: &Path) -> std::io::Result<()> {
    // No new dependency for this — re-writing the directory's own
    // index.theme file with identical bytes bumps its mtime, which is
    // enough to invalidate mtime-based icon cache checks without needing
    // a filetime crate just for `touch`.
    let index = dir.join("index.theme");
    if let Ok(contents) = fs::read(&index) {
        fs::write(&index, contents)?;
    }
    Ok(())
}

// ── Tray-only overrides ─────────────────────────────────────────────────
//
// Written to the Prism theme's own `tray/scalable` directory, separate from
// `apps/scalable` (application icons) and from dock overrides (which don't
// use the theme at all, see `icons::dock_override`). Name-based SNI items
// only: Plasma resolves the item's `IconName` through the theme chain, so a
// file here shadows it. If an app reports the very same name for its tray
// icon and its application icon, both change: that is the theme lookup, not
// something Prism can split.

fn tray_file_names(icon_name: &str) -> Option<Vec<PathBuf>> {
    if icon_name.is_empty() || icon_name.contains('/') || icon_name.starts_with('.') {
        return None;
    }
    let dir = prism_theme_dir()?.join("tray").join("scalable");
    Some(["svg", "png"].iter().map(|e| dir.join(format!("{icon_name}.{e}"))).collect())
}

pub fn tray_override_exists(icon_name: &str) -> bool {
    tray_file_names(icon_name).is_some_and(|v| v.iter().any(|p| p.is_file()))
}

pub fn override_tray_icon(icon_name: &str, source: &Path) -> Result<(), String> {
    if tray_file_names(icon_name).is_none() {
        return Err("only theme-named tray icons can be overridden (this one is a path or empty)".into());
    }
    // Drop a stale file of the other extension so the new one is what resolves.
    reset_theme_slot("tray", icon_name);
    override_theme_slot("tray", icon_name, source)
}

pub fn reset_tray_icon(icon_name: &str) -> Result<(), String> {
    if tray_file_names(icon_name).is_none() {
        return Err("invalid icon name".into());
    }
    reset_theme_slot("tray", icon_name);
    Ok(())
}
