//! Disk sharing over Tailscale: which disks are shared, with whom, at what
//! level, and the background service (`prism-smbhost`) that publishes them.
//!
//! Prism never serves a file itself. It writes one private config file
//! (`~/.config/prism/sharing/shares.json`) and keeps a systemd **user** service
//! running that re-reads it (see the myDrive fork's `daemon.go`). The service
//! writes `status.json` beside it, which is what the UI shows.
//!
//! **People, not one shared login.** Everyone allowed in is a *person*, a
//! Tailscale user, with their own password and their own access to each shared
//! disk: none, read-only, or read-and-change. The service keeps one SMB server
//! per person and sends each connection to that person's server by Tailscale
//! identity, so a password opens only that person's disks, at that person's
//! level. Changing one person never disturbs anyone else.
//!
//! Safety rules, all enforced here and not left to the UI:
//!
//! * Data disks under `/mnt`, `/media` or `/run/media` share on a plain switch.
//!   Any other real disk (`/`, `/home`, `/boot`) is *sensitive*: it can be
//!   shared, but adding it, or giving anyone read-and-change on it, needs an
//!   explicit confirmation that the backend itself checks. `/proc`, `/sys`,
//!   `/dev`, `/run` and `/tmp` are never offered.
//! * A share is a mounted disk Prism has just seen in the disk list, never a
//!   path from the UI.
//! * New shares, and newly allowed people, start read-only.
//! * Only people on the tailnet can connect, and only those the owner allows.
//!
//! Taking access away, or switching a disk off, really stops it: that person's
//! server is rebuilt without it.

use crate::modules_impl::disks::{disks_refresh, disks_snapshot};
use crate::system::run;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;

const SERVICE: &str = "prism-smbhost.service";
const FEATURE: &str = "disk-sharing";
const SHAREABLE_ROOTS: &[&str] = &["/mnt/", "/media/", "/run/media/"];
/// The login name every share uses; the password is the person's own.
const LOGIN_NAME: &str = "mydrive";

/// Serialises every read-modify-write of the config and the service.
static LOCK: Mutex<()> = Mutex::new(());

// ── Config (shared with the daemon) ─────────────────────────────────────

/// What one person may do with one disk. Having no entry means no access.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum Access {
    #[serde(rename = "ro")]
    Read,
    #[serde(rename = "rw")]
    Write,
}

impl Access {
    fn as_str(self) -> &'static str {
        match self {
            Access::Read => "ro",
            Access::Write => "rw",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Share {
    pub name: String,
    pub folder: String,
    /// A system or home disk the owner explicitly chose to share. The daemon
    /// only accepts a drive's top folder (`/`) when this is set.
    #[serde(default)]
    pub system: bool,
    /// Old configs kept "writable" on the share itself, for everyone. Read once
    /// to migrate, never written back.
    #[serde(default, rename = "writable", skip_serializing)]
    legacy_writable: bool,
}

/// One person allowed in, identified by their Tailscale user id.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Person {
    pub id: u64,
    pub password: String,
    /// Share name → level. A share with no entry is not offered to them.
    #[serde(default)]
    pub access: BTreeMap<String, Access>,
}

/// The daemon's config file. The daemon ignores `enabled`; it is Prism's own
/// switch for the whole service.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Config {
    #[serde(default = "yes")]
    enabled: bool,
    #[serde(default)]
    people: Vec<Person>,
    #[serde(default)]
    shares: Vec<Share>,
    // Old single-login fields: read once to migrate, never written back.
    #[serde(default, skip_serializing)]
    password: String,
    #[serde(default, skip_serializing)]
    allowed_users: Vec<u64>,
    #[serde(default, skip_serializing)]
    open_users: Vec<u64>,
    #[serde(default, skip_serializing)]
    open_password: String,
}

fn yes() -> bool {
    true
}

impl Default for Config {
    fn default() -> Self {
        Self {
            enabled: true,
            people: vec![],
            shares: vec![],
            password: String::new(),
            allowed_users: vec![],
            open_users: vec![],
            open_password: String::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct DaemonStatus {
    #[serde(default)]
    pub running: bool,
    #[serde(default)]
    pub host: Option<String>,
    #[serde(default)]
    pub shares: Vec<String>,
    #[serde(default)]
    pub error: Option<String>,
}

fn sharing_dir() -> Option<PathBuf> {
    Some(dirs::config_dir()?.join("prism").join("sharing"))
}
fn config_path() -> Option<PathBuf> {
    Some(sharing_dir()?.join("shares.json"))
}
fn status_path() -> Option<PathBuf> {
    Some(sharing_dir()?.join("status.json"))
}
fn unit_path() -> Option<PathBuf> {
    Some(dirs::config_dir()?.join("systemd").join("user").join(SERVICE))
}

fn load() -> Config {
    config_path().and_then(|p| fs::read_to_string(p).ok()).and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

/// Write a file only its owner can read: the config holds passwords.
fn write_private(path: &Path, contents: &str) -> Result<(), String> {
    let dir = path.parent().ok_or("no directory")?;
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let tmp = path.with_extension("tmp");
    {
        use std::io::Write;
        let mut f = fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&tmp).map_err(|e| e.to_string())?;
        f.write_all(contents.as_bytes()).map_err(|e| e.to_string())?;
    }
    fs::rename(&tmp, path).map_err(|e| e.to_string())
}

fn save(cfg: &Config) -> Result<(), String> {
    let path = config_path().ok_or("no config directory")?;
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o700));
    }
    write_private(&path, &serde_json::to_string_pretty(cfg).map_err(|e| e.to_string())?)
}

fn read_status() -> Option<DaemonStatus> {
    serde_json::from_str(&fs::read_to_string(status_path()?).ok()?).ok()
}

// ── Passwords ───────────────────────────────────────────────────────────

fn base64url(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity(data.len() * 4 / 3 + 2);
    for chunk in data.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = (b[0] as u32) << 16 | (b[1] as u32) << 8 | b[2] as u32;
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        if chunk.len() > 1 {
            out.push(T[(n >> 6) as usize & 63] as char);
        }
        if chunk.len() > 2 {
            out.push(T[n as usize & 63] as char);
        }
    }
    out
}

fn new_password() -> Result<String, String> {
    let mut bytes = [0u8; 24];
    fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut bytes)).map_err(|e| format!("no random source: {e}"))?;
    Ok(base64url(&bytes))
}

