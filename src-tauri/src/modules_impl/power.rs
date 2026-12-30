//! Power: battery and charging state, power profile, peripheral batteries and
//! an estimate of power use for the tray popover's System tab.
//!
//! Sources (all read-only except the explicit profile setter):
//! * UPower on the **system** bus (`org.freedesktop.UPower`): daemon
//!   properties `OnBattery` / `LidIsClosed` / `LidIsPresent`, and per device
//!   (from `EnumerateDevices`) `Type`, `Model`, `Percentage`, `State`,
//!   `TimeToEmpty`, `TimeToFull`, `EnergyRate`, `Temperature`, `EnergyFull`,
//!   `EnergyFullDesign`, `PowerSupply`, `Online`, `IsPresent`.
//! * Power profiles, optional: `net.hadess.PowerProfiles` or
//!   `org.freedesktop.UPower.PowerProfiles` on the system bus. Only
//!   `power_set_profile` writes (`ActiveProfile` via Properties.Set).
//! * CPU package power from RAPL: `/sys/class/powercap/*rapl*/energy_uj`
//!   sampled across the interval. Usually root-only; unreadable → `None`.
//!
//! `Requirement::DBus` only checks the session bus, so the manifest requires
//! the `upower` binary instead.

use crate::modules::{Category, Module, ModuleCtx, ModuleManifest, Permission, PopoverWidget, Requirement};
use once_cell::sync::Lazy;
use serde::Serialize;
use serde_json::Value;
use std::collections::{HashMap, VecDeque};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use zbus::blocking::Connection;
use zbus::zvariant::{OwnedValue, Value as ZValue};

pub static MANIFEST: ModuleManifest = ModuleManifest {
    id: "power",
    name: "Power",
    description: "Battery and charging state, power profile, peripheral batteries and an estimate of power use.",
    category: Category::System,
    version: "0.1.0",
    background: true,
    requires: &[Requirement::Binary("upower")],
    permissions: &[
        Permission::SessionDBus("org.freedesktop.UPower (system bus, read-only)"),
        Permission::FilesRead("/sys/class/power_supply, /sys/class/powercap"),
    ],
    touches: &[],
    popover: Some(PopoverWidget { tab: Category::System, component: "power" }),
    route: "power",
};

const HISTORY_LEN: usize = 60;
const SAMPLE_EVERY: Duration = Duration::from_secs(5);
const UPOWER: &str = "org.freedesktop.UPower";
const UPOWER_PATH: &str = "/org/freedesktop/UPower";
const IF_UPOWER: &str = "org.freedesktop.UPower";
const IF_DEVICE: &str = "org.freedesktop.UPower.Device";
const POWERCAP: &str = "/sys/class/powercap";

/// (bus name, object path, interface) of the two known power-profile services.
const PROFILE_SERVICES: [(&str, &str, &str); 2] = [
    ("net.hadess.PowerProfiles", "/net/hadess/PowerProfiles", "net.hadess.PowerProfiles"),
    ("org.freedesktop.UPower.PowerProfiles", "/org/freedesktop/UPower/PowerProfiles", "org.freedesktop.UPower.PowerProfiles"),
];

// ── Snapshot ────────────────────────────────────────────────────────────

#[derive(Debug, Serialize, Clone, PartialEq)]
pub struct Battery {
    pub name: String,
    pub percent: f64,
    /// "charging" | "discharging" | "empty" | "full" | "pending-charge" | "pending-discharge" | "unknown"
    pub state: String,
    /// Ready-made line: "Charging · 38 min to full".
    pub status_text: String,
    pub time_to_empty_s: Option<u64>,
    pub time_to_full_s: Option<u64>,
    pub rate_w: Option<f64>,
    pub health_percent: Option<f64>,
    pub temperature_c: Option<f64>,
    pub vendor: String,
    pub model: String,
}

