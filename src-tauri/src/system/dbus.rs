//! Tiny session-bus helpers on top of zbus's blocking API.

use zbus::blocking::Connection;

pub fn session() -> Option<Connection> {
    Connection::session().ok()
}

/// Whether `name` currently has an owner on the session bus.
pub fn name_has_owner(name: &str) -> bool {
    let Some(conn) = session() else { return false };
    let Ok(proxy) = zbus::blocking::fdo::DBusProxy::new(&conn) else { return false };
    let Ok(bus_name) = zbus::names::BusName::try_from(name) else { return false };
    proxy.name_has_owner(bus_name).unwrap_or(false)
}
