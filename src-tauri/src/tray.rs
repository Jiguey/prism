//! Prism's own tray icon: a StatusNotifierItem served over the session bus
//! (spec §4.1). Tauri's Linux tray only exposes a menu and never delivers
//! click events, so Prism registers its own SNI with `ItemIsMenu=false`,
//! which makes Plasma call `Activate(x, y)` on left-click — that is what
//! opens the popover. Verified live: registration and click delivery.
//!
//! The icon is either a theme icon name (user-selectable on the Tray page)
//! or, when the Monitor settings ask for usage bars in the tray, a small
//! ARGB pixmap re-rendered on every sample (`set_pixmap`). Per the SNI
//! spec hosts prefer `IconName` when it is non-empty, so pixmap mode clears
//! the name and signals `NewIcon`.

use crate::kde::config;
use crate::popover;
use once_cell::sync::Lazy;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;
use tauri::AppHandle;
use zbus::blocking::Connection;
use zbus::zvariant::OwnedObjectPath;

const PATH: &str = "/StatusNotifierItem";
const WATCHER: &str = "org.kde.StatusNotifierWatcher";
pub const DEFAULT_ICON: &str = "preferences-desktop-theme";
/// SNI `Id` — what Plasma's system tray config refers to in shownItems=.
pub const SNI_ID: &str = "prism";

/// `(width, height, ARGB32 big-endian bytes)` — the SNI `IconPixmap` shape.
pub type Pixmap = (i32, i32, Vec<u8>);

struct IconState {
    name: String,
    pixmap: Option<Pixmap>,
}

static ICON: Lazy<Mutex<IconState>> = Lazy::new(|| {
    let name = crate::modules::state::load().popover.tray_icon.unwrap_or_else(|| DEFAULT_ICON.into());
    Mutex::new(IconState { name, pixmap: None })
});
static CONN: Lazy<Mutex<Option<Connection>>> = Lazy::new(|| Mutex::new(None));

pub struct Item {
    app: AppHandle,
}

#[zbus::interface(name = "org.kde.StatusNotifierItem")]
impl Item {
    #[zbus(property)]
    fn category(&self) -> &str {
        "ApplicationStatus"
    }
    #[zbus(property)]
    fn id(&self) -> &str {
        SNI_ID
    }
    #[zbus(property)]
    fn title(&self) -> &str {
        "Prism"
    }
    #[zbus(property)]
    fn status(&self) -> &str {
        "Active"
    }
    #[zbus(property)]
    fn window_id(&self) -> i32 {
        0
    }
    #[zbus(property)]
    fn icon_name(&self) -> String {
        let st = ICON.lock().unwrap();
        if st.pixmap.is_some() { String::new() } else { st.name.clone() }
    }
    #[zbus(property)]
    fn icon_pixmap(&self) -> Vec<Pixmap> {
        ICON.lock().unwrap().pixmap.clone().into_iter().collect()
    }
    #[zbus(property)]
    fn icon_theme_path(&self) -> &str {
        ""
    }
    #[zbus(property)]
    fn overlay_icon_name(&self) -> &str {
        ""
    }
    #[zbus(property)]
    fn attention_icon_name(&self) -> &str {
        ""
    }
    #[zbus(property)]
    fn item_is_menu(&self) -> bool {
        false
    }
    #[zbus(property)]
    fn menu(&self) -> OwnedObjectPath {
        OwnedObjectPath::try_from("/NO_DBUSMENU").unwrap()
    }
    #[zbus(property)]
    fn tool_tip(&self) -> (String, Vec<Pixmap>, String, String) {
        (
            ICON.lock().unwrap().name.clone(),
            vec![],
            "Prism".into(),
            "Click for quick controls · right-click for menu".into(),
        )
    }

    fn activate(&self, x: i32, y: i32) {
        popover::toggle(&self.app, x, y, false);
    }

    fn secondary_activate(&self, _x: i32, _y: i32) {
        popover::open_main(&self.app, None);
    }

    fn context_menu(&self, x: i32, y: i32) {
        popover::toggle(&self.app, x, y, true);
    }

    fn scroll(&self, _delta: i32, _orientation: &str) {}

