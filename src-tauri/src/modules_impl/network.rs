//! Network: download / upload speed of the active interface, which apps hold
//! connections, local address and session totals for the tray popover's
//! System tab.
//!
//! Sources (all read-only): `/proc/net/dev` for byte counters (sampled every
//! second); `ip -j route show default` to find the active interface;
//! `ip -j -4 addr show dev <if>` for the local IPv4; `/sys/class/net/<if>/
//! wireless` to tell Wi-Fi from Ethernet; `nmcli -t -f active,ssid dev wifi`
//! for the SSID (best effort); `ss -tunpH` every five seconds for the
//! per-process connection count (only the user's own processes are
//! attributed without root, which is what we want).

use crate::modules::{state, Category, Module, ModuleCtx, ModuleManifest, Permission, PopoverWidget};
use once_cell::sync::Lazy;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, VecDeque};
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

pub static MANIFEST: ModuleManifest = ModuleManifest {
    id: "network",
    name: "Network",
    description: "Download and upload speed, which apps have connections, local address, session totals.",
    category: Category::System,
    version: "0.1.0",
    background: true,
    requires: &[],
    permissions: &[
        Permission::FilesRead("/proc/net, /sys/class/net"),
        Permission::Network("speed test, only when you press the button"),
    ],
    touches: &[],
    popover: Some(PopoverWidget { tab: Category::System, component: "network" }),
    route: "network",
};

/// Samples kept per direction: 60 s at one sample per second.
const HISTORY_LEN: usize = 60;
const SAMPLE_EVERY: Duration = Duration::from_secs(1);
const APPS_EVERY: Duration = Duration::from_secs(5);
const MAX_APPS: usize = 5;

// ── Settings ────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Interface to watch; empty = the interface of the default IPv4 route.
    pub interface: String,
    /// Show bit/s instead of B/s.
    pub bits: bool,
    /// Page opened by the Speed test button.
    pub speed_test_url: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self { interface: String::new(), bits: false, speed_test_url: "https://fast.com".into() }
    }
}

// ── Snapshot ────────────────────────────────────────────────────────────

#[derive(Debug, Serialize, Clone, PartialEq)]
pub struct AppConns {
    pub name: String,
    pub connections: u32,
}

#[derive(Serialize, Clone, Default)]
pub struct History {
    /// Bytes per second, oldest → newest, up to `HISTORY_LEN` entries.
    pub down: Vec<f64>,
    pub up: Vec<f64>,
}

#[derive(Serialize, Clone)]
pub struct Snapshot {
    pub iface: String,
    /// "Wi-Fi" | "Ethernet" | "VPN"
    pub kind: String,
    pub ssid: Option<String>,
    pub ipv4: Option<String>,
    pub down_bps: f64,
    pub up_bps: f64,
    pub history: History,
    /// Bytes moved since the module first started this app session.
    pub session_rx: u64,
    pub session_tx: u64,
    /// Processes with established sockets, most connections first (≤ 5).
    /// `None` until the first `ss` run has completed.
    pub apps: Option<Vec<AppConns>>,
    /// Every non-loopback interface on the machine, for the settings page.
    pub interfaces: Vec<String>,
    /// Pre-formatted for convenience (honours `settings.bits`).
    pub down_text: String,
    pub up_text: String,
    /// Nice-rounded sparkline ceiling in B/s and its label.
    pub scale_max: f64,
    pub scale_text: String,
    pub settings: Settings,
}

#[derive(Default)]
struct Shared {
    latest: Mutex<Option<Snapshot>>,
    down_hist: Mutex<VecDeque<f64>>,
    up_hist: Mutex<VecDeque<f64>>,
    /// (iface, rx, tx) session totals; reset when the watched interface changes.
    session: Mutex<Option<(String, u64, u64)>>,
}

static SHARED: Lazy<Shared> = Lazy::new(Shared::default);

struct Worker {
    stop: Arc<AtomicBool>,
    handle: JoinHandle<()>,
}

#[derive(Default)]
pub struct Network {
    worker: Mutex<Option<Worker>>,
}

// ── Readers ─────────────────────────────────────────────────────────────

/// Byte counters per interface from `/proc/net/dev`, loopback excluded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Counters {
    pub iface: String,
    pub rx_bytes: u64,
    pub tx_bytes: u64,
}

