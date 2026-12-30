//! Port Manager: listening TCP/UDP ports with owning process, and kill.
//!
//! Data comes from `ss -ltnup` (listening sockets, TCP + UDP, numeric, with
//! owning process). Process details are filled in from `/proc/<pid>`. Kill
//! goes through the `kill` binary (no libc dependency) and is refused for
//! anything the current user does not own.

use crate::modules::{Category, Module, ModuleManifest, Permission, PopoverWidget, Requirement};
use crate::system::run;
use once_cell::sync::Lazy;
use regex::Regex;
use serde::Serialize;
use serde_json::{json, Value};
use std::fs;
use std::os::unix::fs::MetadataExt;

pub static MANIFEST: ModuleManifest = ModuleManifest {
    id: "port-manager",
    name: "Port Manager",
    description: "See every listening port, which process owns it, and stop it.",
    category: Category::Tools,
    version: "0.1.0",
    background: false,
    requires: &[Requirement::Binary("ss")],
    permissions: &[Permission::ProcessKill, Permission::FilesRead("/proc")],
    touches: &[],
    popover: Some(PopoverWidget { tab: Category::Tools, component: "port-manager" }),
    route: "port-manager",
};

#[derive(Default)]
pub struct PortManager;

impl Module for PortManager {
    fn manifest(&self) -> &'static ModuleManifest {
        &MANIFEST
    }

    fn popover_state(&self) -> Value {
        let ports = list().unwrap_or_default();
        let count = ports.len();
        let top: Vec<&PortEntry> = ports.iter().take(6).collect();
        json!({ "count": count, "ports": top })
    }
}

// ── Data ────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct PortEntry {
    /// "tcp" or "udp".
    pub proto: String,
    /// Bind address as printed by `ss` (e.g. `127.0.0.1`, `[::]`, `*`).
    pub local_addr: String,
    pub port: u16,
    /// Who can reach the socket, derived from `local_addr`:
    /// `"all"` for wildcard binds (`0.0.0.0`, `[::]`, `*`), `"local"` for
    /// loopback (`127.x`, `[::1]`), `"other"` for a specific address.
    pub scope: String,
    pub pid: Option<u32>,
    /// Process name as reported by `ss` (comm).
    pub process: Option<String>,
    /// First ~120 chars of `/proc/<pid>/cmdline`.
    pub cmdline: Option<String>,
    /// Whether the owning process runs as the current user (and so may be
    /// killed by this module). `false` when the pid is unknown, which is
    /// what `ss` reports for sockets owned by other users.
    pub user_owned: bool,
}

const CMDLINE_MAX: usize = 120;

/// `("name",pid=123,fd=4)` — one per process sharing the socket.
static PROC_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r#"\("([^"]*)",pid=(\d+),fd=\d+\)"#).expect("valid regex"));

fn current_uid() -> Option<u32> {
    fs::metadata("/proc/self").ok().map(|m| m.uid())
}

/// Real uid of a process from `/proc/<pid>/status`.
fn process_uid(pid: u32) -> Option<u32> {
    let status = fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
    let line = status.lines().find(|l| l.starts_with("Uid:"))?;
    line.split_whitespace().nth(1)?.parse().ok()
}

fn is_user_owned(pid: u32, uid: Option<u32>) -> bool {
    match (uid, process_uid(pid)) {
        (Some(me), Some(them)) => me == them,
        _ => false,
    }
}

fn process_cmdline(pid: u32) -> Option<String> {
    let raw = fs::read(format!("/proc/{pid}/cmdline")).ok()?;
    let text = String::from_utf8_lossy(&raw).replace('\0', " ");
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    if text.chars().count() > CMDLINE_MAX {
        let cut: String = text.chars().take(CMDLINE_MAX).collect();
        Some(format!("{}…", cut.trim_end()))
    } else {
        Some(text.to_string())
    }
}

