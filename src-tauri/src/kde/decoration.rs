//! Prism's own KWin window decoration (the C++ plugin in `decoration/`).
//! This module only reads and writes its settings file and switches which
//! decoration KWin uses; the plugin does the drawing and re-reads the file
//! whenever KWin reconfigures.

use super::config;
use super::reload::{trigger, ReloadTarget};
use std::fs;
use std::path::{Path, PathBuf};

const FILE: &str = "prismdecorationrc";
const GROUP: &str = "Windeco";
const LIBRARY: &str = "org.kde.prismdecoration";
const THEME: &str = "Prism";
const PLUGIN_PATHS: [&str; 2] = [
    "/usr/lib/qt6/plugins/org.kde.kdecoration3/org.kde.prismdecoration.so",
    "/usr/lib64/qt6/plugins/org.kde.kdecoration3/org.kde.prismdecoration.so",
];

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct DecoSettings {
    pub title_bar_height: u32,
    pub button_size: u32,
    pub button_spacing: u32,
    pub side_margin: u32,
    pub corner_radius: u32,
    /// Use the Window corners (Rounded Corners effect) radius instead.
    pub follow_window_radius: bool,
    /// 0 left, 1 centre, 2 right.
    pub alignment: u32,
    pub title_bar_opacity: u32,
    /// `#rrggbb`, or empty to use the colour scheme's own.
    pub active_color: String,
    pub inactive_color: String,
    pub active_text: String,
    pub inactive_text: String,
    /// Folder name under the icon root; empty = built-in symbols.
    pub icon_set: String,
    pub hover_background: bool,
    pub shadow_size: u32,
    pub shadow_strength: u32,
    pub shadow_color: String,
    /// 0 never, 1 when maximised, 2 always.
    pub hide_title_bar: u32,
    /// -1 follow KWin's border size; 0 none … 6 huge.
    pub border_size: i32,
    pub separator: bool,
    pub match_window_color: bool,
    /// A Qt font string, or empty for the system title bar font.
    pub title_font: String,
    pub gradient: bool,
    pub gradient_intensity: u32,
    pub animations: bool,
    pub separate_inactive_shadow: bool,
    pub inactive_shadow_size: u32,
    pub inactive_shadow_strength: u32,
    pub inactive_shadow_color: String,
}

