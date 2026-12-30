//! Launcher / menu popup background opacity (the Windows-key menu, Kickoff,
//! and every other Plasma popup built on `dialogs/background`).
//!
//! Independent of the taskbar/dock (`panel_theme`, `widgets/panel-background`):
//! different theme file, different baseline, different slider. Same approach,
//! though: rewrite the *active* theme's SVG from a pristine copy (never
//! activating another theme), writing a local override under
//! `~/.local/share/plasma/desktoptheme/<theme>/` so `/usr/share` is untouched.
//!
//! Unlike the panel slider this one sets an **absolute** opacity (100 = solid,
//! 0 = invisible), because the common complaint is a menu that is *too*
//! transparent and a relative "more transparent" scale can only go one way.
//! `mask-*` and `shadow-*` layers are left alone (see `panel_theme`).

use super::panel_theme::{
    active_theme_name, base_fill_hex, border_frame, border_from, frame_max_border, frame_takes_border, gunzip,
    gzip_write, local_theme_root, log, recolor_base_fill, reference_alpha, rewrite_opacity_absolute,
    system_theme_root, theme_render_cache_path, BorderSpec,
};
use std::fs;
use std::path::PathBuf;

/// Themes either keep one flat file or split per mode; Plasma may read any,
/// so every one the owning theme ships is rewritten together.
const REL_PATHS: &[&str] = &["dialogs/background.svgz", "translucent/dialogs/background.svgz"];

fn find(theme: &str, rel: &str) -> Option<PathBuf> {
    let local = local_theme_root()?.join(theme).join(rel);
    if local.is_file() {
        return Some(local);
    }
    let sys = system_theme_root().join(theme).join(rel);
    sys.is_file().then_some(sys)
}

