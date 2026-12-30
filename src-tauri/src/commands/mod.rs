use crate::detection::{self, SessionType};
use crate::icons::decorations::{self, DecorationTheme};
use crate::icons::discovery::{self, AppIcon};
use crate::icons::folders::{self, FolderIcon};
use crate::icons::mimetypes::{self, MimeIcon};
use crate::icons::overrides;
use crate::icons::tray::{self, TrayItem};
use crate::kde::capability_map::{capability_rules, known_gaps, resolve_capability};
use crate::kde::panels::{self, Panel};
use crate::kde::reload::{self, ReloadTarget};
use crate::kde::window_opacity::{self, WindowOpacityState};
use serde::Serialize;
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize)]
pub struct Capabilities {
    pub plasma: bool,
    pub plasma_version: Option<String>,
    pub kwin: bool,
    pub wayland: bool,
    pub desktop_environment: Option<String>,
    /// Per-property support map, e.g. `{ "WindowBlur": true, ... }`.
    pub properties: Value,
    /// Properties with no working mechanism at all, each mapped to why —
    /// distinct from `properties: false`, which just means "not probed
    /// supported on this version". See `known_gaps()`.
    pub gaps: Value,
}

fn cache_path() -> Option<PathBuf> {
    let base = dirs::config_dir()?;
    Some(base.join("prism").join("cache").join("capability.json"))
}

/// Resolves and caches the capability map for the current session (§27).
/// Re-probes every call for now; caching is keyed by Plasma version so the
/// frontend/CLI can read the last-known map without a live Prism process.
#[tauri::command]
pub fn get_capabilities() -> Capabilities {
    let info = detection::detect();

    let mut properties = Map::new();
    if let Some(version) = &info.plasma_version {
        for rule in capability_rules() {
            let supported = resolve_capability(&rule, version);
            properties.insert(format!("{:?}", rule.property), json!(supported));
        }
    }

    let mut gaps = Map::new();
    for (property, reason) in known_gaps() {
        gaps.insert(format!("{:?}", property), json!(reason));
    }

    let capabilities = Capabilities {
        plasma: info.is_plasma,
        plasma_version: info.plasma_version.as_ref().map(|v| v.as_string()),
        kwin: info.kwin_available,
        wayland: info.session_type == SessionType::Wayland,
        desktop_environment: info.desktop_environment.clone(),
        properties: Value::Object(properties),
        gaps: Value::Object(gaps),
    };

    if let Some(path) = cache_path() {
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(text) = serde_json::to_string_pretty(&capabilities) {
            let _ = fs::write(path, text);
        }
    }

    capabilities
}

#[derive(Debug, Clone, Serialize)]
pub struct AppearanceState {
    /// KWin's global "blur" compositor effect. There is one switch for the
    /// whole desktop — see the doc comment on `capability_rules()` for why
    /// Window/Panel/Dock blur can't be independent toggles on vanilla KWin.
    pub blur_enabled: bool,
}

#[tauri::command]
pub fn get_appearance_state() -> AppearanceState {
    // The live compositor state, not just the config file — confirmed
    // live (2026-08-27, see `kde::compositor_blur`'s doc comment) that
    // they can disagree: `kwinrc`'s value doesn't reliably reflect
    // whether the effect is actually loaded, since a plain
    // `KWin.reconfigure()` signal (this command's old mechanism) doesn't
    // unload an already-running effect.
    AppearanceState { blur_enabled: crate::kde::compositor_blur::is_loaded() }
}

/// Toggles KWin's blur effect. Delegates to `kde::compositor_blur` (also
/// used by the panel Blur/Haze slider's own toggle) rather than the plain
/// `kwriteconfig6` + `KWin.reconfigure()` this used to do — confirmed live
/// that mechanism doesn't reliably unload an already-loaded effect, so
/// this toggle had the exact same "looks like it did nothing" bug as the
/// panel one did before that fix (see `compositor_blur`'s doc comment).
#[tauri::command]
pub fn set_blur_enabled(enabled: bool) -> Result<(), String> {
    crate::kde::compositor_blur::set_enabled(enabled)
}

