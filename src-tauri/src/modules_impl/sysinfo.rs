//! System Info: CPU / GPU / memory / disk / temperature / uptime for the
//! tray popover's System tab, with a short sampled history for sparklines.
//!
//! Sources: `sysinfo` for CPU %, memory and disks; `/proc/meminfo` for the
//! cached/buffers breakdown; `/proc/pressure/memory` (PSI) for memory
//! pressure; `/sys/class/hwmon` for CPU (k10temp/coretemp/zenpower) and GPU
//! (amdgpu) temperatures; `/sys/class/drm/card*/device/gpu_busy_percent`
//! for AMD GPU load (NVIDIA/Intel report `None`).

use crate::modules::{state, Category, Module, ModuleCtx, ModuleManifest, Permission, PopoverWidget};
use once_cell::sync::Lazy;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::VecDeque;
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;
use sysinfo::{Disks, System};

pub static MANIFEST: ModuleManifest = ModuleManifest {
    id: "sysinfo",
    name: "System",
    description: "Live CPU, GPU, memory, disk, temperature and uptime in the tray popover.",
    category: Category::System,
    version: "0.2.0",
    background: true,
    requires: &[],
    permissions: &[Permission::FilesRead("/proc, /sys")],
    touches: &[],
    popover: Some(PopoverWidget { tab: Category::System, component: "sysinfo" }),
    route: "monitor",
};

const HISTORY_LEN: usize = 90; // 3 minutes at 2 s

// ── Settings (Monitor page) ─────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Blocks {
    pub temperatures: bool,
    pub cpu: bool,
    pub gpu: bool,
    pub memory: bool,
    pub storage: bool,
    pub uptime: bool,
    pub graphs: bool,
}

