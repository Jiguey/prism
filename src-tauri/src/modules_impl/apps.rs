//! Apps: a small catalog of third-party apps that Prism installs through
//! pacman (or the user's AUR helper) but that stay maintained by their own
//! developers. Prism never builds or bundles them; it only shows whether the
//! package is present and runs the install/remove command in a visible
//! terminal (same reasoning as Updates: pacman asks questions and `sudo`
//! needs a password prompt the user can see).
//!
//! Hermes-KMS is a kernel driver the user builds from a local PKGBUILD, so it
//! is guarded: Prism refuses to install over an existing install and never
//! offers to remove it.

use crate::modules::{which, Category, Module, ModuleManifest, Permission, Requirement};
use crate::modules_impl::updates::open_in_terminal;
use crate::system::pkg;
use serde::Serialize;
use std::process::{Command, Stdio};

pub static MANIFEST: ModuleManifest = ModuleManifest {
    id: "apps",
    name: "App installer",
    description: "Install and launch Hermes-KMS, LocalSend, Spectacle, Curtail and HandBrake through pacman, kept up to date by their own developers.",
    category: Category::Maintenance,
    version: "0.1.0",
    background: false,
    requires: &[Requirement::Binary("pacman")],
    permissions: &[
        Permission::Network("downloading packages from the pacman repos / AUR"),
        Permission::Privileged("pacman -S / -Rns (in a terminal, via sudo)"),
    ],
    touches: &[],
    popover: None,
    route: "apps",
};

#[derive(Default)]
pub struct Apps;