// ── Which disks, and what they are called ───────────────────────────────

/// What may be shared, and how carefully.
///
/// `Ok(false)`: a data disk in one of the usual places, shared on a plain
/// switch. `Ok(true)`: a *sensitive* disk, meaning any other real disk
/// (`/`, `/home`, `/boot`…): it can be shared, but it holds keys, passwords
/// and settings, so adding it, or letting anyone change files on it, needs an
/// explicit confirmation. `Err`: not a disk at all.
fn classify(mount: &str) -> Result<bool, String> {
    let p = Path::new(mount);
    if !p.is_absolute() || p.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err("Not a usable mount point.".into());
    }
    if SHAREABLE_ROOTS.iter().any(|r| mount.starts_with(r) && mount.len() > r.len()) {
        return Ok(false);
    }
    const NEVER: &[&str] = &["/proc", "/sys", "/dev", "/run", "/tmp"];
    if NEVER.iter().any(|n| mount == *n || mount.starts_with(&format!("{n}/"))) {
        return Err("This is a temporary or system-internal location, not a disk.".into());
    }
    Ok(true)
}

const SYSTEM_CONFIRM: &str =
    "This is a system or home disk. Sharing it can expose passwords, SSH keys, browser data and settings, and letting someone change files on it can break the system. Confirm to continue.";

/// A sensitive disk needs a confirmation when it is added, and again whenever
/// someone is given read-and-change on it. Taking access away, renaming, or
/// leaving things as they are never does.
fn needs_system_confirmation(sensitive: bool, newly_shared: bool, newly_writable: bool) -> bool {
    sensitive && (newly_shared || newly_writable)
}

fn valid_share_name(n: &str) -> bool {
    let b = n.as_bytes();
    !b.is_empty()
        && b.len() <= 63
        && b[0].is_ascii_alphanumeric()
        && b.iter().all(|c| c.is_ascii_alphanumeric() || matches!(c, b' ' | b'_' | b'-'))
        && n.trim() == n
}

/// A share name from a disk's label, falling back to its mount point's name.
fn suggest_name(label: &str, mount: &str) -> String {
    if mount == "/" {
        return "root".to_string();
    }
    let from_mount = Path::new(mount).file_name().and_then(|n| n.to_str()).unwrap_or("");
    let source = if label.trim().is_empty() || label.starts_with('/') { from_mount } else { label };
    let cleaned: String = source.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '-' }).collect();
    let trimmed: String = cleaned.trim_matches('-').chars().take(40).collect();
    if trimmed.is_empty() || !trimmed.as_bytes()[0].is_ascii_alphanumeric() {
        "disk".to_string()
    } else {
        trimmed
    }
}

fn unique_name(base: &str, taken: &[&str]) -> String {
    if !taken.iter().any(|t| t.eq_ignore_ascii_case(base)) {
        return base.to_string();
    }
    (2..)
        .map(|n| format!("{base}-{n}"))
        .find(|candidate| !taken.iter().any(|t| t.eq_ignore_ascii_case(candidate)))
        .unwrap_or_else(|| base.to_string())
}

fn url_name(name: &str) -> String {
    name.replace(' ', "%20")
}

// ── Editing shares, people and access (pure, so they are tested) ────────

/// Does anyone have read-and-change on this share?
fn share_writable(cfg: &Config, name: &str) -> bool {
    cfg.people.iter().any(|p| p.access.get(name) == Some(&Access::Write))
}

/// Add a share for `folder`, or update the one that is there. A new share is
/// offered to everyone already allowed, read-only. `writable` sets everyone who
/// has the share to read-and-change (true) or read-only (false); it does not
/// give anyone access they didn't have.
fn upsert_share(cfg: &mut Config, folder: &str, writable: Option<bool>, name: Option<&str>, suggested: &str, system: bool) -> Result<(), String> {
    if let Some(n) = name {
        if !valid_share_name(n) {
            return Err("Use 1–63 letters, numbers, spaces, underscores or hyphens for the share name.".into());
        }
    }
    // Owned, so editing the shares below doesn't fight a borrow of them.
    let others: Vec<String> = cfg.shares.iter().filter(|s| s.folder != folder).map(|s| s.name.clone()).collect();
    if let Some(n) = name {
        if others.iter().any(|t| t.eq_ignore_ascii_case(n)) {
            return Err(format!("Another share is already called {n}."));
        }
    }
    if let Some(i) = cfg.shares.iter().position(|s| s.folder == folder) {
        let old = cfg.shares[i].name.clone();
        let new = name.map(str::to_string).unwrap_or_else(|| old.clone());
        if new != old {
            cfg.shares[i].name = new.clone();
            for p in &mut cfg.people {
                if let Some(a) = p.access.remove(&old) {
                    p.access.insert(new.clone(), a);
                }
            }
        }
        cfg.shares[i].system = system;
        if let Some(w) = writable {
            for p in &mut cfg.people {
                if let Some(a) = p.access.get_mut(&new) {
                    *a = if w { Access::Write } else { Access::Read };
                }
            }
        }
        return Ok(());
    }
    let chosen = match name {
        Some(n) => n.to_string(),
        None => unique_name(suggested, &others.iter().map(String::as_str).collect::<Vec<_>>()),
    };
    let level = if writable == Some(true) { Access::Write } else { Access::Read };
    for p in &mut cfg.people {
        p.access.insert(chosen.clone(), level);
    }
    cfg.shares.push(Share { name: chosen, folder: folder.to_string(), system, legacy_writable: false });
    Ok(())
}

fn remove_share(cfg: &mut Config, folder: &str) {
    if let Some(s) = cfg.shares.iter().find(|s| s.folder == folder).cloned() {
        for p in &mut cfg.people {
            p.access.remove(&s.name);
        }
    }
    cfg.shares.retain(|s| s.folder != folder);
}

/// Everyone shared with needs to exist as a person once there is something to
/// share; the owner always does, since they are always allowed.
fn ensure_owner(cfg: &mut Config, owner: Option<u64>, mut pw: impl FnMut() -> Result<String, String>) -> Result<(), String> {
    let Some(owner) = owner else { return Ok(()) };
    if cfg.shares.is_empty() || cfg.people.iter().any(|p| p.id == owner) {
        return Ok(());
    }
    let access = cfg.shares.iter().map(|s| (s.name.clone(), Access::Read)).collect();
    cfg.people.push(Person { id: owner, password: pw()?, access });
    Ok(())
}