impl Default for Blocks {
    fn default() -> Self {
        Self { temperatures: true, cpu: true, gpu: true, memory: true, storage: true, uptime: true, graphs: true }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// 1, 2 or 5.
    pub interval_secs: u64,
    pub fahrenheit: bool,
    /// Usage metrics drawn as small bars inside the tray icon, in order:
    /// any of "cpu", "gpu", "mem", "disk" (max 3). Empty = plain icon.
    pub tray_metrics: Vec<String>,
    pub blocks: Blocks,
}

impl Default for Settings {
    fn default() -> Self {
        Self { interval_secs: 2, fahrenheit: false, tray_metrics: vec![], blocks: Blocks::default() }
    }
}

// ── Tray pixmap: tiny usage bars ────────────────────────────────────────

const PIX: i32 = 22;

fn bar_color(pct: f32) -> [u8; 4] {
    // ARGB
    if pct >= 90.0 { [255, 0xd6, 0x45, 0x45] } else if pct >= 75.0 { [255, 0xd9, 0x9a, 0x1b] } else { [255, 0x5b, 0x8d, 0xef] }
}

/// Render up to three vertical bars (CPU/GPU/mem/disk) into a 22×22 ARGB32
/// (big-endian) pixmap for the StatusNotifierItem. Transparent background.
pub fn render_bars(values: &[f32]) -> crate::tray::Pixmap {
    let n = values.len().clamp(1, 3) as i32;
    let (bw, gap, top, bottom) = (5, 2, 2, 20);
    let total = n * bw + (n - 1) * gap;
    let x0 = (PIX - total) / 2;
    let mut px = vec![0u8; (PIX * PIX * 4) as usize];
    let put = |px: &mut Vec<u8>, x: i32, y: i32, c: [u8; 4]| {
        if (0..PIX).contains(&x) && (0..PIX).contains(&y) {
            let i = ((y * PIX + x) * 4) as usize;
            px[i..i + 4].copy_from_slice(&c);
        }
    };
    for (k, v) in values.iter().take(3).enumerate() {
        let v = v.clamp(0.0, 100.0);
        let bx = x0 + k as i32 * (bw + gap);
        let h = bottom - top;
        let filled = ((v / 100.0) * h as f32).round() as i32;
        let col = bar_color(v);
        for y in top..bottom {
            for x in bx..bx + bw {
                let c = if y >= bottom - filled { col } else { [70, 255, 255, 255] };
                put(&mut px, x, y, c);
            }
        }
    }
    (PIX, PIX, px)
}

fn update_tray(settings: &Settings, snap: &Snapshot) {
    if settings.tray_metrics.is_empty() {
        crate::tray::set_pixmap(None);
        return;
    }
    let root = snap.disks.iter().find(|d| d.mount == "/").or(snap.disks.first());
    let vals: Vec<f32> = settings
        .tray_metrics
        .iter()
        .take(3)
        .filter_map(|m| match m.as_str() {
            "cpu" => Some(snap.cpu_percent),
            "gpu" => snap.gpu_percent,
            "mem" => Some(if snap.mem_total > 0 { snap.mem_used as f32 / snap.mem_total as f32 * 100.0 } else { 0.0 }),
            "disk" => root.map(|d| if d.total > 0 { d.used as f32 / d.total as f32 * 100.0 } else { 0.0 }),
            _ => None,
        })
        .collect();
    if vals.is_empty() {
        crate::tray::set_pixmap(None);
    } else {
        crate::tray::set_pixmap(Some(render_bars(&vals)));
    }
}

#[derive(Serialize, Clone)]
pub struct DiskInfo {
    pub mount: String,
    pub used: u64,
    pub total: u64,
}

#[derive(Serialize, Clone)]
pub struct Snapshot {
    pub cpu_percent: f32,
    pub cpu_count: usize,
    pub gpu_percent: Option<f32>,
    pub cpu_temp: Option<f32>,
    pub gpu_temp: Option<f32>,
    pub mem_used: u64,
    pub mem_total: u64,
    pub mem_available: u64,
    pub mem_cached: u64,
    pub mem_buffers: u64,
    pub swap_used: u64,
    pub swap_total: u64,
    /// PSI "some avg10" for memory, as a percent of time stalled.
    pub mem_pressure: Option<f32>,
    /// "normal" | "elevated" | "high"
    pub mem_pressure_label: String,
    pub uptime_secs: u64,
    pub load_avg: [f64; 3],
    pub hostname: Option<String>,
    pub kernel: Option<String>,
    pub disks: Vec<DiskInfo>,
    /// Oldest → newest, up to `HISTORY_LEN` entries each.
    pub history: History,
    /// Echoed so the widget can honour block/unit preferences.
    pub settings: Settings,
}

#[derive(Serialize, Clone, Default)]
pub struct History {
    pub cpu: Vec<f32>,
    pub gpu: Vec<f32>,
    pub mem: Vec<f32>,
}

#[derive(Default)]
struct Shared {
    latest: Mutex<Option<Snapshot>>,
    cpu_hist: Mutex<VecDeque<f32>>,
    gpu_hist: Mutex<VecDeque<f32>>,
    mem_hist: Mutex<VecDeque<f32>>,
}

static SHARED: Lazy<Shared> = Lazy::new(Shared::default);

struct Worker {
    stop: Arc<AtomicBool>,
    handle: JoinHandle<()>,
}

#[derive(Default)]
pub struct SystemInfo {
    worker: Mutex<Option<Worker>>,
}

// ── Readers ─────────────────────────────────────────────────────────────

fn read_num<P: AsRef<Path>>(p: P) -> Option<f32> {
    fs::read_to_string(p).ok()?.trim().parse::<f32>().ok()
}

fn gpu_busy_percent() -> Option<f32> {
    let rd = fs::read_dir("/sys/class/drm").ok()?;
    let mut cards: Vec<_> = rd
        .flatten()
        .filter(|e| {
            let n = e.file_name();
            let n = n.to_string_lossy();
            n.starts_with("card") && !n.contains('-')
        })
        .map(|e| e.path())
        .collect();
    cards.sort();
    cards.into_iter().find_map(|c| read_num(c.join("device/gpu_busy_percent")))
}

/// Walk hwmon devices and return (cpu_temp, gpu_temp) in °C.
fn hwmon_temps() -> (Option<f32>, Option<f32>) {
    let mut cpu = None;
    let mut gpu = None;
    let Ok(rd) = fs::read_dir("/sys/class/hwmon") else { return (None, None) };
    for e in rd.flatten() {
        let dir = e.path();
        let name = fs::read_to_string(dir.join("name")).unwrap_or_default().trim().to_string();
        let labelled = |wanted: &[&str]| -> Option<f32> {
            // Find temp<N>_label matching any wanted label, read temp<N>_input.
            let rd = fs::read_dir(&dir).ok()?;
            for f in rd.flatten() {
                let fname = f.file_name();
                let fname = fname.to_string_lossy();
                if let Some(idx) = fname.strip_prefix("temp").and_then(|s| s.strip_suffix("_label")) {
                    let label = fs::read_to_string(f.path()).unwrap_or_default().trim().to_lowercase();
                    if wanted.iter().any(|w| label == *w) {
                        return read_num(dir.join(format!("temp{idx}_input"))).map(|v| v / 1000.0);
                    }
                }
            }
            None
        };
        let first = || read_num(dir.join("temp1_input")).map(|v| v / 1000.0);
        match name.as_str() {
            "k10temp" | "zenpower" => cpu = cpu.or(labelled(&["tctl", "tdie"]).or_else(first)),
            "coretemp" => cpu = cpu.or(labelled(&["package id 0"]).or_else(first)),
            "amdgpu" => gpu = gpu.or(labelled(&["edge"]).or_else(first)),
            "nouveau" | "i915" | "xe" => gpu = gpu.or(first()),
            _ => {}
        }
    }
    (cpu, gpu)
}

fn meminfo() -> (u64, u64, u64) {
    let mut avail = 0;
    let mut cached = 0;
    let mut buffers = 0;
    if let Ok(s) = fs::read_to_string("/proc/meminfo") {
        for line in s.lines() {
            let mut it = line.split_whitespace();
            let (Some(k), Some(v)) = (it.next(), it.next()) else { continue };
            let kb: u64 = v.parse().unwrap_or(0);
            match k {
                "MemAvailable:" => avail = kb * 1024,
                "Cached:" => cached = kb * 1024,
                "Buffers:" => buffers = kb * 1024,
                _ => {}
            }
        }
    }
    (avail, cached, buffers)
}

fn mem_pressure() -> Option<f32> {
    let s = fs::read_to_string("/proc/pressure/memory").ok()?;
    let line = s.lines().find(|l| l.starts_with("some"))?;
    line.split_whitespace()
        .find_map(|t| t.strip_prefix("avg10=").and_then(|v| v.parse::<f32>().ok()))
}

fn pressure_label(p: Option<f32>, available: u64, total: u64) -> String {
    let avail_pct = if total > 0 { available as f32 / total as f32 * 100.0 } else { 100.0 };
    match p {
        Some(v) if v >= 20.0 => "high",
        Some(v) if v >= 5.0 => "elevated",
        _ if avail_pct < 8.0 => "high",
        _ if avail_pct < 15.0 => "elevated",
        _ => "normal",
    }
    .to_string()
}

struct Sampler {
    sys: System,
}

impl Sampler {
    fn new() -> Self {
        let mut sys = System::new();
        sys.refresh_cpu_usage();
        sys.refresh_memory();
        std::thread::sleep(sysinfo::MINIMUM_CPU_UPDATE_INTERVAL);
        Self { sys }
    }

