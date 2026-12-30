//! Dock/taskbar icon highlights: the shape and colour drawn behind a task
//! whose window is open (`normal-*` frame) or selected (`focus-*` frame) in
//! the Plasma theme's `widgets/tasks.svgz`, plus the gap between icons.
//!
//! Same approach as `dialog_theme`: rewrite the *active* theme's SVG from a
//! pristine copy into `~/.local/share/plasma/desktoptheme/<theme>/`, never
//! touching `/usr/share`. The frames are replaced by simple generated ones
//! (nine pieces; corners are quarter discs) so a large radius turns a square
//! cell into a circle. Margins are pinned with `hint-*-margin` elements so
//! the icon doesn't shrink when the pieces get bigger.

use super::panel_theme::{
    active_theme_name, element_range, gunzip, gzip_write, local_theme_root, log, system_theme_root,
    theme_render_cache_path,
};
use std::fs;
use std::path::PathBuf;

const REL: &str = "widgets/tasks.svgz";
const PARTS: [&str; 9] = ["topleft", "top", "topright", "left", "center", "right", "bottomleft", "bottom", "bottomright"];
const EDGE_PREFIXES: [&str; 5] = ["", "north-", "south-", "east-", "west-"];
/// Margin the theme's own frames use; kept so the icon size doesn't change.
const MARGIN: f64 = 2.0;

fn radius_of(shape: &str) -> Option<f64> {
    match shape {
        "square" => Some(1.0),
        "rounded" => Some(10.0),
        "circle" => Some(24.0),
        _ => None,
    }
}

fn find(theme: &str) -> Option<PathBuf> {
    let local = local_theme_root()?.join(theme).join(REL);
    if local.is_file() {
        return Some(local);
    }
    let sys = system_theme_root().join(theme).join(REL);
    sys.is_file().then_some(sys)
}

fn owning() -> Option<(String, PathBuf)> {
    [active_theme_name(), "default".to_string()].into_iter().find_map(|t| find(&t).map(|p| (t, p)))
}

fn target_of(theme: &str) -> Option<PathBuf> {
    Some(local_theme_root()?.join(theme).join(REL))
}

fn baseline_paths(theme: &str) -> Option<(PathBuf, PathBuf)> {
    let d = dirs::config_dir()?.join("prism").join("cache").join("tasks_theme_pristine");
    let n: String = theme.chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') { c } else { '_' }).collect();
    Some((d.join(format!("{n}.svgz")), d.join(format!("{n}.system"))))
}

fn clear_caches(theme: &str) {
    let _ = std::process::Command::new("kbuildsycoca6").status();
    if let Some(c) = theme_render_cache_path(theme) {
        let _ = fs::remove_file(c);
    }
}

fn valid_hex(c: &str) -> bool {
    c.len() == 7 && c.starts_with('#') && c[1..].chars().all(|x| x.is_ascii_hexdigit())
}