/// Parse the text of `/proc/net/dev`. The first two lines are headers; each
/// data line is `  name: rx_bytes rx_packets … (8 fields) tx_bytes …`.
pub fn parse_proc_net_dev(s: &str) -> Vec<Counters> {
    s.lines()
        .filter_map(|line| {
            let (name, rest) = line.split_once(':')?;
            let name = name.trim();
            if name.is_empty() || name == "lo" {
                return None;
            }
            let f: Vec<&str> = rest.split_whitespace().collect();
            if f.len() < 9 {
                return None;
            }
            Some(Counters { iface: name.to_string(), rx_bytes: f[0].parse().ok()?, tx_bytes: f[8].parse().ok()? })
        })
        .collect()
}

fn read_counters() -> Vec<Counters> {
    fs::read_to_string("/proc/net/dev").map(|s| parse_proc_net_dev(&s)).unwrap_or_default()
}

/// Interface of the default IPv4 route (`ip -j route show default`).
pub fn default_route_iface() -> Option<String> {
    let out = crate::system::run("ip", &["-j", "route", "show", "default"]).ok()?;
    parse_default_route(&out)
}

fn parse_default_route(json: &str) -> Option<String> {
    let v: Value = serde_json::from_str(json).ok()?;
    v.as_array()?.iter().find_map(|r| r.get("dev")?.as_str().map(str::to_string))
}

/// Which interface to watch: the configured one if it exists, else the
/// default route's, else the non-loopback one with the most received bytes.
pub fn pick_iface(configured: &str, counters: &[Counters], default_route: Option<&str>) -> Option<String> {
    let has = |n: &str| counters.iter().any(|c| c.iface == n);
    if !configured.is_empty() && has(configured) {
        return Some(configured.to_string());
    }
    if let Some(d) = default_route.filter(|d| has(d)) {
        return Some(d.to_string());
    }
    counters.iter().max_by_key(|c| c.rx_bytes).map(|c| c.iface.clone())
}

/// "VPN" for tunnel-ish names, "Wi-Fi" when the kernel exposes a wireless
/// directory, "Ethernet" otherwise.
pub fn iface_kind(name: &str) -> &'static str {
    if is_vpn_name(name) {
        "VPN"
    } else if Path::new("/sys/class/net").join(name).join("wireless").exists() {
        "Wi-Fi"
    } else {
        "Ethernet"
    }
}

pub fn is_vpn_name(name: &str) -> bool {
    ["tailscale", "wg", "tun", "tap", "proton", "nordlynx", "ppp"].iter().any(|p| name.starts_with(p))
}

fn local_ipv4(iface: &str) -> Option<String> {
    let out = crate::system::run("ip", &["-j", "-4", "addr", "show", "dev", iface]).ok()?;
    parse_local_ipv4(&out)
}

fn parse_local_ipv4(json: &str) -> Option<String> {
    let v: Value = serde_json::from_str(json).ok()?;
    v.as_array()?
        .iter()
        .filter_map(|l| l.get("addr_info")?.as_array())
        .flatten()
        .find_map(|a| a.get("local")?.as_str().map(str::to_string))
}

fn active_ssid() -> Option<String> {
    let out = crate::system::run("nmcli", &["-t", "-f", "active,ssid", "dev", "wifi"]).ok()?;
    parse_ssid(&out)
}

fn parse_ssid(s: &str) -> Option<String> {
    s.lines().find_map(|l| l.strip_prefix("yes:")).map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

/// Every non-loopback interface under `/sys/class/net`, sorted.
pub fn list_interfaces() -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir("/sys/class/net")
        .map(|rd| rd.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n != "lo").collect())
        .unwrap_or_default();
    v.sort();
    v
}

/// Established sockets per process name from `ss -tunpH` output, most first.
/// Lines without a `users:` column (sockets of other users) are skipped.
pub fn parse_ss(out: &str) -> Vec<AppConns> {
    let mut counts: HashMap<String, u32> = HashMap::new();
    for line in out.lines() {
        let mut f = line.split_whitespace();
        let (Some(_proto), Some(state)) = (f.next(), f.next()) else { continue };
        if state != "ESTAB" {
            continue;
        }
        let Some(users) = line.find("users:(").map(|i| &line[i + "users:(".len()..]) else { continue };
        // users:(("name",pid=1,fd=2),("other",pid=3,fd=4))
        let mut rest = users;
        while let Some(i) = rest.find("(\"") {
            let after = &rest[i + 2..];
            let Some(end) = after.find("\",") else { break };
            let name = &after[..end];
            if !name.is_empty() {
                *counts.entry(name.to_string()).or_insert(0) += 1;
            }
            rest = &after[end + 2..];
        }
    }
    let mut v: Vec<AppConns> = counts.into_iter().map(|(name, connections)| AppConns { name, connections }).collect();
    v.sort_by(|a, b| b.connections.cmp(&a.connections).then_with(|| a.name.cmp(&b.name)));
    v.truncate(MAX_APPS);
    v
}

