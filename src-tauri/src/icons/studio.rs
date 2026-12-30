//! Icon studio: lists every icon the base theme ships (installed or not),
//! stores icons designed in the studio under one theme folder organised by
//! type, generates new ones with the local `claude` CLI, and applies a saved
//! design through Prism's override theme.

use super::overrides::{override_theme_slot, prism_theme_dir, reset_theme_slot};
use super::themes::current_base_theme;
use serde::Serialize;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder};

const KINDS: &[&str] = &["apps", "files", "settings", "tray", "other"];
const LABEL: &str = "icon-studio";

#[derive(Debug, Clone, Serialize)]
pub struct ThemeIcon {
    pub name: String,
    pub kind: String,
    /// The theme's own top-level folder it came from (apps, places, mimes, status…).
    pub dir: String,
    pub path: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct DesignedIcon {
    pub kind: String,
    pub name: String,
    pub path: String,
}

pub(crate) fn base_theme_dir() -> Option<PathBuf> {
    let base = current_base_theme(&prism_theme_dir()?)?;
    [dirs::data_dir()?.join("icons"), PathBuf::from("/usr/share/icons")]
        .into_iter()
        .map(|d| d.join(&base))
        .find(|d| d.join("index.theme").is_file())
}

/// Higher is better: scalable beats any raster, bigger beats smaller, symbolic last.
fn score(rel: &Path) -> u32 {
    let s = rel.to_string_lossy();
    if s.contains("scalable") {
        return 100_000;
    }
    if s.contains("symbolic") {
        return 1;
    }
    rel.components()
        .filter_map(|c| c.as_os_str().to_str()?.parse::<u32>().ok())
        .max()
        .unwrap_or(2)
}

fn kind_of(dir: &str, name: &str) -> &'static str {
    match dir {
        "apps" if name.starts_with("preferences") => "settings",
        "preferences" => "settings",
        "apps" => "apps",
        "places" | "mimes" => "files",
        "status" => "tray",
        _ => "other",
    }
}

fn collect(root: &Path, rel: &Path, out: &mut Vec<(PathBuf, PathBuf)>, depth: u8) {
    let Ok(rd) = fs::read_dir(root.join(rel)) else { return };
    for e in rd.flatten() {
        let r = rel.join(e.file_name());
        let p = root.join(&r);
        if p.is_dir() {
            if depth < 3 {
                collect(root, &r, out, depth + 1);
            }
        } else if matches!(p.extension().and_then(|x| x.to_str()), Some("svg" | "png")) {
            out.push((r, p));
        }
    }
}

/// Every icon in the base theme, one entry per kind + name.
pub fn list_theme_icons() -> Vec<ThemeIcon> {
    let Some(root) = base_theme_dir() else { return vec![] };
    let mut best: HashMap<(String, String), (u32, ThemeIcon)> = HashMap::new();
    for dir in ["apps", "places", "mimes", "status", "devices", "categories", "emblems", "actions", "preferences"] {
        let mut files = Vec::new();
        collect(&root, Path::new(dir), &mut files, 0);
        for (rel, path) in files {
            let Some(name) = path.file_stem().and_then(|s| s.to_str()).map(str::to_string) else { continue };
            let kind = kind_of(dir, &name);
            let sc = score(&rel);
            let key = (kind.to_string(), name.clone());
            if best.get(&key).is_none_or(|(s, _)| sc > *s) {
                best.insert(key, (sc, ThemeIcon { name, kind: kind.into(), dir: dir.into(), path: path.display().to_string() }));
            }
        }
    }
    let mut v: Vec<ThemeIcon> = best.into_values().map(|(_, i)| i).collect();
    v.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    v
}

fn theme_folder() -> Result<PathBuf, String> {
    let d = dirs::data_dir().ok_or("no data dir")?.join("prism").join("icon-theme");
    fs::create_dir_all(&d).map_err(|e| e.to_string())?;
    Ok(d)
}

fn checked(kind: &str, name: &str) -> Result<(), String> {
    if !KINDS.contains(&kind) {
        return Err(format!("unknown icon type '{kind}'"));
    }
    if name.is_empty() || name.contains('/') || name.contains('\\') || name.starts_with('.') {
        return Err("invalid icon name".into());
    }
    Ok(())
}

