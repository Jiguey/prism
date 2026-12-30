//! Keep Awake: hold screensaver and power-management inhibitors for a chosen
//! duration (or until turned off) so the screen stays on and the system
//! does not sleep. Background module.
//!
//! Mechanism (verified with `busctl --user introspect` on Plasma 6 Wayland):
//!
//! * `org.freedesktop.ScreenSaver` at `/org/freedesktop/ScreenSaver` (owned
//!   by kwin_wayland): `Inhibit(s app, s reason) -> u cookie`, `UnInhibit(u)`.
//! * `org.freedesktop.PowerManagement.Inhibit` at
//!   `/org/freedesktop/PowerManagement/Inhibit` (owned by PowerDevil): same
//!   signatures.
//!
//! An inhibition is bound to the D-Bus connection that took it, so the
//! session holds one dedicated `zbus::blocking::Connection` per service and
//! drops it after `UnInhibit`; even if `UnInhibit` fails, closing the
//! connection releases the inhibition on the service side.
//!
//! As belt and braces a `systemd-inhibit --what=idle:sleep --mode=block`
//! child holds a logind lock for the same span. Instead of `sleep infinity`
//! it runs `cat` on a pipe we own: closing our end makes `cat` exit, which
//! makes `systemd-inhibit` exit and release the lock — also when Prism
//! crashes, so no lock can outlive the app.
//!
//! The optional lid lock (`--what=handle-lid-switch`) goes through logind's
//! polkit action `org.freedesktop.login1.inhibit-handle-lid-switch`. Many
//! distributions ship it as `auth_admin_keep`, so the polkit agent asks for
//! the administrator password once (then caches it for a few minutes); on
//! systems where the action is implicitly allowed for active sessions there
//! is no prompt. If the child exits right away (authentication denied or
//! cancelled) its stderr is reported as `lid_error`.

use crate::modules::{Category, Module, ModuleCtx, ModuleManifest, Permission, PopoverWidget, Requirement};
use crate::system::notify::{self, Urgency};
use once_cell::sync::Lazy;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::io::Read;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use zbus::blocking::{Connection, Proxy};

pub static MANIFEST: ModuleManifest = ModuleManifest {
    id: "keep-awake",
    name: "Keep Awake",
    description: "Keep the screen on and the system awake for a while, or until you turn it off.",
    category: Category::System,
    version: "0.1.0",
    background: true,
    requires: &[Requirement::DBus("org.freedesktop.ScreenSaver")],
    permissions: &[
        Permission::SessionDBus("org.freedesktop.ScreenSaver"),
        Permission::SessionDBus("org.freedesktop.PowerManagement.Inhibit"),
        Permission::Privileged("systemd-inhibit handle-lid-switch (only if you enable the lid option)"),
        Permission::Notifications,
    ],
    touches: &[],
    popover: Some(PopoverWidget { tab: Category::System, component: "keep-awake" }),
    route: "keep-awake",
};

pub const CHANGED_EVENT: &str = "module:keep-awake:changed";
const APP_NAME: &str = "Prism";
const REASON: &str = "Keep Awake is on";

const SCREENSAVER: Service = Service {
    dest: "org.freedesktop.ScreenSaver",
    path: "/org/freedesktop/ScreenSaver",
    iface: "org.freedesktop.ScreenSaver",
};
const POWER_MANAGEMENT: Service = Service {
    dest: "org.freedesktop.PowerManagement.Inhibit",
    path: "/org/freedesktop/PowerManagement/Inhibit",
    iface: "org.freedesktop.PowerManagement.Inhibit",
};

// ── Settings ────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Duration used by the on/off switch; 0 = indefinite.
    pub default_minutes: u32,
    /// Also block logind's lid-switch handling while awake.
    pub lid: bool,
    /// Desktop notification when a timed session expires.
    pub notify_on_end: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self { default_minutes: 60, lid: false, notify_on_end: true }
    }
}

