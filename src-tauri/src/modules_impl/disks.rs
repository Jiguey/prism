//! Disks: free space, live read/write activity, SMART health and safe
//! eject for the tray popover's System tab.
//!
//! Sources:
//! * UDisks2 on the **system** bus (`org.freedesktop.DBus.ObjectManager.
//!   GetManagedObjects` on `/org/freedesktop/UDisks2`) for the inventory:
//!   mounted filesystems (`.Filesystem.MountPoints`), their block device
//!   (`.Block`), the drive behind it (`.Drive`) and SMART data from
//!   `.Drive.Ata` (SATA) or `.NVMe.Controller` (NVMe, plus
//!   `SmartGetAttributes()` for percentage used / power cycles / total
//!   bytes written and read). LVM / dm volumes carry no `Drive`; the
//!   physical disk is resolved through `/sys/block/<dm>/slaves`.
//! * `sysinfo::Disks` for total / available space per mount point.
//! * `/proc/diskstats` (sectors read / written × 512) sampled every second
//!   for live throughput, a 60-sample history and session totals.
//!
//! Eject / unmount / power-off happen only from the explicit commands;
//! polkit may prompt, which is expected.

use crate::modules::{Category, Module, ModuleCtx, ModuleManifest, Permission, PopoverWidget};
use once_cell::sync::Lazy;
use serde::Serialize;
use serde_json::Value;
use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use zbus::blocking::Connection;
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value as ZValue};

pub static MANIFEST: ModuleManifest = ModuleManifest {
    id: "disks",
    name: "Disks",
    description: "Free space, live read/write activity, SMART health and safe eject for your drives.",
    category: Category::System,
    version: "0.1.0",
    background: true,
    requires: &[],
    permissions: &[
        Permission::SessionDBus("org.freedesktop.UDisks2 (system bus; eject/unmount only when you press the button)"),
        Permission::FilesRead("/proc/diskstats, /sys/block"),
    ],
    touches: &[],
    popover: Some(PopoverWidget { tab: Category::System, component: "disks" }),
    route: "disks",
};

const HISTORY_LEN: usize = 60;
/// Inventory (UDisks) refresh period, in sampler ticks (1 s each).
const INVENTORY_EVERY_TICKS: u64 = 10;
const SECTOR: u64 = 512;

const UDISKS: &str = "org.freedesktop.UDisks2";
const UDISKS_ROOT: &str = "/org/freedesktop/UDisks2";
const IF_BLOCK: &str = "org.freedesktop.UDisks2.Block";
const IF_FS: &str = "org.freedesktop.UDisks2.Filesystem";
const IF_LOOP: &str = "org.freedesktop.UDisks2.Loop";
const IF_DRIVE: &str = "org.freedesktop.UDisks2.Drive";
const IF_ATA: &str = "org.freedesktop.UDisks2.Drive.Ata";
const IF_NVME: &str = "org.freedesktop.UDisks2.NVMe.Controller";

// ── Snapshot types ──────────────────────────────────────────────────────

#[derive(Debug, Serialize, Clone, Default)]
pub struct Smart {
    /// "Verified" | "Failing" | "Not supported" | "No data"
    pub status: String,
    pub temperature_c: Option<f32>,
    pub power_on_hours: Option<u64>,
    pub power_cycles: Option<u64>,
    /// NVMe: `100 − percentage_used`. `None` for ATA.
    pub health_percent: Option<u8>,
    pub bad_sectors: Option<u64>,
    /// Bytes (NVMe: as reported by UDisks; ATA: best-effort from
    /// `total-lbas-written`).
    pub total_written: Option<u64>,
    pub total_read: Option<u64>,
    /// NVMe critical warnings, if any (e.g. "spare", "temperature").
    pub warnings: Vec<String>,
    pub selftest: Option<String>,
}

#[derive(Debug, Serialize, Clone, Default)]
pub struct History {
    pub read: Vec<u64>,
    pub write: Vec<u64>,
}

#[derive(Debug, Serialize, Clone)]
pub struct DiskEntry {
    /// UDisks block object path.
    pub id: String,
    /// Filesystem label, else the mount point.
    pub name: String,
    pub mount: String,
    pub fs_type: String,
    /// e.g. "/dev/nvme0n1p2"
    pub device: String,
    /// Basename whose `/proc/diskstats` row drives the activity graph.
    pub parent_device: String,
    pub total: u64,
    pub available: u64,
    pub used: u64,
    pub percent: f32,
    pub internal: bool,
    pub removable: bool,
    pub ejectable: bool,
    pub model: String,
    pub serial: String,
    pub drive_path: Option<String>,
    pub read_bps: u64,
    pub write_bps: u64,
    pub history: History,
    pub session_read: u64,
    pub session_write: u64,
    pub smart: Option<Smart>,
}

#[derive(Debug, Serialize, Clone)]
pub struct EjectableDrive {
    pub drive_path: String,
    pub name: String,
}

