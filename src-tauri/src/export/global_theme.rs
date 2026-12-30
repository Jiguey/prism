//! Exports the current desktop's theming as a real KDE "Global Theme"
//! (`Plasma/LookAndFeel` KPackage) — the same format installable via
//! System Settings → Appearance → Global Theme → "Install from File".
//!
//! **A Global Theme package is a reference, not a bundle.** Confirmed by
//! reading two real installed packages on this system:
//! `org.kde.breezedark.desktop` (stock) and
//! `com.github.vinceliuice.WhiteSur` (a full third-party theme, already
//! installed) — neither one embeds actual color-scheme/icon-theme/cursor-
//! theme files inside itself. Both are just a `metadata.json` plus a
//! `contents/defaults` file listing component *names* to activate
//! (`[kdeglobals][General] ColorScheme=WhiteSur`, etc.) in the exact same
//! `[file][group] key=value` shape `kde::config` already reads/writes
//! everywhere else in this codebase. Installing WhiteSur's Global Theme
//! alone does nothing useful without the WhiteSur icon theme, cursor
//! theme, and Aurorae decoration *also* being installed separately —
//! which is exactly how it actually ships upstream (several separate
//! downloads, not one atomic package).
//!
//! Since the request was to export "in its entirety" for a *fresh* KDE
//! install that won't already have any of the referenced components,
//! this goes one step further than a real-world Global Theme package
//! normally does: any referenced component that resolves to a
//! *user-installed* (not stock, not already-on-every-KDE-system)
//! directory gets its actual files copied alongside the package, under
//! `bundled-assets/`, with a README explaining where each one needs to
//! land before the Global Theme itself is installed. Stock components
//! (anything under `/usr/share/...`) are left as name-only references —
//! bundling something every KDE install already has would just bloat the
//! export for no benefit.
//!
//! `widgetStyle` (e.g. Kvantum) is deliberately reference-only, never
//! bundled — it names a compiled Qt plugin, not a portable asset
//! directory, the same reasoning `docs/theme-export-import.md` gives for
//! excluding it from scope entirely.

use crate::kde::config;
use serde_json::json;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

struct ThemeComponents {
    widget_style: Option<String>,
    color_scheme: Option<String>,
    icon_theme: Option<String>,
    cursor_theme: Option<String>,
    plasma_theme: Option<String>,
    decoration_library: Option<String>,
    decoration_theme: Option<String>,
    buttons_on_left: Option<String>,
    buttons_on_right: Option<String>,
    splash_theme: Option<String>,
}

const AURORAE_LIBRARY: &str = "org.kde.kwin.aurorae";
const AURORAE_THEME_PREFIX: &str = "__aurorae__svg__";

fn gather_component_names() -> ThemeComponents {
    ThemeComponents {
        widget_style: config::read("kdeglobals", "KDE", "widgetStyle"),
        color_scheme: config::read("kdeglobals", "General", "ColorScheme"),
        icon_theme: config::read("kdeglobals", "Icons", "Theme"),
        cursor_theme: config::read("kcminputrc", "Mouse", "cursorTheme"),
        plasma_theme: config::read("plasmarc", "Theme", "name"),
        decoration_library: config::read("kwinrc", "org.kde.kdecoration2", "library"),
        decoration_theme: config::read("kwinrc", "org.kde.kdecoration2", "theme"),
        buttons_on_left: config::read("kwinrc", "org.kde.kdecoration2", "ButtonsOnLeft"),
        buttons_on_right: config::read("kwinrc", "org.kde.kdecoration2", "ButtonsOnRight"),
        splash_theme: config::read("ksplashrc", "KSplash", "Theme"),
    }
}

/// A local (user-installed, `~/.local/share/...`) directory or file to
/// copy verbatim into `bundled-assets/<dest_subdir>/<name-or-filename>`.
/// `None` means either the component isn't set, or it resolved to a
/// stock/system location that doesn't need bundling.
struct LocalAsset {
    dest_subdir: &'static str,
    source: PathBuf,
}