/// Confirmed working live (2026-08-18) — see `kde::window_opacity`.
#[tauri::command]
pub fn get_window_opacity() -> WindowOpacityState {
    window_opacity::get_state()
}

#[tauri::command]
pub fn set_window_opacity(active: u8, inactive: u8) -> Result<(), String> {
    window_opacity::set(active, inactive)?;
    reload::trigger(ReloadTarget::KWinReconfigure);
    Ok(())
}

#[tauri::command]
pub fn reset_window_opacity() -> Result<(), String> {
    window_opacity::reset()?;
    reload::trigger(ReloadTarget::KWinReconfigure);
    Ok(())
}

/// Application Icon Manager (spec §14) — read-only discovery for this
/// increment, not override/replace yet (that's Phase 5's icon-override
/// layer, spec §17.1).
#[tauri::command]
pub fn list_application_icons() -> Vec<AppIcon> {
    discovery::discover_applications()
}

/// Resolve freedesktop icon theme names to files (for icon pickers).
#[tauri::command]
pub fn resolve_icon_names(names: Vec<String>) -> HashMap<String, String> {
    let refs: Vec<&str> = names.iter().map(String::as_str).collect();
    discovery::resolve_theme_icons_parallel(&refs)
}

/// Every launcher entry with its install source and icon-support rating.
#[tauri::command]
pub fn list_installed_apps() -> Vec<crate::applications::InstalledApp> {
    crate::applications::list_installed_apps()
}

/// Panel/Dock discovery (spec §10, §11).
#[tauri::command]
pub fn list_panels() -> Vec<Panel> {
    panels::discover_panels()
}

#[derive(Debug, Clone, Serialize)]
pub struct DockApp {
    pub raw: String,
    pub app_id: Option<String>,
    pub name: Option<String>,
    pub resolved_path: Option<String>,
    /// The matched app's raw `Icon=` value — needed by the frontend to call
    /// `override_application_icon`/`reset_application_icon`, since a dock
    /// icon *is* an application icon (spec §11, see icons.md). `None` when
    /// there's no matched `.desktop` entry (e.g. `preferred://` launchers),
    /// in which case Replace/Reset cannot be offered.
    pub icon_ref: Option<String>,
    pub overridden: bool,
    /// The *dock* icon is overridden separately from the app's own icon
    /// (`icons::dock_override`); `resolved_path` then shows that icon.
    pub dock_overridden: bool,
}

/// Pinned apps for the first panel found hosting an Icons-Only Task Manager
/// (spec §18's Dock Icon Manager) — each launcher entry cross-referenced
/// against the application list for its display name and current icon.
/// `preferred://<scheme>` entries (e.g. the default file manager
/// placeholder) are resolved to a real app id first, via
/// `kde::panels::resolve_preferred_app_id` — `name`/icon only stay `None`
/// now for a scheme that function doesn't recognize, or when the user has
/// no default set for it at all; the frontend should still show a generic
/// placeholder for those, not an error. Replace/Reset reuse the exact
/// same `override_application_icon`/`reset_application_icon` commands as
/// `/icons/apps`, keyed by `app_id`/`icon_ref`.
#[tauri::command]
pub fn list_dock_apps() -> Vec<DockApp> {
    let Some(dock_panel) = panels::discover_panels()
        .into_iter()
        .find(|p| p.icontasks_applet_id.is_some())
    else {
        return Vec::new();
    };
    let applet_id = dock_panel.icontasks_applet_id.unwrap();
    let launchers = panels::dock_launchers(&dock_panel.id, &applet_id);

    let apps_by_id: HashMap<String, AppIcon> = discovery::discover_applications()
        .into_iter()
        .map(|a| (a.id.clone(), a))
        .collect();

    launchers
        .into_iter()
        .map(|l| {
            let matched = l.app_id.as_ref().and_then(|id| apps_by_id.get(id));
            let dock_icon = l.app_id.as_deref().filter(|_| crate::icons::dock_override::private_launcher_id(&l.raw).is_some())
                .and_then(crate::icons::dock_override::dock_icon_path);
            DockApp {
                dock_overridden: dock_icon.is_some(),
                raw: l.raw,
                app_id: l.app_id,
                name: matched.map(|a| a.name.clone()),
                resolved_path: dock_icon.or_else(|| matched.and_then(|a| a.resolved_path.clone())),
                icon_ref: matched.map(|a| a.icon_ref.clone()),
                overridden: matched.map(|a| a.overridden).unwrap_or(false),
            }
        })
        .collect()
}