// ── Status ──────────────────────────────────────────────────────────────

/// What `popover_state()` and `keep_awake_status` return.
#[derive(Debug, Clone, Serialize)]
pub struct Status {
    pub active: bool,
    /// Unix seconds; `None` while active means indefinite.
    pub ends_at: Option<u64>,
    pub remaining_secs: Option<u64>,
    /// The lid option as configured (applies to the current/next session).
    pub lid: bool,
    /// Why the lid lock could not be taken, if it was requested and failed.
    pub lid_error: Option<String>,
    /// Unix seconds the current session (or its latest duration) started.
    pub since: Option<u64>,
}

fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

// ── D-Bus inhibitors ────────────────────────────────────────────────────

#[derive(Clone, Copy)]
struct Service {
    dest: &'static str,
    path: &'static str,
    iface: &'static str,
}

/// One `Inhibit` cookie on a connection of its own.
struct DbusInhibit {
    conn: Connection,
    service: Service,
    cookie: u32,
}

impl DbusInhibit {
    fn take(service: Service, reason: &str) -> Result<Self, String> {
        let conn = Connection::session().map_err(|e| format!("session bus: {e}"))?;
        let proxy = Proxy::new(&conn, service.dest, service.path, service.iface).map_err(|e| e.to_string())?;
        let cookie: u32 = proxy
            .call("Inhibit", &(APP_NAME, reason))
            .map_err(|e| format!("{}.Inhibit: {e}", service.iface))?;
        Ok(Self { conn, service, cookie })
    }

    fn release(self) {
        if let Ok(proxy) = Proxy::new(&self.conn, self.service.dest, self.service.path, self.service.iface) {
            if let Err(e) = proxy.call_method("UnInhibit", &(self.cookie,)) {
                eprintln!("[keep-awake] {}.UnInhibit({}) failed: {e}", self.service.iface, self.cookie);
            }
        }
        // `self.conn` drops here; the service releases anything still bound
        // to the connection.
    }
}

// ── logind inhibitors via systemd-inhibit ───────────────────────────────

/// `systemd-inhibit … cat` holding a logind lock for as long as `stdin` is
/// open.
struct InhibitChild {
    child: Child,
    stdin: Option<ChildStdin>,
}

