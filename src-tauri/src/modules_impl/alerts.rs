//! Alerts: CPU / memory / temperature / disk / battery thresholds with
//! desktop notifications. Background module.
//!
//! A sampler thread wakes every `interval_secs`, reads the metrics through
//! `sysinfo` (battery straight from `/sys/class/power_supply`), and fires a
//! notification when a threshold has been crossed for `sustain_samples`
//! consecutive samples and the per-condition cooldown has elapsed. The last
//! sample and the last 50 alert events are kept in memory for the settings
//! page and the popover widget.

use crate::modules::{Category, Module, ModuleCtx, ModuleManifest, Permission, PopoverWidget};
use crate::system::notify::{self, Urgency};
use once_cell::sync::Lazy;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::fs;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use sysinfo::{Components, Disks, System};

pub static MANIFEST: ModuleManifest = ModuleManifest {
    id: "alerts",
    name: "Alerts",
    description: "Notify when CPU, memory, temperature, disk or battery cross a threshold you set.",
    category: Category::System,
    version: "0.1.0",
    background: true,
    requires: &[],
    permissions: &[Permission::Notifications, Permission::FilesRead("/proc, /sys/class/hwmon, /sys/class/power_supply")],
    touches: &[],
    popover: Some(PopoverWidget { tab: Category::System, component: "alerts" }),
    route: "alerts",
};

const HISTORY_CAP: usize = 50;

// ── Settings ────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Threshold {
    pub enabled: bool,
    pub value: f64,
}

impl Default for Threshold {
    fn default() -> Self {
        Self { enabled: false, value: 0.0 }
    }
}

impl Threshold {
    const fn on(value: f64) -> Self {
        Self { enabled: true, value }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub interval_secs: u64,
    pub cooldown_secs: u64,
    pub sustain_samples: u32,
    /// Percent; alerts when above.
    pub cpu: Threshold,
    /// Percent; alerts when above.
    pub mem: Threshold,
    /// Degrees Celsius (hottest sensor); alerts when above.
    pub temp: Threshold,
    /// Percent used on `/` or `/home`; alerts when above.
    pub disk: Threshold,
    /// Percent; alerts when below *and* discharging.
    pub battery_low: Threshold,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            interval_secs: 10,
            cooldown_secs: 600,
            sustain_samples: 3,
            cpu: Threshold::on(90.0),
            mem: Threshold::on(90.0),
            temp: Threshold::on(85.0),
            disk: Threshold::on(90.0),
            battery_low: Threshold::on(15.0),
        }
    }
}

// ── Data ────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize)]
pub struct DiskSample {
    pub mount: String,
    pub used: u64,
    pub total: u64,
    pub percent: f32,
}

#[derive(Debug, Clone, Serialize)]
pub struct BatterySample {
    pub percent: f32,
    pub status: String,
    pub discharging: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct Sample {
    /// Unix seconds.
    pub ts: u64,
    pub cpu_percent: f32,
    pub mem_percent: f32,
    pub mem_used: u64,
    pub mem_total: u64,
    /// Hottest sensor, if any sensor is readable.
    pub temp_celsius: Option<f32>,
    pub disks: Vec<DiskSample>,
    /// Fullest of the monitored disks.
    pub disk_percent: Option<f32>,
    pub battery: Option<BatterySample>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AlertEvent {
    /// Unix seconds.
    pub ts: u64,
    /// `cpu` | `mem` | `temp` | `disk` | `battery`.
    pub kind: String,
    pub message: String,
    pub value: f64,
}

/// State shared between the sampler thread, the Tauri commands and the
/// popover. Lives in a static because commands can't downcast `dyn Module`.
#[derive(Default)]
struct Shared {
    latest: Mutex<Option<Sample>>,
    history: Mutex<VecDeque<AlertEvent>>,
    running: AtomicBool,
}

static SHARED: Lazy<Shared> = Lazy::new(Shared::default);

struct Worker {
    stop: Arc<AtomicBool>,
    handle: JoinHandle<()>,
}

#[derive(Default)]
pub struct Alerts {
    worker: Mutex<Option<Worker>>,
}

fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

// ── Sampling ────────────────────────────────────────────────────────────

struct Sampler {
    sys: System,
    components: Components,
}

impl Sampler {
    fn new() -> Self {
        let mut sys = System::new();
        sys.refresh_cpu_usage();
        sys.refresh_memory();
        Self { sys, components: Components::new_with_refreshed_list() }
    }

    fn sample(&mut self) -> Sample {
        self.sys.refresh_cpu_usage();
        self.sys.refresh_memory();
        self.components.refresh(true);

        let mem_total = self.sys.total_memory();
        let mem_used = self.sys.used_memory();
        let mem_percent = if mem_total > 0 { mem_used as f32 / mem_total as f32 * 100.0 } else { 0.0 };

        let temp_celsius = self
            .components
            .iter()
            .filter_map(|c| c.temperature())
            .filter(|t| t.is_finite())
            .fold(None, |acc: Option<f32>, t| Some(acc.map_or(t, |a| a.max(t))));

        let disks: Vec<DiskSample> = Disks::new_with_refreshed_list()
            .iter()
            .filter(|d| {
                let m = d.mount_point();
                d.total_space() > 0 && (m == std::path::Path::new("/") || m == std::path::Path::new("/home"))
            })
            .map(|d| {
                let total = d.total_space();
                let used = total.saturating_sub(d.available_space());
                DiskSample {
                    mount: d.mount_point().to_string_lossy().into_owned(),
                    used,
                    total,
                    percent: used as f32 / total as f32 * 100.0,
                }
            })
            .collect();
        let disk_percent = disks.iter().map(|d| d.percent).fold(None, |acc: Option<f32>, p| Some(acc.map_or(p, |a| a.max(p))));

        Sample {
            ts: now_secs(),
            cpu_percent: self.sys.global_cpu_usage(),
            mem_percent,
            mem_used,
            mem_total,
            temp_celsius,
            disks,
            disk_percent,
            battery: read_battery(),
        }
    }
}

/// First `/sys/class/power_supply/BAT*` with a readable capacity.
fn read_battery() -> Option<BatterySample> {
    let mut entries: Vec<_> = fs::read_dir("/sys/class/power_supply")
        .ok()?
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("BAT"))
        .collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let dir = e.path();
        let Some(percent) = fs::read_to_string(dir.join("capacity")).ok().and_then(|s| s.trim().parse::<f32>().ok()) else {
            continue;
        };
        let status = fs::read_to_string(dir.join("status")).map(|s| s.trim().to_string()).unwrap_or_else(|_| "Unknown".into());
        let discharging = status.eq_ignore_ascii_case("Discharging");
        return Some(BatterySample { percent, status, discharging });
    }
    None
}