/// Allow a person (starting read-only on everything shared, with a password of
/// their own) or take them off. The owner is always allowed and is never removed.
fn set_allowed(cfg: &mut Config, known: &[TailUser], id: u64, allowed: bool, mut pw: impl FnMut() -> Result<String, String>) -> Result<(), String> {
    let user = known.iter().find(|u| u.id == id).ok_or("That person isn't on your tailnet.")?;
    if user.is_you {
        return Ok(());
    }
    if allowed {
        if !cfg.people.iter().any(|p| p.id == id) {
            let access = cfg.shares.iter().map(|s| (s.name.clone(), Access::Read)).collect();
            cfg.people.push(Person { id, password: pw()?, access });
        }
    } else {
        cfg.people.retain(|p| p.id != id);
    }
    Ok(())
}

/// Set one person's level on one share (`None` takes access away).
fn set_access(cfg: &mut Config, id: u64, share: &str, level: Option<Access>) -> Result<(), String> {
    if !cfg.shares.iter().any(|s| s.name == share) {
        return Err("That disk isn't shared.".into());
    }
    let p = cfg.people.iter_mut().find(|p| p.id == id).ok_or("Allow this person first.")?;
    match level {
        Some(l) => {
            p.access.insert(share.to_string(), l);
        }
        None => {
            p.access.remove(share);
        }
    }
    Ok(())
}

