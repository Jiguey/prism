//! Application icon discovery (spec §14).
//!
//! Scans `.desktop` files from the standard XDG application directories and
//! resolves each one's current icon to an actual file path, so the frontend
//! can show a real preview instead of just the theme-name string.

use serde::Serialize;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone, Serialize)]
pub struct AppIcon {
    /// The `.desktop` file's basename without extension (e.g.
    /// `org.kde.konsole`) — stable, used elsewhere to cross-reference
    /// pinned/launcher entries against this list.
    pub id: String,
    pub name: String,
    /// The raw `Icon=` value — either a theme name or an absolute path.
    pub icon_ref: String,
    /// Absolute path to the resolved icon file, if resolvable. `None` means
    /// the theme name couldn't be resolved anywhere in the active theme's
    /// inheritance chain — the frontend should show a placeholder, not fail.
    pub resolved_path: Option<String>,
    /// Whether the resolved icon currently comes from Prism's own override
    /// theme directory rather than the user's original theme — computed by
    /// checking the resolved path's location, not by tracking state
    /// separately, so it can't drift out of sync with reality.
    pub overridden: bool,
}

struct DesktopEntry {
    id: String,
    name: String,
    icon_ref: String,
}

/// Raw fields read off a `.desktop` file, before either scanner (regular
/// apps vs. System Settings modules) decides whether to keep it — the two
/// want opposite answers for `no_display`/`alias_for_systemsettings` (spec:
/// System Settings module entries are real `.desktop` files too, just with
/// `NoDisplay=true` and `X-KDE-AliasFor=systemsettings` since they're never
/// meant to appear in an app launcher — confirmed against all 69
/// `kcm_*.desktop` files on this system, every one has both).
struct RawEntry {
    name: Option<String>,
    icon: Option<String>,
    is_application: bool,
    no_display: bool,
    hidden: bool,
    alias_for_systemsettings: bool,
}

/// Flatpak apps' `.desktop` files live under their own `exports/share/
/// applications` tree, never the plain XDG applications dirs above them —
/// confirmed live: Zen Browser, installed via Flatpak, was completely
/// invisible to discovery (not even an unresolved entry — the id
/// `app.zen_browser.zen` matched nothing at all) because this function
/// simply never looked there. The asset-protocol scope in
/// `tauri.conf.json` already listed both Flatpak paths (added for a
/// different reason — resolving *icon* files a Flatpak app ships), which
/// is what made this gap easy to miss: the icon path was reachable, only
/// the `.desktop` file discovery that would have pointed at it wasn't.
pub(crate) fn application_dirs() -> Vec<PathBuf> {
    // User directory first — scanned first below so its entries win when an
    // id collides with a system one, matching the XDG desktop-file override
    // rule (spec §17.1's same precedence idea, applied to discovery here).
    let mut dirs = Vec::new();
    if let Some(data_dir) = dirs::data_dir() {
        dirs.push(data_dir.join("applications"));
        dirs.push(data_dir.join("flatpak").join("exports").join("share").join("applications"));
    }
    dirs.push(PathBuf::from("/usr/share/applications"));
    dirs.push(PathBuf::from("/var/lib/flatpak/exports/share/applications"));
    dirs
}

fn parse_raw(path: &Path) -> Option<RawEntry> {
    let contents = fs::read_to_string(path).ok()?;
    let mut in_desktop_entry = false;
    let mut raw = RawEntry {
        name: None,
        icon: None,
        is_application: false,
        no_display: false,
        hidden: false,
        alias_for_systemsettings: false,
    };

    for raw_line in contents.lines() {
        let line = raw_line.trim();
        if line.starts_with('[') {
            in_desktop_entry = line == "[Desktop Entry]";
            continue;
        }
        if !in_desktop_entry {
            continue;
        }
        if let Some(v) = line.strip_prefix("Type=") {
            raw.is_application = v == "Application";
        } else if let Some(v) = line.strip_prefix("Name=") {
            raw.name = Some(v.to_string());
        } else if let Some(v) = line.strip_prefix("Icon=") {
            raw.icon = Some(v.to_string());
        } else if let Some(v) = line.strip_prefix("NoDisplay=") {
            raw.no_display = v == "true";
        } else if let Some(v) = line.strip_prefix("Hidden=") {
            raw.hidden = v == "true";
        } else if let Some(v) = line.strip_prefix("X-KDE-AliasFor=") {
            raw.alias_for_systemsettings = v == "systemsettings";
        }
    }

    Some(raw)
}