fn apps_using_network() -> Vec<AppConns> {
    crate::system::run("ss", &["-tunpH"]).map(|o| parse_ss(&o)).unwrap_or_default()
}

// ── Formatting ──────────────────────────────────────────────────────────

/// Human rate. Bytes: `835 B/s`, `12 KB/s`, `1.3 MB/s`; bits: ×8 and
/// `b/s`, `Kb/s`, `Mb/s`, `Gb/s`. Decimal (1000) multiples, as networks use.
pub fn format_rate(bytes_per_sec: f64, bits: bool) -> String {
    let (v, unit) = if bits { (bytes_per_sec * 8.0, "b/s") } else { (bytes_per_sec, "B/s") };
    let v = v.max(0.0);
    if v < 1000.0 {
        format!("{} {unit}", v.round() as u64)
    } else if v < 1_000_000.0 {
        format!("{} K{unit}", (v / 1000.0).round() as u64)
    } else if v < 1_000_000_000.0 {
        format!("{:.1} M{unit}", v / 1_000_000.0)
    } else {
        format!("{:.1} G{unit}", v / 1_000_000_000.0)
    }
}

/// Human byte total for the session row: `260 KB`, `13 MB`, `1.2 GB`.
pub fn format_bytes(b: u64) -> String {
    let b = b as f64;
    if b < 1000.0 {
        format!("{} B", b as u64)
    } else if b < 1_000_000.0 {
        format!("{} KB", (b / 1000.0).round() as u64)
    } else if b < 1_000_000_000.0 {
        format!("{} MB", (b / 1_000_000.0).round() as u64)
    } else {
        format!("{:.1} GB", b / 1_000_000_000.0)
    }
}

/// Round a value up to the next 1 / 2 / 5 × 10ⁿ step, with a floor of
/// 1 000 so an idle link still shows a sensible "1 KB/s" ceiling.
pub fn nice_max(v: f64) -> f64 {
    if !v.is_finite() || v <= 1000.0 {
        return 1000.0;
    }
    let exp = v.log10().floor();
    let base = 10f64.powf(exp);
    let m = v / base;
    let step = if m <= 1.0 {
        1.0
    } else if m <= 2.0 {
        2.0
    } else if m <= 5.0 {
        5.0
    } else {
        10.0
    };
    step * base
}

// ── Sampler ─────────────────────────────────────────────────────────────

struct Sampler {
    settings: Settings,
    iface: Option<String>,
    kind: String,
    ipv4: Option<String>,
    ssid: Option<String>,
    interfaces: Vec<String>,
    last: Option<(Counters, Instant)>,
    apps: Option<Vec<AppConns>>,
    last_apps: Option<Instant>,
    last_meta: Option<Instant>,
}

impl Sampler {
    fn new(settings: Settings) -> Self {
        Self {
            settings,
            iface: None,
            kind: "Ethernet".into(),
            ipv4: None,
            ssid: None,
            interfaces: list_interfaces(),
            last: None,
            apps: None,
            last_apps: None,
            last_meta: None,
        }
    }

    /// Resolve the interface and refresh address / SSID (every 30 s).
    fn refresh_meta(&mut self, counters: &[Counters]) {
        let due = self.last_meta.map(|t| t.elapsed() >= Duration::from_secs(30)).unwrap_or(true);
        if !due {
            return;
        }
        self.last_meta = Some(Instant::now());
        let route = default_route_iface();
        let picked = pick_iface(&self.settings.interface, counters, route.as_deref());
        if picked != self.iface {
            self.iface = picked;
            self.last = None;
        }
        self.interfaces = list_interfaces();
        if let Some(i) = &self.iface {
            self.kind = iface_kind(i).to_string();
            self.ipv4 = local_ipv4(i);
            self.ssid = if self.kind == "Wi-Fi" { active_ssid() } else { None };
        } else {
            self.kind = "Ethernet".into();
            self.ipv4 = None;
            self.ssid = None;
        }
    }