/// The nine pieces of a frame called `id_prefix`, drawn at (`ox`,`oy`).
fn frame_set(id_prefix: &str, color: &str, opacity: u8, r: f64, ox: f64, oy: f64) -> String {
    let (x1, x2, y1, y2) = (ox + r, ox + r + 2.0, oy + r, oy + r + 2.0);
    let st = format!(r#"style="fill:{color};fill-opacity:{};stroke:none""#, f64::from(opacity.min(100)) / 100.0);
    let rect = |name: &str, x: f64, y: f64, w: f64, h: f64| {
        format!(r#"<rect id="{id_prefix}-{name}" x="{x}" y="{y}" width="{w}" height="{h}" {st}/>"#)
    };
    let path = |name: &str, d: String| format!(r#"<path id="{id_prefix}-{name}" d="{d}" {st}/>"#);
    let hint = |name: &str, w: f64, h: f64, y: f64| {
        format!(r#"<rect id="{id_prefix}-hint-{name}-margin" x="{ox}" y="{y}" width="{w}" height="{h}" style="fill:none"/>"#)
    };
    let mut s = String::new();
    s += &path("topleft", format!("M {ox},{y1} A {r} {r} 0 0 1 {x1},{oy} L {x1},{y1} Z"));
    s += &rect("top", x1, oy, 2.0, r);
    s += &path("topright", format!("M {x2},{oy} A {r} {r} 0 0 1 {},{y1} L {x2},{y1} Z", x2 + r));
    s += &rect("left", ox, y1, r, 2.0);
    s += &rect("center", x1, y1, 2.0, 2.0);
    s += &rect("right", x2, y1, r, 2.0);
    s += &path("bottomleft", format!("M {ox},{y2} A {r} {r} 0 0 0 {x1},{} L {x1},{y2} Z", y2 + r));
    s += &rect("bottom", x1, y2, 2.0, r);
    s += &path("bottomright", format!("M {},{y2} A {r} {r} 0 0 1 {x2},{} L {x2},{y2} Z", x2 + r, y2 + r));
    s += &hint("left", MARGIN, 1.0, oy);
    s += &hint("right", MARGIN, 1.0, oy + 4.0);
    s += &hint("top", 1.0, MARGIN, oy + 8.0);
    s += &hint("bottom", 1.0, MARGIN, oy + 12.0);
    s
}

fn remove_frame(svg: &str, prefix: &str) -> String {
    let mut out = svg.to_string();
    for edge in EDGE_PREFIXES {
        for part in PARTS.iter().map(|p| p.to_string()).chain(["hint-left-margin", "hint-right-margin", "hint-top-margin", "hint-bottom-margin"].map(String::from)) {
            let id = format!("{edge}{prefix}-{part}");
            while let Some((a, b)) = element_range(&out, &id) {
                out.replace_range(a..b, "");
            }
        }
    }
    out
}

pub(crate) fn build(pristine: &str, shape: &str, open: Option<&str>, active: Option<&str>, opacity: u8) -> Result<String, String> {
    let r = radius_of(shape).ok_or_else(|| format!("unknown shape '{shape}'"))?;
    let mut svg = pristine.to_string();
    let mut add = String::new();
    for (i, (prefix, color)) in [("normal", open), ("focus", active)].into_iter().enumerate() {
        let Some(color) = color else { continue };
        if !valid_hex(color) {
            return Err(format!("colour must be a #rrggbb literal, got '{color}'"));
        }
        svg = remove_frame(&svg, prefix);
        let oy = 3000.0 + (i as f64) * 400.0;
        for (j, edge) in EDGE_PREFIXES.iter().enumerate() {
            add += &frame_set(&format!("{edge}{prefix}"), color, opacity, r, 3000.0 + (j as f64) * 400.0, oy);
        }
    }
    let marker = format!(
        r#"<g id="prism-task-style" data-prism-shape="{shape}" data-prism-open="{}" data-prism-active="{}" data-prism-opacity="{}"/>"#,
        open.unwrap_or(""),
        active.unwrap_or(""),
        opacity.min(100)
    );
    let close = svg.rfind("</svg>").ok_or("tasks theme has no </svg>")?;
    svg.insert_str(close, &format!("{add}{marker}"));
    Ok(svg)
}

fn marker(svg: &str, name: &str) -> Option<String> {
    let i = svg.find(r#"id="prism-task-style""#)?;
    let tag_end = svg[i..].find("/>")? + i;
    let key = format!(r#"{name}=""#);
    let s = svg[i..tag_end].find(&key)? + i + key.len();
    let e = svg[s..].find('"')? + s;
    let v = svg[s..e].to_string();
    (!v.is_empty()).then_some(v)
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct TaskStyle {
    /// False when the active theme has no task frames Prism can replace.
    pub supported: bool,
    pub shape: String,
    pub open_color: Option<String>,
    pub active_color: Option<String>,
    /// Fill strength of both highlights, 0-100.
    pub opacity: u8,
    pub customised: bool,
}

pub fn get_task_style() -> TaskStyle {
    let Some((theme, source)) = owning() else {
        return TaskStyle { supported: false, shape: "rounded".into(), open_color: None, active_color: None, opacity: 100, customised: false };
    };
    let current = target_of(&theme).filter(|t| t.is_file()).unwrap_or(source);
    let svg = gunzip(&current).unwrap_or_default();
    TaskStyle {
        supported: svg.contains(r#"id="normal-center""#) || svg.contains(r#"id="prism-task-style""#),
        shape: marker(&svg, "data-prism-shape").unwrap_or_else(|| "rounded".into()),
        open_color: marker(&svg, "data-prism-open"),
        active_color: marker(&svg, "data-prism-active"),
        opacity: marker(&svg, "data-prism-opacity").and_then(|v| v.parse().ok()).unwrap_or(100),
        customised: svg.contains(r#"id="prism-task-style""#),
    }
}

pub fn set_task_style(shape: &str, open: Option<String>, active: Option<String>, opacity: u8) -> Result<(), String> {
    let (theme, source) = owning().ok_or("the active theme has no task frames")?;
    let local_root = local_theme_root().ok_or("no local plasma desktoptheme directory")?;
    let (base, mark) = baseline_paths(&theme).ok_or("no cache dir")?;
    if !base.is_file() {
        fs::create_dir_all(base.parent().unwrap()).map_err(|e| e.to_string())?;
        fs::copy(&source, &base).map_err(|e| e.to_string())?;
        if !source.starts_with(&local_root) {
            fs::write(&mark, b"").map_err(|e| e.to_string())?;
        }
    }
    let svg = build(&gunzip(&base)?, shape, open.as_deref(), active.as_deref(), opacity)?;
    let target = target_of(&theme).ok_or("no target path")?;
    gzip_write(&target, &svg)?;
    log(&format!("task style {shape} {open:?} {active:?} {opacity}% -> {}", target.display()));
    clear_caches(&theme);
    Ok(())
}

pub fn reset_task_style() -> Result<(), String> {
    let Some((theme, _)) = owning() else { return Ok(()) };
    let (base, mark) = baseline_paths(&theme).ok_or("no cache dir")?;
    let Some(target) = target_of(&theme) else { return Ok(()) };
    if !base.is_file() {
        return Ok(());
    }
    if mark.is_file() {
        let _ = fs::remove_file(&target);
    } else {
        fs::copy(&base, &target).map_err(|e| e.to_string())?;
    }
    let _ = fs::remove_file(&base);
    let _ = fs::remove_file(&mark);
    clear_caches(&theme);
    Ok(())
}

// ── icon spacing ───────────────────────────────────────────────────────

/// 0 small, 1 medium (Plasma's default), 3 large: the icons-only task
/// manager multiplies its frame margins by this number.
pub fn get_dock_spacing() -> u8 {
    read_spacing().unwrap_or(1)
}

fn read_spacing() -> Option<u8> {
    let text = fs::read_to_string(dirs::config_dir()?.join("plasma-org.kde.plasma.desktop-appletsrc")).ok()?;
    let mut in_icontasks_general = false;
    let mut result = None;
    for line in text.lines() {
        if line.starts_with('[') {
            in_icontasks_general = line.contains("[Applets]") && line.ends_with("[Configuration][General]");
        } else if in_icontasks_general {
            if let Some(v) = line.strip_prefix("iconSpacing=") {
                result = v.trim().parse().ok();
            }
        }
    }
    result
}

/// Applies live through the running shell, so no restart is needed.
pub fn set_dock_spacing(value: u8) -> Result<(), String> {
    if value > 6 {
        return Err("spacing out of range".into());
    }
    let script = format!(
        r#"panels().forEach(function(p){{ p.widgets().forEach(function(w){{ if (w.type == "org.kde.plasma.icontasks") {{ w.currentConfigGroup = ["General"]; w.writeConfig("iconSpacing", {value}); w.reloadConfig(); }} }}); }});"#
    );
    let out = std::process::Command::new("qdbus6")
        .args(["org.kde.plasmashell", "/PlasmaShell", "org.kde.PlasmaShell.evaluateScript", &script])
        .output()
        .map_err(|e| format!("could not reach plasmashell: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r##"<svg xmlns="http://www.w3.org/2000/svg"><rect id="normal-topleft" width="2" height="2"/><rect id="normal-top" width="2" height="2"/><g id="normal-center"><rect/></g><rect id="focus-center" width="2" height="2"/></svg>"##;

    #[test]
    fn replaces_only_the_chosen_frames_and_reads_back() {
        let out = build(SAMPLE, "circle", Some("#112233"), None, 60).unwrap();
        assert!(out.contains(r#"id="focus-center""#), "unchosen frame kept");
        assert_eq!(out.matches(r#"id="normal-center""#).count(), 1, "old frame gone, new one added once");
        assert!(out.contains("fill:#112233"));
        assert_eq!(marker(&out, "data-prism-shape").as_deref(), Some("circle"));
        assert_eq!(marker(&out, "data-prism-open").as_deref(), Some("#112233"));
        assert_eq!(marker(&out, "data-prism-active"), None);
        assert_eq!(marker(&out, "data-prism-opacity").as_deref(), Some("60"));
        assert!(out.contains("fill-opacity:0.6"));
    }

    #[test]
    fn rejects_bad_input() {
        assert!(build(SAMPLE, "blob", None, None, 100).is_err());
        assert!(build(SAMPLE, "circle", Some("red"), None, 100).is_err());
    }
}

#[cfg(test)]
mod live {
    use super::*;
    /// Dev: TS_SHAPE=circle TS_OPEN=#3b82f6 TS_ACTIVE=#f59e0b cargo test --lib live_task -- --ignored --nocapture
    #[test]
    #[ignore]
    fn live_task() {
        println!("before: {:?} spacing {}", get_task_style(), get_dock_spacing());
        if let Ok(shape) = std::env::var("TS_SHAPE") {
            set_task_style(&shape, std::env::var("TS_OPEN").ok(), std::env::var("TS_ACTIVE").ok(), 100).unwrap();
        }
        if std::env::var("TS_RESET").is_ok() {
            reset_task_style().unwrap();
        }
        println!("after: {:?}", get_task_style());
    }
}
