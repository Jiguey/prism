//! Installed-application inventory: every launcher entry plus *how it was
//! installed*, because the install method decides how well custom icons and
//! dock icons stick. Native pacman packages are tracked, reinstallable and
//! have stable `.desktop` ids; Flatpak/Snap/AppImage/hand-placed entries
//! often carry their own icons, sandboxed paths or unstable window class
//! names, so overrides are more likely to be ignored or reset on update.

use crate::icons::discovery::application_dirs;
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum InstallSource {
    Pacman,
    /// Owned by a pacman package that is in no sync repo — AUR or a local build.
    Aur,
    Flatpak,
    Snap,
    Appimage,
    /// Hand-placed `.desktop` file not owned by any package.
    Manual,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum IconSupport {
    Good,
    Poor,
}

#[derive(Debug, Clone, Serialize)]
pub struct InstalledApp {
    pub id: String,
    pub name: String,
    pub desktop_path: String,
    pub source: InstallSource,
    /// Owning pacman package, when there is one.
    pub package: Option<String>,
    pub icon_support: IconSupport,
    /// Why the icon-support rating is what it is.
    pub note: String,
}

struct Entry {
    id: String,
    name: String,
    exec: String,
    path: PathBuf,
}

fn parse_entry(path: &Path, id: String) -> Option<Entry> {
    let contents = fs::read_to_string(path).ok()?;
    let (mut in_entry, mut is_app, mut hidden) = (false, false, false);
    let (mut name, mut exec) = (None, String::new());
    for line in contents.lines().map(str::trim) {
        if line.starts_with('[') {
            in_entry = line == "[Desktop Entry]";
            continue;
        }
        if !in_entry {
            continue;
        }
        if let Some(v) = line.strip_prefix("Type=") {
            is_app = v == "Application";
        } else if let Some(v) = line.strip_prefix("Name=") {
            name = Some(v.to_string());
        } else if let Some(v) = line.strip_prefix("Exec=") {
            exec = v.to_string();
        } else if line == "NoDisplay=true" || line == "Hidden=true" {
            hidden = true;
        }
    }
    if !is_app || hidden {
        return None;
    }
    Some(Entry { id, name: name?, exec, path: path.to_path_buf() })
}

fn scan() -> Vec<Entry> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for dir in application_dirs() {
        let Ok(rd) = fs::read_dir(&dir) else { continue };
        for item in rd.flatten() {
            let path = item.path();
            if path.extension().and_then(|e| e.to_str()) != Some("desktop") {
                continue;
            }
            let Some(id) = path.file_stem().and_then(|s| s.to_str()).map(String::from) else {
                continue;
            };
            if !seen.insert(id.clone()) {
                continue; // a higher-precedence dir already supplied this id
            }
            if let Some(e) = parse_entry(&path, id) {
                out.push(e);
            }
        }
    }
    out
}

/// `path -> package` for every given file pacman owns, in one invocation.
/// `pacman -Qo` prints owned files on stdout and unowned ones on stderr,
/// so stdout alone is the owned set.
fn pacman_owners(paths: &[&Path]) -> HashMap<String, String> {
    let mut map = HashMap::new();
    if paths.is_empty() {
        return map;
    }
    let Ok(out) = Command::new("pacman").arg("-Qo").args(paths).output() else {
        return map;
    };
    for line in String::from_utf8_lossy(&out.stdout).lines() {
        // "<path> is owned by <pkg> <version>"
        if let Some((path, rest)) = line.split_once(" is owned by ") {
            if let Some(pkg) = rest.split_whitespace().next() {
                map.insert(path.to_string(), pkg.to_string());
            }
        }
    }
    map
}

/// Packages not found in any sync repo — on Arch, AUR or local builds.
fn pacman_foreign() -> HashSet<String> {
    Command::new("pacman")
        .arg("-Qqm")
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).lines().map(String::from).collect())
        .unwrap_or_default()
}

fn classify_non_pacman(e: &Entry) -> InstallSource {
    let p = e.path.to_string_lossy();
    if p.contains("/flatpak/exports/") {
        InstallSource::Flatpak
    } else if p.contains("/snapd/") || e.exec.contains("/snap/") || e.exec.starts_with("snap run") {
        InstallSource::Snap
    } else if e.exec.to_lowercase().contains(".appimage") {
        InstallSource::Appimage
    } else {
        InstallSource::Manual
    }
}

fn rating(source: InstallSource) -> (IconSupport, &'static str) {
    match source {
        InstallSource::Pacman => (
            IconSupport::Good,
            "Tracked by pacman: stable desktop id and icon name, and reinstallable.",
        ),
        InstallSource::Aur => (
            IconSupport::Good,
            "Installed as a pacman package (AUR or local build); the icon behaves like a native app's.",
        ),
        InstallSource::Flatpak => (
            IconSupport::Poor,
            "Sandboxed: ships its own icon tree and window class, so theme overrides and dock matching can be ignored or reset on update.",
        ),
        InstallSource::Snap => (
            IconSupport::Poor,
            "Snap ships its own icon paths, which are replaced on every refresh.",
        ),
        InstallSource::Appimage => (
            IconSupport::Poor,
            "Self-contained binary with an embedded icon and no stable desktop id; the dock often can't match its window.",
        ),
        InstallSource::Manual => (
            IconSupport::Poor,
            "Hand-placed launcher not owned by any package; nothing keeps its icon or id stable.",
        ),
    }
}

pub fn list_installed_apps() -> Vec<InstalledApp> {
    let entries = scan();
    let paths: Vec<&Path> = entries.iter().map(|e| e.path.as_path()).collect();
    let owners = pacman_owners(&paths);
    let foreign = pacman_foreign();

    let mut apps: Vec<InstalledApp> = entries
        .iter()
        .map(|e| {
            let owner = owners.get(e.path.to_string_lossy().as_ref()).cloned();
            let (source, package) = match owner {
                Some(pkg) if foreign.contains(&pkg) => (InstallSource::Aur, Some(pkg)),
                Some(pkg) => (InstallSource::Pacman, Some(pkg)),
                None => (classify_non_pacman(e), None),
            };
            let (icon_support, note) = rating(source);
            InstalledApp {
                id: e.id.clone(),
                name: e.name.clone(),
                desktop_path: e.path.to_string_lossy().into_owned(),
                source,
                package,
                icon_support,
                note: note.to_string(),
            }
        })
        .collect();
    apps.sort_by_key(|a| a.name.to_lowercase());
    apps
}
