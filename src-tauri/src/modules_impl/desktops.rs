//! Desktops: switch, add, rename and remove KWin virtual desktops from one
//! button in the tray popover, however many desktops exist.
//!
//! KWin exposes everything on the session bus at
//! `org.kde.KWin /VirtualDesktopManager org.kde.KWin.VirtualDesktopManager`
//! (verified live on Plasma 6 Wayland):
//!
//! * property `desktops` `a(uss)` — position, id, name;
//! * property `current` `s` — the id of the active desktop (read/write: setting
//!   it is how a desktop is switched to);
//! * methods `createDesktop(us)`, `removeDesktop(s)`, `setDesktopName(ss)`.
//!
//! `busctl` is used rather than a D-Bus crate for the same reason the tray
//! code uses it: no introspection needed and the JSON output is trivial to
//! parse. Every argument is passed as its own argv element, so a desktop
//! name typed by the user can never be interpreted by a shell.

use crate::modules::{Category, Module, ModuleManifest, Permission, PopoverWidget, Requirement};
use crate::system::run;
use serde::Serialize;
use serde_json::{json, Value};

const DEST: &str = "org.kde.KWin";
const PATH: &str = "/VirtualDesktopManager";
const IFACE: &str = "org.kde.KWin.VirtualDesktopManager";

/// KWin refuses to create more than this many virtual desktops.
const MAX_DESKTOPS: usize = 20;

pub static MANIFEST: ModuleManifest = ModuleManifest {
    id: "desktops",
    name: "Desktops",
    description: "Switch, add and remove virtual desktops from one tray button, however many you have.",
    category: Category::Windows,
    version: "0.1.0",
    background: false,
    requires: &[Requirement::Binary("busctl"), Requirement::DBus("org.kde.KWin")],
    permissions: &[Permission::SessionDBus("org.kde.KWin")],
    touches: &[],
    popover: Some(PopoverWidget { tab: Category::Windows, component: "desktops" }),
    route: "desktops",
};

#[derive(Default)]
pub struct Desktops;

impl Module for Desktops {
    fn manifest(&self) -> &'static ModuleManifest {
        &MANIFEST
    }

    fn popover_state(&self) -> Value {
        match snapshot() {
            Ok(s) => json!(s),
            Err(e) => json!({ "error": e }),
        }
    }
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Desktop {
    pub id: String,
    pub name: String,
    pub position: u32,
    pub current: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Snapshot {
    pub desktops: Vec<Desktop>,
    pub max: usize,
}

fn get_property(name: &str) -> Result<Value, String> {
    let out = run("busctl", &["--user", "--json=short", "get-property", DEST, PATH, IFACE, name])?;
    let v: Value = serde_json::from_str(out.trim()).map_err(|e| format!("KWin {name}: {e}"))?;
    v.get("data").cloned().ok_or_else(|| format!("KWin {name}: no data"))
}

/// Parse the `desktops` property (`a(uss)`) into rows, marking `current`.
/// Split out so the parsing is testable without a KWin.
fn parse(desktops: &Value, current: &str) -> Result<Vec<Desktop>, String> {
    let rows = desktops.as_array().ok_or("KWin desktops: not an array")?;
    let mut out = Vec::with_capacity(rows.len());
    for r in rows {
        let r = r.as_array().ok_or("KWin desktops: bad row")?;
        let position = r.first().and_then(Value::as_u64).ok_or("KWin desktops: bad position")? as u32;
        let id = r.get(1).and_then(Value::as_str).ok_or("KWin desktops: bad id")?.to_string();
        let name = r.get(2).and_then(Value::as_str).ok_or("KWin desktops: bad name")?.to_string();
        out.push(Desktop { current: id == current, id, name, position });
    }
    out.sort_by_key(|d| d.position);
    Ok(out)
}

pub fn snapshot() -> Result<Snapshot, String> {
    let desktops = get_property("desktops")?;
    let current = get_property("current")?;
    let current = current.as_str().unwrap_or_default();
    Ok(Snapshot { desktops: parse(&desktops, current)?, max: MAX_DESKTOPS })
}

/// KWin desktop ids are UUIDs. Refuse anything else before it reaches busctl,
/// so a malformed id from the UI produces a clear error instead of a D-Bus one.
fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_hexdigit() || c == '-')
}