#[derive(Debug, Serialize, Clone, PartialEq)]
pub struct Peripheral {
    /// "Mouse", "Keyboard", "Headset", …
    pub kind: String,
    pub name: String,
    pub percent: f64,
    pub state: String,
}

#[derive(Debug, Serialize, Clone, PartialEq)]
pub struct Profiles {
    pub active: String,
    pub available: Vec<String>,
}

#[derive(Debug, Serialize, Clone, Default, PartialEq)]
pub struct History {
    /// Watts, oldest → newest, ≤ 60 entries.
    pub watts: Vec<f64>,
    /// Battery percentage, oldest → newest, ≤ 60 entries.
    pub percent: Vec<f64>,
}

#[derive(Debug, Serialize, Clone, PartialEq)]
pub struct Snapshot {
    pub has_battery: bool,
    pub on_battery: bool,
    pub lid_closed: Option<bool>,
    /// Any mains adapter online; `None` when UPower lists no line power.
    pub line_power: Option<bool>,
    pub batteries: Vec<Battery>,
    pub peripherals: Vec<Peripheral>,
    pub ups: Vec<Battery>,
    pub profiles: Option<Profiles>,
    pub cpu_power_w: Option<f64>,
    pub history: History,
}

#[derive(Default)]
struct Shared {
    latest: Mutex<Option<Snapshot>>,
    watts: Mutex<VecDeque<f64>>,
    percent: Mutex<VecDeque<f64>>,
}

static SHARED: Lazy<Shared> = Lazy::new(Shared::default);

struct Worker {
    stop: Arc<AtomicBool>,
    handle: JoinHandle<()>,
}

#[derive(Default)]
pub struct Power {
    worker: Mutex<Option<Worker>>,
}

// ── Pure helpers ────────────────────────────────────────────────────────

/// UPower `Type` enum → label. `None` for line power (1) and unknown (0).
pub fn device_kind(t: u32) -> Option<&'static str> {
    Some(match t {
        2 => "Battery",
        3 => "UPS",
        4 => "Monitor",
        5 => "Mouse",
        6 => "Keyboard",
        7 => "PDA",
        8 => "Phone",
        9 => "Media player",
        10 => "Tablet",
        11 => "Computer",
        12 => "Gaming input",
        13 => "Pen",
        14 => "Touchpad",
        17 => "Headset",
        18 => "Speakers",
        19 => "Headphones",
        22 => "Remote",
        26 => "Wearable",
        27 => "Toy",
        28 => "Bluetooth device",
        _ => return None,
    })
}

/// UPower `State` enum → machine key.
pub fn state_key(s: u32) -> &'static str {
    match s {
        1 => "charging",
        2 => "discharging",
        3 => "empty",
        4 => "full",
        5 => "pending-charge",
        6 => "pending-discharge",
        _ => "unknown",
    }
}

/// `38 min`, `3 h 12 min`, `2 h`, `< 1 min`.
pub fn format_duration(secs: u64) -> String {
    let mins = secs / 60;
    if mins == 0 {
        "< 1 min".into()
    } else if mins < 60 {
        format!("{mins} min")
    } else if mins % 60 == 0 {
        format!("{} h", mins / 60)
    } else {
        format!("{} h {} min", mins / 60, mins % 60)
    }
}

/// `57%` / `57.5%`: whole numbers without a decimal.
pub fn format_percent(p: f64) -> String {
    let p = if p.is_finite() { p.clamp(0.0, 100.0) } else { 0.0 };
    if (p - p.round()).abs() < 0.05 {
        format!("{}%", p.round() as u32)
    } else {
        format!("{p:.1}%")
    }
}

/// Status line shown under the percentage.
pub fn status_text(state: &str, tte: Option<u64>, ttf: Option<u64>) -> String {
    match state {
        "charging" => match ttf {
            Some(t) => format!("Charging · {} to full", format_duration(t)),
            None => "Charging".into(),
        },
        "discharging" => match tte {
            Some(t) => format!("On battery · {} left", format_duration(t)),
            None => "On battery".into(),
        },
        "full" => "Fully charged".into(),
        "empty" => "Empty".into(),
        "pending-charge" => "Not charging".into(),
        "pending-discharge" => "Idle".into(),
        _ => "Unknown".into(),
    }
}

