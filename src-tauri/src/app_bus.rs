//! `org.prism.App` on the session bus. Two jobs:
//!
//! 1. **Single instance.** Launching Prism while it is already running (from
//!    the launcher, a second click, autostart racing a manual start) must not
//!    start a second copy with a second tray icon. A new process first asks
//!    the owner of this name to `Activate` (show the main window) and exits.
//! 2. **Popover placement.** The KWin script that positions the tray popover
//!    asks `PopoverRect` for the rectangle to use at the moment the window
//!    appears, so opening it needs no per-click KWin config writes/reloads.

use crate::popover;
use once_cell::sync::Lazy;
use std::sync::Mutex;
use tauri::AppHandle;
use zbus::blocking::Connection;

pub const NAME: &str = "org.prism.App";
pub const PATH: &str = "/app";

static CONN: Lazy<Mutex<Option<Connection>>> = Lazy::new(|| Mutex::new(None));

pub struct AppIface {
    app: AppHandle,
}

#[zbus::interface(name = "org.prism.App")]
impl AppIface {
    /// "x,y,w,h" for the popover window, in logical screen pixels.
    fn popover_rect(&self) -> String {
        popover::desired_rect()
    }

    /// Returns once the popover page has painted (or after a 2 s timeout);
    /// the placement script reveals the window then.
    fn popover_ready(&self) {
        popover::wait_ready();
    }

    /// Show/focus the main window, optionally at `route` (empty = stay).
    fn activate(&self, route: String) {
        let route = if route.is_empty() { None } else { Some(route) };
        popover::open_main(&self.app, route);
    }
}

/// Claim the name and serve the interface. Returns false if another Prism
/// already owns it (the caller was supposed to have exited earlier).
pub fn start(app: AppHandle) -> bool {
    let built = zbus::blocking::connection::Builder::session()
        .and_then(|b| b.name(NAME))
        .and_then(|b| b.serve_at(PATH, AppIface { app }))
        .and_then(|b| b.build());
    match built {
        Ok(c) => {
            *CONN.lock().unwrap() = Some(c);
            true
        }
        Err(e) => {
            eprintln!("[app_bus] could not claim {NAME}: {e}");
            false
        }
    }
}

/// If another Prism is running, ask it to show its window and return true.
/// Called before anything else starts, so a second launch exits quickly.
pub fn activate_existing(route: Option<&str>) -> bool {
    let Ok(conn) = Connection::session() else { return false };
    let Ok(proxy) = zbus::blocking::fdo::DBusProxy::new(&conn) else { return false };
    let Ok(name) = zbus::names::BusName::try_from(NAME) else { return false };
    if !proxy.name_has_owner(name).unwrap_or(false) {
        return false;
    }
    conn.call_method(Some(NAME), PATH, Some(NAME), "Activate", &(route.unwrap_or(""),)).is_ok()
}