fn local_dir_asset(dest_subdir: &'static str, root_env: &str, name: &str) -> Option<LocalAsset> {
    let root = dirs::data_dir()?.join(root_env).join(name);
    root.is_dir().then_some(LocalAsset { dest_subdir, source: root })
}

fn collect_local_assets(components: &ThemeComponents) -> Vec<LocalAsset> {
    let mut assets = Vec::new();

    if let Some(name) = &components.icon_theme {
        if let Some(a) = local_dir_asset("icons", "icons", name) {
            // Prism's own meta-theme (see icons::overrides' doc comment)
            // only holds the specific icons a user actually overrode —
            // everything else resolves through its `Inherits=` line to a
            // base theme. Confirmed live this base can itself be a local,
            // user-installed theme (this system's YAMIS): without also
            // bundling *that*, an exported "Prism" theme would be hollow
            // on a fresh system — the overridden icons would show, but
            // every other icon YAMIS itself provides would silently fall
            // back to bare hicolor instead.
            if name == crate::icons::overrides::PRISM_THEME_NAME {
                if let Some(base_name) = crate::icons::themes::current_base_theme(&a.source) {
                    if let Some(base_asset) = local_dir_asset("icons", "icons", &base_name) {
                        assets.push(base_asset);
                    }
                }
            }
            assets.push(a);
        }
    }
    if let Some(name) = &components.cursor_theme {
        // Cursor themes live in the same `icons/` tree as icon themes —
        // confirmed live (WhiteSur-cursors is exactly this shape).
        if let Some(a) = local_dir_asset("icons", "icons", name) {
            assets.push(a);
        }
    }
    if let Some(name) = &components.plasma_theme {
        if let Some(a) = local_dir_asset("plasma-desktoptheme", "plasma/desktoptheme", name) {
            assets.push(a);
        }
    }
    if components.decoration_library.as_deref() == Some(AURORAE_LIBRARY) {
        if let Some(theme_value) = &components.decoration_theme {
            if let Some(name) = theme_value.strip_prefix(AURORAE_THEME_PREFIX) {
                if let Some(a) = local_dir_asset("aurorae", "aurorae/themes", name) {
                    assets.push(a);
                }
            }
        }
    }
    if let Some(name) = &components.color_scheme {
        if let Some(data_dir) = dirs::data_dir() {
            let path = data_dir.join("color-schemes").join(format!("{name}.colors"));
            if path.is_file() {
                assets.push(LocalAsset { dest_subdir: "color-schemes", source: path });
            }
        }
    }

    assets
}

fn slugify(name: &str) -> String {
    let slug: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' })
        .collect();
    let trimmed = slug.trim_matches('-');
    if trimmed.is_empty() { "theme".to_string() } else { trimmed.to_string() }
}

fn defaults_file_contents(c: &ThemeComponents) -> String {
    let mut out = String::new();
    let section = |out: &mut String, file: &str, group: &str, pairs: &[(&str, &Option<String>)]| {
        let present: Vec<(&str, &str)> =
            pairs.iter().filter_map(|(k, v)| v.as_deref().map(|v| (*k, v))).collect();
        if present.is_empty() {
            return;
        }
        out.push_str(&format!("[{file}][{group}]\n"));
        for (k, v) in present {
            out.push_str(&format!("{k}={v}\n"));
        }
        out.push('\n');
    };

    section(
        &mut out,
        "kdeglobals",
        "KDE",
        &[("widgetStyle", &c.widget_style)],
    );
    section(
        &mut out,
        "kdeglobals",
        "General",
        &[("ColorScheme", &c.color_scheme)],
    );
    section(&mut out, "kdeglobals", "Icons", &[("Theme", &c.icon_theme)]);
    section(
        &mut out,
        "kcminputrc",
        "Mouse",
        &[("cursorTheme", &c.cursor_theme)],
    );
    section(&mut out, "plasmarc", "Theme", &[("name", &c.plasma_theme)]);
    section(
        &mut out,
        "kwinrc",
        "org.kde.kdecoration2",
        &[
            ("library", &c.decoration_library),
            ("theme", &c.decoration_theme),
            ("ButtonsOnLeft", &c.buttons_on_left),
            ("ButtonsOnRight", &c.buttons_on_right),
        ],
    );
    section(
        &mut out,
        "ksplashrc",
        "KSplash",
        &[("Theme", &c.splash_theme)],
    );

    out
}