/// Battery health: full-charge energy over design energy, as a percent.
pub fn health_percent(full: f64, design: f64) -> Option<f64> {
    if full > 0.0 && design > 0.0 && full.is_finite() && design.is_finite() {
        Some((full / design * 100.0).min(100.0))
    } else {
        None
    }
}

/// Watts from two RAPL `energy_uj` readings, handling counter wraparound at
/// `max_range_uj` (0 = unknown, then a decrease yields `None`).
pub fn rapl_watts(prev_uj: u64, cur_uj: u64, max_range_uj: u64, dt_s: f64) -> Option<f64> {
    if dt_s <= 0.0 {
        return None;
    }
    let delta = if cur_uj >= prev_uj {
        cur_uj - prev_uj
    } else if max_range_uj > prev_uj {
        max_range_uj - prev_uj + cur_uj
    } else {
        return None;
    };
    Some(delta as f64 / 1_000_000.0 / dt_s)
}

fn round1(x: f64) -> f64 {
    (x * 10.0).round() / 10.0
}

// ── D-Bus plumbing ──────────────────────────────────────────────────────

type Props = HashMap<String, OwnedValue>;

fn v_f64(v: &ZValue) -> Option<f64> {
    match v {
        ZValue::F64(x) => Some(*x),
        ZValue::U8(x) => Some(f64::from(*x)),
        ZValue::U16(x) => Some(f64::from(*x)),
        ZValue::U32(x) => Some(f64::from(*x)),
        ZValue::I16(x) => Some(f64::from(*x)),
        ZValue::I32(x) => Some(f64::from(*x)),
        ZValue::I64(x) => Some(*x as f64),
        ZValue::U64(x) => Some(*x as f64),
        ZValue::Value(inner) => v_f64(inner),
        _ => None,
    }
}
fn v_str(v: &ZValue) -> Option<String> {
    match v {
        ZValue::Str(s) => Some(s.as_str().to_string()),
        ZValue::Value(inner) => v_str(inner),
        _ => None,
    }
}
fn v_bool(v: &ZValue) -> Option<bool> {
    match v {
        ZValue::Bool(b) => Some(*b),
        ZValue::Value(inner) => v_bool(inner),
        _ => None,
    }
}
fn p_f64(p: &Props, k: &str) -> Option<f64> {
    p.get(k).and_then(|v| v_f64(v))
}
fn p_str(p: &Props, k: &str) -> String {
    p.get(k).and_then(|v| v_str(v)).unwrap_or_default()
}
fn p_bool(p: &Props, k: &str) -> Option<bool> {
    p.get(k).and_then(|v| v_bool(v))
}

fn get_all(conn: &Connection, dest: &str, path: &str, iface: &str) -> Result<Props, String> {
    let reply = conn
        .call_method(Some(dest), path, Some("org.freedesktop.DBus.Properties"), "GetAll", &(iface,))
        .map_err(|e| e.to_string())?;
    reply.body().deserialize::<Props>().map_err(|e| e.to_string())
}

fn enumerate_devices(conn: &Connection) -> Result<Vec<String>, String> {
    let reply = conn
        .call_method(Some(UPOWER), UPOWER_PATH, Some(IF_UPOWER), "EnumerateDevices", &())
        .map_err(|e| format!("UPower: {e}"))?;
    let paths: Vec<zbus::zvariant::OwnedObjectPath> = reply.body().deserialize().map_err(|e| e.to_string())?;
    Ok(paths.into_iter().map(|p| p.as_str().to_string()).collect())
}

