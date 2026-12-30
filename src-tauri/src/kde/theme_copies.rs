//! Numbered copies of the active Plasma theme, saved after each Appearance
//! Apply (`<theme>-prism-001`, `-002`…) in `~/.local/share/plasma/desktoptheme/`.
//!
//! They are only *saved*, never activated automatically: an earlier Prism
//! switched Plasma to a generated copy and that broke Configure Panel (see
//! `panel_theme`'s header), so the active theme is still edited in place and
//! the copy is a restore point the user can switch to on purpose.

use super::panel_theme::{active_theme_name, local_theme_root, log, system_theme_root};
use std::fs;
use std::path::Path;
use std::time::{Duration, SystemTime};

const SEP: &str = "-prism-";
/// An Apply that touches several controls saves several times in a row;
/// within this window the previous copy is overwritten instead.
const MERGE_WINDOW: Duration = Duration::from_secs(8);

#[derive(Debug, Clone, serde::Serialize)]
pub struct ThemeCopy {
    pub dir_name: String,
    pub label: String,
    pub number: u32,
    /// Seconds since the epoch.
    pub saved_at: u64,
    pub active: bool,
}

/// `Amethyst.Haze-prism-003` -> (`Amethyst.Haze`, Some(3)).
fn split(name: &str) -> (&str, Option<u32>) {
    if let Some((base, n)) = name.rsplit_once(SEP) {
        if let Ok(n) = n.parse::<u32>() {
            return (base, Some(n));
        }
    }
    (name, None)
}

fn copy_dir(src: &Path, dst: &Path) -> std::io::Result<()> {
    fs::create_dir_all(dst)?;
    for e in fs::read_dir(src)? {
        let e = e?;
        let (from, to) = (e.path(), dst.join(e.file_name()));
        if from.is_dir() {
            copy_dir(&from, &to)?;
        } else {
            let _ = fs::remove_file(&to);
            fs::copy(&from, &to)?;
        }
    }
    Ok(())
}

fn rename_in_metadata(dir: &Path, dir_name: &str, label: &str) {
    let json = dir.join("metadata.json");
    if let Ok(text) = fs::read_to_string(&json) {
        if let Ok(mut v) = serde_json::from_str::<serde_json::Value>(&text) {
            if let Some(k) = v.get_mut("KPlugin").and_then(|k| k.as_object_mut()) {
                k.insert("Name".into(), label.into());
                k.insert("Id".into(), dir_name.into());
            }
            let _ = fs::write(&json, serde_json::to_string_pretty(&v).unwrap_or(text));
        }
    }
    let desktop = dir.join("metadata.desktop");
    if let Ok(text) = fs::read_to_string(&desktop) {
        let out: Vec<String> = text
            .lines()
            .map(|l| {
                if l.starts_with("Name=") {
                    format!("Name={label}")
                } else if l.starts_with("X-KDE-PluginInfo-Name=") {
                    format!("X-KDE-PluginInfo-Name={dir_name}")
                } else {
                    l.to_string()
                }
            })
            .collect();
        let _ = fs::write(&desktop, out.join("\n") + "\n");
    }
}

fn mtime_secs(p: &Path) -> u64 {
    fs::metadata(p)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn list_theme_copies() -> Vec<ThemeCopy> {
    let Some(root) = local_theme_root() else { return vec![] };
    let active = active_theme_name();
    let (base, _) = split(&active);
    let base = base.to_string();
    let mut out: Vec<ThemeCopy> = fs::read_dir(&root)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            let (b, n) = split(&name);
            let n = n?;
            let label = format!("{b} copy {n}");
            let matches = b == base;
            matches.then(|| ThemeCopy {
                label,
                number: n,
                saved_at: mtime_secs(&e.path()),
                active: name == active,
                dir_name: name.clone(),
            })
        })
        .collect();
    out.sort_by(|a, b| b.number.cmp(&a.number));
    out
}

/// Saves the active theme (system files plus Prism's local edits) as the next
/// numbered copy. Returns its directory name.
pub fn save_theme_copy() -> Result<String, String> {
    let root = local_theme_root().ok_or("no local plasma desktoptheme directory")?;
    let active = active_theme_name();
    let (base, _) = split(&active);
    let base = base.to_string();
    let existing = list_theme_copies();

    let (number, merging) = match existing.first() {
        Some(latest) if SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map(|d| d.as_secs().saturating_sub(latest.saved_at))
            .unwrap_or(u64::MAX)
            <= MERGE_WINDOW.as_secs() => (latest.number, true),
        Some(latest) => (latest.number + 1, false),
        None => (1, false),
    };
    let dir_name = format!("{base}{SEP}{number:03}");
    let label = format!("{base} copy {number}");
    let dst = root.join(&dir_name);
    if merging {
        let _ = fs::remove_dir_all(&dst);
    }

    // The theme being copied is the real one, not an earlier copy of it.
    let source_name = base.clone();
    let system = system_theme_root().join(&source_name);
    let local = root.join(&source_name);
    if !system.is_dir() && !local.is_dir() {
        return Err(format!("theme '{source_name}' has no folder to copy"));
    }
    if system.is_dir() {
        copy_dir(&system, &dst).map_err(|e| e.to_string())?;
    }
    if local.is_dir() {
        copy_dir(&local, &dst).map_err(|e| e.to_string())?;
    }
    rename_in_metadata(&dst, &dir_name, &label);
    log(&format!("saved theme copy {dir_name}"));
    Ok(dir_name)
}

/// Switches Plasma to a saved copy. Deliberate user action only.
pub fn use_theme_copy(dir_name: &str) -> Result<(), String> {
    let (_, n) = split(dir_name);
    if n.is_none() || dir_name.contains('/') {
        return Err("not a Prism theme copy".into());
    }
    let out = std::process::Command::new("plasma-apply-desktoptheme")
        .arg(dir_name)
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    Ok(())
}

pub fn delete_theme_copy(dir_name: &str) -> Result<(), String> {
    let (_, n) = split(dir_name);
    if n.is_none() || dir_name.contains('/') || dir_name == active_theme_name() {
        return Err("only a copy that isn't in use can be deleted".into());
    }
    let root = local_theme_root().ok_or("no local plasma desktoptheme directory")?;
    fs::remove_dir_all(root.join(dir_name)).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_copy_names() {
        assert_eq!(split("Amethyst.Haze-prism-003"), ("Amethyst.Haze", Some(3)));
        assert_eq!(split("Amethyst.Haze"), ("Amethyst.Haze", None));
        assert_eq!(split("my-prism-theme"), ("my-prism-theme", None));
    }

    #[test]
    fn refuses_paths_and_non_copies() {
        assert!(use_theme_copy("Amethyst.Haze").is_err());
        assert!(delete_theme_copy("../x-prism-001").is_err());
    }
}

#[cfg(test)]
mod live {
    use super::*;
    /// Dev: cargo test --lib live_copy -- --ignored --nocapture
    #[test]
    #[ignore]
    fn live_copy() {
        let a = save_theme_copy().unwrap();
        let b = save_theme_copy().unwrap();
        println!("{a} {b} {:?}", list_theme_copies());
    }
}