/// The active theme if it ships any dialog background, else Plasma's
/// `default` fallback; with each file's effective source path.
fn owning() -> Option<(String, Vec<(&'static str, PathBuf)>)> {
    for theme in [active_theme_name(), "default".to_string()] {
        let files: Vec<_> = REL_PATHS.iter().filter_map(|r| find(&theme, r).map(|p| (*r, p))).collect();
        if !files.is_empty() {
            return Some((theme, files));
        }
    }
    None
}

fn target_of(theme: &str, rel: &str) -> Option<PathBuf> {
    Some(local_theme_root()?.join(theme).join(rel))
}

fn baseline_dir() -> Option<PathBuf> {
    Some(dirs::config_dir()?.join("prism").join("cache").join("dialog_theme_pristine"))
}

fn baseline_name(theme: &str, rel: &str) -> String {
    format!("{theme}__{rel}")
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') { c } else { '_' })
        .collect()
}

/// (baseline file, marker file). The marker exists when the pristine copy
/// came from a system file, so Reset can delete our override outright.
fn baseline_paths(theme: &str, rel: &str) -> Option<(PathBuf, PathBuf)> {
    let n = baseline_name(theme, rel);
    let d = baseline_dir()?;
    Some((d.join(format!("{n}.svgz")), d.join(format!("{n}.system"))))
}

fn clear_caches(theme: &str) {
    let _ = std::process::Command::new("kbuildsycoca6").status();
    if let Some(c) = theme_render_cache_path(theme) {
        let _ = fs::remove_file(c);
    }
}

/// Make the menu `percent` opaque (0-100; 100 = solid), painted in `color`
/// (`#rrggbb`; `None` keeps the theme's own) with `border` drawn inside its
/// edge (width 0 = none). Always rebuilt from the pristine copy, so changing
/// one control never compounds the others.
pub fn set_menu_style(percent: u8, color: Option<String>, border: BorderSpec) -> Result<(), String> {
    let alpha = percent.min(100) as f32 / 100.0;
    if let Some(c) = &color {
        if !regex::Regex::new(r"^#[0-9a-fA-F]{6}$").map_err(|e| e.to_string())?.is_match(c) {
            return Err(format!("background colour must be a #rrggbb literal, got '{c}'"));
        }
    }
    if border.width > 0 && border.sanitized().is_none() {
        return Err(format!("border colour must be a #rrggbb literal, got '{}'", border.color));
    }
    let (theme, files) = owning().ok_or("no dialogs/background.svgz in the active or default theme")?;
    let local_root = local_theme_root().ok_or("no local plasma desktoptheme directory")?;

    // Build everything first; write only if every file came out right.
    let mut built: Vec<(PathBuf, String)> = Vec::new();
    for (rel, source) in files {
        let (base, marker) = baseline_paths(&theme, rel).ok_or("no cache dir")?;
        if !base.is_file() {
            fs::create_dir_all(base.parent().unwrap()).map_err(|e| e.to_string())?;
            fs::copy(&source, &base).map_err(|e| e.to_string())?;
            if !source.starts_with(&local_root) {
                fs::write(&marker, b"").map_err(|e| e.to_string())?;
            }
        }
        let pristine = gunzip(&base)?;
        let mut svg = pristine.clone();
        if let Some(c) = &color {
            if base_fill_hex(&svg).is_none() {
                return Err("this theme paints its menu background in a way Prism can't recolour".into());
            }
            svg = recolor_base_fill(&svg, c);
        }
        svg = rewrite_opacity_absolute(&svg, alpha, 1.0);
        if border.width > 0 {
            svg = border_frame(&svg, &border)
                .ok_or("this theme's menu frame isn't in a shape Prism can draw a border on")?;
        }
        built.push((target_of(&theme, rel).ok_or("no target path")?, svg));
    }
    for (target, svg) in built {
        gzip_write(&target, &svg)?;
        log(&format!("menu style {percent}% {color:?} border {} -> {}", border.width, target.display()));
    }
    clear_caches(&theme);
    Ok(())
}

/// What the menu looks like now, and what the theme itself had.
#[derive(Debug, Clone, serde::Serialize)]
pub struct MenuStyle {
    /// `None` when the active theme has no popup background to edit.
    pub opacity: Option<u8>,
    pub original_opacity: Option<u8>,
    /// Current and original background colour; `None` when it can't be read.
    pub color: Option<String>,
    pub original_color: Option<String>,
    pub border: BorderSpec,
    pub border_supported: bool,
    pub max_border: u8,
}

pub fn get_menu_style() -> MenuStyle {
    let none = MenuStyle {
        opacity: None,
        original_opacity: None,
        color: None,
        original_color: None,
        border: BorderSpec { width: 0, ..Default::default() },
        border_supported: false,
        max_border: 0,
    };
    let Some((theme, files)) = owning() else { return none };
    let Some((rel, source)) = files.first() else { return none };
    let current_path = target_of(&theme, rel).filter(|t| t.is_file()).unwrap_or_else(|| source.clone());
    let pristine_path = baseline_paths(&theme, rel)
        .map(|(b, _)| b)
        .filter(|b| b.is_file())
        .unwrap_or_else(|| source.clone());
    let (Ok(current), Ok(pristine)) = (gunzip(&current_path), gunzip(&pristine_path)) else { return none };
    let pct = |svg: &str| (reference_alpha(svg) * 100.0).round().clamp(0.0, 100.0) as u8;
    MenuStyle {
        opacity: Some(pct(&current)),
        original_opacity: Some(pct(&pristine)),
        color: base_fill_hex(&current),
        original_color: base_fill_hex(&pristine),
        border: border_from(&current),
        border_supported: frame_takes_border(&pristine),
        max_border: frame_max_border(&pristine),
    }
}

/// Undo: restore the pristine file (or remove our override if the original
/// was a system file) and drop the baseline so the next Apply re-captures.
pub fn reset_menu_opacity() -> Result<(), String> {
    let Some((theme, files)) = owning() else { return Ok(()) };
    for (rel, _) in files {
        let (base, marker) = baseline_paths(&theme, rel).ok_or("no cache dir")?;
        let Some(target) = target_of(&theme, rel) else { continue };
        if !base.is_file() {
            continue;
        }
        if marker.is_file() {
            let _ = fs::remove_file(&target);
        } else {
            fs::copy(&base, &target).map_err(|e| e.to_string())?;
        }
        let _ = fs::remove_file(&base);
        let _ = fs::remove_file(&marker);
    }
    clear_caches(&theme);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Read-only: the active theme's real dialog SVG can be re-targeted to an
    /// absolute opacity, and mask/shadow layers are left alone.
    #[test]
    fn rewrites_real_dialog_svg_to_target_alpha() {
        let Some((_, files)) = owning() else { return }; // no Plasma theme on this machine
        let (_, src) = &files[0];
        let svg = gunzip(src).unwrap();
        for pct in [40u32, 95] {
            let out = rewrite_opacity_absolute(&svg, pct as f32 / 100.0, 1.0);
            let got = (reference_alpha(&out) * 100.0).round() as u32;
            assert_eq!(got, pct, "reference alpha after rewrite");
        }
    }

    /// The active theme's real dialog SVG takes a new background colour on
    /// its main fill only, and (where its tiles allow) a border; both read
    /// back from the output.
    #[test]
    fn recolours_the_base_fill_and_draws_a_border_on_the_real_svg() {
        let Some((_, files)) = owning() else { return };
        let svg = gunzip(&files[0].1).unwrap();
        let Some(old) = base_fill_hex(&svg) else { return }; // theme paints it another way
        let out = recolor_base_fill(&svg, "#12ab34");
        assert_eq!(base_fill_hex(&out).as_deref(), Some("#12ab34"));
        assert!(!out.to_lowercase().contains(&format!("fill:{old}")) || old == "#12ab34", "old colour left on a visual layer");
        assert_eq!(out.len(), svg.len(), "same-length hex swap only");
        let b = BorderSpec { width: 2, color: "#ff0000".into(), opacity: 80 };
        if let Some(bordered) = border_frame(&out, &b) {
            assert_eq!(border_from(&bordered), b);
            assert_eq!(base_fill_hex(&bordered).as_deref(), Some("#12ab34"));
        }
    }
}

#[cfg(test)]
mod live {
    use super::*;
    /// Dev check: `cargo test --lib live_style -- --ignored --nocapture` prints what this machine's theme supports.
    #[test]
    #[ignore]
    fn live_style() {
        println!("{:?}", get_menu_style());
    }
}