fn parse_desktop_file(path: &Path, id: String) -> Option<DesktopEntry> {
    let raw = parse_raw(path)?;
    if !raw.is_application || raw.no_display || raw.hidden {
        return None;
    }
    Some(DesktopEntry { id, name: raw.name?, icon_ref: raw.icon.unwrap_or_default() })
}

fn parse_settings_module_file(path: &Path, id: String) -> Option<DesktopEntry> {
    let raw = parse_raw(path)?;
    if !raw.is_application || raw.hidden || !raw.alias_for_systemsettings {
        return None;
    }
    Some(DesktopEntry { id, name: raw.name?, icon_ref: raw.icon.unwrap_or_default() })
}

fn scan_desktop_entries_with(
    parse: impl Fn(&Path, String) -> Option<DesktopEntry>,
) -> Vec<DesktopEntry> {
    let mut seen_ids = std::collections::HashSet::new();
    let mut entries = Vec::new();

    for dir in application_dirs() {
        let Ok(read_dir) = fs::read_dir(&dir) else {
            continue;
        };
        for item in read_dir.flatten() {
            let path = item.path();
            if path.extension().and_then(|e| e.to_str()) != Some("desktop") {
                continue;
            }
            let Some(id) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            if !seen_ids.insert(id.to_string()) {
                continue; // already found in a higher-precedence dir
            }
            if let Some(parsed) = parse(&path, id.to_string()) {
                entries.push(parsed);
            }
        }
    }

    entries
}

fn scan_desktop_entries() -> Vec<DesktopEntry> {
    scan_desktop_entries_with(parse_desktop_file)
}

fn scan_settings_module_entries() -> Vec<DesktopEntry> {
    scan_desktop_entries_with(parse_settings_module_file)
}