#[derive(Debug, Serialize, Clone, Default)]
pub struct Snapshot {
    pub disks: Vec<DiskEntry>,
    pub ejectable: Vec<EjectableDrive>,
    /// Unix seconds of the last inventory read.
    pub inventory_at: u64,
    pub error: Option<String>,
}

// ── Shared state ────────────────────────────────────────────────────────

/// Inventory entry, without activity.
#[derive(Debug, Clone)]
struct FsInfo {
    id: String,
    name: String,
    mount: String,
    fs_type: String,
    device: String,
    parent_device: String,
    total: u64,
    available: u64,
    internal: bool,
    removable: bool,
    ejectable: bool,
    model: String,
    serial: String,
    drive_path: Option<String>,
    smart: Option<Smart>,
}

#[derive(Debug, Clone)]
struct Inventory {
    disks: Vec<FsInfo>,
    ejectable: Vec<EjectableDrive>,
    at: u64,
}

#[derive(Default)]
struct Activity {
    read_hist: VecDeque<u64>,
    write_hist: VecDeque<u64>,
    read_bps: u64,
    write_bps: u64,
    session_read: u64,
    session_write: u64,
    last: Option<(u64, u64, Instant)>,
}

#[derive(Default)]
struct Shared {
    latest: Mutex<Option<Snapshot>>,
    inventory: Mutex<Option<Inventory>>,
    inventory_error: Mutex<Option<String>>,
    activity: Mutex<HashMap<String, Activity>>,
    refresh_now: AtomicBool,
}

static SHARED: Lazy<Shared> = Lazy::new(Shared::default);

struct Worker {
    stop: Arc<AtomicBool>,
    handle: JoinHandle<()>,
}

#[derive(Default)]
pub struct Disks {
    worker: Mutex<Option<Worker>>,
}

// ── Pure helpers (tested) ───────────────────────────────────────────────

/// Whole-disk basename for a partition: `nvme0n1p2 → nvme0n1`,
/// `sda1 → sda`, `mmcblk0p1 → mmcblk0`; device-mapper, md, loop, zram and
/// optical names are already whole devices (`dm-0 → dm-0`).
pub fn parent_device(name: &str) -> String {
    // "<something ending in a digit>p<digits>" → partition of an
    // nvme / mmc / loop / nbd style disk.
    if let Some(idx) = name.rfind('p') {
        let (head, tail) = name.split_at(idx);
        let digits = &tail[1..];
        if !digits.is_empty()
            && digits.chars().all(|c| c.is_ascii_digit())
            && head.ends_with(|c: char| c.is_ascii_digit())
        {
            return head.to_string();
        }
    }
    // Names whose trailing digits are part of the device, not a partition
    // (their partitions always use the "p<N>" form handled above).
    const WHOLE: [&str; 9] = ["dm-", "md", "sr", "loop", "zram", "ram", "nbd", "mmcblk", "nvme"];
    if WHOLE.iter().any(|p| name.starts_with(p)) {
        return name.to_string();
    }
    let trimmed = name.trim_end_matches(|c: char| c.is_ascii_digit());
    if trimmed.is_empty() || trimmed.contains(|c: char| c.is_ascii_digit()) {
        name.to_string()
    } else {
        trimmed.to_string()
    }
}

/// `/proc/diskstats` → basename → (bytes read, bytes written).
pub fn parse_diskstats(text: &str) -> HashMap<String, (u64, u64)> {
    let mut out = HashMap::new();
    for line in text.lines() {
        let f: Vec<&str> = line.split_whitespace().collect();
        // major minor name reads_completed reads_merged sectors_read ms_reading
        // writes_completed writes_merged sectors_written ...
        if f.len() < 10 {
            continue;
        }
        let (Ok(sr), Ok(sw)) = (f[5].parse::<u64>(), f[9].parse::<u64>()) else { continue };
        out.insert(f[2].to_string(), (sr * SECTOR, sw * SECTOR));
    }
    out
}

/// UDisks reports temperatures in kelvin (0 = unknown).
pub fn kelvin_to_c(k: f64) -> Option<f32> {
    if k <= 0.0 || !k.is_finite() {
        None
    } else {
        Some(((k - 273.15) * 10.0).round() as f32 / 10.0)
    }
}

/// Decimal units, one decimal for GB/TB ("494.3 GB", "1.8 TB"), with a
/// trailing ".0" dropped ("494 GB").
pub fn fmt_size(bytes: u64) -> String {
    let b = bytes as f64;
    let one_dp = |v: f64, unit: &str| {
        let s = format!("{v:.1}");
        let s = s.strip_suffix(".0").unwrap_or(&s).to_string();
        format!("{s} {unit}")
    };
    if b >= 1e12 {
        one_dp(b / 1e12, "TB")
    } else if b >= 1e9 {
        one_dp(b / 1e9, "GB")
    } else if b >= 1e6 {
        format!("{:.0} MB", b / 1e6)
    } else if b >= 1e3 {
        format!("{:.0} KB", b / 1e3)
    } else {
        format!("{bytes} B")
    }
}