// ── Threshold evaluation ────────────────────────────────────────────────

#[derive(Default)]
struct Condition {
    consecutive: u32,
    last_fired: Option<u64>,
}

struct Evaluator {
    settings: Settings,
    conditions: HashMap<String, Condition>,
}

/// One threshold check from a sample: `key` is unique per condition (disk
/// conditions are per mount), `kind` is what the event reports.
struct Check {
    key: String,
    kind: &'static str,
    hit: bool,
    value: f64,
    message: String,
    urgency: Urgency,
    icon: &'static str,
}

impl Evaluator {
    fn new(settings: Settings) -> Self {
        Self { settings, conditions: HashMap::new() }
    }

    fn checks(&self, s: &Sample) -> Vec<Check> {
        let st = &self.settings;
        let mut out = Vec::new();
        if st.cpu.enabled {
            out.push(Check {
                key: "cpu".into(),
                kind: "cpu",
                hit: f64::from(s.cpu_percent) > st.cpu.value,
                value: f64::from(s.cpu_percent),
                message: format!("CPU at {:.0}% (threshold {:.0}%)", s.cpu_percent, st.cpu.value),
                urgency: Urgency::Normal,
                icon: "dialog-warning",
            });
        }
        if st.mem.enabled {
            out.push(Check {
                key: "mem".into(),
                kind: "mem",
                hit: f64::from(s.mem_percent) > st.mem.value,
                value: f64::from(s.mem_percent),
                message: format!(
                    "Memory at {:.0}% ({} / {} used, threshold {:.0}%)",
                    s.mem_percent,
                    fmt_bytes(s.mem_used),
                    fmt_bytes(s.mem_total),
                    st.mem.value
                ),
                urgency: Urgency::Normal,
                icon: "dialog-warning",
            });
        }
        if st.temp.enabled {
            if let Some(t) = s.temp_celsius {
                out.push(Check {
                    key: "temp".into(),
                    kind: "temp",
                    hit: f64::from(t) > st.temp.value,
                    value: f64::from(t),
                    message: format!("Temperature at {:.0} °C (threshold {:.0} °C)", t, st.temp.value),
                    urgency: Urgency::Normal,
                    icon: "temperature-warm",
                });
            }
        }
        if st.disk.enabled {
            for d in &s.disks {
                out.push(Check {
                    key: format!("disk:{}", d.mount),
                    kind: "disk",
                    hit: f64::from(d.percent) > st.disk.value,
                    value: f64::from(d.percent),
                    message: format!(
                        "Disk {} at {:.0}% ({} of {} used, threshold {:.0}%)",
                        d.mount,
                        d.percent,
                        fmt_bytes(d.used),
                        fmt_bytes(d.total),
                        st.disk.value
                    ),
                    urgency: Urgency::Normal,
                    icon: "drive-harddisk",
                });
            }
        }
        if st.battery_low.enabled {
            if let Some(b) = &s.battery {
                out.push(Check {
                    key: "battery".into(),
                    kind: "battery",
                    hit: b.discharging && f64::from(b.percent) < st.battery_low.value,
                    value: f64::from(b.percent),
                    message: format!("Battery at {:.0}% and discharging (threshold {:.0}%)", b.percent, st.battery_low.value),
                    urgency: Urgency::Critical,
                    icon: "battery-caution",
                });
            }
        }
        out
    }