impl InhibitChild {
    fn spawn(what: &str, why: &str) -> Result<Self, String> {
        if !crate::modules::which("systemd-inhibit") {
            return Err("systemd-inhibit is not installed".into());
        }
        let mut child = Command::new("systemd-inhibit")
            .arg(format!("--what={what}"))
            .arg(format!("--who={APP_NAME}"))
            .arg(format!("--why={why}"))
            .arg("--mode=block")
            .arg("cat")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("systemd-inhibit: {e}"))?;
        let stdin = child.stdin.take();
        Ok(Self { child, stdin })
    }

    /// `Some(reason)` once the child has exited on its own (the lock is gone).
    fn poll_exit(&mut self) -> Option<String> {
        match self.child.try_wait() {
            Ok(Some(status)) => {
                let mut err = String::new();
                if let Some(mut stderr) = self.child.stderr.take() {
                    let _ = stderr.read_to_string(&mut err);
                }
                let err = err.trim();
                Some(if err.is_empty() {
                    format!("systemd-inhibit exited ({status})")
                } else {
                    err.lines().last().unwrap_or(err).to_string()
                })
            }
            Ok(None) => None,
            Err(e) => Some(format!("systemd-inhibit: {e}")),
        }
    }

    fn stop(mut self) {
        // EOF on the pipe → `cat` exits → systemd-inhibit exits → lock freed.
        drop(self.stdin.take());
        for _ in 0..40 {
            if matches!(self.child.try_wait(), Ok(Some(_))) {
                return;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

// ── Session ─────────────────────────────────────────────────────────────

struct Session {
    screensaver: DbusInhibit,
    power: Option<DbusInhibit>,
    sleep: Option<InhibitChild>,
    lid: Option<InhibitChild>,
    lid_error: Option<String>,
    since: u64,
    ends_at: Option<u64>,
}

impl Session {
    fn acquire(ends_at: Option<u64>, lid: bool) -> Result<Self, String> {
        let screensaver = DbusInhibit::take(SCREENSAVER, REASON)?;
        let power = match DbusInhibit::take(POWER_MANAGEMENT, REASON) {
            Ok(p) => Some(p),
            Err(e) => {
                eprintln!("[keep-awake] power-management inhibit unavailable: {e}");
                None
            }
        };
        let sleep = match InhibitChild::spawn("idle:sleep", REASON) {
            Ok(c) => Some(c),
            Err(e) => {
                eprintln!("[keep-awake] logind inhibit unavailable: {e}");
                None
            }
        };
        let mut s = Self { screensaver, power, sleep, lid: None, lid_error: None, since: now_secs(), ends_at };
        if lid {
            s.take_lid();
        }
        Ok(s)
    }

    fn take_lid(&mut self) {
        if self.lid.is_some() {
            return;
        }
        match InhibitChild::spawn("handle-lid-switch", "Keep awake (lid)") {
            Ok(c) => {
                self.lid = Some(c);
                self.lid_error = None;
            }
            Err(e) => self.lid_error = Some(e),
        }
    }

    fn drop_lid(&mut self) {
        if let Some(c) = self.lid.take() {
            c.stop();
        }
        self.lid_error = None;
    }

    /// Notice a lid child that died on its own (auth denied/cancelled).
    /// Returns `true` if the status changed.
    fn poll_lid(&mut self) -> bool {
        let Some(err) = self.lid.as_mut().and_then(InhibitChild::poll_exit) else {
            return false;
        };
        self.lid = None;
        self.lid_error = Some(err);
        true
    }

    fn release(mut self) {
        self.drop_lid();
        if let Some(c) = self.sleep.take() {
            c.stop();
        }
        if let Some(p) = self.power.take() {
            p.release();
        }
        self.screensaver.release();
    }
}

// ── Shared state ────────────────────────────────────────────────────────

/// Shared between the tick thread, the Tauri commands and the popover. Lives
/// in a static because commands can't downcast `dyn Module`.
#[derive(Default)]
struct Shared {
    session: Mutex<Option<Session>>,
    settings: Mutex<Settings>,
    ctx: Mutex<Option<ModuleCtx>>,
    running: AtomicBool,
}

static SHARED: Lazy<Shared> = Lazy::new(Shared::default);

fn settings() -> Settings {
    SHARED.settings.lock().unwrap().clone()
}

fn status_of(session: &mut Option<Session>, settings: &Settings) -> Status {
    let now = now_secs();
    match session.as_mut() {
        Some(s) => {
            s.poll_lid();
            Status {
                active: true,
                ends_at: s.ends_at,
                remaining_secs: s.ends_at.map(|e| e.saturating_sub(now)),
                lid: settings.lid,
                lid_error: s.lid_error.clone(),
                since: Some(s.since),
            }
        }
        None => Status { active: false, ends_at: None, remaining_secs: None, lid: settings.lid, lid_error: None, since: None },
    }
}

pub fn status() -> Status {
    let settings = settings();
    status_of(&mut SHARED.session.lock().unwrap(), &settings)
}

fn emit_changed() {
    let ctx = SHARED.ctx.lock().unwrap().clone();
    if let Some(ctx) = ctx {
        (ctx.emit)(CHANGED_EVENT, serde_json::to_value(status()).unwrap_or(Value::Null));
    }
}

/// Take the session out and release it outside the lock.
fn release_session() -> bool {
    let taken = SHARED.session.lock().unwrap().take();
    match taken {
        Some(s) => {
            s.release();
            true
        }
        None => false,
    }
}

fn persist(settings: &Settings) -> Result<(), String> {
    let mut st = crate::modules::state::load();
    st.set_settings(MANIFEST.id, serde_json::to_value(settings).map_err(|e| e.to_string())?);
    crate::modules::state::save(&st)?;
    *SHARED.settings.lock().unwrap() = settings.clone();
    Ok(())
}

fn ensure_running() -> Result<(), String> {
    if SHARED.running.load(Ordering::Relaxed) {
        Ok(())
    } else {
        Err("Keep Awake module is not running".into())
    }
}

/// Start a session, or re-time the running one without re-taking inhibitors.
fn start_session(ends_at: Option<u64>) -> Result<Status, String> {
    let settings = settings();
    let mut guard = SHARED.session.lock().unwrap();
    match guard.as_mut() {
        Some(s) => {
            s.ends_at = ends_at;
            s.since = now_secs();
            if settings.lid && s.lid.is_none() {
                s.take_lid();
            }
        }
        None => *guard = Some(Session::acquire(ends_at, settings.lid)?),
    }
    let st = status_of(&mut guard, &settings);
    drop(guard);
    emit_changed();
    Ok(st)
}

// ── Tick thread ─────────────────────────────────────────────────────────

fn run(stop: Arc<AtomicBool>) {
    while !stop.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_secs(1));
        if stop.load(Ordering::Relaxed) {
            return;
        }
        let now = now_secs();
        let mut lid_changed = false;
        let due = {
            let mut guard = SHARED.session.lock().unwrap();
            match guard.as_mut() {
                Some(s) => {
                    lid_changed = s.poll_lid();
                    s.ends_at.is_some_and(|e| now >= e)
                }
                None => false,
            }
        };
        if due {
            if release_session() {
                if settings().notify_on_end {
                    if let Err(e) = notify::send(
                        "Keep Awake ended",
                        "Your system follows its normal power rules again.",
                        "preferences-desktop-screensaver",
                        Urgency::Low,
                    ) {
                        eprintln!("[keep-awake] notification failed: {e}");
                    }
                }
                emit_changed();
            }
        } else if lid_changed {
            emit_changed();
        }
    }
}

struct Worker {
    stop: Arc<AtomicBool>,
    handle: JoinHandle<()>,
}

#[derive(Default)]
pub struct KeepAwake {
    worker: Mutex<Option<Worker>>,
}

impl Module for KeepAwake {
    fn manifest(&self) -> &'static ModuleManifest {
        &MANIFEST
    }

    fn start(&self, ctx: &ModuleCtx) -> Result<(), String> {
        self.stop();
        *SHARED.settings.lock().unwrap() = crate::modules::state::settings_for(MANIFEST.id);
        *SHARED.ctx.lock().unwrap() = Some(ctx.clone());
        let stop = Arc::new(AtomicBool::new(false));
        let handle = std::thread::Builder::new()
            .name("prism-keep-awake".into())
            .spawn({
                let stop = stop.clone();
                move || run(stop)
            })
            .map_err(|e| format!("failed to spawn keep-awake thread: {e}"))?;
        *self.worker.lock().unwrap() = Some(Worker { stop, handle });
        SHARED.running.store(true, Ordering::Relaxed);
        Ok(())
    }

    /// Disabling the module releases every inhibitor.
    fn stop(&self) {
        let worker = self.worker.lock().unwrap().take();
        if let Some(w) = worker {
            w.stop.store(true, Ordering::Relaxed);
            let _ = w.handle.join();
        }
        SHARED.running.store(false, Ordering::Relaxed);
        if release_session() {
            emit_changed();
        }
    }

    fn popover_state(&self) -> Value {
        serde_json::to_value(status()).unwrap_or(Value::Null)
    }
}