/// System Tray Manager discovery/classification (spec §19). Read-only
/// snapshot for this increment — not the signal-driven live watching §19.2
/// calls for, see `icons::tray` doc comment.
#[tauri::command]
pub fn list_tray_items() -> Vec<TrayItem> {
    tray::discover_tray_items()
}

/// Icon override (spec §15, §17) — `source_path` is an absolute path to the
/// replacement SVG/PNG the user picked via the native file dialog.
#[tauri::command]
pub fn override_application_icon(
    app_id: String,
    icon_ref: String,
    source_path: String,
) -> Result<(), String> {
    overrides::override_application_icon(&app_id, &icon_ref, std::path::Path::new(&source_path))
}

#[tauri::command]
pub fn reset_application_icon(app_id: String, icon_ref: String) -> Result<(), String> {
    overrides::reset_application_icon(&app_id, &icon_ref)
}

/// System Settings module icons (Mouse, Keyboard, Sound, etc.) — a
/// distinct category from `/icons/apps`, but Replace/Reset reuse the exact
/// same `override_application_icon`/`reset_application_icon` commands
/// above, keyed by the same `app_id`/`icon_ref` shape (see
/// `discovery::discover_system_settings_icons`'s doc comment).
#[tauri::command]
pub fn list_system_settings_icons() -> Vec<AppIcon> {
    discovery::discover_system_settings_icons()
}

/// Window decoration button icons (Aurorae SVG themes) — every installed
/// theme, not just the active one (see `icons::decorations`' doc
/// comment).
#[tauri::command]
pub fn list_decoration_themes() -> Vec<DecorationTheme> {
    decorations::list_decoration_themes()
}

#[tauri::command]
pub fn set_decoration_theme(theme_name: String) -> Result<(), String> {
    decorations::set_decoration_theme(&theme_name)
}

#[tauri::command]
pub fn override_decoration_button(
    theme_name: String,
    button_id: String,
    source_path: String,
) -> Result<(), String> {
    decorations::override_decoration_button(&theme_name, &button_id, std::path::Path::new(&source_path))
}

#[tauri::command]
pub fn reset_decoration_button(theme_name: String, button_id: String) -> Result<(), String> {
    decorations::reset_decoration_button(&theme_name, &button_id)
}

/// Folder icons (spec: "the different types of folders... git folder or
/// regular empty folder") — a theme-wide category browser, see
/// `icons::folders`' doc comment for why this isn't a filesystem scan.
#[tauri::command]
pub fn list_folder_icons() -> Vec<FolderIcon> {
    folders::discover_folder_icons()
}

#[tauri::command]
pub fn override_folder_icon(name: String, source_path: String) -> Result<(), String> {
    folders::override_folder_icon(&name, std::path::Path::new(&source_path))
}

#[tauri::command]
pub fn reset_folder_icon(name: String) -> Result<(), String> {
    folders::reset_folder_icon(&name)
}

/// File type icons (spec: "every file type like .zip .html and the icon
/// we have for them") — see `icons::mimetypes`' doc comment for how the
/// curated list was grounded.
#[tauri::command]
pub fn list_mime_icons() -> Vec<MimeIcon> {
    mimetypes::discover_mime_icons()
}

