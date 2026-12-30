//! Dock (and panel) thickness, read and set live through Plasma's scripting
//! interface. Nothing is stored by Prism: Plasma keeps the height itself.

use std::process::Command;

pub const MIN_HEIGHT: u32 = 24;
pub const MAX_HEIGHT: u32 = 120;

fn run(script: &str) -> Result<String, String> {
    let out = Command::new("qdbus6")
        .args(["org.kde.plasmashell", "/PlasmaShell", "org.kde.PlasmaShell.evaluateScript", script])
        .output()
        .map_err(|e| format!("could not reach plasmashell: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    Ok(String::from_utf8_lossy(&out.stdout).to_string())
}

/// `(height, is_dock)` for every panel, in Plasma's order.
fn panels() -> Vec<(u32, bool)> {
    let script = r#"panels().forEach(function(p){ var d=false; p.widgets().forEach(function(w){ if (w.type == "org.kde.plasma.icontasks") d=true; }); print(p.height + ":" + d + ";"); });"#;
    run(script).map(|o| parse(&o)).unwrap_or_default()
}

fn parse(out: &str) -> Vec<(u32, bool)> {
    out.split(';')
        .filter_map(|part| {
            let (h, d) = part.trim().split_once(':')?;
            Some((h.trim().parse().ok()?, d.trim() == "true"))
        })
        .collect()
}

/// The dock's height in px (the first panel hosting the icon-only task manager).
pub fn get_dock_height() -> Option<u32> {
    panels().into_iter().find(|p| p.1).map(|p| p.0)
}

/// The thinnest panel: the corner radius can't exceed half of it.
pub fn smallest_panel_height() -> Option<u32> {
    panels().into_iter().map(|p| p.0).filter(|h| *h > 0).min()
}

pub fn set_dock_height(height: u32) -> Result<(), String> {
    if !(MIN_HEIGHT..=MAX_HEIGHT).contains(&height) {
        return Err(format!("dock height must be {MIN_HEIGHT} to {MAX_HEIGHT} px"));
    }
    run(&format!(
        r#"panels().forEach(function(p){{ p.widgets().forEach(function(w){{ if (w.type == "org.kde.plasma.icontasks") p.height = {height}; }}); }});"#
    ))
    .map(|_| ())
}

/// The taskbar's height in px (the first panel that is not the dock).
pub fn get_taskbar_height() -> Option<u32> {
    panels().into_iter().find(|p| !p.1).map(|p| p.0)
}

pub fn set_taskbar_height(height: u32) -> Result<(), String> {
    if !(MIN_HEIGHT..=MAX_HEIGHT).contains(&height) {
        return Err(format!("taskbar height must be {MIN_HEIGHT} to {MAX_HEIGHT} px"));
    }
    run(&format!(
        r#"panels().forEach(function(p){{ var d=false; p.widgets().forEach(function(w){{ if (w.type == "org.kde.plasma.icontasks") d=true; }}); if (!d) p.height = {height}; }});"#
    ))
    .map(|_| ())
}

/// Plasma's own default for the system tray's `iconSpacing`.
pub const DEFAULT_TRAY_SPACING: u8 = 2;
pub const MAX_TRAY_SPACING: u8 = 12;

/// Gap between tray icons, in multiples of Plasma's small spacing.
pub fn get_tray_spacing() -> u8 {
    let script = format!(
        r#"panels().forEach(function(p){{ p.widgets().forEach(function(w){{ if (w.type == "org.kde.plasma.systemtray") {{ w.currentConfigGroup = ["General"]; print(w.readConfig("iconSpacing", {DEFAULT_TRAY_SPACING})); }} }}); }});"#
    );
    run(&script).ok().and_then(|o| o.trim().parse().ok()).unwrap_or(DEFAULT_TRAY_SPACING)
}

pub fn set_tray_spacing(value: u8) -> Result<(), String> {
    if value > MAX_TRAY_SPACING {
        return Err(format!("tray spacing must be 0 to {MAX_TRAY_SPACING}"));
    }
    run(&format!(
        r#"panels().forEach(function(p){{ p.widgets().forEach(function(w){{ if (w.type == "org.kde.plasma.systemtray") {{ w.currentConfigGroup = ["General"]; w.writeConfig("iconSpacing", {value}); w.reloadConfig(); }} }}); }});"#
    ))
    .map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_plasmas_panel_listing() {
        assert_eq!(parse("50:false;46:true;"), vec![(50, false), (46, true)]);
        assert!(parse("").is_empty());
    }

    #[test]
    fn out_of_range_values_are_refused_before_touching_plasma() {
        assert!(set_taskbar_height(10).is_err());
        assert!(set_taskbar_height(500).is_err());
        assert!(set_tray_spacing(MAX_TRAY_SPACING + 1).is_err());
    }
}

#[cfg(test)]
mod live {
    use super::*;
    /// Dev check on a running Plasma session: `cargo test --lib live::round_trips -- --ignored`.
    #[test]
    #[ignore]
    fn round_trips() {
        let (sp, h) = (get_tray_spacing(), get_taskbar_height());
        set_tray_spacing(5).unwrap();
        assert_eq!(get_tray_spacing(), 5);
        if let Some(h) = h {
            set_taskbar_height(h + 6).unwrap();
            assert_eq!(get_taskbar_height(), Some(h + 6));
            set_taskbar_height(h).unwrap();
        }
        set_tray_spacing(sp).unwrap();
    }
}