/// Mount points that are not "the user's disks".
fn hidden_mount(m: &str) -> bool {
    m == "/boot"
        || m.starts_with("/boot/")
        || m.starts_with("/run")
        || m.starts_with("/snap/")
        || m.starts_with("/var/lib/snapd")
        || m.starts_with("/var/lib/flatpak")
        || m.starts_with("/sys")
        || m.starts_with("/proc")
        || m.starts_with("/dev")
        || m.starts_with("/tmp")
}

fn hidden_fs_type(t: &str) -> bool {
    matches!(t, "tmpfs" | "squashfs" | "overlay" | "devtmpfs" | "efivarfs" | "swap" | "iso9660")
}

// ── zvariant helpers ────────────────────────────────────────────────────

fn v_str(v: &ZValue) -> Option<String> {
    match v {
        ZValue::Str(s) => Some(s.as_str().to_string()),
        ZValue::ObjectPath(p) => Some(p.as_str().to_string()),
        ZValue::Value(inner) => v_str(inner),
        _ => None,
    }
}

fn v_u64(v: &ZValue) -> Option<u64> {
    match v {
        ZValue::U8(x) => Some(u64::from(*x)),
        ZValue::U16(x) => Some(u64::from(*x)),
        ZValue::U32(x) => Some(u64::from(*x)),
        ZValue::U64(x) => Some(*x),
        ZValue::I16(x) => u64::try_from(*x).ok(),
        ZValue::I32(x) => u64::try_from(*x).ok(),
        ZValue::I64(x) => u64::try_from(*x).ok(),
        ZValue::F64(x) if *x >= 0.0 => Some(*x as u64),
        ZValue::Value(inner) => v_u64(inner),
        _ => None,
    }
}

fn v_i64(v: &ZValue) -> Option<i64> {
    match v {
        ZValue::I16(x) => Some(i64::from(*x)),
        ZValue::I32(x) => Some(i64::from(*x)),
        ZValue::I64(x) => Some(*x),
        ZValue::Value(inner) => v_i64(inner),
        _ => v_u64(v).and_then(|x| i64::try_from(x).ok()),
    }
}

fn v_f64(v: &ZValue) -> Option<f64> {
    match v {
        ZValue::F64(x) => Some(*x),
        ZValue::Value(inner) => v_f64(inner),
        _ => v_u64(v).map(|x| x as f64),
    }
}

fn v_bool(v: &ZValue) -> Option<bool> {
    match v {
        ZValue::Bool(b) => Some(*b),
        ZValue::Value(inner) => v_bool(inner),
        _ => None,
    }
}

/// `ay` (NUL-terminated C string) → String.
fn v_bytes_str(v: &ZValue) -> Option<String> {
    match v {
        ZValue::Array(a) => {
            let bytes: Vec<u8> = a
                .iter()
                .filter_map(|e| match e {
                    ZValue::U8(b) => Some(*b),
                    _ => None,
                })
                .take_while(|b| *b != 0)
                .collect();
            Some(String::from_utf8_lossy(&bytes).into_owned())
        }
        ZValue::Value(inner) => v_bytes_str(inner),
        _ => None,
    }
}

/// `aay` → Vec<String>.
fn v_bytes_strs(v: &ZValue) -> Vec<String> {
    match v {
        ZValue::Array(a) => a.iter().filter_map(v_bytes_str).collect(),
        ZValue::Value(inner) => v_bytes_strs(inner),
        _ => vec![],
    }
}

fn v_strs(v: &ZValue) -> Vec<String> {
    match v {
        ZValue::Array(a) => a.iter().filter_map(v_str).collect(),
        ZValue::Value(inner) => v_strs(inner),
        _ => vec![],
    }
}

type Props = HashMap<String, OwnedValue>;
type Managed = HashMap<OwnedObjectPath, HashMap<String, Props>>;

fn p_str(p: &Props, k: &str) -> String {
    p.get(k).and_then(|v| v_str(v)).unwrap_or_default()
}
fn p_u64(p: &Props, k: &str) -> Option<u64> {
    p.get(k).and_then(|v| v_u64(v))
}
fn p_i64(p: &Props, k: &str) -> Option<i64> {
    p.get(k).and_then(|v| v_i64(v))
}
fn p_f64(p: &Props, k: &str) -> Option<f64> {
    p.get(k).and_then(|v| v_f64(v))
}
fn p_bool(p: &Props, k: &str) -> bool {
    p.get(k).and_then(|v| v_bool(v)).unwrap_or(false)
}

fn empty_opts() -> HashMap<&'static str, ZValue<'static>> {
    HashMap::new()
}

// ── UDisks2 ─────────────────────────────────────────────────────────────

fn system_bus() -> Result<Connection, String> {
    Connection::system().map_err(|e| format!("system bus: {e}"))
}

fn managed_objects(conn: &Connection) -> Result<Managed, String> {
    let reply = conn
        .call_method(Some(UDISKS), UDISKS_ROOT, Some("org.freedesktop.DBus.ObjectManager"), "GetManagedObjects", &())
        .map_err(|e| format!("UDisks2: {e}"))?;
    reply.body().deserialize::<Managed>().map_err(|e| format!("UDisks2 reply: {e}"))
}