    fn sample(&mut self) -> Option<Snapshot> {
        let counters = read_counters();
        self.refresh_meta(&counters);
        let iface = self.iface.clone()?;
        let now = Instant::now();
        let cur = counters.into_iter().find(|c| c.iface == iface)?;

        let (down_bps, up_bps) = match &self.last {
            Some((prev, t)) if prev.iface == cur.iface => {
                let dt = now.duration_since(*t).as_secs_f64().max(0.001);
                (
                    cur.rx_bytes.saturating_sub(prev.rx_bytes) as f64 / dt,
                    cur.tx_bytes.saturating_sub(prev.tx_bytes) as f64 / dt,
                )
            }
            _ => (0.0, 0.0),
        };

        // Session totals: delta accumulation so a counter reset or an
        // interface change never produces a huge jump.
        {
            let mut s = SHARED.session.lock().unwrap();
            let (rx_d, tx_d) = match &self.last {
                Some((prev, _)) if prev.iface == cur.iface => {
                    (cur.rx_bytes.saturating_sub(prev.rx_bytes), cur.tx_bytes.saturating_sub(prev.tx_bytes))
                }
                _ => (0, 0),
            };
            match s.as_mut() {
                Some((i, rx, tx)) if *i == cur.iface => {
                    *rx += rx_d;
                    *tx += tx_d;
                }
                _ => *s = Some((cur.iface.clone(), 0, 0)),
            }
        }
        let (session_rx, session_tx) = SHARED.session.lock().unwrap().as_ref().map(|(_, rx, tx)| (*rx, *tx)).unwrap_or((0, 0));

        if self.last.is_some() {
            push(&SHARED.down_hist, down_bps);
            push(&SHARED.up_hist, up_bps);
        }
        self.last = Some((cur, now));

        if self.last_apps.map(|t| t.elapsed() >= APPS_EVERY).unwrap_or(true) {
            self.apps = Some(apps_using_network());
            self.last_apps = Some(now);
        }

        let history = History {
            down: SHARED.down_hist.lock().unwrap().iter().copied().collect(),
            up: SHARED.up_hist.lock().unwrap().iter().copied().collect(),
        };
        let peak = history.down.iter().chain(history.up.iter()).copied().fold(0.0, f64::max);
        let scale_max = nice_max(peak);

        Some(Snapshot {
            iface,
            kind: self.kind.clone(),
            ssid: self.ssid.clone(),
            ipv4: self.ipv4.clone(),
            down_bps,
            up_bps,
            history,
            session_rx,
            session_tx,
            apps: self.apps.clone(),
            interfaces: self.interfaces.clone(),
            down_text: format_rate(down_bps, self.settings.bits),
            up_text: format_rate(up_bps, self.settings.bits),
            scale_max,
            scale_text: format_rate(scale_max, self.settings.bits),
            settings: self.settings.clone(),
        })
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

impl Module for Network {
    fn manifest(&self) -> &'static ModuleManifest {
        &MANIFEST
    }

    fn start(&self, _ctx: &ModuleCtx) -> Result<(), String> {
        self.stop();
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let handle = std::thread::Builder::new()
            .name("prism-network".into())
            .spawn(move || {
                let settings: Settings = state::settings_for(MANIFEST.id);
                let mut s = Sampler::new(settings);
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
pub fn network_snapshot() -> Option<Snapshot> {
    SHARED.latest.lock().unwrap().clone()
}

#[tauri::command]
pub fn network_interfaces() -> Vec<String> {
    list_interfaces()
}

/// Open the configured speed-test page in the default browser. There is no
/// CLI speed-test tool on this machine (no `speedtest`, `speedtest-cli` or
/// `fast`), so the test runs in the browser; this is the only time the
/// module touches the network. `xdg-open` is run on a detached thread so a
/// slow browser launch never blocks the UI.
#[tauri::command]
pub fn network_speed_test() -> Result<(), String> {
    let settings: Settings = state::settings_for(MANIFEST.id);
    let url = settings.speed_test_url.trim().to_string();
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return Err("Speed test URL must start with http:// or https://".into());
    }
    std::thread::Builder::new()
        .name("prism-network-open".into())
        .spawn(move || {
            if let Err(e) = crate::system::run("xdg-open", &[&url]) {
                eprintln!("[network] xdg-open failed: {e}");
            }
        })
        .map_err(|e| e.to_string())?;
    Ok(())
}

// ── Tests ───────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    const PROC_NET_DEV: &str = "\
Inter-|   Receive                                                |  Transmit
 face |bytes    packets errs drop fifo frame compressed multicast|bytes    packets errs drop fifo colls carrier compressed
    lo: 18597141   42045    0    0    0     0          0         0 18597141   42045    0    0    0     0       0          0
  eno1: 7704001550 14161920    0    0    0     0          0     28979 193332692186 203281296    0    0    0     0       0          0
tailscale0:    1234       5    0    0    0     0          0         0     5678      6    0    0    0     0       0          0
";

    #[test]
    fn parses_proc_net_dev_and_skips_headers_and_lo() {
        let c = parse_proc_net_dev(PROC_NET_DEV);
        assert_eq!(c.len(), 2, "lo and the two header lines are dropped: {c:?}");
        assert_eq!(c[0], Counters { iface: "eno1".into(), rx_bytes: 7_704_001_550, tx_bytes: 193_332_692_186 });
        assert_eq!(c[1], Counters { iface: "tailscale0".into(), rx_bytes: 1234, tx_bytes: 5678 });
    }

    #[test]
    fn picks_interface_in_priority_order() {
        let c = parse_proc_net_dev(PROC_NET_DEV);
        assert_eq!(pick_iface("tailscale0", &c, Some("eno1")).as_deref(), Some("tailscale0"));
        // Configured but absent → fall through to the default route.
        assert_eq!(pick_iface("wlan9", &c, Some("eno1")).as_deref(), Some("eno1"));
        // No route → busiest interface.
        assert_eq!(pick_iface("", &c, None).as_deref(), Some("eno1"));
        assert_eq!(pick_iface("", &[], None), None);
    }

    #[test]
    fn parses_ip_json() {
        let route = r#"[{"dst":"default","gateway":"192.0.2.1","dev":"eno1","protocol":"dhcp","prefsrc":"192.0.2.10","metric":100,"flags":[]}]"#;
        assert_eq!(parse_default_route(route).as_deref(), Some("eno1"));
        assert_eq!(parse_default_route("[]"), None);
        assert_eq!(parse_default_route("not json"), None);

        let addr = r#"[{"ifindex":2,"ifname":"eno1","addr_info":[{"family":"inet","local":"192.0.2.10","prefixlen":24}]}]"#;
        assert_eq!(parse_local_ipv4(addr).as_deref(), Some("192.0.2.10"));
        assert_eq!(parse_local_ipv4(r#"[{"ifname":"x","addr_info":[]}]"#), None);
    }

    #[test]
    fn parses_nmcli_ssid() {
        assert_eq!(parse_ssid("no:Other\nyes:Home Net\nno:Cafe\n").as_deref(), Some("Home Net"));
        assert_eq!(parse_ssid("no:Other\n"), None);
        assert_eq!(parse_ssid(""), None);
    }

    #[test]
    fn classifies_vpn_names() {
        assert!(is_vpn_name("tailscale0"));
        assert!(is_vpn_name("wg0"));
        assert!(is_vpn_name("tun0"));
        assert!(!is_vpn_name("eno1"));
        assert!(!is_vpn_name("wlan0"));
        assert_eq!(iface_kind("tailscale0"), "VPN");
    }

    #[test]
    fn formats_rates() {
        assert_eq!(format_rate(835.0, false), "835 B/s");
        assert_eq!(format_rate(0.0, false), "0 B/s");
        assert_eq!(format_rate(3_400.0, false), "3 KB/s");
        assert_eq!(format_rate(835_000.0, false), "835 KB/s");
        assert_eq!(format_rate(1_000_000.0, false), "1.0 MB/s");
        assert_eq!(format_rate(1_340_000.0, false), "1.3 MB/s");
        assert_eq!(format_rate(2_500_000_000.0, false), "2.5 GB/s");
        // bits: ×8
        assert_eq!(format_rate(100.0, true), "800 b/s");
        assert_eq!(format_rate(835_000.0, true), "6.7 Mb/s");
        assert_eq!(format_rate(3_400.0, true), "27 Kb/s");
        assert_eq!(format_rate(-5.0, false), "0 B/s");
    }

    #[test]
    fn formats_byte_totals() {
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(260_000), "260 KB");
        assert_eq!(format_bytes(13_400_000), "13 MB");
        assert_eq!(format_bytes(1_250_000_000), "1.2 GB");
    }

    #[test]
    fn nice_max_rounds_up_to_1_2_5_steps() {
        assert_eq!(nice_max(0.0), 1000.0);
        assert_eq!(nice_max(999.0), 1000.0);
        assert_eq!(nice_max(1000.0), 1000.0);
        assert_eq!(nice_max(1001.0), 2000.0);
        assert_eq!(nice_max(1500.0), 2000.0);
        assert_eq!(nice_max(2000.0), 2000.0);
        assert_eq!(nice_max(3000.0), 5000.0);
        assert_eq!(nice_max(5000.0), 5000.0);
        assert_eq!(nice_max(7000.0), 10_000.0);
        assert_eq!(nice_max(835_000.0), 1_000_000.0);
        assert_eq!(nice_max(1_200_000.0), 2_000_000.0);
        assert_eq!(nice_max(f64::NAN), 1000.0);
        assert_eq!(format_rate(nice_max(835_000.0), false), "1.0 MB/s");
    }

    #[test]
    fn parses_ss_output() {
        let out = "\
udp ESTAB 0      0      192.0.2.10%eno1:68        192.0.2.1:67
tcp ESTAB 0      0           192.0.2.10:48206   198.51.100.20:443   users:((\"chat\",pid=101,fd=10))
tcp ESTAB 0      0           192.0.2.10:50596   198.51.100.20:443   users:((\"chat\",pid=102,fd=10))
tcp ESTAB 0      0           192.0.2.10:34794 203.0.113.30:443   users:((\"Mail\",pid=103,fd=28))
tcp LISTEN 0     128               0.0.0.0:22          0.0.0.0:*     users:((\"sshd\",pid=1,fd=3))
tcp ESTAB 0      0           192.0.2.10:1234    10.0.0.1:443   users:((\"a\",pid=1,fd=3),(\"b\",pid=2,fd=4))
tcp ESTAB 0      0           192.0.2.10:1235    10.0.0.1:443   users:((\"b\",pid=2,fd=5))
";
        let apps = parse_ss(out);
        assert_eq!(
            apps,
            vec![
                AppConns { name: "b".into(), connections: 2 },
                AppConns { name: "chat".into(), connections: 2 },
                AppConns { name: "Mail".into(), connections: 1 },
                AppConns { name: "a".into(), connections: 1 },
            ]
        );
        assert!(parse_ss("").is_empty());
    }

    #[test]
    fn parse_ss_keeps_only_top_five() {
        let mut s = String::new();
        for i in 0..8 {
            for _ in 0..=i {
                s.push_str(&format!("tcp ESTAB 0 0 1.1.1.1:1 2.2.2.2:2 users:((\"p{i}\",pid=1,fd=1))\n"));
            }
        }
        let apps = parse_ss(&s);
        assert_eq!(apps.len(), MAX_APPS);
        assert_eq!(apps[0], AppConns { name: "p7".into(), connections: 8 });
        assert_eq!(apps[4], AppConns { name: "p3".into(), connections: 4 });
    }

    #[test]
    fn settings_default_and_partial() {
        let s: Settings = serde_json::from_value(serde_json::json!({})).unwrap();
        assert_eq!(s.interface, "");
        assert!(!s.bits);
        assert_eq!(s.speed_test_url, "https://fast.com");
        let s: Settings = serde_json::from_value(serde_json::json!({"bits": true})).unwrap();
        assert!(s.bits);
        assert_eq!(s.speed_test_url, "https://fast.com");
    }

    /// Reads the live machine once (read-only). `cargo test -- --ignored`.
    #[test]
    #[ignore]
    fn live_sample_once() {
        let counters = read_counters();
        assert!(!counters.is_empty(), "no interfaces in /proc/net/dev");
        let route = default_route_iface();
        let iface = pick_iface("", &counters, route.as_deref()).expect("an interface");
        println!("iface={iface} kind={} route={route:?} ipv4={:?}", iface_kind(&iface), local_ipv4(&iface));
        println!("apps={:?}", apps_using_network());
        let mut s = Sampler::new(Settings::default());
        let first = s.sample().expect("snapshot");
        std::thread::sleep(Duration::from_millis(1100));
        let second = s.sample().expect("snapshot");
        assert_eq!(first.iface, second.iface);
        assert!(second.down_bps >= 0.0 && second.up_bps >= 0.0);
        println!("down={} up={} scale={}", second.down_text, second.up_text, second.scale_text);
    }
}