impl Default for DecoSettings {
    fn default() -> Self {
        Self {
            title_bar_height: 30,
            button_size: 18,
            button_spacing: 6,
            side_margin: 8,
            corner_radius: 10,
            follow_window_radius: false,
            alignment: 1,
            title_bar_opacity: 100,
            active_color: String::new(),
            inactive_color: String::new(),
            active_text: String::new(),
            inactive_text: String::new(),
            icon_set: String::new(),
            hover_background: true,
            shadow_size: 3,
            shadow_strength: 100,
            shadow_color: "#000000".into(),
            hide_title_bar: 0,
            border_size: -1,
            separator: false,
            match_window_color: false,
            title_font: String::new(),
            gradient: false,
            gradient_intensity: 20,
            animations: true,
            separate_inactive_shadow: false,
            inactive_shadow_size: 3,
            inactive_shadow_strength: 50,
            inactive_shadow_color: "#000000".into(),
        }
    }
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct DecoStatus {
    /// The plugin file is installed where KWin looks.
    pub installed: bool,
    /// KWin is using it right now.
    pub active: bool,
    pub install_command: String,
    pub icon_sets: Vec<String>,
    pub icon_root: String,
    pub settings: DecoSettings,
}

pub fn icon_root() -> PathBuf {
    dirs::data_dir().unwrap_or_default().join("prism").join("decoration-icons")
}

fn installed() -> bool {
    PLUGIN_PATHS.iter().any(|p| Path::new(p).is_file())
}

fn active() -> bool {
    config::read("kwinrc", "org.kde.kdecoration2", "library").as_deref() == Some(LIBRARY)
}

fn install_command() -> String {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("decoration").join("install.sh");
    let p = p.canonicalize().unwrap_or(p);
    format!("bash '{}'", p.display())
}

fn icon_sets() -> Vec<String> {
    let mut out: Vec<String> = fs::read_dir(icon_root())
        .map(|d| d.flatten().filter(|e| e.path().is_dir()).filter_map(|e| e.file_name().into_string().ok()).collect())
        .unwrap_or_default();
    out.sort();
    out
}

fn num(key: &str, default: u32) -> u32 {
    config::read(FILE, GROUP, key).and_then(|v| v.trim().parse().ok()).unwrap_or(default)
}

fn flag(key: &str, default: bool) -> bool {
    match config::read(FILE, GROUP, key).as_deref() {
        Some("true") => true,
        Some("false") => false,
        _ => default,
    }
}

fn text(key: &str) -> String {
    config::read(FILE, GROUP, key).unwrap_or_default()
}

pub fn get() -> DecoStatus {
    let d = DecoSettings::default();
    DecoStatus {
        installed: installed(),
        active: active(),
        install_command: install_command(),
        icon_sets: icon_sets(),
        icon_root: icon_root().display().to_string(),
        settings: DecoSettings {
            title_bar_height: num("TitleBarHeight", d.title_bar_height),
            button_size: num("ButtonSize", d.button_size),
            button_spacing: num("ButtonSpacing", d.button_spacing),
            side_margin: num("SideMargin", d.side_margin),
            corner_radius: num("CornerRadius", d.corner_radius),
            follow_window_radius: config::read(FILE, GROUP, "FollowWindowRadius").as_deref() == Some("true"),
            alignment: num("TitleAlignment", d.alignment),
            title_bar_opacity: num("TitleBarOpacity", d.title_bar_opacity),
            active_color: text("ActiveColor"),
            inactive_color: text("InactiveColor"),
            active_text: text("ActiveTextColor"),
            inactive_text: text("InactiveTextColor"),
            icon_set: text("IconSet"),
            hover_background: config::read(FILE, GROUP, "HoverBackground").as_deref() != Some("false"),
            shadow_size: num("ShadowSize", d.shadow_size),
            shadow_strength: num("ShadowStrength", d.shadow_strength),
            shadow_color: config::read(FILE, GROUP, "ShadowColor").unwrap_or(d.shadow_color),
            hide_title_bar: num("HideTitleBar", 0),
            border_size: config::read(FILE, GROUP, "BorderSize").and_then(|v| v.trim().parse().ok()).unwrap_or(-1),
            separator: flag("Separator", false),
            match_window_color: flag("MatchWindowColor", false),
            title_font: text("TitleFont"),
            gradient: flag("Gradient", false),
            gradient_intensity: num("GradientIntensity", 20),
            animations: flag("Animations", true),
            separate_inactive_shadow: flag("SeparateInactiveShadow", false),
            inactive_shadow_size: num("InactiveShadowSize", 3),
            inactive_shadow_strength: num("InactiveShadowStrength", 50),
            inactive_shadow_color: config::read(FILE, GROUP, "InactiveShadowColor").unwrap_or(d.inactive_shadow_color),
        },
    }
}

fn valid_colour(s: &str) -> bool {
    s.is_empty() || (s.len() == 7 && s.starts_with('#') && s[1..].chars().all(|c| c.is_ascii_hexdigit()))
}

pub fn set(s: &DecoSettings) -> Result<(), String> {
    for (label, c) in [
        ("title bar colour", &s.active_color),
        ("inactive title bar colour", &s.inactive_color),
        ("title text colour", &s.active_text),
        ("inactive title text colour", &s.inactive_text),
        ("shadow colour", &s.shadow_color),
        ("inactive shadow colour", &s.inactive_shadow_color),
    ] {
        if !valid_colour(c) {
            return Err(format!("{label} must be #rrggbb, got '{c}'"));
        }
    }
    if s.icon_set.contains('/') || s.icon_set.contains("..") {
        return Err("icon set must be a folder name".into());
    }
    let mut ok = true;
    let mut failed: Vec<String> = Vec::new();
    let mut put = |key: &str, value: String| {
        // An empty colour means "use the scheme's": remove the key instead of storing "".
        let good = if value.is_empty() { config::delete(FILE, GROUP, key) } else { config::write(FILE, GROUP, key, &value) };
        if !good {
            failed.push(key.to_string());
        }
        ok &= good;
    };
    put("TitleBarHeight", s.title_bar_height.clamp(16, 96).to_string());
    put("ButtonSize", s.button_size.clamp(8, 64).to_string());
    put("ButtonSpacing", s.button_spacing.min(40).to_string());
    put("SideMargin", s.side_margin.min(60).to_string());
    put("CornerRadius", s.corner_radius.min(40).to_string());
    put("FollowWindowRadius", s.follow_window_radius.to_string());
    put("TitleAlignment", s.alignment.min(2).to_string());
    put("TitleBarOpacity", s.title_bar_opacity.min(100).to_string());
    put("ActiveColor", s.active_color.clone());
    put("InactiveColor", s.inactive_color.clone());
    put("ActiveTextColor", s.active_text.clone());
    put("InactiveTextColor", s.inactive_text.clone());
    put("IconSet", s.icon_set.clone());
    put("HoverBackground", s.hover_background.to_string());
    put("ShadowSize", s.shadow_size.min(4).to_string());
    put("ShadowStrength", s.shadow_strength.clamp(10, 100).to_string());
    put("ShadowColor", s.shadow_color.clone());
    put("HideTitleBar", s.hide_title_bar.min(2).to_string());
    put("BorderSize", s.border_size.clamp(-1, 6).to_string());
    put("Separator", s.separator.to_string());
    put("MatchWindowColor", s.match_window_color.to_string());
    put("TitleFont", s.title_font.clone());
    put("Gradient", s.gradient.to_string());
    put("GradientIntensity", s.gradient_intensity.min(100).to_string());
    put("Animations", s.animations.to_string());
    put("SeparateInactiveShadow", s.separate_inactive_shadow.to_string());
    put("InactiveShadowSize", s.inactive_shadow_size.min(4).to_string());
    put("InactiveShadowStrength", s.inactive_shadow_strength.clamp(10, 100).to_string());
    put("InactiveShadowColor", s.inactive_shadow_color.clone());
    if !ok {
        return Err(format!("could not write prismdecorationrc ({})", failed.join(", ")));
    }
    trigger(ReloadTarget::KWinReconfigure);
    Ok(())
}

fn previous_path() -> Option<PathBuf> {
    Some(dirs::config_dir()?.join("prism").join("decoration-previous"))
}

/// Switch KWin to the Prism decoration, remembering what was in use; or back.
pub fn set_active(on: bool) -> Result<(), String> {
    const G: &str = "org.kde.kdecoration2";
    if on {
        if !installed() {
            return Err("the Prism decoration isn't installed yet".into());
        }
        if !active() {
            let lib = config::read("kwinrc", G, "library").unwrap_or_else(|| "org.kde.breeze".into());
            let theme = config::read("kwinrc", G, "theme").unwrap_or_else(|| "Breeze".into());
            if let Some(p) = previous_path() {
                if let Some(dir) = p.parent() {
                    let _ = fs::create_dir_all(dir);
                }
                fs::write(p, format!("{lib}\n{theme}\n")).map_err(|e| e.to_string())?;
            }
        }
        if !(config::write("kwinrc", G, "library", LIBRARY) & config::write("kwinrc", G, "theme", THEME)) {
            return Err("could not write kwinrc".into());
        }
    } else {
        let (lib, theme) = previous_path()
            .and_then(|p| fs::read_to_string(p).ok())
            .and_then(|t| {
                let mut l = t.lines();
                Some((l.next()?.to_string(), l.next()?.to_string()))
            })
            .filter(|(l, _)| l != LIBRARY)
            .unwrap_or(("org.kde.breeze".into(), "Breeze".into()));
        if !(config::write("kwinrc", G, "library", &lib) & config::write("kwinrc", G, "theme", &theme)) {
            return Err("could not write kwinrc".into());
        }
    }
    trigger(ReloadTarget::KWinReconfigure);
    Ok(())
}

/// Make KWin rebuild every title bar from the saved settings: flip to the
/// stock decoration and straight back. Works even when the running plugin
/// copy predates the live file watcher.
pub fn refresh() -> Result<(), String> {
    if !active() {
        return Ok(());
    }
    refresh_steps(
        &mut |k, v| config::write("kwinrc", "org.kde.kdecoration2", k, v),
        &mut || {
            trigger(ReloadTarget::KWinReconfigure);
        },
        &mut || std::thread::sleep(std::time::Duration::from_millis(350)),
    );
    Ok(())
}

/// The refresh sequence, with its effects passed in so it can be tested:
/// stock decoration, reconfigure, pause, Prism decoration, reconfigure.
fn refresh_steps(
    write: &mut dyn FnMut(&str, &str) -> bool,
    reconfigure: &mut dyn FnMut(),
    pause: &mut dyn FnMut(),
) {
    write("library", "org.kde.breeze");
    write("theme", "Breeze");
    reconfigure();
    pause();
    write("library", LIBRARY);
    write("theme", THEME);
    reconfigure();
}

/// A starter icon set, so custom button icons work out of the box. Each file
/// draws with `currentColor`, which the plugin replaces with the title text
/// colour; add `<name>-hover.svg` or `<name>-inactive.svg` for other states.
pub fn write_starter_set(name: &str) -> Result<(), String> {
    if name.is_empty() || name.contains('/') || name.contains("..") {
        return Err("give the icon set a plain folder name".into());
    }
    let dir = icon_root().join(name);
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let svg = |body: &str| {
        format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">{body}</svg>"#
        )
    };
    let files: [(&str, String); 11] = [
        ("close", svg(r#"<path d="M7 7l10 10M17 7L7 17"/>"#)),
        ("maximize", svg(r#"<rect x="6" y="6" width="12" height="12" rx="3"/>"#)),
        ("restore", svg(r#"<rect x="5" y="9" width="10" height="10" rx="2.5"/><path d="M9 9V8a3 3 0 0 1 3-3h4a3 3 0 0 1 3 3v4a3 3 0 0 1-3 3h-1"/>"#)),
        ("minimize", svg(r#"<path d="M6 12h12"/>"#)),
        ("pin", svg(r#"<circle cx="12" cy="12" r="5"/>"#)),
        ("pinned", svg(r#"<circle cx="12" cy="12" r="5" fill="currentColor"/>"#)),
        ("keep-above", svg(r#"<path d="M6 14l6-6 6 6"/>"#)),
        ("keep-below", svg(r#"<path d="M6 10l6 6 6-6"/>"#)),
        ("shade", svg(r#"<path d="M6 7h12M7 12l5 5 5-5"/>"#)),
        ("unshade", svg(r#"<path d="M6 17h12M7 12l5-5 5 5"/>"#)),
        ("help", svg(r#"<path d="M9.5 9.5a2.5 2.5 0 1 1 3.5 2.3c-.7.4-1 .9-1 1.7M12 17v.01"/>"#)),
    ];
    for (file, body) in files {
        fs::write(dir.join(format!("{file}.svg")), body).map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn refresh_flips_to_breeze_and_back_in_order() {
        use std::cell::RefCell;
        let log = RefCell::new(Vec::<String>::new());
        refresh_steps(
            &mut |k, v| {
                log.borrow_mut().push(format!("w {k}={v}"));
                true
            },
            &mut || log.borrow_mut().push("reconfigure".into()),
            &mut || log.borrow_mut().push("pause".into()),
        );
        assert_eq!(
            *log.borrow(),
            vec![
                "w library=org.kde.breeze",
                "w theme=Breeze",
                "reconfigure",
                "pause",
                "w library=org.kde.prismdecoration",
                "w theme=Prism",
                "reconfigure",
            ]
        );
    }

    use super::*;

    #[test]
    fn colours_are_checked() {
        assert!(valid_colour(""));
        assert!(valid_colour("#a1B2c3"));
        assert!(!valid_colour("a1b2c3"));
        assert!(!valid_colour("#12345"));
    }

    #[test]
    fn icon_set_names_cannot_escape_the_folder() {
        assert!(write_starter_set("../x").is_err());
        assert!(write_starter_set("").is_err());
    }
}

// ── Which buttons, and where ───────────────────────────────────────────

/// KWin's one-letter button codes, in the order the UI lists them.
pub const BUTTON_CODES: &str = "MSHIAXFBL";

#[derive(Debug, Clone, serde::Serialize)]
pub struct ButtonLayout {
    pub left: String,
    pub right: String,
}

pub fn get_buttons() -> ButtonLayout {
    let read = |k: &str, d: &str| config::read("kwinrc", "org.kde.kdecoration2", k).unwrap_or_else(|| d.to_string());
    ButtonLayout { left: read("ButtonsOnLeft", "MS"), right: read("ButtonsOnRight", "HIAX") }
}

fn clean_codes(s: &str) -> Result<String, String> {
    let mut seen = String::new();
    for c in s.chars() {
        if c != '_' && !BUTTON_CODES.contains(c) {
            return Err(format!("unknown button code '{c}'"));
        }
        // Each real button once; spacers (`_`) may repeat.
        if c != '_' && seen.contains(c) {
            return Err(format!("button '{c}' listed twice"));
        }
        seen.push(c);
    }
    Ok(seen)
}

/// Writes the layout for whichever decoration is active (it is KWin's setting).
pub fn set_buttons(left: &str, right: &str) -> Result<(), String> {
    let (l, r) = (clean_codes(left)?, clean_codes(right)?);
    if l.chars().any(|c| c != '_' && r.contains(c)) {
        return Err("a button can only be on one side".into());
    }
    if !(config::write("kwinrc", "org.kde.kdecoration2", "ButtonsOnLeft", &l)
        & config::write("kwinrc", "org.kde.kdecoration2", "ButtonsOnRight", &r))
    {
        return Err("could not write kwinrc".into());
    }
    trigger(ReloadTarget::KWinReconfigure);
    Ok(())
}

#[cfg(test)]
mod button_tests {
    use super::*;

    #[test]
    fn layout_codes_are_validated() {
        assert_eq!(clean_codes("XIA").unwrap(), "XIA");
        assert!(clean_codes("XX").is_err());
        assert!(clean_codes("Q").is_err());
        assert!(clean_codes("X_I_").is_ok());
        assert!(set_buttons("XI", "IA").is_err());
    }
}

#[cfg(test)]
mod live_refresh {
    use super::*;
    /// Dev check on a running session: `cargo test --lib live_refresh -- --ignored`.
    /// Refreshing must leave the Prism decoration selected, as before.
    #[test]
    #[ignore]
    fn refresh_leaves_prism_active() {
        if !active() {
            return;
        }
        refresh().unwrap();
        assert!(active());
    }
}

#[cfg(test)]
mod live_apply {
    use super::*;
    /// Dev check on a running session: change height + alignment through the same
    /// calls the Apply button makes. `cargo test --lib live_apply -- --ignored`.
    #[test]
    #[ignore]
    fn set_then_refresh() {
        if !active() {
            return;
        }
        let mut s = get().settings;
        s.title_bar_height = std::env::var("H").ok().and_then(|v| v.parse().ok()).unwrap_or(40);
        s.alignment = std::env::var("A").ok().and_then(|v| v.parse().ok()).unwrap_or(2);
        set(&s).unwrap();
        refresh().unwrap();
    }
}