/// Physical whole-disk basename behind a device-mapper / md device, via
/// `/sys/block/<name>/slaves`. `None` for a plain disk or partition.
fn physical_disk(name: &str) -> Option<String> {
    fn walk(name: &str, depth: u8) -> Option<String> {
        if depth > 6 {
            return None;
        }
        let dir = Path::new("/sys/block").join(name).join("slaves");
        let mut slaves: Vec<String> = fs::read_dir(dir).ok()?.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        slaves.sort();
        // The first slave is enough: every slave of a stacked device sits on the same physical disk.
        let whole = parent_device(slaves.first()?);
        Some(walk(&whole, depth + 1).unwrap_or(whole))
    }
    walk(name, 0)
}

fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// SMART from `org.freedesktop.UDisks2.NVMe.Controller` (+ attributes call).
fn smart_nvme(conn: &Connection, path: &str, p: &Props) -> Smart {
    let mut s = Smart {
        temperature_c: p_f64(p, "SmartTemperature").and_then(kelvin_to_c),
        power_on_hours: p_u64(p, "SmartPowerOnHours"),
        warnings: p.get("SmartCriticalWarning").map(|v| v_strs(v)).unwrap_or_default(),
        selftest: Some(p_str(p, "SmartSelftestStatus")).filter(|s| !s.is_empty()),
        ..Default::default()
    };
    let updated = p_u64(p, "SmartUpdated").unwrap_or(0);
    s.status = if updated == 0 {
        "No data".into()
    } else if s.warnings.is_empty() {
        "Verified".into()
    } else {
        "Failing".into()
    };
    // Best-effort: percentage used, power cycles, totals (bytes per udisks).
    if let Ok(reply) = conn.call_method(Some(UDISKS), path, Some(IF_NVME), "SmartGetAttributes", &(empty_opts(),)) {
        if let Ok(attrs) = reply.body().deserialize::<Props>() {
            if let Some(pu) = p_u64(&attrs, "percent_used") {
                s.health_percent = Some(100u8.saturating_sub(pu.min(100) as u8));
            }
            s.power_cycles = p_u64(&attrs, "power_cycles");
            s.total_written = p_u64(&attrs, "total_data_written");
            s.total_read = p_u64(&attrs, "total_data_read");
            if let Some(me) = p_u64(&attrs, "media_errors") {
                s.bad_sectors = Some(me);
            }
        }
    }
    s
}

/// SMART from `org.freedesktop.UDisks2.Drive.Ata` (+ attributes call).
fn smart_ata(conn: &Connection, path: &str, p: &Props) -> Smart {
    if !p_bool(p, "SmartSupported") {
        return Smart { status: "Not supported".into(), ..Default::default() };
    }
    let updated = p_u64(p, "SmartUpdated").unwrap_or(0);
    let mut s = Smart {
        status: if updated == 0 {
            "No data".into()
        } else if p_bool(p, "SmartFailing") {
            "Failing".into()
        } else {
            "Verified".into()
        },
        temperature_c: p_f64(p, "SmartTemperature").and_then(kelvin_to_c),
        power_on_hours: p_u64(p, "SmartPowerOnSeconds").filter(|v| *v > 0).map(|v| v / 3600),
        bad_sectors: p_i64(p, "SmartNumBadSectors").filter(|v| *v >= 0).map(|v| v as u64),
        selftest: Some(p_str(p, "SmartSelftestStatus")).filter(|s| !s.is_empty()),
        ..Default::default()
    };
    if updated == 0 {
        return s;
    }
    // a(ysqiiixia{sv}): id, name, flags, value, worst, threshold, pretty, pretty_unit, expansion.
    type AtaAttr = (u8, String, u16, i32, i32, i32, i64, i32, Props);
    if let Ok(reply) = conn.call_method(Some(UDISKS), path, Some(IF_ATA), "SmartGetAttributes", &(empty_opts(),)) {
        if let Ok(attrs) = reply.body().deserialize::<Vec<AtaAttr>>() {
            for (_id, name, _flags, _val, _worst, _thr, pretty, unit, _exp) in attrs {
                // pretty_unit: 0 unknown, 1 dimensionless, 2 ms, 3 sectors, 4 mK, 5 MB (libatasmart)
                let bytes = match unit {
                    3 => Some(pretty.max(0) as u64 * SECTOR),
                    5 => Some(pretty.max(0) as u64 * 1_000_000),
                    _ => None,
                };
                match name.as_str() {
                    "power-cycle-count" => s.power_cycles = Some(pretty.max(0) as u64),
                    "total-lbas-written" => s.total_written = bytes,
                    "total-lbas-read" => s.total_read = bytes,
                    _ => {}
                }
            }
        }
    }
    s
}