pub fn list_designed_icons() -> Vec<DesignedIcon> {
    let Ok(root) = theme_folder() else { return vec![] };
    let mut out = Vec::new();
    for kind in KINDS {
        let Ok(rd) = fs::read_dir(root.join(kind)) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            if p.extension().and_then(|x| x.to_str()) == Some("svg") {
                if let Some(name) = p.file_stem().and_then(|s| s.to_str()) {
                    out.push(DesignedIcon { kind: (*kind).into(), name: name.into(), path: p.display().to_string() });
                }
            }
        }
    }
    out
}

pub fn save_designed_icon(kind: &str, name: &str, svg: &str, meta: &str) -> Result<String, String> {
    checked(kind, name)?;
    if !svg.contains("<svg") {
        return Err("that isn't an SVG".into());
    }
    let dir = theme_folder()?.join(kind);
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let file = dir.join(format!("{name}.svg"));
    fs::write(&file, svg).map_err(|e| e.to_string())?;
    fs::write(dir.join(format!("{name}.json")), meta).map_err(|e| e.to_string())?;
    Ok(file.display().to_string())
}

/// Installs the saved design as an override in Prism's own theme.
pub fn apply_designed_icon(kind: &str, name: &str, dir: &str) -> Result<(), String> {
    checked(kind, name)?;
    let src = theme_folder()?.join(kind).join(format!("{name}.svg"));
    if !src.is_file() {
        return Err("save the icon first".into());
    }
    let slot = match dir {
        "apps" | "preferences" => "apps",
        "places" => "places",
        "mimes" => "mimetypes",
        "status" => "tray",
        _ => "symbolic",
    };
    reset_theme_slot(slot, name);
    override_theme_slot(slot, name, &src)
}

/// Copies an inspiration image next to the icon's design; returns the copy.
pub fn add_reference(kind: &str, name: &str, source: &str) -> Result<String, String> {
    checked(kind, name)?;
    let src = Path::new(source);
    let ext = src.extension().and_then(|e| e.to_str()).unwrap_or("png").to_lowercase();
    if !matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp" | "gif" | "svg") {
        return Err("references must be images".into());
    }
    let dir = theme_folder()?.join(kind).join("references");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let mut n = 1;
    let dest = loop {
        let d = dir.join(format!("{name}-{n}.{ext}"));
        if !d.exists() {
            break d;
        }
        n += 1;
    };
    fs::copy(src, &dest).map_err(|e| e.to_string())?;
    Ok(dest.display().to_string())
}

fn claude_bin() -> PathBuf {
    if let Some(home) = dirs::home_dir() {
        let p = home.join(".local").join("bin").join("claude");
        if p.is_file() {
            return p;
        }
    }
    PathBuf::from("claude")
}

pub fn extract_svg(text: &str) -> Option<String> {
    let start = text.find("<svg")?;
    let end = text.rfind("</svg>")? + "</svg>".len();
    (end > start).then(|| text[start..end].to_string())
}

pub async fn generate_icon(
    kind: &str,
    name: &str,
    overall: &str,
    prompt: &str,
    current: Option<String>,
    references: Vec<String>,
) -> Result<String, String> {
    checked(kind, name)?;
    let mut p = format!(
        "Design one icon for a custom Linux icon theme and answer with the SVG only.\n\n\
         Icon name: {name}\nType: {kind}\n\n\
         Overall direction for the whole theme:\n{}\n\n\
         What the user wants for this icon:\n{}\n\n",
        if overall.trim().is_empty() { "(none given)" } else { overall.trim() },
        if prompt.trim().is_empty() { "(nothing specific, follow the overall direction)" } else { prompt.trim() },
    );
    if let Some(c) = current.filter(|c| !c.is_empty()) {
        p.push_str(&format!("The icon as it looks now (read this file and keep it recognisable unless told otherwise): {c}\n"));
    }
    if !references.is_empty() {
        p.push_str("Inspiration images (read each one and take the style from it, do not copy it):\n");
        for r in &references {
            p.push_str(&format!("- {r}\n"));
        }
    }
    p.push_str(
        "\nRules: one complete SVG document with viewBox=\"0 0 64 64\", vector shapes only, no embedded raster images, \
         no scripts, no external references, no text unless the icon needs it. Reply with a single ```svg fenced block \
         and nothing else.",
    );

    let text = ask_claude(&p, 300).await?;
    extract_svg(&text).ok_or_else(|| "claude didn't return an SVG".to_string())
}

