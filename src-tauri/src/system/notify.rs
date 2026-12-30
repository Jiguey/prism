//! Desktop notifications via `org.freedesktop.Notifications`.

use zbus::blocking::Proxy;

#[derive(Clone, Copy)]
pub enum Urgency {
    Low = 0,
    Normal = 1,
    Critical = 2,
}

pub fn send(summary: &str, body: &str, icon: &str, urgency: Urgency) -> Result<u32, String> {
    let conn = super::dbus::session().ok_or("no session bus")?;
    let proxy = Proxy::new(
        &conn,
        "org.freedesktop.Notifications",
        "/org/freedesktop/Notifications",
        "org.freedesktop.Notifications",
    )
    .map_err(|e| e.to_string())?;
    let mut hints = std::collections::HashMap::new();
    hints.insert("urgency", zbus::zvariant::Value::U8(urgency as u8));
    let actions: Vec<&str> = vec![];
    let id: u32 = proxy
        .call("Notify", &("Prism", 0u32, icon, summary, body, actions, hints, -1i32))
        .map_err(|e| e.to_string())?;
    Ok(id)
}