/// One-time move from the old single shared login to people: the owner and
/// everyone who was allowed each get their own password and the old read/write
/// setting for each share. The old fields are cleared. Does nothing when the
/// owner can't be identified yet (Tailscale down), so it is retried later.
fn migrate(cfg: &mut Config, owner: Option<u64>, mut pw: impl FnMut() -> Result<String, String>) -> Result<bool, String> {
    let legacy = !cfg.password.is_empty() || !cfg.allowed_users.is_empty() || !cfg.open_users.is_empty();
    if !legacy || !cfg.people.is_empty() {
        // Nothing to migrate, or already people: just drop the stale fields.
        let had = legacy;
        cfg.password.clear();
        cfg.allowed_users.clear();
        cfg.open_users.clear();
        cfg.open_password.clear();
        return Ok(had);
    }
    let Some(owner) = owner else { return Ok(false) };
    let mut ids = vec![owner];
    for id in cfg.allowed_users.clone() {
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    let access: BTreeMap<String, Access> =
        cfg.shares.iter().map(|s| (s.name.clone(), if s.legacy_writable { Access::Write } else { Access::Read })).collect();
    for id in ids {
        cfg.people.push(Person { id, password: pw()?, access: access.clone() });
    }
    cfg.password.clear();
    cfg.allowed_users.clear();
    cfg.open_users.clear();
    cfg.open_password.clear();
    for s in &mut cfg.shares {
        s.legacy_writable = false;
    }
    Ok(true)
}

// ── The service ─────────────────────────────────────────────────────────

fn render_unit(binary: &Path, config: &Path) -> Result<String, String> {
    let bad = |s: &str| s.contains(['"', '%', '\n', '\r']);
    let (b, c) = (binary.to_string_lossy(), config.to_string_lossy());
    if bad(&b) || bad(&c) {
        return Err("The program or config path contains a character a service file can't hold.".into());
    }
    Ok(format!(
        "[Unit]\n\
         Description=Prism disk sharing (SMB over Tailscale)\n\
         StartLimitIntervalSec=0\n\
         \n\
         [Service]\n\
         Type=simple\n\
         ExecStart=\"{b}\" --config \"{c}\"\n\
         Restart=on-failure\n\
         RestartSec=5\n\
         NoNewPrivileges=yes\n\
         \n\
         [Install]\n\
         WantedBy=default.target\n"
    ))
}

fn systemctl(args: &[&str]) -> Result<String, String> {
    let mut all = vec!["--user"];
    all.extend_from_slice(args);
    run("systemctl", &all)
}

fn service_active() -> bool {
    systemctl(&["is-active", SERVICE]).map(|o| o.trim() == "active").unwrap_or(false)
}

/// Write the unit file if it is missing or out of date. True when it changed.
fn ensure_unit(binary: &Path) -> Result<bool, String> {
    let path = unit_path().ok_or("no config directory")?;
    let wanted = render_unit(binary, &config_path().ok_or("no config directory")?)?;
    if fs::read_to_string(&path).ok().as_deref() == Some(wanted.as_str()) {
        return Ok(false);
    }
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    fs::write(&path, wanted).map_err(|e| e.to_string())?;
    systemctl(&["daemon-reload"])?;
    Ok(true)
}

/// Make the service match the config: running while sharing is on and someone
/// has something to open, stopped and disabled otherwise.
fn apply(cfg: &Config) -> Result<(), String> {
    let something_to_open = cfg.people.iter().any(|p| !p.access.is_empty());
    if cfg.enabled && !cfg.shares.is_empty() && something_to_open {
        let binary = crate::setup::smbhost_path().ok_or("The SMB host (prism-smbhost) isn't installed.")?;
        let changed = ensure_unit(&binary)?;
        systemctl(&["enable", "--now", SERVICE])?;
        if changed && service_active() {
            systemctl(&["restart", SERVICE])?;
        }
    } else if unit_path().map(|p| p.exists()).unwrap_or(false) {
        // Stopping also withdraws the Tailscale route.
        let _ = systemctl(&["disable", "--now", SERVICE]);
    }
    Ok(())
}

// ── Tailscale people ────────────────────────────────────────────────────

/// Tailscale user ids can pass 2^53, which JavaScript can't hold exactly in a
/// number, so the UI always sees them as strings.
fn ser_id<S: serde::Serializer>(v: &u64, s: S) -> Result<S::Ok, S::Error> {
    s.serialize_str(&v.to_string())
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct TailUser {
    #[serde(serialize_with = "ser_id")]
    pub id: u64,
    pub login: String,
    pub devices: Vec<String>,
    /// The owner of this computer: always allowed, nothing to choose.
    pub is_you: bool,
    /// May connect at all (has a password and a server).
    pub allowed: bool,
    /// Disk (mount point) → `"ro"` or `"rw"`. A disk with no entry is not
    /// offered to this person.
    pub access: BTreeMap<String, String>,
}

fn parse_tail_users(json: &str) -> Result<Vec<TailUser>, String> {
    let v: Value = serde_json::from_str(json).map_err(|e| format!("tailscale status: {e}"))?;
    let me = v.get("Self").and_then(|s| s.get("UserID")).and_then(Value::as_u64).unwrap_or(0);
    let logins = v.get("User").and_then(Value::as_object);
    let login_of = |id: u64| {
        logins
            .and_then(|m| m.get(&id.to_string()))
            .and_then(|u| u.get("LoginName"))
            .and_then(Value::as_str)
            .unwrap_or("unknown")
            .to_string()
    };
    let mut users: Vec<TailUser> = Vec::new();
    let mut add = |id: u64, device: &str| {
        if id == 0 {
            return;
        }
        match users.iter_mut().find(|u| u.id == id) {
            Some(u) => u.devices.push(device.to_string()),
            None => users.push(TailUser {
                id,
                login: login_of(id),
                devices: vec![device.to_string()],
                is_you: id == me,
                allowed: id == me,
                access: BTreeMap::new(),
            }),
        }
    };
    if let Some(s) = v.get("Self") {
        add(me, s.get("HostName").and_then(Value::as_str).unwrap_or("this computer"));
    }
    if let Some(peers) = v.get("Peer").and_then(Value::as_object) {
        for p in peers.values() {
            let id = p.get("UserID").and_then(Value::as_u64).unwrap_or(0);
            add(id, p.get("HostName").and_then(Value::as_str).unwrap_or("device"));
        }
    }
    users.sort_by(|a, b| b.is_you.cmp(&a.is_you).then(a.login.cmp(&b.login)));
    for u in &mut users {
        u.devices.sort();
        u.devices.dedup();
    }
    Ok(users)
}

fn tail_users() -> Vec<TailUser> {
    run("tailscale", &["status", "--json"]).ok().and_then(|o| parse_tail_users(&o).ok()).unwrap_or_default()
}

fn owner_id(users: &[TailUser]) -> Option<u64> {
    users.iter().find(|u| u.is_you).map(|u| u.id)
}

/// Fill in what each person is currently allowed to do, by disk.
fn with_access(mut users: Vec<TailUser>, cfg: &Config) -> Vec<TailUser> {
    for u in &mut users {
        let person = cfg.people.iter().find(|p| p.id == u.id);
        u.allowed = u.is_you || person.is_some();
        u.access = person
            .map(|p| {
                cfg.shares
                    .iter()
                    .filter_map(|s| p.access.get(&s.name).map(|a| (s.folder.clone(), a.as_str().to_string())))
                    .collect()
            })
            .unwrap_or_default();
    }
    users
}

// ── State shown in the UI ───────────────────────────────────────────────

#[derive(Debug, Clone)]
struct DiskInfo {
    mount: String,
    label: String,
    fs_type: String,
    total: u64,
    internal: bool,
}

fn current_disks() -> Vec<DiskInfo> {
    let _ = disks_refresh();
    let mut seen = Vec::<String>::new();
    disks_snapshot()
        .map(|s| s.disks)
        .unwrap_or_default()
        .into_iter()
        .filter(|d| !d.mount.is_empty())
        .filter(|d| {
            let fresh = !seen.contains(&d.mount);
            seen.push(d.mount.clone());
            fresh
        })
        .map(|d| DiskInfo { mount: d.mount, label: d.name, fs_type: d.fs_type, total: d.total, internal: d.internal })
        .collect()
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct DiskShare {
    pub mount: String,
    pub label: String,
    pub fs_type: String,
    pub total: u64,
    pub internal: bool,
    pub eligible: bool,
    /// A system or home disk: shareable, but only after an explicit confirmation.
    pub sensitive: bool,
    /// Why this disk can't be shared, when it can't.
    pub reason: Option<String>,
    pub shared: bool,
    /// Somebody can change files on it.
    pub writable: bool,
    /// The share's name now, or the one it would get.
    pub share_name: String,
    /// `smb://host/name` to open on another computer, once it is live.
    pub address: Option<String>,
    /// The service reports it as published right now.
    pub live: bool,
}

fn disk_rows(disks: &[DiskInfo], cfg: &Config, status: Option<&DaemonStatus>) -> Vec<DiskShare> {
    let taken: Vec<&str> = cfg.shares.iter().map(|s| s.name.as_str()).collect();
    disks
        .iter()
        .map(|d| {
            let existing = cfg.shares.iter().find(|s| s.folder == d.mount);
            let check = classify(&d.mount);
            let share_name = match existing {
                Some(s) => s.name.clone(),
                None => unique_name(&suggest_name(&d.label, &d.mount), &taken),
            };
            let live = existing.map(|s| status.map(|st| st.running && st.shares.iter().any(|n| n == &s.name)).unwrap_or(false)).unwrap_or(false);
            let host = status.and_then(|s| s.host.clone());
            DiskShare {
                mount: d.mount.clone(),
                label: d.label.clone(),
                fs_type: d.fs_type.clone(),
                total: d.total,
                internal: d.internal,
                eligible: check.is_ok(),
                sensitive: check.as_ref().copied().unwrap_or(false),
                reason: check.err(),
                shared: existing.is_some(),
                writable: existing.map(|s| share_writable(cfg, &s.name)).unwrap_or(false),
                address: if live { host.map(|h| format!("smb://{h}/{}", url_name(&share_name))) } else { None },
                share_name,
                live,
            }
        })
        .collect()
}

#[derive(Debug, Clone, Serialize)]
pub struct SharingState {
    /// Prism's switch for the whole sharing service.
    pub service_enabled: bool,
    pub service_active: bool,
    pub host_installed: bool,
    /// The login name every share uses; the password is the person's own.
    pub login: String,
    /// Setup items that stop sharing from working at all.
    pub blocked_by: Vec<String>,
    /// Setup items Prism can't verify; sharing is allowed but worth a look.
    pub warnings: Vec<String>,
    pub status: Option<DaemonStatus>,
    pub disks: Vec<DiskShare>,
    /// Everyone on the tailnet, with what each is allowed to do.
    pub users: Vec<TailUser>,
}

fn build_state() -> SharingState {
    let cfg = load();
    let status = read_status();
    let (blocked_by, warnings) = crate::setup::feature_blockers(FEATURE);
    SharingState {
        service_enabled: cfg.enabled,
        service_active: service_active(),
        host_installed: crate::setup::smbhost_path().is_some(),
        login: LOGIN_NAME.to_string(),
        blocked_by,
        warnings,
        disks: disk_rows(&current_disks(), &cfg, status.as_ref()),
        status,
        users: with_access(tail_users(), &cfg),
    }
}

// ── Commands ────────────────────────────────────────────────────────────

/// Load the config, moving an old single-login one to people if needed.
fn load_migrated() -> Result<Config, String> {
    let mut cfg = load();
    let owner = owner_id(&tail_users());
    if migrate(&mut cfg, owner, new_password)? {
        save(&cfg)?;
        // A running service still holds the old config shape (and maybe the
        // old program); restart it so it reads the new one.
        if service_active() {
            let _ = systemctl(&["restart", SERVICE]);
        }
    }
    Ok(cfg)
}

/// Save, apply and report. A failure to start still leaves the choice saved,
/// so the UI can say what is wrong without losing what the user set.
fn commit(mut cfg: Config) -> Result<SharingState, String> {
    ensure_owner(&mut cfg, owner_id(&tail_users()), new_password)?;
    for p in &mut cfg.people {
        if p.password.len() < 16 {
            p.password = new_password()?;
        }
    }
    save(&cfg)?;
    let applied = apply(&cfg);
    let state = build_state();
    applied.map(|_| state).map_err(|e| format!("Saved, but sharing couldn't start: {e}"))
}

#[tauri::command]
pub async fn sharing_state() -> Result<SharingState, String> {
    crate::setup::blocking(|| {
        // The first look after an upgrade moves the old login to people.
        let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _ = load_migrated();
        drop(_guard);
        build_state()
    })
    .await
}

#[tauri::command]
pub async fn sharing_set_share(
    mount: String,
    enabled: bool,
    writable: Option<bool>,
    name: Option<String>,
    confirm_system: Option<bool>,
) -> Result<SharingState, String> {
    crate::setup::blocking(move || -> Result<SharingState, String> {
        let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut cfg = load_migrated()?;
        if enabled {
            // Only a mounted disk Prism can see right now, never a path from the UI.
            let disk = current_disks().into_iter().find(|d| d.mount == mount).ok_or("That disk isn't mounted right now.")?;
            let sensitive = classify(&disk.mount)?;
            let (hard, _) = crate::setup::feature_blockers(FEATURE);
            if !hard.is_empty() {
                return Err(format!("Finish setup first: {}.", hard.join(", ")));
            }
            let existing = cfg.shares.iter().find(|s| s.folder == disk.mount).map(|s| s.name.clone());
            let was_writable = existing.as_deref().map(|n| share_writable(&cfg, n)).unwrap_or(false);
            if needs_system_confirmation(sensitive, existing.is_none(), writable == Some(true) && !was_writable) && confirm_system != Some(true) {
                return Err(SYSTEM_CONFIRM.into());
            }
            let suggested = suggest_name(&disk.label, &disk.mount);
            upsert_share(&mut cfg, &disk.mount, writable, name.as_deref(), &suggested, sensitive)?;
        } else {
            remove_share(&mut cfg, &mount);
        }
        commit(cfg)
    })
    .await?
}

#[tauri::command]
pub async fn sharing_set_service(enabled: bool) -> Result<SharingState, String> {
    crate::setup::blocking(move || -> Result<SharingState, String> {
        let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut cfg = load_migrated()?;
        cfg.enabled = enabled;
        commit(cfg)
    })
    .await?
}

/// Allow a person or take them off. A newly allowed person gets a password of
/// their own and read-only access to everything shared; adjust per disk with
/// `sharing_set_access`.
#[tauri::command]
pub async fn sharing_set_user(id: String, allowed: bool) -> Result<SharingState, String> {
    crate::setup::blocking(move || -> Result<SharingState, String> {
        let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let id: u64 = id.parse().map_err(|_| "Not a valid person id.".to_string())?;
        let mut cfg = load_migrated()?;
        set_allowed(&mut cfg, &tail_users(), id, allowed, new_password)?;
        commit(cfg)
    })
    .await?
}

/// Set one person's level on one disk: `"none"`, `"ro"` or `"rw"`. Giving
/// read-and-change on a system or home disk needs `confirm_system`.
#[tauri::command]
pub async fn sharing_set_access(id: String, mount: String, level: String, confirm_system: Option<bool>) -> Result<SharingState, String> {
    crate::setup::blocking(move || -> Result<SharingState, String> {
        let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let id: u64 = id.parse().map_err(|_| "Not a valid person id.".to_string())?;
        let want = match level.as_str() {
            "none" => None,
            "ro" => Some(Access::Read),
            "rw" => Some(Access::Write),
            _ => return Err("Choose none, read-only or read-and-change.".into()),
        };
        let mut cfg = load_migrated()?;
        let share = cfg.shares.iter().find(|s| s.folder == mount).cloned().ok_or("That disk isn't shared.")?;
        let was = cfg.people.iter().find(|p| p.id == id).and_then(|p| p.access.get(&share.name).copied());
        if needs_system_confirmation(share.system, false, want == Some(Access::Write) && was != Some(Access::Write)) && confirm_system != Some(true) {
            return Err(SYSTEM_CONFIRM.into());
        }
        set_access(&mut cfg, id, &share.name, want)?;
        commit(cfg)
    })
    .await?
}

/// A person's password, shown only when asked for; the polled state never
/// carries it.
#[tauri::command]
pub async fn sharing_password(id: String) -> Result<String, String> {
    crate::setup::blocking(move || -> Result<String, String> {
        let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let id: u64 = id.parse().map_err(|_| "Not a valid person id.".to_string())?;
        let cfg = load_migrated()?;
        cfg.people.iter().find(|p| p.id == id).map(|p| p.password.clone()).ok_or_else(|| "Allow this person first.".to_string())
    })
    .await?
}

/// A fresh password for one person. Only their devices have to sign in again.
#[tauri::command]
pub async fn sharing_new_password(id: String) -> Result<SharingState, String> {
    crate::setup::blocking(move || -> Result<SharingState, String> {
        let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let id: u64 = id.parse().map_err(|_| "Not a valid person id.".to_string())?;
        let mut cfg = load_migrated()?;
        let p = cfg.people.iter_mut().find(|p| p.id == id).ok_or("Allow this person first.")?;
        p.password = new_password()?;
        commit(cfg)
    })
    .await?
}

// ── Tests ───────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    fn pw() -> Result<String, String> {
        Ok("generated-password-123".to_string())
    }

    fn share(name: &str, folder: &str) -> Share {
        Share { name: name.into(), folder: folder.into(), system: false, legacy_writable: false }
    }

    fn person(id: u64, access: &[(&str, Access)]) -> Person {
        Person { id, password: "x".repeat(20), access: access.iter().map(|(n, a)| (n.to_string(), *a)).collect() }
    }

    fn cfg(shares: &[(&str, &str)], people: Vec<Person>) -> Config {
        Config { people, shares: shares.iter().map(|(n, f)| share(n, f)).collect(), ..Config::default() }
    }

    fn people() -> Vec<TailUser> {
        let u = |id: u64, you: bool| TailUser {
            id,
            login: format!("u{id}"),
            devices: vec![],
            is_you: you,
            allowed: you,
            access: BTreeMap::new(),
        };
        vec![u(1, true), u(2, false), u(3, false)]
    }

    #[test]
    fn base64url_matches_known_vectors() {
        assert_eq!(base64url(b"foobar"), "Zm9vYmFy");
        assert_eq!(base64url(b"fo"), "Zm8");
        assert_eq!(base64url(b"f"), "Zg");
        assert_eq!(base64url(&[0xfb, 0xff, 0xbf]), "-_-_", "url-safe alphabet, no + or /");
        assert_eq!(base64url(&[0u8; 24]).len(), 32);
    }

    #[test]
    fn data_disks_are_plain_and_system_disks_are_sensitive() {
        for plain in ["/mnt/files", "/media/usb", "/run/media/alex/STICK", "/mnt/a/b"] {
            assert_eq!(classify(plain), Ok(false), "{plain} is an ordinary data disk");
        }
        for sensitive in ["/", "/home", "/boot", "/efi", "/mnt", "/var/lib/stuff", "/srv/data"] {
            assert_eq!(classify(sensitive), Ok(true), "{sensitive} may be shared only after confirming");
        }
        for never in ["/proc", "/sys", "/dev", "/run", "/run/user/1000", "/tmp", "/dev/shm", "/mnt/../etc", "relative/mnt", ""] {
            assert!(classify(never).is_err(), "{never:?} is not a disk and must never be offered");
        }
    }

    #[test]
    fn sensitive_disks_need_a_confirmation_to_add_and_to_allow_changes() {
        assert!(!needs_system_confirmation(false, true, true), "plain disks never ask");
        assert!(needs_system_confirmation(true, true, false), "adding a sensitive disk asks");
        assert!(needs_system_confirmation(true, false, true), "giving someone read-and-change asks");
        assert!(!needs_system_confirmation(true, false, false), "taking access away or renaming never asks");
    }

    #[test]
    fn share_names_are_validated_like_the_daemon_does() {
        assert!(valid_share_name("files"));
        assert!(valid_share_name("My Disk_2-b"));
        for bad in ["", " lead", "trail ", "-x", "a/b", "a..b"] {
            assert!(!valid_share_name(bad), "{bad:?}");
        }
        assert!(!valid_share_name(&"a".repeat(64)));
    }

    #[test]
    fn names_are_suggested_from_the_label_or_the_mount() {
        assert_eq!(suggest_name("Backup Drive", "/mnt/x"), "Backup-Drive");
        assert_eq!(suggest_name("/mnt/files", "/mnt/files"), "files", "a mount path is not a label");
        assert_eq!(suggest_name("", "/run/media/alex/STICK"), "STICK");
        assert_eq!(suggest_name("***", "/mnt/***"), "disk");
        assert_eq!(suggest_name("/", "/"), "root");
        assert!(valid_share_name(&suggest_name("Ünï cödé!", "/mnt/x")));
        assert!(suggest_name(&"a".repeat(100), "/mnt/x").len() <= 40);
    }

    #[test]
    fn names_are_made_unique_ignoring_case() {
        assert_eq!(unique_name("files", &[]), "files");
        assert_eq!(unique_name("files", &["Files"]), "files-2");
        assert_eq!(unique_name("files", &["files", "files-2"]), "files-3");
    }

    #[test]
    fn a_new_share_starts_read_only_for_everyone_already_allowed() {
        let mut c = cfg(&[], vec![person(1, &[]), person(2, &[])]);
        upsert_share(&mut c, "/mnt/files", None, None, "files", false).unwrap();
        assert_eq!(c.shares, vec![share("files", "/mnt/files")]);
        assert!(c.people.iter().all(|p| p.access.get("files") == Some(&Access::Read)));
    }

    #[test]
    fn writable_sets_everyone_who_has_the_share_but_never_adds_access() {
        let mut c = cfg(&[("files", "/mnt/files")], vec![person(1, &[("files", Access::Read)]), person(2, &[])]);
        upsert_share(&mut c, "/mnt/files", Some(true), None, "ignored", false).unwrap();
        assert_eq!(c.people[0].access.get("files"), Some(&Access::Write));
        assert!(c.people[1].access.is_empty(), "someone with no access must not gain any");
        assert!(share_writable(&c, "files"));
        upsert_share(&mut c, "/mnt/files", Some(false), None, "ignored", false).unwrap();
        assert!(!share_writable(&c, "files"));
        assert_eq!(c.people[0].access.get("files"), Some(&Access::Read));
    }

    #[test]
    fn renaming_a_share_keeps_everyones_access() {
        let mut c = cfg(&[("files", "/mnt/files")], vec![person(1, &[("files", Access::Write)])]);
        upsert_share(&mut c, "/mnt/files", None, Some("renamed"), "x", false).unwrap();
        assert_eq!(c.shares[0].name, "renamed");
        assert_eq!(c.people[0].access.get("renamed"), Some(&Access::Write));
        assert!(!c.people[0].access.contains_key("files"));
    }

    #[test]
    fn two_disks_never_share_a_name() {
        let mut c = cfg(&[("files", "/mnt/a")], vec![]);
        upsert_share(&mut c, "/mnt/b", None, None, "files", false).unwrap();
        assert_eq!(c.shares[1].name, "files-2");
        assert!(upsert_share(&mut c, "/mnt/b", None, Some("FILES"), "x", false).is_err());
        assert!(upsert_share(&mut c, "/mnt/b", None, Some("bad/name"), "x", false).is_err());
    }

    #[test]
    fn removing_a_share_removes_it_from_everyones_access() {
        let mut c = cfg(&[("a", "/mnt/a"), ("b", "/mnt/b")], vec![person(1, &[("a", Access::Read), ("b", Access::Write)])]);
        remove_share(&mut c, "/mnt/a");
        assert_eq!(c.shares.len(), 1);
        assert!(!c.people[0].access.contains_key("a") && c.people[0].access.contains_key("b"));
        remove_share(&mut c, "/mnt/nope");
        assert_eq!(c.shares.len(), 1);
    }

    #[test]
    fn a_system_share_remembers_that_it_is_one() {
        let mut c = cfg(&[], vec![]);
        upsert_share(&mut c, "/", None, None, "root", true).unwrap();
        assert!(c.shares[0].system);
        let v: Value = serde_json::to_value(&c).unwrap();
        assert_eq!(v["shares"][0]["system"], true, "the daemon reads this field to accept a top folder");
    }

    #[test]
    fn allowing_someone_gives_them_their_own_password_and_read_only() {
        let mut c = cfg(&[("files", "/mnt/files")], vec![]);
        set_allowed(&mut c, &people(), 2, true, pw).unwrap();
        assert_eq!(c.people.len(), 1);
        assert_eq!(c.people[0].id, 2);
        assert_eq!(c.people[0].password, "generated-password-123");
        assert_eq!(c.people[0].access.get("files"), Some(&Access::Read), "a newly allowed person starts read-only");
        let again = c.people[0].password.clone();
        set_allowed(&mut c, &people(), 2, true, || Ok("another-password-9999".into())).unwrap();
        assert_eq!(c.people[0].password, again, "allowing twice must not change their password");
    }

    #[test]
    fn removing_someone_deletes_their_access_and_password() {
        let mut c = cfg(&[("files", "/mnt/files")], vec![person(2, &[("files", Access::Write)])]);
        set_allowed(&mut c, &people(), 2, false, pw).unwrap();
        assert!(c.people.is_empty());
        set_allowed(&mut c, &people(), 2, true, pw).unwrap();
        assert_eq!(c.people[0].access.get("files"), Some(&Access::Read), "allowing them again starts from the safe default");
    }

    #[test]
    fn the_owner_is_always_allowed_and_never_removed() {
        let mut c = cfg(&[("files", "/mnt/files")], vec![person(1, &[("files", Access::Read)])]);
        set_allowed(&mut c, &people(), 1, false, pw).unwrap();
        assert_eq!(c.people.len(), 1, "the owner can't be taken off");
        assert!(with_access(people(), &c)[0].allowed);
    }

    #[test]
    fn nobody_unknown_can_be_allowed() {
        let mut c = cfg(&[("files", "/mnt/files")], vec![]);
        assert!(set_allowed(&mut c, &people(), 99, true, pw).is_err());
        assert!(c.people.is_empty());
    }

    #[test]
    fn the_owner_gets_a_person_entry_once_something_is_shared() {
        let mut c = cfg(&[], vec![]);
        ensure_owner(&mut c, Some(1), pw).unwrap();
        assert!(c.people.is_empty(), "nothing is shared yet");
        c.shares.push(share("files", "/mnt/files"));
        ensure_owner(&mut c, Some(1), pw).unwrap();
        assert_eq!(c.people.len(), 1);
        assert_eq!(c.people[0].access.get("files"), Some(&Access::Read));
        ensure_owner(&mut c, Some(1), pw).unwrap();
        assert_eq!(c.people.len(), 1, "never twice");
        ensure_owner(&mut c, None, pw).unwrap();
    }

    #[test]
    fn access_is_set_per_person_per_share() {
        let mut c = cfg(&[("a", "/mnt/a"), ("b", "/mnt/b")], vec![person(2, &[("a", Access::Read)])]);
        set_access(&mut c, 2, "b", Some(Access::Write)).unwrap();
        set_access(&mut c, 2, "a", None).unwrap();
        assert_eq!(c.people[0].access.get("b"), Some(&Access::Write));
        assert!(!c.people[0].access.contains_key("a"));
        assert!(set_access(&mut c, 3, "a", Some(Access::Read)).is_err(), "not allowed yet");
        assert!(set_access(&mut c, 2, "nope", Some(Access::Read)).is_err(), "not a shared disk");
    }

    #[test]
    fn the_old_single_login_becomes_people_with_the_old_read_write_setting() {
        let mut c: Config = serde_json::from_str(
            r#"{"enabled":true,"password":"old-shared-password-1234","allowed_users":[2],"open_users":[1,2],"open_password":"x",
                "shares":[{"name":"files","folder":"/mnt/files","writable":true},{"name":"root","folder":"/","writable":false,"system":true}]}"#,
        )
        .unwrap();
        assert!(migrate(&mut c, Some(1), pw).unwrap());
        assert_eq!(c.people.iter().map(|p| p.id).collect::<Vec<_>>(), vec![1, 2], "the owner and the allowed person");
        for p in &c.people {
            assert_eq!(p.access.get("files"), Some(&Access::Write), "was writable");
            assert_eq!(p.access.get("root"), Some(&Access::Read), "was read-only");
            assert_ne!(p.password, "old-shared-password-1234", "each person gets a fresh password of their own");
        }
        let v: Value = serde_json::to_value(&c).unwrap();
        for old in ["password", "allowed_users", "open_users", "open_password"] {
            assert!(v.get(old).is_none(), "the old field {old} must not be written back");
        }
        assert!(v["shares"][0].get("writable").is_none());
        assert!(!migrate(&mut c, Some(1), pw).unwrap(), "migrating twice must do nothing");
    }

    #[test]
    fn migration_waits_when_the_owner_cant_be_identified() {
        let mut c: Config = serde_json::from_str(r#"{"password":"old-shared-password-1234","shares":[{"name":"a","folder":"/mnt/a"}]}"#).unwrap();
        assert!(!migrate(&mut c, None, pw).unwrap());
        assert!(c.people.is_empty() && !c.password.is_empty(), "nothing is lost while Tailscale is down");
    }

    #[test]
    fn a_new_config_serialises_in_the_shape_the_daemon_reads() {
        let c = cfg(&[("files", "/mnt/files")], vec![person(7, &[("files", Access::Write)])]);
        let v: Value = serde_json::to_value(&c).unwrap();
        assert_eq!(v["people"][0]["id"], 7);
        assert_eq!(v["people"][0]["access"]["files"], "rw");
        assert!(v["people"][0]["password"].is_string());
        assert_eq!(v["shares"][0]["name"], "files");
        assert_eq!(v["shares"][0]["folder"], "/mnt/files");
        let empty: Config = serde_json::from_str("{}").unwrap();
        assert!(empty.enabled && empty.people.is_empty() && empty.shares.is_empty());
    }

    #[test]
    fn the_unit_file_runs_the_daemon_with_the_config() {
        let u = render_unit(Path::new("/home/a/.local/bin/prism-smbhost"), Path::new("/home/a/.config/prism/sharing/shares.json")).unwrap();
        assert!(u.contains("ExecStart=\"/home/a/.local/bin/prism-smbhost\" --config \"/home/a/.config/prism/sharing/shares.json\""));
        assert!(u.contains("Restart=on-failure") && u.contains("WantedBy=default.target"));
        assert!(render_unit(Path::new("/bad\"path"), Path::new("/c")).is_err());
        assert!(render_unit(Path::new("/b"), Path::new("/c%h")).is_err(), "systemd specifiers must not slip in");
    }

    #[test]
    fn tailscale_people_are_grouped_by_user() {
        let json = r#"{
            "Self": {"HostName":"server","UserID":10},
            "User": {"10":{"LoginName":"owner@x"},"20":{"LoginName":"me@y"}},
            "Peer": {
                "a":{"HostName":"air","UserID":20},
                "b":{"HostName":"phone","UserID":20},
                "c":{"HostName":"server2","UserID":10}
            }}"#;
        let u = parse_tail_users(json).unwrap();
        assert_eq!(u.len(), 2);
        assert!(u[0].is_you && u[0].login == "owner@x", "you come first");
        assert_eq!(u[1].devices, vec!["air", "phone"]);
        assert_eq!(owner_id(&u), Some(10));
        assert!(parse_tail_users("garbage").is_err());
    }

    #[test]
    fn each_person_sees_their_own_access_by_disk() {
        let c = cfg(
            &[("files", "/mnt/files"), ("root", "/")],
            vec![person(1, &[("files", Access::Write), ("root", Access::Read)]), person(2, &[("files", Access::Read)])],
        );
        let seen = with_access(people(), &c);
        assert_eq!(seen[0].access.get("/mnt/files").map(String::as_str), Some("rw"));
        assert_eq!(seen[0].access.get("/").map(String::as_str), Some("ro"));
        assert!(seen[1].allowed);
        assert_eq!(seen[1].access.get("/mnt/files").map(String::as_str), Some("ro"));
        assert!(!seen[1].access.contains_key("/"), "no entry means not offered");
        assert!(!seen[2].allowed && seen[2].access.is_empty());
    }

    fn disk(mount: &str, label: &str) -> DiskInfo {
        DiskInfo { mount: mount.into(), label: label.into(), fs_type: "ext4".into(), total: 100, internal: true }
    }

    #[test]
    fn disk_rows_show_eligibility_sensitivity_and_live_state() {
        let c = cfg(&[("files", "/mnt/files")], vec![person(1, &[("files", Access::Write)])]);
        let status = DaemonStatus { running: true, host: Some("100.1.2.3".into()), shares: vec!["files".into()], error: None };
        let rows = disk_rows(&[disk("/mnt/files", "files"), disk("/", "root"), disk("/home", "home"), disk("/mnt/other", "Other One")], &c, Some(&status));
        assert!(rows[0].shared && rows[0].live && rows[0].writable && rows[0].eligible);
        assert_eq!(rows[0].address.as_deref(), Some("smb://100.1.2.3/files"));
        assert!(rows[1].eligible && rows[1].sensitive && !rows[1].shared);
        assert!(rows[2].eligible && rows[2].sensitive);
        assert!(!rows[0].sensitive && !rows[3].sensitive);
        assert!(rows[3].eligible && !rows[3].shared && rows[3].share_name == "Other-One" && rows[3].address.is_none());
    }

    #[test]
    fn a_share_the_service_is_not_serving_is_not_live() {
        let c = cfg(&[("files", "/mnt/files")], vec![person(1, &[("files", Access::Read)])]);
        let down = DaemonStatus { running: false, host: None, shares: vec![], error: Some("tailscale".into()) };
        assert!(!disk_rows(&[disk("/mnt/files", "files")], &c, Some(&down))[0].live);
        assert!(!disk_rows(&[disk("/mnt/files", "files")], &c, None)[0].live);
    }

    #[test]
    fn ids_reach_the_ui_as_strings_so_none_lose_precision() {
        let big: u64 = 9_007_199_254_740_993; // 2^53 + 1: a JS number would round it
        let u = TailUser { id: big, login: "a".into(), devices: vec![], is_you: false, allowed: false, access: BTreeMap::new() };
        let v: Value = serde_json::to_value(&u).unwrap();
        assert_eq!(v["id"], "9007199254740993");
    }

    #[test]
    fn share_names_with_spaces_make_valid_addresses() {
        assert_eq!(url_name("My Disk"), "My%20Disk");
    }

    /// Developer aid: `cargo test --lib live_state -- --ignored --nocapture`
    /// prints the sharing state for the machine running it. Read-only: it
    /// shares nothing and writes nothing.
    #[test]
    #[ignore = "reads this machine's disks, Tailscale and service state"]
    fn live_state() {
        let s = build_state();
        println!("service_enabled={} active={} host_installed={}", s.service_enabled, s.service_active, s.host_installed);
        println!("blocked_by={:?}\nwarnings={:?}\nstatus={:?}", s.blocked_by, s.warnings, s.status);
        for d in &s.disks {
            println!("disk {:<22} eligible={:<5} sensitive={:<5} shared={:<5} writable={:<5} name={}", d.mount, d.eligible, d.sensitive, d.shared, d.writable, d.share_name);
        }
        for u in &s.users {
            println!("user {} {} you={} allowed={} access={:?}", u.id, u.login, u.is_you, u.allowed, u.access);
        }
    }
}