/// Runs the local `claude` CLI once with read-only file access and returns its reply.
pub(crate) async fn ask_claude(prompt: &str, timeout_secs: u64) -> Result<String, String> {
    use tokio::io::AsyncWriteExt;
    let mut cmd = tokio::process::Command::new(claude_bin());
    cmd.args(["-p", "--output-format", "text", "--allowedTools", "Read"])
        .current_dir(std::env::temp_dir())
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    let mut child = cmd.spawn().map_err(|e| format!("could not start the claude CLI: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(prompt.as_bytes()).await.map_err(|e| e.to_string())?;
    }
    let out = tokio::time::timeout(std::time::Duration::from_secs(timeout_secs), child.wait_with_output())
        .await
        .map_err(|_| format!("claude took too long ({} minutes)", timeout_secs / 60))?
        .map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    if !out.status.success() && text.trim().is_empty() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(format!("claude failed: {}", err.trim().chars().take(300).collect::<String>()));
    }
    Ok(text)
}

fn enc(s: &str) -> String {
    s.bytes()
        .map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") })
        .collect()
}

/// Opens (or re-points) the separate studio window for one icon.
pub fn open_studio(app: &AppHandle, kind: &str, name: &str, dir: &str, path: &str) -> Result<(), String> {
    checked(kind, name)?;
    let url = format!("/icon-studio?kind={}&name={}&dir={}&path={}", enc(kind), enc(name), enc(dir), enc(path));
    if let Some(w) = app.get_webview_window(LABEL) {
        w.eval(&format!("window.location.assign({url:?})")).map_err(|e| e.to_string())?;
        let _ = w.show();
        let _ = w.set_focus();
        return Ok(());
    }
    WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App(url.into()))
        .title("Icon studio")
        .inner_size(1180.0, 640.0)
        .min_inner_size(900.0, 520.0)
        .build()
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_the_svg_from_a_fenced_reply() {
        let t = "Here:\n```svg\n<svg viewBox=\"0 0 64 64\"><rect/></svg>\n```\nDone";
        assert_eq!(extract_svg(t).unwrap(), "<svg viewBox=\"0 0 64 64\"><rect/></svg>");
        assert!(extract_svg("no svg here").is_none());
    }

    #[test]
    fn rejects_bad_names_and_kinds() {
        assert!(checked("apps", "../x").is_err());
        assert!(checked("nope", "x").is_err());
        assert!(checked("tray", "audio-volume-high").is_ok());
    }

    #[test]
    fn scalable_wins_over_raster() {
        assert!(score(Path::new("apps/scalable/a.svg")) > score(Path::new("apps/32/a.svg")));
        assert!(score(Path::new("apps/32/a.svg")) > score(Path::new("apps/16/a.svg")));
        assert!(score(Path::new("apps/16/a.svg")) > score(Path::new("apps/symbolic/a.svg")));
    }
}

#[cfg(test)]
mod live {
    use super::*;
    /// Dev check: needs the claude CLI. `cargo test --lib live_studio -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn live_studio() {
        let icons = list_theme_icons();
        for k in KINDS {
            println!("{k}: {}", icons.iter().filter(|i| i.kind == *k).count());
        }
        let rt = tokio::runtime::Runtime::new().unwrap();
        let svg = rt
            .block_on(generate_icon("tray", "test-icon", "flat, rounded, two colours", "a simple speaker", None, vec![]))
            .unwrap();
        println!("{} bytes: {}", svg.len(), &svg[..svg.len().min(200)]);
    }
}

#[cfg(test)]
mod inventory {
    use crate::commands as c;
    use std::fmt::Write;