    /// Applies sustain + cooldown; returns the checks that should fire now.
    fn evaluate(&mut self, s: &Sample) -> Vec<Check> {
        let sustain = self.settings.sustain_samples.max(1);
        let cooldown = self.settings.cooldown_secs;
        let now = s.ts;
        let checks = self.checks(s);
        let mut fired = Vec::new();
        for c in checks {
            let cond = self.conditions.entry(c.key.clone()).or_default();
            if !c.hit {
                cond.consecutive = 0;
                continue;
            }
            cond.consecutive = cond.consecutive.saturating_add(1);
            if cond.consecutive < sustain {
                continue;
            }
            let cooled = cond.last_fired.map_or(true, |t| now.saturating_sub(t) >= cooldown);
            if !cooled {
                continue;
            }
            cond.last_fired = Some(now);
            fired.push(c);
        }
        fired
    }
}

fn fmt_bytes(b: u64) -> String {
    const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
    const MIB: f64 = 1024.0 * 1024.0;
    let b = b as f64;
    if b >= GIB {
        format!("{:.1} GiB", b / GIB)
    } else {
        format!("{:.0} MiB", b / MIB)
    }
}

fn push_event(ev: AlertEvent) {
    let mut h = SHARED.history.lock().unwrap();
    h.push_front(ev);
    while h.len() > HISTORY_CAP {
        h.pop_back();
    }
}

// ── Worker loop ─────────────────────────────────────────────────────────

fn run(ctx: ModuleCtx, settings: Settings, stop: Arc<AtomicBool>) {
    let interval = settings.interval_secs.max(1);
    let mut sampler = Sampler::new();
    let mut eval = Evaluator::new(settings);
    // Two CPU refreshes are needed for a meaningful usage figure.
    std::thread::sleep(sysinfo::MINIMUM_CPU_UPDATE_INTERVAL);

    while !stop.load(Ordering::Relaxed) {
        let sample = sampler.sample();
        for c in eval.evaluate(&sample) {
            if let Err(e) = notify::send("Prism alert", &c.message, c.icon, c.urgency) {
                eprintln!("[alerts] notification failed: {e}");
            }
            let ev = AlertEvent { ts: sample.ts, kind: c.kind.to_string(), message: c.message, value: c.value };
            (ctx.emit)("module:alerts:event", serde_json::to_value(&ev).unwrap_or(Value::Null));
            push_event(ev);
        }
        (ctx.emit)("module:alerts:sample", serde_json::to_value(&sample).unwrap_or(Value::Null));
        *SHARED.latest.lock().unwrap() = Some(sample);

        // Sleep in ≤1 s slices so `stop` is prompt.
        for _ in 0..interval {
            if stop.load(Ordering::Relaxed) {
                return;
            }
            std::thread::sleep(Duration::from_secs(1));
        }
    }
}

impl Module for Alerts {
    fn manifest(&self) -> &'static ModuleManifest {
        &MANIFEST
    }

    fn start(&self, ctx: &ModuleCtx) -> Result<(), String> {
        self.stop();
        let settings: Settings = crate::modules::state::settings_for("alerts");
        let stop = Arc::new(AtomicBool::new(false));
        let handle = std::thread::Builder::new()
            .name("prism-alerts".into())
            .spawn({
                let ctx = ctx.clone();
                let stop = stop.clone();
                move || run(ctx, settings, stop)
            })
            .map_err(|e| format!("failed to spawn alerts thread: {e}"))?;
        *self.worker.lock().unwrap() = Some(Worker { stop, handle });
        SHARED.running.store(true, Ordering::Relaxed);
        Ok(())
    }

    fn stop(&self) {
        let worker = self.worker.lock().unwrap().take();
        if let Some(w) = worker {
            w.stop.store(true, Ordering::Relaxed);
            let _ = w.handle.join();
        }
        SHARED.running.store(false, Ordering::Relaxed);
    }

    fn popover_state(&self) -> Value {
        let sample = SHARED.latest.lock().unwrap().clone();
        let last_event = SHARED.history.lock().unwrap().front().cloned();
        json!({
            "sample": sample,
            "last_event": last_event,
            "running": SHARED.running.load(Ordering::Relaxed),
        })
    }
}

// ── Tauri commands ──────────────────────────────────────────────────────

#[tauri::command]
pub fn alerts_latest() -> Result<Sample, String> {
    if !SHARED.running.load(Ordering::Relaxed) {
        return Err("alerts module is not running".into());
    }
    SHARED.latest.lock().unwrap().clone().ok_or_else(|| "no sample yet".into())
}

#[tauri::command]
pub fn alerts_history() -> Vec<AlertEvent> {
    SHARED.history.lock().unwrap().iter().cloned().collect()
}

#[tauri::command]
pub fn alerts_clear_history() {
    SHARED.history.lock().unwrap().clear();
}

#[tauri::command]
pub fn alerts_test_notification() -> Result<(), String> {
    notify::send(
        "Prism alert (test)",
        "Alerts are working. Real alerts look like this.",
        "dialog-information",
        Urgency::Normal,
    )
    .map(|_| ())
}