    #[zbus(signal)]
    async fn new_status(ctxt: &zbus::object_server::SignalEmitter<'_>, status: &str) -> zbus::Result<()>;
    #[zbus(signal)]
    async fn new_icon(ctxt: &zbus::object_server::SignalEmitter<'_>) -> zbus::Result<()>;
    #[zbus(signal)]
    async fn new_tool_tip(ctxt: &zbus::object_server::SignalEmitter<'_>) -> zbus::Result<()>;
}

fn signal_new_icon() {
    let conn = CONN.lock().unwrap().clone();
    let Some(conn) = conn else { return };
    let server = conn.object_server();
    if let Ok(iface) = server.interface::<_, Item>(PATH) {
        let emitter = iface.signal_emitter().clone();
        let _ = zbus::block_on(Item::new_icon(&emitter));
        let _ = zbus::block_on(Item::new_tool_tip(&emitter));
    }
}

/// Switch the tray to a theme icon name (persisted by the caller).
pub fn set_icon_name(name: &str) {
    {
        let mut st = ICON.lock().unwrap();
        st.name = if name.trim().is_empty() { DEFAULT_ICON.into() } else { name.into() };
    }
    signal_new_icon();
}

/// Switch the tray to a rendered pixmap (`None` returns to the icon name).
/// Cheap when nothing changed.
pub fn set_pixmap(p: Option<Pixmap>) {
    {
        let mut st = ICON.lock().unwrap();
        if st.pixmap == p {
            return;
        }
        st.pixmap = p;
    }
    signal_new_icon();
}

pub fn current_icon_name() -> String {
    ICON.lock().unwrap().name.clone()
}

fn register(conn: &Connection, name: &str) -> zbus::Result<()> {
    conn.call_method(
        Some(WATCHER),
        "/StatusNotifierWatcher",
        Some(WATCHER),
        "RegisterStatusNotifierItem",
        &(name,),
    )
    .map(|_| ())
}

fn watcher_owner(conn: &Connection) -> Option<String> {
    let proxy = zbus::blocking::fdo::DBusProxy::new(conn).ok()?;
    let name = zbus::names::BusName::try_from(WATCHER).ok()?;
    proxy.get_name_owner(name).ok().map(|o| o.to_string())
}

/// Start the tray item on its own thread. Returns a stop flag; the item is
/// unregistered automatically when the connection drops at exit.
pub fn start(app: AppHandle) -> Arc<AtomicBool> {
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    thread::Builder::new()
        .name("prism-tray".into())
        .spawn(move || {
            let name = format!("org.kde.StatusNotifierItem-{}-1", std::process::id());
            let conn = match zbus::blocking::connection::Builder::session()
                .and_then(|b| b.name(name.as_str()))
                .and_then(|b| b.serve_at(PATH, Item { app: app.clone() }))
                .and_then(|b| b.build())
            {
                Ok(c) => c,
                Err(e) => {
                    eprintln!("[tray] could not create StatusNotifierItem: {e}");
                    return;
                }
            };
            *CONN.lock().unwrap() = Some(conn.clone());
            let mut last_owner: Option<String> = None;
            // Register now and again whenever the watcher (kded) restarts,
            // which is what happens on a Plasma shell restart.
            while !flag.load(Ordering::Relaxed) {
                let owner = watcher_owner(&conn);
                if owner.is_some() && owner != last_owner {
                    match register(&conn, &name) {
                        Ok(()) => last_owner = owner,
                        Err(e) => eprintln!("[tray] register failed: {e}"),
                    }
                } else if owner.is_none() {
                    last_owner = None;
                }
                thread::sleep(Duration::from_secs(5));
            }
            *CONN.lock().unwrap() = None;
        })
        .expect("spawn tray thread");
    stop
}

// ── Plasma system tray visibility ───────────────────────────────────────

const APPLETS_RC: &str = "plasma-org.kde.plasma.desktop-appletsrc";

/// Containment ids whose plugin is the system tray, by parsing the applets
/// config directly (kreadconfig6 cannot enumerate groups).
fn systray_containments() -> Vec<String> {
    let Some(path) = dirs::config_dir().map(|d| d.join(APPLETS_RC)) else { return vec![] };
    let Ok(text) = std::fs::read_to_string(path) else { return vec![] };
    let mut out = Vec::new();
    let mut current: Option<String> = None;
    for line in text.lines() {
        let l = line.trim();
        if l.starts_with('[') {
            // "[Containments][12]" exactly (not deeper groups)
            let parts: Vec<&str> = l.trim_matches(|c| c == '[' || c == ']').split("][").collect();
            current = if parts.len() == 2 && parts[0] == "Containments" { Some(parts[1].to_string()) } else { None };
        } else if let (Some(id), Some(v)) = (&current, l.strip_prefix("plugin=")) {
            if v == "org.kde.plasma.private.systemtray" {
                out.push(id.clone());
            }
        }
    }
    out
}

/// Add Prism's SNI id to `shownItems=` of every system tray so the icon is
/// never tucked into the "hidden icons" overflow. Plasma only re-reads
/// this on a shell restart, which the caller must offer.
pub fn force_visible() -> Result<String, String> {
    let ids = systray_containments();
    if ids.is_empty() {
        return Err("no system tray containment found in the Plasma applets config".into());
    }
    for id in &ids {
        let groups = ["Containments", id.as_str(), "General"];
        let mut shown: Vec<String> = config::read_nested(APPLETS_RC, &groups, "shownItems")
            .unwrap_or_default()
            .split(',')
            .filter(|s| !s.is_empty())
            .map(String::from)
            .collect();
        if !shown.iter().any(|s| s == SNI_ID) {
            shown.push(SNI_ID.into());
            if !config::write_nested(APPLETS_RC, &groups, "shownItems", &shown.join(",")) {
                return Err("kwriteconfig6 failed".into());
            }
        }
        let hidden: Vec<String> = config::read_nested(APPLETS_RC, &groups, "hiddenItems")
            .unwrap_or_default()
            .split(',')
            .filter(|s| !s.is_empty() && *s != SNI_ID)
            .map(String::from)
            .collect();
        config::write_nested(APPLETS_RC, &groups, "hiddenItems", &hidden.join(","));
    }
    Ok(format!(
        "Marked Prism as always shown in {} system tray(s). Restart the desktop shell to apply.",
        ids.len()
    ))
}

#[tauri::command]
pub fn tray_force_visible() -> Result<String, String> {
    force_visible()
}

#[tauri::command]
pub fn tray_set_icon(name: String) -> Result<(), String> {
    let mut st = crate::modules::state::load();
    st.popover.tray_icon = Some(name.clone());
    crate::modules::state::save(&st)?;
    set_icon_name(&name);
    Ok(())
}

#[tauri::command]
pub fn tray_icon_name() -> String {
    current_icon_name()
}