#[tauri::command]
pub fn override_mime_icon(name: String, source_path: String) -> Result<(), String> {
    mimetypes::override_mime_icon(&name, std::path::Path::new(&source_path))
}

#[tauri::command]
pub fn reset_mime_icon(name: String) -> Result<(), String> {
    mimetypes::reset_mime_icon(&name)
}

/// Icon theme browsing/switching (spec §16) — every installed, selectable
/// icon theme, flagged with which one Prism originally inherited from
/// (`is_original`) and which one it inherits from right now (`is_active`).
#[tauri::command]
pub fn list_icon_themes() -> Vec<crate::icons::themes::IconTheme> {
    crate::icons::themes::list_icon_themes()
}

#[tauri::command]
pub fn set_icon_theme(theme_name: String) -> Result<(), String> {
    crate::icons::themes::set_base_theme(&theme_name)
}

/// Switches back to whichever theme is flagged `is_original` — the "reset
/// in case we break something" action.
#[tauri::command]
pub fn reset_icon_theme() -> Result<(), String> {
    crate::icons::themes::reset_base_theme()
}

/// Restarts the Plasma shell so already-running processes (the taskbar,
/// panels) pick up the current icon theme — spec §24.2 apply-only territory,
/// only ever called from an explicit, user-warned action (`/themes`'s
/// "Restart desktop shell" button), never automatically after a switch.
#[tauri::command]
pub fn restart_plasma_shell() -> bool {
    reload::restart_plasma_shell()
}

/// Panel/dock background transparency (spec's PanelOpacity/DockOpacity
/// gap) via a generated Plasma desktop theme — see
/// `kde::panel_theme`'s doc comment for why this is the only way to get a
/// real percentage, and why it's shared across every panel rather than
/// per-panel. Writes config only; the caller (the "Restart desktop shell"
/// button) is responsible for making it visible, same as icon theme
/// switches.
#[tauri::command]
pub fn get_panel_opacity() -> u8 {
    crate::kde::panel_theme::get_panel_opacity()
}

#[tauri::command]
pub fn set_panel_opacity(percent: u8) -> Result<(), String> {
    crate::kde::panel_theme::set_panel_opacity(percent)
}

/// The 3-state Opaque/Translucent/Adaptive mode (spec: KDE's own
/// `PanelConfiguration.qml` dropdown, now exposed directly in Prism per
/// request rather than relying on the real KDE UI, which was found to be
/// locked on this system for reasons unrelated to Prism — see kde.md).
/// Only Translucent needs `set_panel_opacity`'s percentage/Prism's theme
/// at all — Opaque/Adaptive go through this command instead, which
/// doesn't touch the active theme unless reverting away from Translucent.
#[tauri::command]
pub fn get_panel_mode() -> crate::kde::panel_theme::PanelMode {
    crate::kde::panel_theme::get_panel_mode()
}

#[tauri::command]
pub fn set_panel_mode(mode: crate::kde::panel_theme::PanelMode) -> Result<(), String> {
    crate::kde::panel_theme::set_panel_mode(mode)
}

#[tauri::command]
pub fn reset_panel_opacity() -> Result<(), String> {
    crate::kde::panel_theme::reset_panel_opacity()
}

/// Independent Blur/Haze level for the shadow-gradient layer baked into
/// the active theme's panel background — see `kde::panel_theme`'s
/// `rewrite_opacity` doc comment for why this exists as its own slider
/// rather than being folded into `set_panel_opacity`.
#[tauri::command]
pub fn get_panel_blur() -> u8 {
    crate::kde::panel_theme::get_panel_blur()
}

#[tauri::command]
pub fn set_panel_blur(percent: u8) -> Result<(), String> {
    crate::kde::panel_theme::set_panel_blur(percent)
}