/// Split `ss`'s local-address column into (address, port). Handles
/// `127.0.0.1:80`, `[::]:22`, `*:443`, `0.0.0.0%virbr0:67`.
fn split_addr_port(s: &str) -> Option<(String, u16)> {
    let idx = s.rfind(':')?;
    let port = s[idx + 1..].parse().ok()?;
    Some((s[..idx].to_string(), port))
}

/// Classify a bind address as printed by `ss` (see `PortEntry::scope`).
/// An interface suffix (`0.0.0.0%virbr0`) is ignored: the bind is still a
/// wildcard on that interface.
fn scope_of(addr: &str) -> &'static str {
    let base = addr.split('%').next().unwrap_or(addr);
    let base = base.trim_start_matches('[').trim_end_matches(']');
    match base {
        "*" | "0.0.0.0" | "::" => "all",
        "::1" => "local",
        _ if base.starts_with("127.") => "local",
        _ => "other",
    }
}

fn parse_ss(output: &str, uid: Option<u32>) -> Vec<PortEntry> {
    let mut entries: Vec<PortEntry> = Vec::new();
    for line in output.lines().skip(1) {
        let mut cols = line.split_whitespace();
        let proto = match cols.next() {
            Some(p @ ("tcp" | "udp")) => p.to_string(),
            _ => continue,
        };
        // State Recv-Q Send-Q
        let (_state, _recv, _send) = (cols.next(), cols.next(), cols.next());
        let Some(local) = cols.next() else { continue };
        let Some((local_addr, port)) = split_addr_port(local) else { continue };

        let procs: Vec<(String, u32)> = match line.find("users:(") {
            Some(i) => PROC_RE
                .captures_iter(&line[i..])
                .filter_map(|c| Some((c[1].to_string(), c[2].parse().ok()?)))
                .collect(),
            None => Vec::new(),
        };

        let scope = scope_of(&local_addr).to_string();

        if procs.is_empty() {
            entries.push(PortEntry {
                proto,
                local_addr,
                port,
                scope,
                pid: None,
                process: None,
                cmdline: None,
                user_owned: false,
            });
            continue;
        }
        for (name, pid) in procs {
            entries.push(PortEntry {
                proto: proto.clone(),
                local_addr: local_addr.clone(),
                port,
                scope: scope.clone(),
                pid: Some(pid),
                process: Some(name),
                cmdline: process_cmdline(pid),
                user_owned: is_user_owned(pid, uid),
            });
        }
    }

    entries.sort_by(|a, b| {
        (a.port, &a.proto, &a.local_addr, a.pid).cmp(&(b.port, &b.proto, &b.local_addr, b.pid))
    });
    entries.dedup_by(|a, b| {
        a.proto == b.proto && a.local_addr == b.local_addr && a.port == b.port && a.pid == b.pid
    });
    entries
}

fn list() -> Result<Vec<PortEntry>, String> {
    let out = run("ss", &["-ltnup"])?;
    Ok(parse_ss(&out, current_uid()))
}

fn kill(pid: u32, force: bool) -> Result<(), String> {
    if pid <= 1 {
        return Err("refusing to signal pid 0/1".into());
    }
    if pid == std::process::id() {
        return Err("refusing to kill Prism itself".into());
    }
    if process_uid(pid).is_none() {
        return Err(format!("process {pid} no longer exists"));
    }
    if !is_user_owned(pid, current_uid()) {
        return Err(format!("process {pid} is not owned by you"));
    }
    let sig = if force { "-KILL" } else { "-TERM" };
    run("kill", &[sig, &pid.to_string()]).map(|_| ())
}

// ── Tauri commands ──────────────────────────────────────────────────────

#[tauri::command]
pub fn port_manager_list() -> Result<Vec<PortEntry>, String> {
    list()
}

