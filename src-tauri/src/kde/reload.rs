//! Reload mechanisms from the §24.2 reload matrix.
//! `plasmashell --replace` (`restart_plasma_shell()` below) is deliberately
//! separate from every other function in this file — per §24.2 rule 1,
//! anything requiring it is apply-only and must go through an explicit,
//! user-warned path (`/themes`'s "Restart desktop shell" button), never
//! triggered automatically from a live-preview code path the way
//! `trigger()`/`broadcast_icon_changed()` are.

use std::process::Command;

pub enum ReloadTarget {
    KWinReconfigure,
    KWinReloadConfig,
}

pub fn trigger(target: ReloadTarget) -> bool {
    let method = match target {
        ReloadTarget::KWinReconfigure => "org.kde.KWin.reconfigure",
        ReloadTarget::KWinReloadConfig => "org.kde.KWin.reloadConfig",
    };

    Command::new("qdbus6")
        .args(["org.kde.KWin", "/KWin", method])
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

/// Rebuilds KDE's system configuration cache (spec §17.3's documented
/// mechanism for `.desktop`/package changes) — needed after installing a
/// new KPackage-based asset (e.g. an Aurorae decoration theme) that wasn't
/// there when KWin/plasmashell last scanned for them. Degrades gracefully
/// (returns `false`, doesn't panic) if unavailable, per spec §17.3's
/// guidance for sandboxed/non-KDE sessions.
pub fn rebuild_desktop_cache() -> bool {
    Command::new("kbuildsycoca6")
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

/// Broadcasts the `org.kde.KIconLoader` `iconChanged` signal (spec §17.3's
/// "DBus: org.kde.KIconThemes reload signal", named more precisely here
/// after finding the real interface) — this is the piece `icons.md` had
/// flagged as "not sent... whether other already-running apps' already-
/// drawn icons refresh live without that signal is unconfirmed". It's now
/// confirmed both ways: without this signal, an already-running app (the
/// user's own KDE taskbar/launcher, live-tested 2026-08-20) keeps showing a
/// stale icon after Reset even though the underlying file/resolution is
/// already correct; sending this exact signal via `dbus-send` (no DBus
/// crate needed — same reasoning as `tray.rs` choosing `busctl` over
/// `zbus`) fixed it immediately, confirmed live by the user before this was
/// wired in as code. `KIconLoader::Desktop` is `0` — the group argument
/// existing receivers key off, though most just refresh unconditionally on
/// any group. Broadcast signals don't require owning the destination
/// path/interface, so no service registration is needed to send this.
/// Degrades gracefully if `dbus-send` is unavailable, same as
/// `rebuild_desktop_cache()`.
pub fn broadcast_icon_changed() -> bool {
    Command::new("dbus-send")
        .args([
            "--session",
            "--type=signal",
            "/KIconLoader",
            "org.kde.KIconLoader.iconChanged",
            "int32:0",
        ])
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

/// Restarts the Plasma shell (`plasmashell --replace`) — the only mechanism
/// confirmed to make already-running processes (the taskbar, panels) drop
/// their cached icon theme and re-read it, since `broadcast_icon_changed()`
/// only reaches processes that already listen for that signal group and a
/// theme *switch* (as opposed to a single overridden icon) empirically
/// doesn't (see `icons.md`'s "Confirmed NOT working: already-running
/// external apps" section — this is the fix for exactly that gap).
///
/// `--replace` tells the new instance to take over from and terminate
/// whatever `plasmashell` is currently running — spawned detached
/// (`spawn()`, not `status()`/`output()`) since the caller must not block
/// waiting on a process that's designed to keep running as the new shell.
/// No `sudo`/privilege escalation (spec §29) — `plasmashell` always runs as
/// the logged-in user.
pub fn restart_plasma_shell() -> bool {
    Command::new("plasmashell")
        .arg("--replace")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .is_ok()
}
