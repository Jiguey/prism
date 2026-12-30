//! Desktop environment / session / Plasma version detection (spec §27).

use serde::Serialize;
use std::env;
use std::process::Command;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PlasmaVersion {
    pub major: u8,
    pub minor: u8,
    pub patch: u8,
}

impl PlasmaVersion {
    pub fn new(major: u8, minor: u8, patch: u8) -> Self {
        Self { major, minor, patch }
    }

    /// Parses output like "plasmashell 6.2.4" or a bare "6.2.4".
    pub fn parse(raw: &str) -> Option<Self> {
        let version_str = raw.split_whitespace().last()?;
        let mut parts = version_str.split('.');
        let major = parts.next()?.parse().ok()?;
        let minor = parts.next().unwrap_or("0").parse().ok()?;
        let patch = parts.next().unwrap_or("0").parse().ok()?;
        Some(Self { major, minor, patch })
    }

    pub fn as_string(&self) -> String {
        format!("{}.{}.{}", self.major, self.minor, self.patch)
    }

    pub fn at_least(&self, other: &PlasmaVersion) -> bool {
        (self.major, self.minor, self.patch) >= (other.major, other.minor, other.patch)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SessionType {
    Wayland,
    X11,
    Unknown,
}

#[derive(Debug, Clone, Serialize)]
pub struct DesktopInfo {
    pub desktop_environment: Option<String>,
    pub is_plasma: bool,
    pub plasma_version: Option<PlasmaVersion>,
    pub window_manager: Option<String>,
    pub session_type: SessionType,
    pub kwin_available: bool,
}

pub fn detect_session_type() -> SessionType {
    match env::var("XDG_SESSION_TYPE").ok().as_deref() {
        Some("wayland") => SessionType::Wayland,
        Some("x11") => SessionType::X11,
        _ => {
            if env::var("WAYLAND_DISPLAY").is_ok() {
                SessionType::Wayland
            } else if env::var("DISPLAY").is_ok() {
                SessionType::X11
            } else {
                SessionType::Unknown
            }
        }
    }
}

pub fn detect_desktop_environment() -> Option<String> {
    env::var("XDG_CURRENT_DESKTOP")
        .ok()
        .or_else(|| env::var("DESKTOP_SESSION").ok())
}

pub fn detect_plasma_version() -> Option<PlasmaVersion> {
    let output = Command::new("plasmashell").arg("--version").output().ok()?;
    if !output.status.success() {
        return None;
    }
    let raw = String::from_utf8_lossy(&output.stdout);
    PlasmaVersion::parse(raw.trim())
}

fn command_exists(bin: &str) -> bool {
    Command::new("which")
        .arg(bin)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

pub fn detect_kwin_available() -> bool {
    command_exists("kwin_wayland") || command_exists("kwin_x11")
}

/// Works around GTK3 drawing its own generic fallback title bar under KDE
/// Plasma Wayland sessions instead of matching KWin's native Breeze
/// decoration. GTK's Wayland backend does not request server-side
/// decoration for arbitrary GTK3 apps (Tauri's window included), so it
/// falls back to a plain client-side title bar that looks nothing like the
/// rest of the desktop — this violates the "native-feeling" premise in
/// spec §1. Forcing the GDK backend to X11 makes the window an XWayland
/// client instead, which KWin decorates identically to every other native
/// app (confirmed visually: dark Breeze SSD vs. a generic tan CSD bar).
///
/// Must run before GTK initializes, i.e. from `main()` before
/// `prism_lib::run()` is called — GDK reads `GDK_BACKEND` once at startup.
/// Only forces the override on KDE + Wayland; X11 sessions and non-KDE
/// desktops already get correctly native-looking decorations, and an
/// explicit user-set `GDK_BACKEND` is always respected.
pub fn ensure_native_window_decorations() {
    let is_kde = detect_desktop_environment()
        .map(|d| d.to_lowercase().contains("kde"))
        .unwrap_or(false);
    let is_wayland = detect_session_type() == SessionType::Wayland;

    if is_kde && is_wayland && env::var("GDK_BACKEND").is_err() {
        // SAFETY: called at the very start of main(), before any other
        // threads exist and before GTK/tao touch the environment.
        unsafe {
            env::set_var("GDK_BACKEND", "x11");
        }
    }
}

/// Runs all detection probes once. Cheap enough to call at startup;
/// callers that need it repeatedly should cache the result themselves.
pub fn detect() -> DesktopInfo {
    let desktop_environment = detect_desktop_environment();
    let is_plasma = desktop_environment
        .as_deref()
        .map(|d| d.to_lowercase().contains("kde"))
        .unwrap_or(false);
    let plasma_version = if is_plasma { detect_plasma_version() } else { None };
    let session_type = detect_session_type();
    let window_manager = if is_plasma { Some("KWin".to_string()) } else { None };
    let kwin_available = is_plasma && detect_kwin_available();

    DesktopInfo {
        desktop_environment,
        is_plasma,
        plasma_version,
        window_manager,
        session_type,
        kwin_available,
    }
}