/// Read the whole inventory from UDisks2 + sysinfo. Read-only.
fn read_inventory() -> Result<Inventory, String> {
    let conn = system_bus()?;
    let objs = managed_objects(&conn)?;
    let empty = Props::new();

    // Space per mount point.
    let usage: HashMap<String, (u64, u64, String)> = sysinfo::Disks::new_with_refreshed_list()
        .iter()
        .map(|d| {
            (
                d.mount_point().to_string_lossy().into_owned(),
                (d.total_space(), d.available_space(), d.file_system().to_string_lossy().into_owned()),
            )
        })
        .collect();

    // Block basename → drive path (for resolving dm volumes to a drive).
    let mut drive_of_block: HashMap<String, String> = HashMap::new();
    for (_path, ifaces) in &objs {
        if let Some(b) = ifaces.get(IF_BLOCK) {
            let dev = b.get("Device").and_then(|v| v_bytes_str(v)).unwrap_or_default();
            let drive = p_str(b, "Drive");
            if let Some(base) = dev.rsplit('/').next() {
                if drive != "/" && !drive.is_empty() {
                    drive_of_block.insert(base.to_string(), drive);
                }
            }
        }
    }

    let drive_props = |path: &str| -> Option<&HashMap<String, Props>> {
        if path.is_empty() || path == "/" {
            return None;
        }
        objs.iter().find(|(p, _)| p.as_str() == path).map(|(_, i)| i)
    };

    let mut disks: Vec<FsInfo> = Vec::new();
    let mut mounted_on_drive: HashMap<String, Vec<String>> = HashMap::new();

    for (path, ifaces) in &objs {
        let (Some(block), Some(fsys)) = (ifaces.get(IF_BLOCK), ifaces.get(IF_FS)) else { continue };
        if ifaces.contains_key(IF_LOOP) {
            continue;
        }
        let mounts = fsys.get("MountPoints").map(|v| v_bytes_strs(v)).unwrap_or_default();
        let Some(mount) = mounts.iter().find(|m| !hidden_mount(m)).cloned() else { continue };
        let device = block.get("Device").and_then(|v| v_bytes_str(v)).unwrap_or_default();
        let base = device.rsplit('/').next().unwrap_or("").to_string();
        let (sys_total, sys_avail, sys_fs) = usage.get(&mount).cloned().unwrap_or_default();
        let mut fs_type = p_str(block, "IdType");
        if fs_type.is_empty() {
            fs_type = sys_fs;
        }
        if hidden_fs_type(&fs_type) {
            continue;
        }
        let label = p_str(block, "IdLabel");
        let total = if sys_total > 0 { sys_total } else { p_u64(block, "Size").unwrap_or(0) };
        let parent = parent_device(&base);

        // Drive: direct, or through dm slaves.
        let mut drive_path = p_str(block, "Drive");
        if drive_path == "/" || drive_path.is_empty() {
            drive_path = physical_disk(&base).and_then(|d| drive_of_block.get(&d).cloned()).unwrap_or_default();
        }
        let dr_ifaces = drive_props(&drive_path);
        let dr = dr_ifaces.and_then(|i| i.get(IF_DRIVE)).unwrap_or(&empty);
        let model = {
            let v = p_str(dr, "Vendor");
            let m = p_str(dr, "Model");
            if v.is_empty() || m.starts_with(&v) { m } else { format!("{v} {m}") }
        };
        let removable = p_bool(dr, "Removable");
        let ejectable = p_bool(dr, "Ejectable");
        let bus = p_str(dr, "ConnectionBus");
        let internal = !(bus == "usb" || removable);
        let smart = dr_ifaces.and_then(|i| {
            if let Some(n) = i.get(IF_NVME) {
                Some(smart_nvme(&conn, &drive_path, n))
            } else {
                i.get(IF_ATA).map(|a| smart_ata(&conn, &drive_path, a))
            }
        });
        if !drive_path.is_empty() {
            mounted_on_drive.entry(drive_path.clone()).or_default().push(if label.is_empty() { mount.clone() } else { label.clone() });
        }
        disks.push(FsInfo {
            id: path.as_str().to_string(),
            name: if label.is_empty() { mount.clone() } else { label },
            mount,
            fs_type,
            device,
            parent_device: parent,
            total,
            available: sys_avail,
            internal,
            removable,
            ejectable,
            model,
            serial: p_str(dr, "Serial"),
            drive_path: if drive_path.is_empty() { None } else { Some(drive_path) },
            smart,
        });
    }
    disks.sort_by(|a, b| a.mount.cmp(&b.mount));

    // Drives that can be ejected right now: removable / usb / ejectable with media.
    let mut ejectable: Vec<EjectableDrive> = Vec::new();
    for (path, ifaces) in &objs {
        let Some(dr) = ifaces.get(IF_DRIVE) else { continue };
        let external = p_bool(dr, "Removable") || p_bool(dr, "Ejectable") || p_str(dr, "ConnectionBus") == "usb";
        if !external || !p_bool(dr, "MediaAvailable") {
            continue;
        }
        let name = mounted_on_drive
            .get(path.as_str())
            .map(|v| v.join(", "))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| p_str(dr, "Model"));
        ejectable.push(EjectableDrive { drive_path: path.as_str().to_string(), name });
    }
    ejectable.sort_by(|a, b| a.name.cmp(&b.name));

    Ok(Inventory { disks, ejectable, at: now_secs() })
}