fn metadata_json(id: &str, display_name: &str) -> String {
    json!({
        "KPackageStructure": "Plasma/LookAndFeel",
        "KPlugin": {
            "Id": id,
            "Name": display_name,
            "Description": format!("Exported from Prism on {}", chrono::Utc::now().format("%Y-%m-%d")),
            "License": "Unknown — exported theme, redistribute per the license of each bundled component"
        }
    })
    .to_string()
}

fn readme_contents(id: &str, display_name: &str, assets: &[LocalAsset]) -> String {
    let mut out = format!(
        "{display_name} — exported from Prism\n\
         =========================================\n\n\
         This is a KDE \"Global Theme\" package (Plasma/LookAndFeel), plus\n\
         any of its referenced components that were user-installed rather\n\
         than already part of every KDE system.\n\n\
         Install, in this order:\n\n"
    );

    if !assets.is_empty() {
        out.push_str("1. Copy each folder under bundled-assets/ to the matching location:\n\n");
        for a in assets {
            let dest = match a.dest_subdir {
                "icons" => "~/.local/share/icons/",
                "plasma-desktoptheme" => "~/.local/share/plasma/desktoptheme/",
                "aurorae" => "~/.local/share/aurorae/themes/",
                "color-schemes" => "~/.local/share/color-schemes/",
                other => other,
            };
            let name = a.source.file_name().and_then(|n| n.to_str()).unwrap_or("?");
            out.push_str(&format!("   bundled-assets/{}/{name} -> {dest}\n", a.dest_subdir));
        }
        out.push('\n');
    }

    out.push_str(&format!(
        "{}. Copy the look-and-feel/{id}/ folder to:\n   \
         ~/.local/share/plasma/look-and-feel/{id}/\n\n\
         {}. Run: kbuildsycoca6\n\n\
         {}. Open System Settings -> Appearance -> Global Theme, select\n   \
         \"{display_name}\", and apply.\n\n\
         Note: if a widget style (Qt application style) other than a\n\
         built-in one was active, it isn't bundled here — install it\n\
         separately first, or the referenced style will silently fall\n\
         back to the target system's default.\n",
        if assets.is_empty() { 1 } else { 2 },
        if assets.is_empty() { 2 } else { 3 },
        if assets.is_empty() { 3 } else { 4 },
    ));

    out
}

/// Skips VCS metadata directories — confirmed live these show up for
/// real: this system's YAMIS icon theme is a git clone, and its `.git/`
/// alone was 2.5MB of a 23MB theme, pure bloat with nothing to do with
/// the theme itself.
fn is_vcs_dir(name: &std::ffi::OsStr) -> bool {
    matches!(name.to_str(), Some(".git") | Some(".svn") | Some(".hg"))
}