fn clean_name(name: &str) -> String {
    name.trim().chars().filter(|c| !c.is_control()).take(40).collect()
}

// ── Tauri commands ──────────────────────────────────────────────────────

#[tauri::command]
pub fn desktops_snapshot() -> Result<Snapshot, String> {
    snapshot()
}

/// Switch to a desktop by id.
#[tauri::command]
pub fn desktops_switch(id: String) -> Result<(), String> {
    if !valid_id(&id) {
        return Err("Not a desktop id".into());
    }
    run("busctl", &["--user", "set-property", DEST, PATH, IFACE, "current", "s", &id])?;
    Ok(())
}

/// Add a desktop at the end and switch to it. An empty name gets "Desktop N".
#[tauri::command]
pub fn desktops_create(name: String) -> Result<Snapshot, String> {
    let before = snapshot()?;
    if before.desktops.len() >= MAX_DESKTOPS {
        return Err(format!("KWin allows at most {MAX_DESKTOPS} desktops"));
    }
    let position = before.desktops.len() as u32;
    let name = clean_name(&name);
    let name = if name.is_empty() { format!("Desktop {}", position + 1) } else { name };
    run("busctl", &["--user", "call", DEST, PATH, IFACE, "createDesktop", "us", &position.to_string(), &name])?;
    let after = snapshot()?;
    // The new desktop is the one that was not there before; go to it.
    if let Some(new) = after.desktops.iter().find(|d| !before.desktops.iter().any(|b| b.id == d.id)) {
        let _ = desktops_switch(new.id.clone());
    }
    snapshot()
}

#[tauri::command]
pub fn desktops_rename(id: String, name: String) -> Result<(), String> {
    if !valid_id(&id) {
        return Err("Not a desktop id".into());
    }
    let name = clean_name(&name);
    if name.is_empty() {
        return Err("A desktop needs a name".into());
    }
    run("busctl", &["--user", "call", DEST, PATH, IFACE, "setDesktopName", "ss", &id, &name])?;
    Ok(())
}

/// Remove a desktop. Its windows move to a neighbour (KWin's behaviour). The
/// last desktop can never be removed.
#[tauri::command]
pub fn desktops_remove(id: String) -> Result<Snapshot, String> {
    if !valid_id(&id) {
        return Err("Not a desktop id".into());
    }
    if snapshot()?.desktops.len() <= 1 {
        return Err("The last desktop can't be removed".into());
    }
    run("busctl", &["--user", "call", DEST, PATH, IFACE, "removeDesktop", "s", &id])?;
    snapshot()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_what_kwin_returns() {
        let v = json!([[0, "9a4df9cf-3e5a-4f73-991e-f0ca8e547017", "Desktop 1"], [1, "11111111-2222-3333-4444-555555555555", "Work"]]);
        let rows = parse(&v, "11111111-2222-3333-4444-555555555555").unwrap();
        assert_eq!(rows.len(), 2);
        assert!(!rows[0].current);
        assert!(rows[1].current);
        assert_eq!(rows[1].name, "Work");
    }

    #[test]
    fn rows_come_back_in_position_order() {
        let v = json!([[1, "b", "Two"], [0, "a", "One"]]);
        let rows = parse(&v, "a").unwrap();
        assert_eq!(rows[0].name, "One");
    }

    #[test]
    fn malformed_data_is_an_error_not_a_panic() {
        assert!(parse(&json!("nope"), "").is_err());
        assert!(parse(&json!([[0, 5, "x"]]), "").is_err());
    }

    #[test]
    fn ids_must_look_like_uuids() {
        assert!(valid_id("9a4df9cf-3e5a-4f73-991e-f0ca8e547017"));
        assert!(!valid_id(""));
        assert!(!valid_id("x; rm -rf /"));
    }

    #[test]
    fn names_are_trimmed_and_capped() {
        assert_eq!(clean_name("  Work\n"), "Work");
        assert_eq!(clean_name(&"a".repeat(100)).chars().count(), 40);
    }
}