    /// Dev: `cargo test --lib dump_inventory -- --ignored --nocapture` writes ~/prism-icon-inventory.txt
    #[test]
    #[ignore]
    fn dump_inventory() {
        let home = dirs::home_dir().unwrap();
        let rel = |p: &Option<String>| p.clone().unwrap_or_else(|| "(unresolved)".into()).replace(&home.display().to_string(), "~");
        let mut o = String::new();
        let base = super::base_theme_dir().map(|d| d.display().to_string()).unwrap_or_default();
        writeln!(o, "ICON INVENTORY. Base theme folder: {base}\nColumns: name | what it is | icon file\n").unwrap();

        let folders = c::list_folder_icons();
        writeln!(o, "=== FOLDERS ({}) ===", folders.len()).unwrap();
        for f in &folders {
            writeln!(o, "{} | {} | {}", f.name, f.label, rel(&f.resolved_path)).unwrap();
        }
        let mimes = c::list_mime_icons();
        writeln!(o, "\n=== FILE TYPES ({}) ===", mimes.len()).unwrap();
        for m in &mimes {
            writeln!(o, "{} | {} {} | {}", m.name, m.label, m.extensions.iter().map(|e| format!(".{e}")).collect::<Vec<_>>().join(" "), rel(&m.resolved_path)).unwrap();
        }
        let apps = c::list_application_icons();
        writeln!(o, "\n=== APPLICATIONS ({}) ===", apps.len()).unwrap();
        for a in &apps {
            writeln!(o, "{} | {} | {}", a.icon_ref, a.name, rel(&a.resolved_path)).unwrap();
        }
        let settings = c::list_system_settings_icons();
        writeln!(o, "\n=== SYSTEM SETTINGS PAGES ({}) ===", settings.len()).unwrap();
        for s in &settings {
            writeln!(o, "{} | {} | {}", s.icon_ref, s.name, rel(&s.resolved_path)).unwrap();
        }
        let tray = c::list_tray_items();
        writeln!(o, "\n=== TRAY ICONS ({} items) ===", tray.len()).unwrap();
        for t in &tray {
            let kind = match &t.kind {
                crate::icons::tray::TrayIconKind::NameBased { icon_name } => icon_name.clone(),
                _ => "(image data from the app)".into(),
            };
            writeln!(o, "{} | {} | {}", kind, t.title, rel(&t.resolved_path)).unwrap();
            for v in &t.variants {
                writeln!(o, "    state {} | {}", v.label, v.path.replace(&home.display().to_string(), "~")).unwrap();
            }
            if let Some(a) = &t.attention_icon { writeln!(o, "    attention icon: {a}").unwrap(); }
            if let Some(a) = &t.overlay_icon { writeln!(o, "    overlay icon: {a}").unwrap(); }
        }
        // Plasma's own system tray items (volume, network, battery…) are drawn by
        // Plasma, not registered as tray items, so list the standard names it uses.
        let mut groups: Vec<(&str, Vec<String>)> = Vec::new();
        let mut g = |t: &'static str, names: Vec<String>| groups.push((t, names));
        let sfx = |bases: &[&str]| -> Vec<String> {
            bases.iter().flat_map(|b| [b.to_string(), format!("{b}-symbolic")]).collect()
        };
        g("VOLUME / AUDIO", sfx(&["audio-volume-muted", "audio-volume-low", "audio-volume-medium", "audio-volume-high", "audio-volume-muted-blocked", "audio-card", "audio-headphones", "audio-headset", "audio-speakers", "microphone-sensitivity-muted", "microphone-sensitivity-low", "microphone-sensitivity-medium", "microphone-sensitivity-high"]));
        g("NETWORK", sfx(&["network-wired", "network-wired-activated", "network-wired-disconnected", "network-offline", "network-disconnect", "network-wireless", "network-wireless-disconnected", "network-wireless-offline", "network-wireless-acquiring", "network-wireless-connected-00", "network-wireless-connected-25", "network-wireless-connected-50", "network-wireless-connected-75", "network-wireless-connected-100", "network-wireless-signal-none", "network-wireless-signal-weak", "network-wireless-signal-ok", "network-wireless-signal-good", "network-wireless-signal-excellent", "network-wireless-hotspot", "network-vpn", "network-vpn-acquiring", "network-mobile-100", "network-mobile-0"]));
        let mut batt = vec![];
        for lvl in [0, 10, 20, 30, 40, 50, 60, 70, 80, 90, 100] {
            batt.push(format!("battery-level-{lvl}-symbolic"));
            batt.push(format!("battery-level-{lvl}-charging-symbolic"));
            batt.push(format!("battery-{lvl:03}"));
            batt.push(format!("battery-{lvl:03}-charging"));
        }
        for n in ["battery-full", "battery-good", "battery-low", "battery-caution", "battery-empty", "battery-missing", "battery-full-charging", "battery-low-charging", "battery-caution-charging", "battery-full-charged", "battery-profile-performance", "battery-profile-balanced", "battery-profile-powersave"] {
            batt.push(n.into());
            batt.push(format!("{n}-symbolic"));
        }
        g("BATTERY", batt);
        g("BLUETOOTH", sfx(&["bluetooth", "bluetooth-active", "bluetooth-disabled", "bluetooth-connected", "preferences-system-bluetooth"]));
        g("BRIGHTNESS / POWER / MISC PANEL", sfx(&["brightness-high", "display-brightness", "system-shutdown", "system-reboot", "system-suspend", "system-lock-screen", "system-log-out", "preferences-system-network", "notifications", "notifications-disabled", "preferences-desktop-notification", "weather-clear", "clock", "view-calendar", "edit-paste", "klipper", "drive-removable-media", "media-eject", "camera-web", "video-display", "input-keyboard", "input-touchpad", "caps-lock", "num-lock", "preferences-desktop-keyboard"]));
        for (title, names) in &groups {
            let map = c::resolve_icon_names(names.clone());
            let found: Vec<_> = names.iter().filter(|n| map.contains_key(*n)).collect();
            writeln!(o, "\n=== PLASMA PANEL: {title} ({} found of {} checked) ===", found.len(), names.len()).unwrap();
            for n in found {
                writeln!(o, "{n} | {}", map[n].replace(&home.display().to_string(), "~")).unwrap();
            }
        }
        let out = home.join("Desktop").join("Icon inventory");
        std::fs::create_dir_all(&out).unwrap();
        std::fs::write(out.join("icon-inventory.txt"), o).unwrap();
    }
}

