//! pacman / AUR / Flatpak queries shared by Applications, Uninstaller,
//! Cleaner and Updates. Read-only here; anything that changes the system
//! goes through `run_privileged` from the calling module.

use serde::Serialize;
use std::collections::HashSet;

use super::run;

#[derive(Debug, Clone, Serialize)]
pub struct Package {
    pub name: String,
    pub version: String,
}

/// `pacman -Q`: every installed package.
pub fn installed() -> Result<Vec<Package>, String> {
    Ok(run("pacman", &["-Q"])?
        .lines()
        .filter_map(|l| {
            let (n, v) = l.split_once(' ')?;
            Some(Package { name: n.into(), version: v.into() })
        })
        .collect())
}

/// `pacman -Qqm`: packages in no sync repo (AUR / local builds).
pub fn foreign() -> HashSet<String> {
    run("pacman", &["-Qqm"]).map(|s| s.lines().map(String::from).collect()).unwrap_or_default()
}

/// `pacman -Qqdt`: orphans (installed as deps, no longer required).
pub fn orphans() -> Vec<String> {
    run("pacman", &["-Qqdt"]).map(|s| s.lines().map(String::from).collect()).unwrap_or_default()
}

/// `pacman -Ql <pkg>`: files owned by a package.
pub fn files_of(pkg: &str) -> Vec<String> {
    run("pacman", &["-Qlq", pkg]).map(|s| s.lines().map(String::from).collect()).unwrap_or_default()
}

/// `pacman -Qi <pkg>` as key → value pairs.
pub fn info(pkg: &str) -> Vec<(String, String)> {
    run("pacman", &["-Qi", pkg])
        .map(|s| {
            s.lines()
                .filter_map(|l| l.split_once(" : "))
                .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
                .collect()
        })
        .unwrap_or_default()
}

/// `pacman -Ss <term>`: search the sync repos. Returns (name, version, description).
pub fn search_repos(term: &str) -> Vec<(String, String, String)> {
    let Ok(out) = run("pacman", &["-Ss", term]) else { return vec![] };
    let lines: Vec<&str> = out.lines().collect();
    let mut res = Vec::new();
    let mut i = 0;
    while i + 1 < lines.len() {
        let head = lines[i];
        let desc = lines[i + 1].trim();
        if let Some((repo_name, rest)) = head.split_once(' ') {
            let name = repo_name.split('/').nth(1).unwrap_or(repo_name);
            let version = rest.split_whitespace().next().unwrap_or("");
            res.push((name.to_string(), version.to_string(), desc.to_string()));
        }
        i += 2;
    }
    res
}

/// Pacman updates available, from the sync DB as last refreshed
/// (`pacman -Qu`, no network). Returns (name, old, new).
pub fn pacman_updates() -> Vec<(String, String, String)> {
    run("pacman", &["-Qu"])
        .map(|s| {
            s.lines()
                .filter_map(|l| {
                    let mut it = l.split_whitespace();
                    let name = it.next()?;
                    let old = it.next()?;
                    it.next()?; // "->"
                    let new = it.next()?;
                    Some((name.into(), old.into(), new.into()))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Detected AUR helper on PATH, if any.
pub fn aur_helper() -> Option<&'static str> {
    ["paru", "yay", "pikaur", "trizen"].into_iter().find(|h| crate::modules::which(h))
}

/// Flatpak updates (`flatpak remote-ls --updates`), if flatpak exists.
pub fn flatpak_updates() -> Vec<(String, String)> {
    if !crate::modules::which("flatpak") { return vec![]; }
    run("flatpak", &["remote-ls", "--updates", "--columns=application,version"])
        .map(|s| {
            s.lines()
                .filter_map(|l| {
                    let mut it = l.split('\t');
                    Some((it.next()?.trim().into(), it.next().unwrap_or("").trim().into()))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Installed Flatpak apps: (application id, name, version).
pub fn flatpak_installed() -> Vec<(String, String, String)> {
    if !crate::modules::which("flatpak") { return vec![]; }
    run("flatpak", &["list", "--app", "--columns=application,name,version"])
        .map(|s| {
            s.lines()
                .filter_map(|l| {
                    let mut it = l.split('\t');
                    Some((it.next()?.trim().into(), it.next().unwrap_or("").trim().into(), it.next().unwrap_or("").trim().into()))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Pacman cache size in bytes (`/var/cache/pacman/pkg`).
pub fn cache_size() -> u64 {
    dir_size(std::path::Path::new("/var/cache/pacman/pkg"))
}

pub fn dir_size(p: &std::path::Path) -> u64 {
    let Ok(rd) = std::fs::read_dir(p) else { return 0 };
    rd.flatten()
        .map(|e| {
            let md = match e.metadata() { Ok(m) => m, Err(_) => return 0 };
            if md.is_dir() { dir_size(&e.path()) } else { md.len() }
        })
        .sum()
}