/// `kiconfinder6` has no size/variant option at all (confirmed via
/// `kiconfinder6 --help` — just `iconname`, nothing else) and in practice
/// returns whichever sized directory it happens to scan first, which
/// isn't consistently the best one — confirmed live: `kiconfinder6 folder`
/// on this system returns `places/16/folder.svg` even though
/// `places/scalable/folder.svg` also exists right next to it. For a theme
/// that draws small and large icons differently (common — small sizes are
/// often simplified for legibility), that silently shows a *different*,
/// less-detailed icon than the one actually used at real desktop sizes —
/// confirmed to be the cause of a live report that Prism's folder preview
/// looked "filled in" while an actual desktop folder looked "hollow."
/// Rewrites a resolved path to its `scalable` sibling if one exists,
/// falling back to the largest available numbered-size sibling otherwise,
/// then resolves any symlink to its real target.
///
/// **The symlink resolution is not optional polish — it works around a
/// real bug in Tauri itself** (confirmed by reading
/// `tauri-2.11.5/src/scope/fs.rs`'s `try_resolve_symlink_and_canonicalize`,
/// the function backing the asset protocol's scope check that gates every
/// `convertFileSrc` image load): it calls `std::fs::read_link()` on a
/// symlink, which returns the target exactly as stored on disk *without*
/// resolving it against the symlink's own parent directory. Icon themes
/// very commonly symlink one file name to another *in the same
/// directory* using a bare relative target with no path component at all
/// (confirmed live: `application-zip.svg -> application-x-rdata.svg`,
/// and 585 of this theme's 703 mimetype icons are exactly this pattern)
/// — `read_link()` on that returns literally `"application-x-rdata.svg"`,
/// which doesn't exist relative to the app's own working directory, so
/// Tauri's own existence check fails and it returns that bogus relative
/// path unresolved. A bare filename can never match an absolute-path
/// scope pattern like `$HOME/.local/share/icons/**`, so the request is
/// silently rejected — surfacing as a broken-image icon in the UI even
/// though this function had already resolved a perfectly real file.
/// Canonicalizing here means the frontend never receives a symlink path
/// at all, only the real file underneath, sidestepping Tauri's bug
/// entirely rather than working around it per-caller.
fn prefer_higher_resolution(path: &str) -> String {
    let p = Path::new(path);
    let (Some(size_dir), Some(file_name)) = (p.parent(), p.file_name()) else {
        return canonicalize_or_self(path);
    };
    let Some(category_dir) = size_dir.parent() else {
        return canonicalize_or_self(path);
    };

    let scalable_candidate = category_dir.join("scalable").join(file_name);
    if scalable_candidate.is_file() {
        return canonicalize_or_self(&scalable_candidate.to_string_lossy());
    }

    let mut best: Option<(u32, PathBuf)> = None;
    if let Ok(entries) = std::fs::read_dir(category_dir) {
        for entry in entries.flatten() {
            let Some(n) = entry.file_name().to_str().and_then(|s| s.parse::<u32>().ok()) else {
                continue;
            };
            let candidate = entry.path().join(file_name);
            if candidate.is_file() && best.as_ref().map(|(best_n, _)| n > *best_n).unwrap_or(true) {
                best = Some((n, candidate));
            }
        }
    }
    match best {
        Some((_, path)) => canonicalize_or_self(&path.to_string_lossy()),
        None => canonicalize_or_self(path),
    }
}

pub(crate) fn canonicalize_or_self(path: &str) -> String {
    std::fs::canonicalize(path)
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_else(|_| path.to_string())
}

/// Resolves a batch of icon theme names to file paths in a single
/// `kiconfinder6` call (spec §26: prefer official KDE tools) — one process
/// spawn for the whole app list instead of one per icon, since each spawn
/// costs ~100ms and there can be 150+ applications. `pub(crate)` — also
/// used by `icons::tray` for name-based tray icon previews.
///
/// **Only reliable for names that resolve to their own dedicated icon.**
/// When several requested names share a fallback (e.g. multiple MIME
/// types all falling back to the same `*-x-generic` icon — confirmed
/// live), their output lines collapse to the same file stem and this
/// can't tell which request produced which line; some end up silently
/// missing from the map even though a fallback icon genuinely exists for
/// them. Fine for real installed apps (nearly always have their own
/// dedicated icon), wrong often enough for curated MIME/places lists that
/// `resolve_theme_icons_parallel` exists instead for those.
pub(crate) fn resolve_theme_icons(names: &[&str]) -> HashMap<String, String> {
    if names.is_empty() {
        return HashMap::new();
    }

    let Ok(output) = Command::new("kiconfinder6").args(names).output() else {
        return HashMap::new();
    };

    // kiconfinder6 omits a line entirely for names it can't resolve, so
    // output order doesn't line up positionally with input order — match by
    // the resolved file's stem (icon names are their own file's basename)
    // instead of by position.
    let mut map = HashMap::new();
    for line in String::from_utf8_lossy(&output.stdout).lines() {
        let line = line.trim();
        if let Some(stem) = Path::new(line).file_stem().and_then(|s| s.to_str()) {
            map.insert(stem.to_string(), prefer_higher_resolution(line));
        }
    }
    map
}