#[cfg(test)]
mod import_design_system {
    /// Dev: DS_DIR=<normalised svgs> DS_MAP=<tsv: kind dir name svgbase> cargo test --lib import_ds -- --ignored --nocapture
    #[test]
    #[ignore]
    fn import_ds() {
        let dir = std::env::var("DS_DIR").unwrap();
        let map = std::fs::read_to_string(std::env::var("DS_MAP").unwrap()).unwrap();
        for line in map.lines().filter(|l| !l.trim().is_empty()) {
            let f: Vec<&str> = line.split('\t').collect();
            let svg = std::fs::read_to_string(format!("{dir}/{}.svg", f[3])).unwrap();
            let meta = format!("{{\"source\":\"Arch-Design System/{}.svg\"}}", f[3]);
            super::save_designed_icon(f[0], f[2], &svg, &meta).unwrap();
            super::apply_designed_icon(f[0], f[2], f[1]).unwrap();
            println!("applied {} <- {}", f[2], f[3]);
        }
    }
}

#[cfg(test)]
mod import_design_system_png {
    use crate::icons::overrides::{override_theme_slot, reset_theme_slot};
    /// Dev: DS_PNG=<dir of png> DS_MAPS=<tsv files joined by :> cargo test --lib import_ds_png -- --ignored --nocapture
    #[test]
    #[ignore]
    fn import_ds_png() {
        let dir = std::env::var("DS_PNG").unwrap();
        for mapfile in std::env::var("DS_MAPS").unwrap().split(':') {
            for line in std::fs::read_to_string(mapfile).unwrap().lines().filter(|l| !l.trim().is_empty()) {
                let f: Vec<&str> = line.split('\t').collect();
                let slot = match f[1] {
                    "apps" => "apps",
                    "places" => "places",
                    "mimes" => "mimetypes",
                    other => panic!("slot {other}"),
                };
                reset_theme_slot(slot, f[2]);
                override_theme_slot(slot, f[2], std::path::Path::new(&format!("{dir}/{}.png", f[3]))).unwrap();
                println!("applied {} <- {}", f[2], f[3]);
            }
        }
    }
}