/// Panel/dock corner radius in SVG user units (≈ px at 1×; 0 = the
/// theme's own square corners, up to `panel_shape_info().max_radius`)
/// — see `kde::panel_theme`'s `Tile` doc comment for the mechanism.
/// Per-theme, not per-Plasma-version, so its support check is separate
/// from the static `known_gaps` table.
#[tauri::command]
pub fn get_panel_corner_radius() -> u8 {
    crate::kde::panel_theme::get_panel_corner_radius()
}

#[tauri::command]
pub fn set_panel_corner_radius(
    radius: u8,
    edges: Vec<crate::kde::panel_theme::PanelEdge>,
) -> Result<(), String> {
    crate::kde::panel_theme::set_panel_corner_radius(radius, edges)
}

/// Separate transparency (0-100, 0 = solid) for the panels the shape is
/// applied to (e.g. a solid dock under a translucent taskbar); `None` =
/// they follow the main Transparency.
#[tauri::command]
pub fn get_panel_edge_opacity() -> Option<u8> {
    crate::kde::panel_theme::get_panel_edge_opacity()
}

#[tauri::command]
pub fn set_panel_edge_opacity(
    percent: Option<u8>,
    edges: Vec<crate::kde::panel_theme::PanelEdge>,
) -> Result<(), String> {
    crate::kde::panel_theme::set_panel_edge_opacity(percent, edges)
}

#[tauri::command]
pub fn get_panel_edge_colors() -> Vec<crate::kde::panel_theme::EdgeColor> {
    crate::kde::panel_theme::get_panel_edge_colors()
}

/// Own background colour for individual panels (taskbar, dock).
#[tauri::command]
pub fn set_panel_edge_colors(
    colors: Vec<crate::kde::panel_theme::EdgeColor>,
    edges: Vec<crate::kde::panel_theme::PanelEdge>,
) -> Result<(), String> {
    crate::kde::panel_theme::set_panel_edge_colors(colors, edges)
}

/// Panel/dock border — width in SVG user units, `#rrggbb` colour, and
/// its own 0-100 opacity. Same tile-reshaping mechanism as the corner
/// radius, written in the same single pass.
#[tauri::command]
pub fn get_panel_border() -> crate::kde::panel_theme::BorderSpec {
    crate::kde::panel_theme::get_panel_border()
}

#[tauri::command]
pub fn set_panel_border(
    border: crate::kde::panel_theme::BorderSpec,
    edges: Vec<crate::kde::panel_theme::PanelEdge>,
) -> Result<(), String> {
    crate::kde::panel_theme::set_panel_border(border, edges)
}

#[tauri::command]
pub fn panel_shape_info() -> crate::kde::panel_theme::PanelShapeInfo {
    crate::kde::panel_theme::panel_shape_info()
}

/// Exports the current desktop's theming as a real, installable KDE
/// Global Theme package — see `export::global_theme`'s doc comment for
/// exactly what that means and why it isn't just a Prism-internal format.
/// `dest_path` comes from the frontend's native save dialog, so this is
/// pure backend work with no path-picking logic of its own.
#[tauri::command]
pub fn export_global_theme(dest_path: String, display_name: String) -> Result<(), String> {
    crate::export::global_theme::export_global_theme(std::path::Path::new(&dest_path), &display_name)
}

/// Installs a previously exported Global Theme zip via `kpackagetool6`.
/// The user picks the zip with the frontend's open dialog; the installed
/// theme then appears in System Settings → Appearance → Global Theme.
#[tauri::command]
pub fn import_global_theme(src_path: String) -> Result<String, String> {
    crate::system::run(
        "kpackagetool6",
        &["--type", "Plasma/LookAndFeel", "--install", &src_path],
    )
    .map(|out| {
        let trimmed = out.trim();
        if trimmed.is_empty() {
            "Theme installed. Apply it in System Settings → Appearance → Global Theme.".into()
        } else {
            format!("Theme installed. Apply it in System Settings → Appearance → Global Theme.\n{trimmed}")
        }
    })
}