// ── Activity sampler ────────────────────────────────────────────────────

fn sample_activity(devices: &HashSet<String>) {
    let Ok(text) = fs::read_to_string("/proc/diskstats") else { return };
    let stats = parse_diskstats(&text);
    let now = Instant::now();
    let mut act = SHARED.activity.lock().unwrap();
    for dev in devices {
        let Some(&(r, w)) = stats.get(dev) else { continue };
        let a = act.entry(dev.clone()).or_default();
        if let Some((pr, pw, t)) = a.last {
            let dt = now.duration_since(t).as_secs_f64().max(0.001);
            let dr = r.saturating_sub(pr);
            let dw = w.saturating_sub(pw);
            a.read_bps = (dr as f64 / dt).round() as u64;
            a.write_bps = (dw as f64 / dt).round() as u64;
            a.session_read += dr;
            a.session_write += dw;
            a.read_hist.push_back(a.read_bps);
            a.write_hist.push_back(a.write_bps);
            while a.read_hist.len() > HISTORY_LEN {
                a.read_hist.pop_front();
            }
            while a.write_hist.len() > HISTORY_LEN {
                a.write_hist.pop_front();
            }
        }
        a.last = Some((r, w, now));
    }
}

fn build_snapshot() -> Snapshot {
    let inv = SHARED.inventory.lock().unwrap().clone();
    let err = SHARED.inventory_error.lock().unwrap().clone();
    let Some(inv) = inv else {
        return Snapshot { error: err, ..Default::default() };
    };
    let act = SHARED.activity.lock().unwrap();
    let disks = inv
        .disks
        .iter()
        .map(|f| {
            let a = act.get(&f.parent_device);
            let used = f.total.saturating_sub(f.available);
            DiskEntry {
                id: f.id.clone(),
                name: f.name.clone(),
                mount: f.mount.clone(),
                fs_type: f.fs_type.clone(),
                device: f.device.clone(),
                parent_device: f.parent_device.clone(),
                total: f.total,
                available: f.available,
                used,
                percent: if f.total > 0 { (used as f64 / f.total as f64 * 1000.0).round() as f32 / 10.0 } else { 0.0 },
                internal: f.internal,
                removable: f.removable,
                ejectable: f.ejectable,
                model: f.model.clone(),
                serial: f.serial.clone(),
                drive_path: f.drive_path.clone(),
                read_bps: a.map(|a| a.read_bps).unwrap_or(0),
                write_bps: a.map(|a| a.write_bps).unwrap_or(0),
                history: History {
                    read: a.map(|a| a.read_hist.iter().copied().collect()).unwrap_or_default(),
                    write: a.map(|a| a.write_hist.iter().copied().collect()).unwrap_or_default(),
                },
                session_read: a.map(|a| a.session_read).unwrap_or(0),
                session_write: a.map(|a| a.session_write).unwrap_or(0),
                smart: f.smart.clone(),
            }
        })
        .collect();
    Snapshot { disks, ejectable: inv.ejectable.clone(), inventory_at: inv.at, error: err }
}

fn refresh_inventory() -> Result<(), String> {
    match read_inventory() {
        Ok(inv) => {
            *SHARED.inventory.lock().unwrap() = Some(inv);
            *SHARED.inventory_error.lock().unwrap() = None;
            Ok(())
        }
        Err(e) => {
            *SHARED.inventory_error.lock().unwrap() = Some(e.clone());
            Err(e)
        }
    }
}

fn tracked_devices() -> HashSet<String> {
    SHARED
        .inventory
        .lock()
        .unwrap()
        .as_ref()
        .map(|i| i.disks.iter().map(|d| d.parent_device.clone()).collect())
        .unwrap_or_default()
}

// ── Module ──────────────────────────────────────────────────────────────