// ── Tauri commands ──────────────────────────────────────────────────────

/// `None` or `0` minutes = indefinite.
#[tauri::command]
pub fn keep_awake_start(minutes: Option<u32>) -> Result<Status, String> {
    ensure_running()?;
    let ends_at = minutes.filter(|m| *m > 0).map(|m| now_secs() + u64::from(m) * 60);
    start_session(ends_at)
}

#[tauri::command]
pub fn keep_awake_start_until(unix_secs: u64) -> Result<Status, String> {
    ensure_running()?;
    if unix_secs <= now_secs() {
        return Err("That time has already passed".into());
    }
    start_session(Some(unix_secs))
}

#[tauri::command]
pub fn keep_awake_stop() -> Status {
    if release_session() {
        emit_changed();
    }
    status()
}

#[tauri::command]
pub fn keep_awake_status() -> Status {
    status()
}

/// Persists the whole settings object without restarting the module (a
/// restart would release an active session) and applies the lid option to
/// the running session immediately.
#[tauri::command]
pub fn keep_awake_set_settings(settings: Settings) -> Result<Status, String> {
    persist(&settings)?;
    let mut guard = SHARED.session.lock().unwrap();
    if let Some(s) = guard.as_mut() {
        if settings.lid {
            s.take_lid();
        } else {
            s.drop_lid();
        }
    }
    let st = status_of(&mut guard, &settings);
    drop(guard);
    emit_changed();
    Ok(st)
}