impl Module for Apps {
    fn manifest(&self) -> &'static ModuleManifest {
        &MANIFEST
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Source {
    /// Official repos: `sudo pacman -S`.
    Repo,
    /// AUR: needs an AUR helper (paru/yay/...).
    Aur,
    /// Built from a local PKGBUILD checkout (`makepkg -si`), relative to $HOME.
    Local(&'static str),
}

struct Entry {
    id: &'static str,
    name: &'static str,
    description: &'static str,
    package: &'static str,
    source: Source,
    url: &'static str,
    /// Executable to start from the UI; `None` for non-launchable (drivers).
    launch: Option<&'static str>,
    /// Allow Prism to remove it (`pacman -Rns`).
    removable: bool,
}

const CATALOG: &[Entry] = &[
    Entry {
        id: "hermes-kms",
        name: "Hermes-KMS",
        description: "Zero-copy virtual display DRM/KMS driver (DKMS) used by Hermes streaming.",
        package: "hermes-kms-dkms-git",
        source: Source::Local("Hermes-KMS"),
        url: "https://github.com/MrOz59/Hermes-KMS",
        launch: None,
        removable: false,
    },
    Entry {
        id: "localsend",
        name: "LocalSend",
        description: "Share files with nearby devices over your local network, no internet needed.",
        package: "localsend-bin",
        source: Source::Aur,
        url: "https://localsend.org",
        launch: Some("localsend_app"),
        removable: true,
    },
    Entry {
        id: "spectacle",
        name: "Spectacle",
        description: "KDE screenshot and screen recording tool.",
        package: "spectacle",
        source: Source::Repo,
        url: "https://apps.kde.org/spectacle/",
        launch: Some("spectacle"),
        removable: true,
    },
    Entry {
        id: "curtail",
        name: "Curtail",
        description: "Image compressor for PNG, JPEG, WebP and SVG, lossless or lossy.",
        package: "curtail",
        source: Source::Repo,
        url: "https://github.com/Huluti/Curtail",
        launch: Some("curtail"),
        removable: true,
    },
    Entry {
        id: "handbrake",
        name: "HandBrake",
        description: "Multithreaded video transcoder.",
        package: "handbrake",
        source: Source::Repo,
        url: "https://handbrake.fr",
        launch: Some("ghb"),
        removable: true,
    },
];

#[derive(Debug, Clone, Serialize)]
pub struct AppRow {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub package: &'static str,
    /// "repo" | "aur" | "local"
    pub source: &'static str,
    pub url: &'static str,
    pub installed: bool,
    pub version: Option<String>,
    pub launchable: bool,
    pub removable: bool,
    /// Why Install is unavailable (e.g. no AUR helper); `None` = can install.
    pub blocked: Option<String>,
}

fn entry(id: &str) -> Result<&'static Entry, String> {
    CATALOG.iter().find(|e| e.id == id).ok_or_else(|| format!("unknown app `{id}`"))
}

/// Installed version of `pkg` from the local pacman DB, if present.
fn installed_version(pkg: &str) -> Option<String> {
    let out = Command::new("pacman").args(["-Q", pkg]).stderr(Stdio::null()).output().ok()?;
    if !out.status.success() {
        return None;
    }
    String::from_utf8_lossy(&out.stdout).split_whitespace().nth(1).map(str::to_string)
}

fn local_dir(rel: &str) -> std::path::PathBuf {
    std::env::var_os("HOME").map(std::path::PathBuf::from).unwrap_or_default().join(rel)
}

fn blocked_reason(e: &Entry) -> Option<String> {
    match e.source {
        Source::Repo => None,
        Source::Aur => pkg::aur_helper().is_none().then(|| "needs an AUR helper (paru or yay)".to_string()),
        Source::Local(rel) => (!local_dir(rel).join("PKGBUILD").is_file())
            .then(|| format!("no PKGBUILD at ~/{rel}")),
    }
}

fn row(e: &Entry) -> AppRow {
    let version = installed_version(e.package);
    AppRow {
        id: e.id,
        name: e.name,
        description: e.description,
        package: e.package,
        source: match e.source {
            Source::Repo => "repo",
            Source::Aur => "aur",
            Source::Local(_) => "local",
        },
        url: e.url,
        installed: version.is_some(),
        version,
        launchable: e.launch.is_some_and(which),
        removable: e.removable,
        blocked: blocked_reason(e),
    }
}

fn install_command(e: &Entry) -> Result<String, String> {
    let cmd = match e.source {
        Source::Repo => format!("sudo pacman -S --needed {}", e.package),
        Source::Aur => {
            let h = pkg::aur_helper().ok_or("no AUR helper (paru/yay/...) found")?;
            format!("{h} -S --needed {}", e.package)
        }
        Source::Local(rel) => {
            let dir = local_dir(rel);
            if !dir.join("PKGBUILD").is_file() {
                return Err(format!("no PKGBUILD at {}", dir.display()));
            }
            // Single-quoted path: $HOME paths with spaces stay one argument.
            format!("cd '{}' && makepkg -si", dir.to_string_lossy().replace('\'', "'\\''"))
        }
    };
    Ok(format!("{cmd}; echo; read -p 'Press Enter to close'"))
}

#[tauri::command(async)]
pub fn apps_list() -> Vec<AppRow> {
    CATALOG.iter().map(row).collect()
}

/// Open a terminal that installs the app's package. Refuses if it is already
/// installed so a working install (notably the Hermes-KMS driver) is never
/// rebuilt or replaced from here.
#[tauri::command]
pub fn apps_install(id: String) -> Result<(), String> {
    let e = entry(&id)?;
    if installed_version(e.package).is_some() {
        return Err(format!("{} is already installed", e.name));
    }
    open_in_terminal(&install_command(e)?)
}

/// Open a terminal that removes the package (and its unneeded dependencies).
#[tauri::command]
pub fn apps_remove(id: String) -> Result<(), String> {
    let e = entry(&id)?;
    if !e.removable {
        return Err(format!("{} can't be removed from Prism", e.name));
    }
    if installed_version(e.package).is_none() {
        return Err(format!("{} is not installed", e.name));
    }
    open_in_terminal(&format!("sudo pacman -Rns {}; echo; read -p 'Press Enter to close'", e.package))
}

#[tauri::command]
pub fn apps_launch(id: String) -> Result<(), String> {
    let e = entry(&id)?;
    let bin = e.launch.filter(|b| which(b)).ok_or_else(|| format!("{} can't be launched", e.name))?;
    let mut child = Command::new(bin)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|err| format!("{bin}: {err}"))?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_ids_unique_and_hermes_guarded() {
        for (i, a) in CATALOG.iter().enumerate() {
            assert!(CATALOG[i + 1..].iter().all(|b| b.id != a.id));
        }
        assert!(!entry("hermes-kms").unwrap().removable);
        assert!(entry("nope").is_err());
    }
}