impl Module for Disks {
    fn manifest(&self) -> &'static ModuleManifest {
        &MANIFEST
    }

    fn start(&self, _ctx: &ModuleCtx) -> Result<(), String> {
        self.stop();
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let handle = std::thread::Builder::new()
            .name("prism-disks".into())
            .spawn(move || {
                let mut tick: u64 = 0;
                while !flag.load(Ordering::Relaxed) {
                    if tick % INVENTORY_EVERY_TICKS == 0 || SHARED.refresh_now.swap(false, Ordering::Relaxed) {
                        if let Err(e) = refresh_inventory() {
                            eprintln!("[disks] inventory: {e}");
                        }
                    }
                    sample_activity(&tracked_devices());
                    *SHARED.latest.lock().unwrap() = Some(build_snapshot());
                    tick += 1;
                    let mut slept = Duration::ZERO;
                    while slept < Duration::from_secs(1) && !flag.load(Ordering::Relaxed) {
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

// ── Eject ───────────────────────────────────────────────────────────────

/// Unmount every mounted filesystem on `drive_path`, then `Drive.Eject`
/// (if Ejectable) or `Drive.PowerOff` (if CanPowerOff). Internal drives
/// are refused.
fn eject_drive(conn: &Connection, objs: &Managed, drive_path: &str) -> Result<String, String> {
    let drive = objs
        .iter()
        .find(|(p, _)| p.as_str() == drive_path)
        .and_then(|(_, i)| i.get(IF_DRIVE))
        .ok_or_else(|| format!("{drive_path} is not a drive"))?;
    let removable = p_bool(drive, "Removable");
    let ejectable = p_bool(drive, "Ejectable");
    let can_power_off = p_bool(drive, "CanPowerOff");
    let usb = p_str(drive, "ConnectionBus") == "usb";
    let model = p_str(drive, "Model");
    if !(removable || ejectable || usb) {
        return Err(format!("{model} is an internal drive; Prism only ejects removable or USB drives."));
    }

    let mut unmounted = 0usize;
    for (path, ifaces) in objs {
        let (Some(block), Some(fsys)) = (ifaces.get(IF_BLOCK), ifaces.get(IF_FS)) else { continue };
        if p_str(block, "Drive") != drive_path {
            continue;
        }
        let mounts = fsys.get("MountPoints").map(|v| v_bytes_strs(v)).unwrap_or_default();
        if mounts.is_empty() {
            continue;
        }
        conn.call_method(Some(UDISKS), path.as_str(), Some(IF_FS), "Unmount", &(empty_opts(),))
            .map_err(|e| format!("unmount {}: {e}", mounts.join(", ")))?;
        unmounted += 1;
    }

    let action = if ejectable {
        conn.call_method(Some(UDISKS), drive_path, Some(IF_DRIVE), "Eject", &(empty_opts(),)).map_err(|e| format!("eject: {e}"))?;
        "ejected"
    } else if can_power_off {
        conn.call_method(Some(UDISKS), drive_path, Some(IF_DRIVE), "PowerOff", &(empty_opts(),)).map_err(|e| format!("power off: {e}"))?;
        "powered off"
    } else {
        "unmounted"
    };
    Ok(format!(
        "{model}: {unmounted} filesystem{} unmounted, {action}. Safe to remove.",
        if unmounted == 1 { "" } else { "s" }
    ))
}

// ── Tauri commands ──────────────────────────────────────────────────────

#[tauri::command]
pub fn disks_snapshot() -> Option<Snapshot> {
    SHARED.latest.lock().unwrap().clone()
}

/// Re-read the inventory now (works even when the module isn't running).
#[tauri::command]
pub fn disks_refresh() -> Result<(), String> {
    refresh_inventory()?;
    *SHARED.latest.lock().unwrap() = Some(build_snapshot());
    Ok(())
}

#[tauri::command]
pub fn disks_eject(drive_path: String) -> Result<String, String> {
    let conn = system_bus()?;
    let objs = managed_objects(&conn)?;
    let msg = eject_drive(&conn, &objs, &drive_path)?;
    SHARED.refresh_now.store(true, Ordering::Relaxed);
    let _ = disks_refresh();
    Ok(msg)
}

#[tauri::command]
pub fn disks_eject_all() -> Result<Vec<String>, String> {
    let conn = system_bus()?;
    let objs = managed_objects(&conn)?;
    let targets: Vec<String> = SHARED
        .inventory
        .lock()
        .unwrap()
        .as_ref()
        .map(|i| i.ejectable.iter().map(|e| e.drive_path.clone()).collect())
        .unwrap_or_default();
    if targets.is_empty() {
        return Err("No external disk ready to eject.".into());
    }
    let mut out = Vec::new();
    let mut failed = Vec::new();
    for t in targets {
        match eject_drive(&conn, &objs, &t) {
            Ok(m) => out.push(m),
            Err(e) => failed.push(e),
        }
    }
    let _ = disks_refresh();
    if !failed.is_empty() && out.is_empty() {
        return Err(failed.join("\n"));
    }
    out.extend(failed);
    Ok(out)
}

/// Open a mount point in the file manager (detached `xdg-open`).
#[tauri::command]
pub fn disks_open(mount: String) -> Result<(), String> {
    if !mount.starts_with('/') || !Path::new(&mount).is_dir() {
        return Err(format!("{mount} is not a directory"));
    }
    std::process::Command::new("xdg-open")
        .arg(&mount)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("xdg-open: {e}"))
}

// ── Tests ───────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parent_device_rules() {
        assert_eq!(parent_device("nvme0n1p2"), "nvme0n1");
        assert_eq!(parent_device("nvme0n1"), "nvme0n1");
        assert_eq!(parent_device("sda1"), "sda");
        assert_eq!(parent_device("sda"), "sda");
        assert_eq!(parent_device("sdb12"), "sdb");
        assert_eq!(parent_device("vda3"), "vda");
        assert_eq!(parent_device("mmcblk0p1"), "mmcblk0");
        assert_eq!(parent_device("mmcblk0"), "mmcblk0");
        assert_eq!(parent_device("dm-0"), "dm-0");
        assert_eq!(parent_device("md127"), "md127");
        assert_eq!(parent_device("sr0"), "sr0");
        assert_eq!(parent_device("loop3"), "loop3");
        assert_eq!(parent_device("loop3p1"), "loop3");
        assert_eq!(parent_device("zram0"), "zram0");
        assert_eq!(parent_device(""), "");
    }

    #[test]
    fn diskstats_parse() {
        let text = "\
 259       0 nvme1n1 15382896 2311282 1592817026 3634850 31098141 19637760 8262373392 221589924 0 15610900 227736381 135604 0 685572384 248236 1455601 2263368
 259       3 nvme0n1p2 3081888 4299572 209633236 1143193 2256153 1156184 273261088 19859574 0 5846330 21302966 55791 0 580084064 300198 0 0
 253       0 dm-0 2121117 0 129428938 930491 2463337 0 242570248 13048440 0 6003144 14028682 11167 0 190721960 49751 0 0
  11       0 sr0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0
garbage line
";
        let m = parse_diskstats(text);
        assert_eq!(m.len(), 4);
        assert_eq!(m["nvme1n1"], (1592817026 * 512, 8262373392 * 512));
        assert_eq!(m["nvme0n1p2"], (209633236 * 512, 273261088 * 512));
        assert_eq!(m["dm-0"], (129428938 * 512, 242570248 * 512));
        assert_eq!(m["sr0"], (0, 0));
    }

    #[test]
    fn kelvin() {
        assert_eq!(kelvin_to_c(0.0), None);
        assert_eq!(kelvin_to_c(-1.0), None);
        assert_eq!(kelvin_to_c(302.0), Some(28.9));
        assert_eq!(kelvin_to_c(308.0), Some(34.9));
        assert_eq!(kelvin_to_c(273.15), Some(0.0));
        assert_eq!(kelvin_to_c(f64::NAN), None);
    }

    #[test]
    fn size_format() {
        assert_eq!(fmt_size(0), "0 B");
        assert_eq!(fmt_size(900), "900 B");
        assert_eq!(fmt_size(1_500), "2 KB");
        assert_eq!(fmt_size(52_428_800), "52 MB");
        assert_eq!(fmt_size(494_000_000_000), "494 GB");
        assert_eq!(fmt_size(221_300_000_000), "221.3 GB");
        assert_eq!(fmt_size(1_024_000_000), "1 GB");
        assert_eq!(fmt_size(1_800_000_000_000), "1.8 TB");
        assert_eq!(fmt_size(2_000_398_934_016), "2 TB");
    }

    #[test]
    fn hidden_mounts_and_types() {
        assert!(hidden_mount("/boot"));
        assert!(hidden_mount("/boot/efi"));
        assert!(hidden_mount("/run/media/x"));
        assert!(hidden_mount("/snap/core/1"));
        assert!(hidden_mount("/var/lib/flatpak"));
        assert!(!hidden_mount("/"));
        assert!(!hidden_mount("/home"));
        assert!(!hidden_mount("/mnt/files"));
        assert!(!hidden_mount("/bootstrap")); // prefix, not /boot
        assert!(hidden_fs_type("tmpfs"));
        assert!(hidden_fs_type("squashfs"));
        assert!(!hidden_fs_type("ext4"));
        assert!(!hidden_fs_type("btrfs"));
    }

    #[test]
    fn activity_deltas() {
        let mut a = Activity::default();
        let t0 = Instant::now();
        a.last = Some((1000, 2000, t0 - Duration::from_secs(2)));
        // Simulate what sample_activity does for one device.
        let (r, w) = (3000u64, 2512u64);
        let (pr, pw, t) = a.last.unwrap();
        let dt = t0.duration_since(t).as_secs_f64();
        a.read_bps = ((r - pr) as f64 / dt).round() as u64;
        a.write_bps = ((w - pw) as f64 / dt).round() as u64;
        assert!((995..=1005).contains(&a.read_bps), "{}", a.read_bps);
        assert!((250..=260).contains(&a.write_bps), "{}", a.write_bps);
    }

    /// Read-only: lists what UDisks2 exposes on this machine.
    /// `cargo test --lib modules_impl::disks -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn live_udisks_inventory() {
        let inv = read_inventory().expect("UDisks2 inventory");
        println!("inventory at {} ({} filesystems, {} ejectable)", inv.at, inv.disks.len(), inv.ejectable.len());
        for d in &inv.disks {
            println!(
                "{:<12} {:<22} {:<6} dev={} parent={} total={} avail={} internal={} removable={} ejectable={} model={:?} serial={:?} drive={:?}",
                d.name,
                d.mount,
                d.fs_type,
                d.device,
                d.parent_device,
                fmt_size(d.total),
                fmt_size(d.available),
                d.internal,
                d.removable,
                d.ejectable,
                d.model,
                d.serial,
                d.drive_path
            );
            println!("    smart: {:?}", d.smart);
        }
        for e in &inv.ejectable {
            println!("ejectable: {} ({})", e.name, e.drive_path);
        }
        let text = fs::read_to_string("/proc/diskstats").unwrap();
        let stats = parse_diskstats(&text);
        for d in &inv.disks {
            println!("diskstats {} → {:?}", d.parent_device, stats.get(&d.parent_device));
        }
    }
}