/// Power profiles from whichever service answers, if any.
fn read_profiles(conn: &Connection) -> Option<Profiles> {
    for (dest, path, iface) in PROFILE_SERVICES {
        let Ok(props) = get_all(conn, dest, path, iface) else { continue };
        let active = p_str(&props, "ActiveProfile");
        if active.is_empty() {
            continue;
        }
        let mut available: Vec<String> = props
            .get("Profiles")
            .and_then(|v| v.try_clone().ok())
            .and_then(|v| Vec::<HashMap<String, OwnedValue>>::try_from(v).ok())
            .map(|list| list.iter().map(|m| p_str(m, "Profile")).filter(|s| !s.is_empty()).collect())
            .unwrap_or_default();
        if !available.contains(&active) {
            available.push(active.clone());
        }
        return Some(Profiles { active, available });
    }
    None
}

// ── Device parsing ──────────────────────────────────────────────────────

/// One UPower device, normalised.
#[derive(Debug, Clone, PartialEq)]
pub struct Device {
    pub kind_id: u32,
    pub native_path: String,
    pub vendor: String,
    pub model: String,
    pub percent: f64,
    pub state: u32,
    pub tte: u64,
    pub ttf: u64,
    pub rate_w: f64,
    pub temperature: f64,
    pub energy_full: f64,
    pub energy_design: f64,
    pub power_supply: bool,
    pub online: bool,
    pub is_present: bool,
}

pub fn parse_device(p: &Props) -> Device {
    let f = |k: &str| p_f64(p, k).unwrap_or(0.0);
    Device {
        kind_id: f("Type") as u32,
        native_path: p_str(p, "NativePath"),
        vendor: p_str(p, "Vendor"),
        model: p_str(p, "Model"),
        percent: f("Percentage"),
        state: f("State") as u32,
        tte: f("TimeToEmpty").max(0.0) as u64,
        ttf: f("TimeToFull").max(0.0) as u64,
        rate_w: f("EnergyRate"),
        temperature: f("Temperature"),
        energy_full: f("EnergyFull"),
        energy_design: f("EnergyFullDesign"),
        power_supply: p_bool(p, "PowerSupply").unwrap_or(false),
        online: p_bool(p, "Online").unwrap_or(false),
        is_present: p_bool(p, "IsPresent").unwrap_or(true),
    }
}

fn display_name(d: &Device) -> String {
    let m = d.model.trim();
    if !m.is_empty() {
        return m.to_string();
    }
    let n = d.native_path.trim();
    if n.is_empty() { device_kind(d.kind_id).unwrap_or("Device").to_string() } else { n.to_string() }
}

fn to_battery(d: &Device) -> Battery {
    let state = state_key(d.state);
    let tte = (d.tte > 0).then_some(d.tte);
    let ttf = (d.ttf > 0).then_some(d.ttf);
    Battery {
        name: display_name(d),
        percent: round1(d.percent),
        state: state.into(),
        status_text: status_text(state, tte, ttf),
        time_to_empty_s: tte,
        time_to_full_s: ttf,
        rate_w: (d.rate_w > 0.0).then(|| round1(d.rate_w)),
        health_percent: health_percent(d.energy_full, d.energy_design).map(round1),
        temperature_c: (d.temperature > 0.0).then(|| round1(d.temperature)),
        vendor: d.vendor.trim().to_string(),
        model: d.model.trim().to_string(),
    }
}

/// Daemon-level facts.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Daemon {
    pub on_battery: bool,
    pub lid_present: bool,
    pub lid_closed: bool,
}