/// System Sounds browser/preview — see `sounds`' doc comment.
#[tauri::command]
pub fn list_sound_events() -> Vec<crate::sounds::SoundEvent> {
    crate::sounds::discover_sound_events()
}

#[tauri::command]
pub fn play_sound_event(event_id: String) -> Result<(), String> {
    crate::sounds::play_sound_event(&event_id)
}

#[tauri::command]
pub fn override_sound_event(event_id: String, source_path: String) -> Result<(), String> {
    crate::sounds::override_sound_event(&event_id, std::path::Path::new(&source_path))
}

#[tauri::command]
pub fn reset_sound_event(event_id: String) -> Result<(), String> {
    crate::sounds::reset_sound_event(&event_id)
}

/// Launcher/menu popup look (opacity, background colour, border), independent of the
/// taskbar/dock. See `kde::dialog_theme`.
#[tauri::command]
pub fn get_menu_style() -> crate::kde::dialog_theme::MenuStyle {
    crate::kde::dialog_theme::get_menu_style()
}

#[tauri::command]
pub fn set_menu_style(
    percent: u8,
    color: Option<String>,
    border: crate::kde::panel_theme::BorderSpec,
) -> Result<(), String> {
    crate::kde::dialog_theme::set_menu_style(percent, color, border)
}

#[tauri::command]
pub fn reset_menu_opacity() -> Result<(), String> {
    crate::kde::dialog_theme::reset_menu_opacity()
}

/// Dock-only icon: changes the pinned launcher, not the application's icon.
/// Returns whether the running dock updated live (else restart the shell).
#[tauri::command]
pub fn override_dock_icon(app_id: String, source_path: String) -> Result<bool, String> {
    crate::icons::dock_override::override_dock_icon(&app_id, std::path::Path::new(&source_path))
}

#[tauri::command]
pub fn reset_dock_icon(app_id: String) -> Result<bool, String> {
    crate::icons::dock_override::reset_dock_icon(&app_id)
}

/// Tray-only icon override for a theme-named tray item.
#[tauri::command]
pub fn override_tray_icon(icon_name: String, source_path: String) -> Result<(), String> {
    overrides::override_tray_icon(&icon_name, std::path::Path::new(&source_path))
}

#[tauri::command]
pub fn reset_tray_icon(icon_name: String) -> Result<(), String> {
    overrides::reset_tray_icon(&icon_name)
}

/// Icon design board: the user's per-icon prompts. `brief.json` is what the
/// board reloads; `brief.md` is the same thing written for Claude to read.
fn icon_brief_dir() -> Result<std::path::PathBuf, String> {
    let d = dirs::config_dir().ok_or("no config dir")?.join("prism").join("icon-brief");
    std::fs::create_dir_all(&d).map_err(|e| e.to_string())?;
    Ok(d)
}

#[tauri::command]
pub fn load_icon_brief() -> Result<String, String> {
    let p = icon_brief_dir()?.join("brief.json");
    Ok(std::fs::read_to_string(p).unwrap_or_default())
}

/// Saves the board state and its markdown rendering; returns the markdown path.
#[tauri::command]
pub fn save_icon_brief(json: String, markdown: String) -> Result<String, String> {
    let d = icon_brief_dir()?;
    std::fs::write(d.join("brief.json"), json).map_err(|e| e.to_string())?;
    let md = d.join("brief.md");
    std::fs::write(&md, markdown).map_err(|e| e.to_string())?;
    Ok(md.display().to_string())
}

// ── Icon studio ────────────────────────────────────────────────────────
use crate::icons::studio;

#[tauri::command]
pub fn list_theme_icons() -> Vec<studio::ThemeIcon> {
    studio::list_theme_icons()
}

#[tauri::command]
pub fn list_designed_icons() -> Vec<studio::DesignedIcon> {
    studio::list_designed_icons()
}

