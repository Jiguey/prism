//! Window corner radius, through the third-party "Rounded Corners" KWin
//! effect (matinlotfali/KDE-Rounded-Corners). Breeze itself has no radius
//! setting. The effect is not part of Prism: this only reads whether it is
//! installed and writes its `[Round-Corners] Size` in `kwinrc`.

use super::config;
use super::reload::{trigger, ReloadTarget};
use std::path::Path;

const PLUGIN: &str = "kwin4_effect_shapecorners";
const FILE: &str = "kwinrc";
const GROUP: &str = "Round-Corners";
/// The effect's own default.
const DEFAULT_RADIUS: u8 = 20;
pub const MAX_RADIUS: u8 = 40;

#[derive(Debug, Clone, serde::Serialize)]
pub struct WindowRadius {
    pub installed: bool,
    pub enabled: bool,
    pub radius: u8,
    pub max: u8,
}

fn installed() -> bool {
    let name = format!("{PLUGIN}.so");
    // KWin only loads system plugin folders, so user-local installs don't count.
    let dirs = ["/usr/lib/qt6/plugins", "/usr/lib/qt/plugins", "/usr/lib64/qt6/plugins"];
    dirs.iter().any(|d| ["kwin/effects/plugins", "kwin-x11/effects/plugins"].iter().any(|s| Path::new(d).join(s).join(&name).is_file()))
}

pub fn get() -> WindowRadius {
    WindowRadius {
        installed: installed(),
        enabled: config::read(FILE, "Plugins", &format!("{PLUGIN}Enabled")).as_deref() == Some("true"),
        radius: config::read(FILE, GROUP, "Size").and_then(|v| v.parse().ok()).unwrap_or(DEFAULT_RADIUS),
        max: MAX_RADIUS,
    }
}

pub fn set_radius(radius: u8) -> Result<(), String> {
    if radius > MAX_RADIUS {
        return Err(format!("radius must be 0 to {MAX_RADIUS}"));
    }
    if !installed() {
        return Err("the Rounded Corners effect isn't installed".into());
    }
    let v = radius.to_string();
    // Active and inactive windows share one value so they don't differ.
    let ok = config::write(FILE, GROUP, "Size", &v) & config::write(FILE, GROUP, "InactiveCornerRadius", &v);
    if !ok {
        return Err("could not write kwinrc".into());
    }
    trigger(ReloadTarget::KWinReconfigure);
    load_effect();
    Ok(())
}

/// Installing the effect doesn't load it into the running compositor, and
/// restarting the Plasma shell doesn't restart KWin; ask KWin to load it now.
fn load_effect() {
    // The effect only reads its size when it loads, so unload first to make
    // an already-loaded effect pick up the new value on every window.
    let _ = std::process::Command::new("qdbus6")
        .args(["org.kde.KWin", "/Effects", "org.kde.kwin.Effects.unloadEffect", PLUGIN])
        .output();
    let _ = std::process::Command::new("qdbus6")
        .args(["org.kde.KWin", "/Effects", "org.kde.kwin.Effects.loadEffect", PLUGIN])
        .output();
}

pub fn set_enabled(on: bool) -> Result<(), String> {
    if on && !installed() {
        return Err("the Rounded Corners effect isn't installed".into());
    }
    if !config::write(FILE, "Plugins", &format!("{PLUGIN}Enabled"), if on { "true" } else { "false" }) {
        return Err("could not write kwinrc".into());
    }
    trigger(ReloadTarget::KWinReconfigure);
    if on {
        load_effect();
    }
    Ok(())
}