fn copy_dir_recursive(src: &Path, dest: &Path) -> Result<(), String> {
    fs::create_dir_all(dest).map_err(|e| e.to_string())?;
    for entry in fs::read_dir(src).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        if entry.path().is_dir() && is_vcs_dir(&entry.file_name()) {
            continue;
        }
        let dest_path = dest.join(entry.file_name());
        if entry.path().is_dir() {
            copy_dir_recursive(&entry.path(), &dest_path)?;
        } else {
            fs::copy(entry.path(), &dest_path).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

fn work_root() -> Option<PathBuf> {
    Some(dirs::config_dir()?.join("prism").join("cache").join("export_work"))
}

/// Builds the Global Theme package and everything it references locally,
/// zips it (via `bsdtar` — no zip-writing crate needed, matching this
/// codebase's established preference for shelling out to system tools),
/// and writes the result to `dest_zip`.
pub fn export_global_theme(dest_zip: &Path, display_name: &str) -> Result<(), String> {
    let work_dir = work_root().ok_or("could not resolve a working directory")?;
    if work_dir.exists() {
        fs::remove_dir_all(&work_dir).map_err(|e| e.to_string())?;
    }
    fs::create_dir_all(&work_dir).map_err(|e| e.to_string())?;

    let id = format!("com.prism.export.{}", slugify(display_name));
    let components = gather_component_names();
    let assets = collect_local_assets(&components);

    let package_dir = work_dir.join("look-and-feel").join(&id);
    let contents_dir = package_dir.join("contents");
    fs::create_dir_all(&contents_dir).map_err(|e| e.to_string())?;

    fs::write(package_dir.join("metadata.json"), metadata_json(&id, display_name))
        .map_err(|e| e.to_string())?;
    fs::write(contents_dir.join("defaults"), defaults_file_contents(&components))
        .map_err(|e| e.to_string())?;

    for asset in &assets {
        let name = asset.source.file_name().ok_or("asset has no file name")?;
        let dest = work_dir.join("bundled-assets").join(asset.dest_subdir).join(name);
        if asset.source.is_dir() {
            copy_dir_recursive(&asset.source, &dest)?;
        } else {
            fs::create_dir_all(dest.parent().ok_or("bad asset dest path")?)
                .map_err(|e| e.to_string())?;
            fs::copy(&asset.source, &dest).map_err(|e| e.to_string())?;
        }
    }

    fs::write(work_dir.join("README.txt"), readme_contents(&id, display_name, &assets))
        .map_err(|e| e.to_string())?;

    if let Some(parent) = dest_zip.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let status = Command::new("bsdtar")
        .args(["-a", "-cf"])
        .arg(dest_zip)
        .args(["-C"])
        .arg(&work_dir)
        .arg(".")
        .status()
        .map_err(|e| e.to_string())?;
    if !status.success() {
        return Err("bsdtar failed to build the export archive".to_string());
    }

    fs::remove_dir_all(&work_dir).map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vcs_directories_are_recognized_for_exclusion() {
        assert!(is_vcs_dir(std::ffi::OsStr::new(".git")));
        assert!(is_vcs_dir(std::ffi::OsStr::new(".svn")));
        assert!(!is_vcs_dir(std::ffi::OsStr::new("widgets")));
        assert!(!is_vcs_dir(std::ffi::OsStr::new("gitstuff")));
    }

    #[test]
    fn slugify_produces_a_safe_lowercase_id_fragment() {
        assert_eq!(slugify("My Cool Theme!"), "my-cool-theme");
        assert_eq!(slugify(""), "theme");
        assert_eq!(slugify("   "), "theme");
        assert_eq!(slugify("Already-fine_123"), "already-fine-123");
    }

    #[test]
    fn defaults_file_skips_unset_components() {
        let c = ThemeComponents {
            widget_style: Some("Breeze".to_string()),
            color_scheme: None,
            icon_theme: Some("Prism".to_string()),
            cursor_theme: None,
            plasma_theme: None,
            decoration_library: None,
            decoration_theme: None,
            buttons_on_left: None,
            buttons_on_right: None,
            splash_theme: None,
        };
        let out = defaults_file_contents(&c);
        assert!(out.contains("[kdeglobals][KDE]"));
        assert!(out.contains("widgetStyle=Breeze"));
        assert!(out.contains("[kdeglobals][Icons]"));
        assert!(out.contains("Theme=Prism"));
        assert!(!out.contains("[kdeglobals][General]"), "unset ColorScheme should not emit a section");
        assert!(!out.contains("[plasmarc]"));
    }

    #[test]
    fn metadata_json_is_valid_and_has_the_right_structure() {
        let text = metadata_json("com.prism.export.test", "Test Theme");
        let parsed: serde_json::Value = serde_json::from_str(&text).expect("must be valid JSON");
        assert_eq!(parsed["KPackageStructure"], "Plasma/LookAndFeel");
        assert_eq!(parsed["KPlugin"]["Id"], "com.prism.export.test");
        assert_eq!(parsed["KPlugin"]["Name"], "Test Theme");
    }
}