/// Sort devices into batteries / UPS / peripherals / line power and assemble
/// the snapshot (history is attached by the caller).
pub fn build_snapshot(devices: &[Device], daemon: Daemon, profiles: Option<Profiles>, cpu_power_w: Option<f64>) -> Snapshot {
    let mut batteries = vec![];
    let mut ups = vec![];
    let mut peripherals = vec![];
    let mut line: Option<bool> = None;
    for d in devices {
        if d.kind_id == 1 {
            line = Some(line.unwrap_or(false) || d.online);
            continue;
        }
        if !d.is_present {
            continue;
        }
        match d.kind_id {
            2 if d.power_supply => batteries.push(to_battery(d)),
            3 => ups.push(to_battery(d)),
            _ => {
                if let Some(kind) = device_kind(d.kind_id) {
                    peripherals.push(Peripheral {
                        kind: kind.into(),
                        name: display_name(d),
                        percent: round1(d.percent),
                        state: state_key(d.state).into(),
                    });
                }
            }
        }
    }
    Snapshot {
        has_battery: !batteries.is_empty(),
        on_battery: daemon.on_battery,
        lid_closed: daemon.lid_present.then_some(daemon.lid_closed),
        line_power: line,
        batteries,
        peripherals,
        ups,
        profiles,
        cpu_power_w: cpu_power_w.map(round1),
        history: History::default(),
    }
}

// ── RAPL ────────────────────────────────────────────────────────────────

/// Package-level RAPL domains: `intel-rapl:0`, `intel-rapl-mmio:0`,
/// `amd-rapl:0` … (one colon, no sub-domains).
pub fn is_package_domain(name: &str) -> bool {
    let Some((prefix, idx)) = name.split_once(':') else { return false };
    prefix.contains("rapl") && !idx.is_empty() && idx.chars().all(|c| c.is_ascii_digit())
}