#[tauri::command]
pub fn save_designed_icon(kind: String, name: String, svg: String, meta: String) -> Result<String, String> {
    studio::save_designed_icon(&kind, &name, &svg, &meta)
}

#[tauri::command]
pub fn apply_designed_icon(kind: String, name: String, dir: String) -> Result<(), String> {
    studio::apply_designed_icon(&kind, &name, &dir)
}

#[tauri::command]
pub fn add_icon_reference(kind: String, name: String, source: String) -> Result<String, String> {
    studio::add_reference(&kind, &name, &source)
}

#[tauri::command]
pub async fn generate_icon(
    kind: String,
    name: String,
    overall: String,
    prompt: String,
    current: Option<String>,
    references: Vec<String>,
) -> Result<String, String> {
    studio::generate_icon(&kind, &name, &overall, &prompt, current, references).await
}

// ── Icon replacement wizard ────────────────────────────────────────────
#[tauri::command]
pub fn open_icon_wizard(app: tauri::AppHandle, mode: String, app_id: String, name: String, icon_ref: String, path: String) -> Result<(), String> {
    crate::icons::wizard::open(&app, &mode, &app_id, &name, &icon_ref, &path)
}

#[tauri::command]
pub fn get_theme_profile() -> Result<crate::icons::wizard::ThemeProfile, String> {
    crate::icons::wizard::get_profile()
}

#[tauri::command]
pub fn save_theme_profile(text: String) -> Result<(), String> {
    crate::icons::wizard::save_profile(&text)
}

#[tauri::command]
pub async fn generate_theme_profile() -> Result<crate::icons::wizard::ThemeProfile, String> {
    crate::icons::wizard::generate_profile().await
}

/// `svg` (made by Claude) or `file` (chosen on disk); `dest` None saves to the Desktop.
fn wizard_source<'a>(svg: &'a Option<String>, file: &'a Option<String>) -> Result<crate::icons::wizard::Source<'a>, String> {
    match (svg, file) {
        (Some(s), _) => Ok(crate::icons::wizard::Source::Svg(s)),
        (None, Some(f)) => Ok(crate::icons::wizard::Source::File(std::path::Path::new(f))),
        _ => Err("there is no icon yet".into()),
    }
}

#[tauri::command]
pub fn wizard_save_icon(name: String, svg: Option<String>, file: Option<String>, dest: Option<String>) -> Result<String, String> {
    let src = wizard_source(&svg, &file)?;
    crate::icons::wizard::save_copy(&name, &src, dest.as_deref().map(std::path::Path::new))
}

#[tauri::command]
pub fn wizard_replace_icon(mode: String, app_id: String, icon_ref: String, svg: Option<String>, file: Option<String>) -> Result<bool, String> {
    let src = wizard_source(&svg, &file)?;
    crate::icons::wizard::replace(&mode, &app_id, &icon_ref, &src)
}

#[tauri::command]
pub fn open_icon_studio(app: tauri::AppHandle, kind: String, name: String, dir: String, path: String) -> Result<(), String> {
    studio::open_studio(&app, &kind, &name, &dir, &path)
}

// ── Dock icon highlights and spacing ───────────────────────────────────
#[tauri::command]
pub fn get_task_style() -> crate::kde::task_theme::TaskStyle {
    crate::kde::task_theme::get_task_style()
}

#[tauri::command]
pub fn set_task_style(shape: String, open_color: Option<String>, active_color: Option<String>, opacity: u8) -> Result<(), String> {
    crate::kde::task_theme::set_task_style(&shape, open_color, active_color, opacity)
}

#[tauri::command]
pub fn reset_task_style() -> Result<(), String> {
    crate::kde::task_theme::reset_task_style()
}

#[tauri::command]
pub fn get_dock_spacing() -> u8 {
    crate::kde::task_theme::get_dock_spacing()
}

#[tauri::command]
pub fn set_dock_spacing(value: u8) -> Result<(), String> {
    crate::kde::task_theme::set_dock_spacing(value)
}