/// Resolves a single icon-theme name unambiguously — unlike
/// `resolve_theme_icons`'s batched stem-matching, a lone `kiconfinder6`
/// call's result can always be attributed correctly to the name that was
/// asked for, whether it's a dedicated icon or KIconLoader's own fallback
/// (e.g. an unthemed MIME type falling back to a generic like
/// `image-x-generic` — a real, common, and entirely valid result, not a
/// failure to resolve).
fn resolve_theme_icon_exact(name: &str) -> Option<String> {
    let output = Command::new("kiconfinder6").arg(name).output().ok()?;
    let path = String::from_utf8_lossy(&output.stdout).trim().to_string();
    (!path.is_empty()).then(|| prefer_higher_resolution(&path))
}

/// `resolve_theme_icon_exact`, run for every name in parallel (plain
/// `std::thread::scope`, no new dependency) rather than the ~150+ serial
/// spawns `resolve_theme_icons` specifically avoids for the full app
/// list — fine here because `icons::folders`/`icons::mimetypes`' curated
/// slot lists are short (a few dozen at most), so even one process per
/// name stays fast when parallelized. Keyed by the *requested* name, not
/// the resolved file's stem, so lookups by the original name always work.
pub(crate) fn resolve_theme_icons_parallel(names: &[&str]) -> HashMap<String, String> {
    std::thread::scope(|scope| {
        names
            .iter()
            .map(|&name| scope.spawn(move || (name.to_string(), resolve_theme_icon_exact(name))))
            .collect::<Vec<_>>()
            .into_iter()
            .filter_map(|handle| handle.join().ok())
            .filter_map(|(name, path)| path.map(|p| (name, p)))
            .collect()
    })
}

fn resolve_icons(entries: Vec<DesktopEntry>) -> Vec<AppIcon> {
    let theme_names: Vec<&str> = entries
        .iter()
        .filter(|e| !e.icon_ref.starts_with('/') && !e.icon_ref.is_empty())
        .map(|e| e.icon_ref.as_str())
        .collect();

    let resolved = resolve_theme_icons(&theme_names);
    let prism_dir = super::overrides::prism_theme_dir();

    entries
        .into_iter()
        .map(|e| {
            let resolved_path = if e.icon_ref.starts_with('/') {
                // Canonicalized, not the raw path, for the same reason
                // `tray.rs`'s absolute-path branch is (see
                // `canonicalize_or_self`'s doc comment) — confirmed live:
                // Cursor's `Icon=/opt/cursor/cursor.png` was going through
                // this exact uncanonicalized path.
                Path::new(&e.icon_ref).is_file().then(|| canonicalize_or_self(&e.icon_ref))
            } else {
                resolved.get(e.icon_ref.as_str()).cloned()
            };
            let overridden = match (&resolved_path, &prism_dir) {
                (Some(path), Some(dir)) => Path::new(path).starts_with(dir),
                _ => false,
            };
            AppIcon {
                id: e.id,
                name: e.name,
                icon_ref: e.icon_ref,
                resolved_path,
                overridden,
            }
        })
        .collect()
}

pub fn discover_applications() -> Vec<AppIcon> {
    let mut apps = resolve_icons(scan_desktop_entries());
    apps.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    apps
}

/// System Settings module icons (Mouse, Keyboard, Sound, and every other
/// `kcm_*` page) — the "system category" icons distinct from regular
/// application icons. Reuses `AppIcon`/`resolve_icons` and, on the
/// frontend, the exact same `override_application_icon`/
/// `reset_application_icon` commands as `/icons/apps`: these are real
/// `.desktop` files with `Icon=` values resolved the identical way (always
/// Rule 1/theme-name in practice — confirmed against all 69 on this
/// system — but Rule 2 would work too, unmodified), just excluded from
/// `discover_applications()` by its `NoDisplay=true` filter, which these
/// entries always set since they're never meant to appear in an app
/// launcher.
pub fn discover_system_settings_icons() -> Vec<AppIcon> {
    let mut icons = resolve_icons(scan_settings_module_entries());
    icons.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    icons
}