fn rapl_domains() -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = fs::read_dir(POWERCAP)
        .map(|rd| {
            rd.flatten()
                .filter(|e| is_package_domain(&e.file_name().to_string_lossy()))
                .map(|e| e.path())
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

fn read_u64(path: &PathBuf) -> Option<u64> {
    fs::read_to_string(path).ok()?.trim().parse().ok()
}

/// `(energy_uj, max_energy_range_uj)` per readable package domain.
fn read_rapl() -> Vec<(PathBuf, u64, u64)> {
    rapl_domains()
        .into_iter()
        .filter_map(|d| {
            let e = read_u64(&d.join("energy_uj"))?;
            let m = read_u64(&d.join("max_energy_range_uj")).unwrap_or(0);
            Some((d, e, m))
        })
        .collect()
}

// ── Sampler ─────────────────────────────────────────────────────────────

#[derive(Default)]
struct Sampler {
    conn: Option<Connection>,
    last_rapl: Option<(Vec<(PathBuf, u64, u64)>, Instant)>,
}

impl Sampler {
    fn cpu_power(&mut self) -> Option<f64> {
        let now = Instant::now();
        let cur = read_rapl();
        let prev = self.last_rapl.take();
        let result = match (&prev, cur.is_empty()) {
            (Some((p, t)), false) => {
                let dt = now.duration_since(*t).as_secs_f64();
                let mut total = 0.0;
                let mut any = false;
                for (path, e, m) in &cur {
                    if let Some((_, pe, _)) = p.iter().find(|(pp, _, _)| pp == path) {
                        if let Some(w) = rapl_watts(*pe, *e, *m, dt) {
                            total += w;
                            any = true;
                        }
                    }
                }
                any.then_some(total)
            }
            _ => None,
        };
        if !cur.is_empty() {
            self.last_rapl = Some((cur, now));
        }
        result
    }

    fn sample(&mut self) -> Option<Snapshot> {
        if self.conn.is_none() {
            self.conn = Connection::system().ok();
        }
        let conn = self.conn.clone()?;
        let paths = match enumerate_devices(&conn) {
            Ok(p) => p,
            Err(_) => {
                self.conn = None;
                return None;
            }
        };
        let devices: Vec<Device> =
            paths.iter().filter_map(|p| get_all(&conn, UPOWER, p, IF_DEVICE).ok()).map(|p| parse_device(&p)).collect();
        let dp = get_all(&conn, UPOWER, UPOWER_PATH, IF_UPOWER).unwrap_or_default();
        let daemon = Daemon {
            on_battery: p_bool(&dp, "OnBattery").unwrap_or(false),
            lid_present: p_bool(&dp, "LidIsPresent").unwrap_or(false),
            lid_closed: p_bool(&dp, "LidIsClosed").unwrap_or(false),
        };
        let profiles = read_profiles(&conn);
        let cpu = self.cpu_power();
        let mut snap = build_snapshot(&devices, daemon, profiles, cpu);

        let battery_w: f64 = snap.batteries.iter().filter_map(|b| b.rate_w).sum();
        let watts = if snap.has_battery && battery_w > 0.0 { Some(battery_w) } else { snap.cpu_power_w };
        if let Some(w) = watts {
            push(&SHARED.watts, w);
        }
        if snap.has_battery {
            let avg = snap.batteries.iter().map(|b| b.percent).sum::<f64>() / snap.batteries.len() as f64;
            push(&SHARED.percent, avg);
        }
        snap.history = History {
            watts: SHARED.watts.lock().unwrap().iter().copied().collect(),
            percent: SHARED.percent.lock().unwrap().iter().copied().collect(),
        };
        Some(snap)
    }
}

fn push(q: &Mutex<VecDeque<f64>>, v: f64) {
    let mut q = q.lock().unwrap();
    q.push_back(v);
    while q.len() > HISTORY_LEN {
        q.pop_front();
    }
}

// ── Module ──────────────────────────────────────────────────────────────

impl Module for Power {
    fn manifest(&self) -> &'static ModuleManifest {
        &MANIFEST
    }

    fn start(&self, _ctx: &ModuleCtx) -> Result<(), String> {
        self.stop();
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let handle = std::thread::Builder::new()
            .name("prism-power".into())
            .spawn(move || {
                let mut s = Sampler::default();
                while !flag.load(Ordering::Relaxed) {
                    if let Some(snap) = s.sample() {
                        *SHARED.latest.lock().unwrap() = Some(snap);
                    }
                    let mut slept = Duration::ZERO;
                    while slept < SAMPLE_EVERY && !flag.load(Ordering::Relaxed) {
                        std::thread::sleep(Duration::from_millis(250));
                        slept += Duration::from_millis(250);
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        *self.worker.lock().unwrap() = Some(Worker { stop, handle });
        Ok(())
    }

    fn stop(&self) {
        if let Some(w) = self.worker.lock().unwrap().take() {
            w.stop.store(true, Ordering::Relaxed);
            let _ = w.handle.join();
        }
    }

    fn popover_state(&self) -> Value {
        match SHARED.latest.lock().unwrap().as_ref() {
            Some(s) => serde_json::to_value(s).unwrap_or(Value::Null),
            None => Value::Null,
        }
    }
}

// ── Tauri commands ──────────────────────────────────────────────────────

#[tauri::command]
pub fn power_snapshot() -> Option<Snapshot> {
    SHARED.latest.lock().unwrap().clone()
}

/// Set the active power profile (the only write this module performs).
#[tauri::command]
pub fn power_set_profile(name: String) -> Result<(), String> {
    let name = name.trim().to_string();
    if name.is_empty() {
        return Err("No profile given".into());
    }
    let conn = Connection::system().map_err(|e| format!("system bus: {e}"))?;
    for (dest, path, iface) in PROFILE_SERVICES {
        if get_all(&conn, dest, path, iface).is_err() {
            continue;
        }
        conn.call_method(
            Some(dest),
            path,
            Some("org.freedesktop.DBus.Properties"),
            "Set",
            &(iface, "ActiveProfile", ZValue::from(name.as_str())),
        )
        .map_err(|e| format!("set profile: {e}"))?;
        return Ok(());
    }
    Err("No power-profiles service".into())
}

// ── Tests ───────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn props(items: Vec<(&str, ZValue<'static>)>) -> Props {
        items.into_iter().map(|(k, v)| (k.to_string(), OwnedValue::try_from(v).unwrap())).collect()
    }

    fn laptop_devices() -> Vec<Device> {
        let ac = parse_device(&props(vec![("Type", 1u32.into()), ("Online", true.into()), ("PowerSupply", true.into())]));
        let bat = parse_device(&props(vec![
            ("Type", 2u32.into()),
            ("PowerSupply", true.into()),
            ("IsPresent", true.into()),
            ("Model", "BAT-X".into()),
            ("Vendor", "ACME".into()),
            ("Percentage", 57.5f64.into()),
            ("State", 1u32.into()),
            ("TimeToFull", 2280i64.into()),
            ("TimeToEmpty", 0i64.into()),
            ("EnergyRate", 22.34f64.into()),
            ("EnergyFull", 45.0f64.into()),
            ("EnergyFullDesign", 50.0f64.into()),
            ("Temperature", 0.0f64.into()),
        ]));
        let mouse = parse_device(&props(vec![
            ("Type", 5u32.into()),
            ("Model", "MX Master".into()),
            ("Percentage", 15.0f64.into()),
            ("State", 2u32.into()),
        ]));
        vec![ac, bat, mouse]
    }

    #[test]
    fn maps_type_and_state_enums() {
        assert_eq!(device_kind(1), None);
        assert_eq!(device_kind(2), Some("Battery"));
        assert_eq!(device_kind(3), Some("UPS"));
        assert_eq!(device_kind(5), Some("Mouse"));
        assert_eq!(device_kind(6), Some("Keyboard"));
        assert_eq!(device_kind(17), Some("Headset"));
        assert_eq!(device_kind(0), None);
        assert_eq!(state_key(1), "charging");
        assert_eq!(state_key(2), "discharging");
        assert_eq!(state_key(3), "empty");
        assert_eq!(state_key(4), "full");
        assert_eq!(state_key(5), "pending-charge");
        assert_eq!(state_key(6), "pending-discharge");
        assert_eq!(state_key(0), "unknown");
        assert_eq!(state_key(99), "unknown");
    }

    #[test]
    fn formats_time_and_percent() {
        assert_eq!(format_duration(20), "< 1 min");
        assert_eq!(format_duration(38 * 60), "38 min");
        assert_eq!(format_duration(3 * 3600 + 12 * 60), "3 h 12 min");
        assert_eq!(format_duration(2 * 3600), "2 h");
        assert_eq!(format_percent(57.0), "57%");
        assert_eq!(format_percent(57.5), "57.5%");
        assert_eq!(format_percent(120.0), "100%");
        assert_eq!(format_percent(f64::NAN), "0%");
        assert_eq!(status_text("charging", None, Some(38 * 60)), "Charging · 38 min to full");
        assert_eq!(status_text("discharging", Some(3 * 3600 + 12 * 60), None), "On battery · 3 h 12 min left");
        assert_eq!(status_text("discharging", None, None), "On battery");
        assert_eq!(status_text("full", None, None), "Fully charged");
    }

    #[test]
    fn rapl_delta_and_wraparound() {
        // 10 W for 5 s = 50 J = 50_000_000 uJ
        assert_eq!(rapl_watts(1_000_000, 51_000_000, 262_143_328_850, 5.0), Some(10.0));
        // Wrap: counter went from 99 to 4 with range 100 → 5 uJ delta.
        let w = rapl_watts(99_000_000, 4_000_000, 100_000_000, 1.0).unwrap();
        assert!((w - 5.0).abs() < 1e-9, "{w}");
        // Decrease with unknown range → unusable.
        assert_eq!(rapl_watts(10, 5, 0, 1.0), None);
        assert_eq!(rapl_watts(5, 10, 0, 0.0), None);
    }

    #[test]
    fn recognises_package_domains() {
        assert!(is_package_domain("intel-rapl:0"));
        assert!(is_package_domain("amd-rapl:1"));
        assert!(is_package_domain("intel-rapl-mmio:0"));
        assert!(!is_package_domain("intel-rapl:0:0"));
        assert!(!is_package_domain("intel-rapl"));
        assert!(!is_package_domain("dtpm:0"));
    }

    #[test]
    fn computes_health() {
        assert_eq!(health_percent(45.0, 50.0), Some(90.0));
        assert_eq!(health_percent(55.0, 50.0), Some(100.0));
        assert_eq!(health_percent(0.0, 50.0), None);
        assert_eq!(health_percent(45.0, 0.0), None);
    }

    #[test]
    fn laptop_snapshot_shape() {
        let prof = Profiles { active: "balanced".into(), available: vec!["power-saver".into(), "balanced".into(), "performance".into()] };
        let s = build_snapshot(&laptop_devices(), Daemon { on_battery: false, lid_present: true, lid_closed: false }, Some(prof), Some(12.34));
        let v = serde_json::to_value(&s).unwrap();
        assert_eq!(v["has_battery"], json!(true));
        assert_eq!(v["on_battery"], json!(false));
        assert_eq!(v["lid_closed"], json!(false));
        assert_eq!(v["line_power"], json!(true));
        assert_eq!(v["cpu_power_w"], json!(12.3));
        assert_eq!(v["profiles"]["active"], json!("balanced"));
        let b = &v["batteries"][0];
        assert_eq!(b["name"], json!("BAT-X"));
        assert_eq!(b["percent"], json!(57.5));
        assert_eq!(b["state"], json!("charging"));
        assert_eq!(b["status_text"], json!("Charging · 38 min to full"));
        assert_eq!(b["time_to_full_s"], json!(2280));
        assert_eq!(b["time_to_empty_s"], Value::Null);
        assert_eq!(b["rate_w"], json!(22.3));
        assert_eq!(b["health_percent"], json!(90.0));
        assert_eq!(b["temperature_c"], Value::Null);
        assert_eq!(v["peripherals"][0]["kind"], json!("Mouse"));
        assert_eq!(v["peripherals"][0]["percent"], json!(15.0));
        assert_eq!(v["peripherals"][0]["state"], json!("discharging"));
        assert_eq!(v["ups"], json!([]));
        assert_eq!(v["history"], json!({"watts": [], "percent": []}));
    }

    #[test]
    fn desktop_snapshot_shape() {
        let s = build_snapshot(&[], Daemon::default(), None, None);
        let v = serde_json::to_value(&s).unwrap();
        assert_eq!(v["has_battery"], json!(false));
        assert_eq!(v["on_battery"], json!(false));
        assert_eq!(v["lid_closed"], Value::Null);
        assert_eq!(v["line_power"], Value::Null);
        assert_eq!(v["profiles"], Value::Null);
        assert_eq!(v["cpu_power_w"], Value::Null);
        assert_eq!(v["batteries"], json!([]));
        assert_eq!(v["peripherals"], json!([]));
    }

    #[test]
    fn ups_and_absent_batteries() {
        let ups = parse_device(&props(vec![("Type", 3u32.into()), ("Model", "Back-UPS".into()), ("Percentage", 100.0f64.into()), ("State", 4u32.into())]));
        let absent = parse_device(&props(vec![("Type", 2u32.into()), ("PowerSupply", true.into()), ("IsPresent", false.into())]));
        let s = build_snapshot(&[ups, absent], Daemon::default(), None, None);
        assert!(!s.has_battery);
        assert_eq!(s.ups.len(), 1);
        assert_eq!(s.ups[0].status_text, "Fully charged");
    }

    /// Reads the live machine once (read-only). `cargo test -- --ignored`.
    /// Never calls the profile setter.
    #[test]
    #[ignore]
    fn live_snapshot_once() {
        println!("rapl domains: {:?} readable: {:?}", rapl_domains(), read_rapl().len());
        let mut s = Sampler::default();
        let snap = s.sample().expect("UPower snapshot");
        println!("{}", serde_json::to_string_pretty(&snap).unwrap());
    }
}