#[tauri::command]
pub fn port_manager_kill(pid: u32, force: bool) -> Result<(), String> {
    kill(pid, force)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "\
Netid State  Recv-Q Send-Q Local Address:Port  Peer Address:PortProcess
udp   UNCONN 0      0            0.0.0.0:5353       0.0.0.0:*
udp   UNCONN 0      0     0.0.0.0%virbr0:67         0.0.0.0:*
udp   UNCONN 0      0                  *:47998            *:*    users:((\"wl-copy\",pid=18940,fd=51))
tcp   LISTEN 0      128             [::]:22            [::]:*
tcp   LISTEN 0      4096  [fd7a:115c::a7a]:51708         [::]:*
tcp   LISTEN 0      4096               *:8080             *:*    users:((\"nginx\",pid=200,fd=6),(\"nginx\",pid=201,fd=6))
tcp   LISTEN 0      4096       127.0.0.1:8080       0.0.0.0:*    users:((\"nginx\",pid=200,fd=7))
";

    #[test]
    fn parses_addresses_ports_and_processes() {
        let e = parse_ss(SAMPLE, None);
        // 7 lines, one of which names two pids sharing a socket.
        assert_eq!(e.len(), 8);
        assert_eq!(e[0].port, 22);
        assert_eq!(e[0].local_addr, "[::]");
        assert_eq!(e[1].port, 67);
        assert_eq!(e[1].local_addr, "0.0.0.0%virbr0");
        let v6 = e.iter().find(|x| x.port == 51708).unwrap();
        assert_eq!(v6.local_addr, "[fd7a:115c::a7a]");
        let shared: Vec<_> = e.iter().filter(|x| x.port == 8080 && x.local_addr == "*").collect();
        assert_eq!(shared.len(), 2);
        assert_eq!(shared[0].pid, Some(200));
        assert_eq!(shared[1].pid, Some(201));
        assert_eq!(shared[0].process.as_deref(), Some("nginx"));
        let wl = e.iter().find(|x| x.port == 47998).unwrap();
        assert_eq!(wl.proto, "udp");
        assert_eq!(wl.pid, Some(18940));
    }

    #[test]
    fn dedupes_identical_rows() {
        let doubled = format!("{SAMPLE}{}", SAMPLE.lines().skip(1).collect::<Vec<_>>().join("\n"));
        assert_eq!(parse_ss(&doubled, None).len(), 8);
    }

    /// Read-only smoke test against the real `ss`; run with `--ignored`.
    #[test]
    #[ignore]
    fn lists_live_ports() {
        let e = list().expect("ss runs");
        for p in &e {
            println!("{p:?}");
        }
        assert!(e.windows(2).all(|w| w[0].port <= w[1].port));
        assert!(e.iter().any(|p| p.user_owned && p.cmdline.is_some()));
    }

    #[test]
    fn scopes() {
        assert_eq!(scope_of("*"), "all");
        assert_eq!(scope_of("0.0.0.0"), "all");
        assert_eq!(scope_of("[::]"), "all");
        assert_eq!(scope_of("0.0.0.0%virbr0"), "all");
        assert_eq!(scope_of("127.0.0.1"), "local");
        assert_eq!(scope_of("127.0.0.53%lo"), "local");
        assert_eq!(scope_of("[::1]"), "local");
        assert_eq!(scope_of("192.168.1.10"), "other");
        assert_eq!(scope_of("[fd7a:115c::a7a]"), "other");

        let e = parse_ss(SAMPLE, None);
        let by_port = |p: u16| e.iter().find(|x| x.port == p).unwrap();
        assert_eq!(by_port(22).scope, "all");
        assert_eq!(by_port(67).scope, "all");
        assert_eq!(by_port(51708).scope, "other");
        let lo = e.iter().find(|x| x.port == 8080 && x.local_addr == "127.0.0.1").unwrap();
        assert_eq!(lo.scope, "local");
    }

    #[test]
    fn split_addr() {
        assert_eq!(split_addr_port("*:80"), Some(("*".into(), 80)));
        assert_eq!(split_addr_port("[::1]:443"), Some(("[::1]".into(), 443)));
        assert_eq!(split_addr_port("nonsense"), None);
    }
}