// ── Saved copies of the Plasma theme ───────────────────────────────────
#[tauri::command]
pub fn list_theme_copies() -> Vec<crate::kde::theme_copies::ThemeCopy> {
    crate::kde::theme_copies::list_theme_copies()
}

#[tauri::command]
pub fn save_theme_copy() -> Result<String, String> {
    crate::kde::theme_copies::save_theme_copy()
}

#[tauri::command]
pub fn use_theme_copy(dir_name: String) -> Result<(), String> {
    crate::kde::theme_copies::use_theme_copy(&dir_name)
}

#[tauri::command]
pub fn delete_theme_copy(dir_name: String) -> Result<(), String> {
    crate::kde::theme_copies::delete_theme_copy(&dir_name)
}

// ── Window corner radius (Rounded Corners KWin effect) ─────────────────
#[tauri::command]
pub fn get_window_radius() -> crate::kde::window_radius::WindowRadius {
    crate::kde::window_radius::get()
}

#[tauri::command]
pub fn set_window_radius(radius: u8) -> Result<(), String> {
    crate::kde::window_radius::set_radius(radius)
}

#[tauri::command]
pub fn set_window_radius_effect(enabled: bool) -> Result<(), String> {
    crate::kde::window_radius::set_enabled(enabled)
}

// ── Dock height ────────────────────────────────────────────────────────
#[tauri::command]
pub fn get_taskbar_height() -> Option<u32> {
    crate::kde::dock_size::get_taskbar_height()
}

#[tauri::command]
pub fn set_taskbar_height(height: u32) -> Result<(), String> {
    crate::kde::dock_size::set_taskbar_height(height)
}

#[tauri::command]
pub fn get_tray_spacing() -> u8 {
    crate::kde::dock_size::get_tray_spacing()
}

#[tauri::command]
pub fn set_tray_spacing(value: u8) -> Result<(), String> {
    crate::kde::dock_size::set_tray_spacing(value)
}

#[tauri::command]
pub fn get_dock_height() -> Option<u32> {
    crate::kde::dock_size::get_dock_height()
}

#[tauri::command]
pub fn set_dock_height(height: u32) -> Result<(), String> {
    crate::kde::dock_size::set_dock_height(height)
}

// ── Title bar and shadows (stock Breeze) ───────────────────────────────
#[tauri::command]
pub fn get_titlebar() -> crate::kde::titlebar::TitleBar {
    crate::kde::titlebar::get()
}

#[tauri::command]
pub fn set_titlebar(button_size: u8, shadow_size: u8, shadow_strength: u8, shadow_color: String) -> Result<(), String> {
    crate::kde::titlebar::set(button_size, shadow_size, shadow_strength, &shadow_color)
}

// ── Prism window decoration ────────────────────────────────────────────
#[tauri::command]
pub fn get_decoration() -> crate::kde::decoration::DecoStatus {
    crate::kde::decoration::get()
}

#[tauri::command]
pub fn set_decoration(settings: crate::kde::decoration::DecoSettings) -> Result<(), String> {
    crate::kde::decoration::set(&settings)
}

#[tauri::command]
pub fn set_decoration_active(on: bool) -> Result<(), String> {
    crate::kde::decoration::set_active(on)
}

#[tauri::command]
pub fn refresh_decorations() -> Result<(), String> {
    crate::kde::decoration::refresh()
}

#[tauri::command]
pub fn create_decoration_icon_set(name: String) -> Result<(), String> {
    crate::kde::decoration::write_starter_set(&name)
}

#[tauri::command]
pub fn get_decoration_buttons() -> crate::kde::decoration::ButtonLayout {
    crate::kde::decoration::get_buttons()
}

#[tauri::command]
pub fn set_decoration_buttons(left: String, right: String) -> Result<(), String> {
    crate::kde::decoration::set_buttons(&left, &right)
}