    fn sample(&mut self, settings: &Settings) -> Snapshot {
        self.sys.refresh_cpu_usage();
        self.sys.refresh_memory();
        let (cpu_temp, gpu_temp) = hwmon_temps();
        let (mem_available, mem_cached, mem_buffers) = meminfo();
        let mem_total = self.sys.total_memory();
        let mem_used = self.sys.used_memory();
        let pressure = mem_pressure();
        let disks = Disks::new_with_refreshed_list()
            .iter()
            .filter(|d| {
                let m = d.mount_point().to_string_lossy();
                !m.starts_with("/boot") && !m.starts_with("/run") && !m.starts_with("/var/lib/flatpak") && d.total_space() > 0
            })
            .map(|d| DiskInfo {
                mount: d.mount_point().to_string_lossy().into_owned(),
                used: d.total_space() - d.available_space(),
                total: d.total_space(),
            })
            .collect();
        let la = System::load_average();
        let cpu_percent = self.sys.global_cpu_usage();
        let gpu_percent = gpu_busy_percent();

        push(&SHARED.cpu_hist, cpu_percent);
        push(&SHARED.gpu_hist, gpu_percent.unwrap_or(0.0));
        push(&SHARED.mem_hist, if mem_total > 0 { mem_used as f32 / mem_total as f32 * 100.0 } else { 0.0 });

        Snapshot {
            cpu_percent,
            cpu_count: self.sys.cpus().len(),
            gpu_percent,
            cpu_temp,
            gpu_temp,
            mem_used,
            mem_total,
            mem_available,
            mem_cached,
            mem_buffers,
            swap_used: self.sys.used_swap(),
            swap_total: self.sys.total_swap(),
            mem_pressure: pressure,
            mem_pressure_label: pressure_label(pressure, mem_available, mem_total),
            uptime_secs: System::uptime(),
            load_avg: [la.one, la.five, la.fifteen],
            hostname: System::host_name(),
            kernel: System::kernel_version(),
            disks,
            history: History {
                cpu: SHARED.cpu_hist.lock().unwrap().iter().copied().collect(),
                gpu: SHARED.gpu_hist.lock().unwrap().iter().copied().collect(),
                mem: SHARED.mem_hist.lock().unwrap().iter().copied().collect(),
            },
            settings: settings.clone(),
        }
    }
}

fn push(q: &Mutex<VecDeque<f32>>, v: f32) {
    let mut q = q.lock().unwrap();
    q.push_back(v);
    while q.len() > HISTORY_LEN {
        q.pop_front();
    }
}

// ── Module ──────────────────────────────────────────────────────────────

impl Module for SystemInfo {
    fn manifest(&self) -> &'static ModuleManifest {
        &MANIFEST
    }

    fn start(&self, _ctx: &ModuleCtx) -> Result<(), String> {
        self.stop();
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let handle = std::thread::Builder::new()
            .name("prism-sysinfo".into())
            .spawn(move || {
                let settings: Settings = state::settings_for(MANIFEST.id);
                let every = Duration::from_secs(settings.interval_secs.clamp(1, 10));
                let mut s = Sampler::new();
                while !flag.load(Ordering::Relaxed) {
                    let snap = s.sample(&settings);
                    update_tray(&settings, &snap);
                    *SHARED.latest.lock().unwrap() = Some(snap);
                    let mut slept = Duration::ZERO;
                    while slept < every && !flag.load(Ordering::Relaxed) {
                        std::thread::sleep(Duration::from_millis(250));
                        slept += Duration::from_millis(250);
                    }
                }
                crate::tray::set_pixmap(None);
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

#[tauri::command]
pub fn sysinfo_snapshot() -> Result<Value, String> {
    let m = crate::modules::HOST.module("sysinfo").ok_or("sysinfo module missing")?;
    Ok(m.popover_state())
}