/// Applies immediately if a session is active, otherwise just persists.
#[tauri::command]
pub fn keep_awake_set_lid(enabled: bool) -> Result<Status, String> {
    let mut s = settings();
    s.lid = enabled;
    keep_awake_set_settings(s)
}

// ── Tests ───────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_defaults() {
        let s: Settings = serde_json::from_value(serde_json::json!({})).unwrap();
        assert_eq!(s.default_minutes, 60);
        assert!(!s.lid);
        assert!(s.notify_on_end);
        let s: Settings = serde_json::from_value(serde_json::json!({ "lid": true, "default_minutes": 5 })).unwrap();
        assert!(s.lid);
        assert_eq!(s.default_minutes, 5);
        assert!(s.notify_on_end);
    }

    #[test]
    fn inactive_status_is_empty() {
        let mut none = None;
        let st = status_of(&mut none, &Settings::default());
        assert!(!st.active);
        assert_eq!(st.ends_at, None);
        assert_eq!(st.remaining_secs, None);
        assert_eq!(st.since, None);
        assert_eq!(st.lid_error, None);
    }

    /// Takes and immediately releases a screensaver inhibition. Skipped when
    /// there is no session bus or no screensaver service.
    #[test]
    fn dbus_inhibit_round_trip() {
        if !crate::system::dbus::name_has_owner(SCREENSAVER.dest) {
            eprintln!("skipping: {} not on the session bus", SCREENSAVER.dest);
            return;
        }
        let inhibit = DbusInhibit::take(SCREENSAVER, "Prism unit test").expect("Inhibit");
        assert!(inhibit.cookie > 0);
        inhibit.release();
    }

    /// Takes and releases a logind idle lock through `systemd-inhibit … cat`
    /// and checks the child really exits when the pipe closes. Never touches
    /// the lid switch.
    #[test]
    fn systemd_inhibit_child_exits_on_eof() {
        if !crate::modules::which("systemd-inhibit") || std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_none() {
            eprintln!("skipping: no systemd-inhibit or no session bus");
            return;
        }
        let mut child = InhibitChild::spawn("idle", "Prism unit test").expect("spawn");
        std::thread::sleep(Duration::from_millis(300));
        if let Some(err) = child.poll_exit() {
            eprintln!("skipping: systemd-inhibit exited early ({err})");
            return;
        }
        let pid = child.child.id();
        child.stop();
        // `kill -0` fails once the process is gone (or reaped).
        let alive = Command::new("kill").args(["-0", &pid.to_string()]).status().map(|s| s.success()).unwrap_or(false);
        assert!(!alive, "systemd-inhibit {pid} still alive after stop()");
    }
}
