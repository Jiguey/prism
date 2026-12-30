//! Notification Island: a notch that is part of the top panel (the "Dynamic
//! Island" idea, much more minimal): black, horizontally centred, exactly as
//! tall as the panel and flush with the top edge of the screen, square top
//! corners and rounded bottom corners. It shows what is playing, the latest
//! desktop notification, the Pomodoro timer and Keep Awake; hover peeks the
//! item's controls, click opens a card that grows downward. Background
//! module that owns a window.
//!
//! # Window
//!
//! The window (label `island`, title `Prism Island`, route `/island`) is
//! created in `start` through `ModuleCtx::app`, visible, transparent (the
//! page paints the black shape; `popover.square_corners` falls back to an
//! opaque black window) — a window created hidden and shown later paints
//! black on Wayland (see `popover.rs`). It is closed in `stop` and
//! re-created on the next `start`. Creation happens on a helper thread that
//! first waits for a previous instance (closed by `stop`) to be destroyed,
//! because `close()` is asynchronous and the label must be free.
//!
//! # Placement
//!
//! Wayland clients cannot place their own windows, so a generated KWin
//! script (`<data_dir>/island-place.js`, plugin `prism-island-place`, loaded
//! through `qdbus6` like `layouts.rs`/`quit_on_close.rs`) is the placer: for
//! the window captioned `Prism Island` it sets keep-above / no border / skip
//! flags, pins it to the top of the output that holds the top panel and
//! centres it horizontally, re-applying (only when different) on
//! `windowAdded`, `frameGeometryChanged` and screen changes — so a resize
//! from `island_set_size` keeps it centred. The script reports the detected
//! panel height back by owning the session-bus name `org.prism.Island`
//! (`/island`, method `bar(height, screenWidth)`, both strings). If the
//! script cannot be loaded the old forced-position rule
//! (`popover::force_window_position`) is written as a fallback.
//!
//! # Sizing
//!
//! The page measures its content and calls `island_set_size(width, height)`;
//! the backend only clamps (56..=640 wide, bar height..=320 tall).
//!
//! # Hide when idle
//!
//! With `hide_when_idle` the tick thread closes the window after 10 s
//! without activity and re-creates it (visible, never hide/show) the moment
//! something becomes active. The sources keep running without the window.
//!
//! # Sources
//!
//! * **Media** — MPRIS over the session bus, polled once a second on the
//!   tick thread: every `org.mpris.MediaPlayer2.*` name is read with one
//!   `Properties.GetAll` on the `Player` interface; the first player that is
//!   `Playing` wins, else the first one listed. Controls call
//!   `PlayPause` / `Next` / `Previous` on that player.
//! * **Notifications** — a dedicated connection turned into a bus monitor
//!   (`org.freedesktop.DBus.Monitoring.BecomeMonitor`) with a match rule for
//!   `Notify` method calls on `org.freedesktop.Notifications`; the raw
//!   `(susssasa{sv}i)` body is parsed and mirrored. Read-only: nothing is
//!   sent and the real notification server is untouched. If the bus refuses
//!   `BecomeMonitor` the error is reported in the status (`monitor_error`)
//!   and the rest of the island keeps working.
//! * **Prism activity** — `popover_state()` of the Pomodoro, Keep Awake and
//!   Updates modules.
//!
//! The tick thread emits `module:island:state` only when the state changed
//! (the media position is excluded from that comparison), and the monitor
//! thread emits `module:island:notification` per mirrored notification.

use crate::modules::{Category, Module, ModuleCtx, ModuleManifest, Permission};
use crate::popover;
use once_cell::sync::Lazy;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::process::Command;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::window::Color;
use tauri::{AppHandle, LogicalSize, Manager, WebviewUrl, WebviewWindowBuilder};
use zbus::zvariant::{OwnedValue, Value as ZValue};

pub static MANIFEST: ModuleManifest = ModuleManifest {
    id: "island",
    name: "Notification Island",
    description: "A small pill at the top of the screen: now playing, notifications, your timer and Keep Awake, with quick controls.",
    category: Category::System,
    version: "0.1.0",
    background: true,
    requires: &[],
    permissions: &[
        Permission::SessionDBus("org.freedesktop.Notifications (read-only monitor)"),
        Permission::SessionDBus("org.mpris.MediaPlayer2.* (media control)"),
    ],
    touches: &[],
    popover: None,
    route: "island",
};

pub const LABEL: &str = "island";
pub const TITLE: &str = "Prism Island";
pub const STATE_EVENT: &str = "module:island:state";
pub const NOTIFICATION_EVENT: &str = "module:island:notification";
pub const SERVICE_NAME: &str = "org.prism.Island";
pub const OBJECT_PATH: &str = "/island";
pub const IFACE: &str = "org.prism.Island";
const PLUGIN: &str = "prism-island-place";
const RULE_GROUP: &str = "prism-island";
/// Mirrored notifications kept for the expanded view / history.
const HISTORY_CAP: usize = 20;
/// Panel height assumed until the placement script reports the real one.
pub const DEFAULT_BAR: u32 = 32;
pub const MIN_WIDTH: u32 = 56;
pub const MAX_WIDTH: u32 = 640;
pub const MAX_HEIGHT: u32 = 320;
/// Seconds without activity before `hide_when_idle` closes the window.
const IDLE_CLOSE_SECS: u64 = 10;

const MPRIS_PREFIX: &str = "org.mpris.MediaPlayer2.";
const MPRIS_PATH: &str = "/org/mpris/MediaPlayer2";
const MPRIS_PLAYER: &str = "org.mpris.MediaPlayer2.Player";
const NOTIFICATIONS_IFACE: &str = "org.freedesktop.Notifications";

// ── Settings ────────────────────────────────────────────────────────────

/// Old saved settings may still carry `size` and `offset_y`; unknown keys are
/// ignored by serde (no `deny_unknown_fields`), so they parse fine.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub show_media: bool,
    pub show_notifications: bool,
    pub show_timer: bool,
    pub show_keep_awake: bool,
    /// How long a new notification takes over the resting row.
    pub notification_secs: u64,
    /// Delay between the pointer leaving the open card and it collapsing.
    pub collapse_after_secs: u64,
    /// 1px light outline around the shape.
    pub outline: bool,
    /// Close the window after 10 s without activity; re-create on activity.
    pub hide_when_idle: bool,
    /// Hovering the island swaps its row for the item's inline controls.
    pub hover_peek: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            show_media: true,
            show_notifications: true,
            show_timer: true,
            show_keep_awake: true,
            notification_secs: 6,
            collapse_after_secs: 4,
            outline: false,
            hide_when_idle: false,
            hover_peek: true,
        }
    }
}

// ── Pure helpers: priority, geometry, sizing ────────────────────────────

/// What the island is primarily showing. Order is the priority.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Item {
    Notification,
    Media,
    Pomodoro,
    KeepAwake,
    Idle,
}

/// Active items, highest priority first: fresh notification > playing media
/// > running Pomodoro > active Keep Awake.
pub fn active_items(notice: bool, media_playing: bool, pomodoro: bool, keep_awake: bool) -> Vec<Item> {
    let mut v = Vec::with_capacity(4);
    if notice {
        v.push(Item::Notification);
    }
    if media_playing {
        v.push(Item::Media);
    }
    if pomodoro {
        v.push(Item::Pomodoro);
    }
    if keep_awake {
        v.push(Item::KeepAwake);
    }
    v
}

/// The primary item (`Idle` when nothing is active).
#[allow(dead_code)] // reference implementation, mirrored by the page and used in tests
pub fn primary_item(notice: bool, media_playing: bool, pomodoro: bool, keep_awake: bool) -> Item {
    active_items(notice, media_playing, pomodoro, keep_awake).first().copied().unwrap_or(Item::Idle)
}

#[allow(dead_code)] // mirrors the KWin script's math; used in tests
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// Top-left of an island of width `win_w` on `screen`: horizontally centred
/// on the output, flush with its top edge. The KWin script computes the same
/// thing (`Math.round`).
#[allow(dead_code)]
pub fn island_origin(screen: Rect, win_w: f64) -> (i64, i64) {
    (((screen.x + (screen.w - win_w) / 2.0).round()) as i64, screen.y.round() as i64)
}

/// Clamp a requested window size: 56..=640 wide, `bar`..=320 tall.
pub fn clamp_size(width: u32, height: u32, bar: u32) -> (u32, u32) {
    let bar = bar.clamp(1, MAX_HEIGHT);
    (width.clamp(MIN_WIDTH, MAX_WIDTH), height.clamp(bar, MAX_HEIGHT))
}

// ── State ───────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Media {
    pub title: String,
    pub artist: String,
    pub art_url: Option<String>,
    pub playing: bool,
    /// Bus name of the player (`org.mpris.MediaPlayer2.spotify`).
    pub player: String,
    pub length_secs: Option<u64>,
    /// Best effort; many players report it stale or not at all.
    pub position_secs: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Notification {
    pub id: u64,
    pub app_name: String,
    pub summary: String,
    pub body: String,
    /// `app_icon` from the Notify call (icon name or path/URL), if any.
    pub icon: Option<String>,
    /// Unix seconds the island started showing it.
    pub shown_at: u64,
    /// The sender's expire timeout in ms (-1 = server default, 0 = never).
    pub expire: i32,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PomodoroInfo {
    pub phase: String,
    pub remaining_secs: u64,
    pub ends_at: Option<u64>,
    pub paused: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct KeepAwakeInfo {
    pub active: bool,
    pub remaining_secs: Option<u64>,
}

/// What `island_status` returns and `module:island:state` carries.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Status {
    /// The open card is requested (`island_expand`).
    pub expanded: bool,
    /// Whether the island window currently exists.
    pub window: bool,
    /// Panel height detected by the placement script (default 32).
    pub bar_height: u32,
    pub screen_width: u32,
    /// The KWin placement script is loaded.
    pub script_loaded: bool,
    pub script_error: Option<String>,
    /// `popover.square_corners`: opaque window, square shape.
    pub square: bool,
    /// Primary item and the other active ones (for the dots).
    pub primary: Item,
    pub others: Vec<Item>,
    pub media: Option<Media>,
    /// Latest mirrored notification until dismissed.
    pub notification: Option<Notification>,
    /// Unix seconds until which the resting row shows the notification.
    pub notice_until: Option<u64>,
    pub pomodoro: Option<PomodoroInfo>,
    pub keep_awake: Option<KeepAwakeInfo>,
    pub updates: u32,
    pub monitor_error: Option<String>,
    pub settings: Settings,
}

impl Status {
    /// Copy with the fields that change every second while nothing
    /// interesting happens blanked, for change detection.
    fn comparable(&self) -> Status {
        let mut s = self.clone();
        if let Some(m) = s.media.as_mut() {
            m.position_secs = None;
        }
        s
    }
}

fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

// ── Shared runtime state ────────────────────────────────────────────────

#[derive(Default)]
struct Inner {
    settings: Settings,
    ctx: Option<ModuleCtx>,
    media: Option<Media>,
    history: VecDeque<Notification>,
    latest: Option<Notification>,
    notice_until: Option<u64>,
    monitor_error: Option<String>,
    script_error: Option<String>,
    /// Last emitted state, for change detection.
    last: Option<Status>,
    seq: u64,
}

struct Shared {
    inner: Mutex<Inner>,
    expanded: AtomicBool,
    running: AtomicBool,
    /// Bumped on every start/stop so stale helper threads can tell.
    generation: AtomicU64,
    bar_height: AtomicU32,
    screen_width: AtomicU32,
    script_loaded: AtomicBool,
    square: AtomicBool,
    /// A window-creation thread is in flight.
    creating: AtomicBool,
    /// The tick thread closed the window for `hide_when_idle`.
    auto_closed: AtomicBool,
    /// The user hid the island explicitly (`island_visible(false)`).
    manual_hidden: AtomicBool,
}

static SHARED: Lazy<Shared> = Lazy::new(|| Shared {
    inner: Mutex::new(Inner::default()),
    expanded: AtomicBool::new(false),
    running: AtomicBool::new(false),
    generation: AtomicU64::new(0),
    bar_height: AtomicU32::new(DEFAULT_BAR),
    screen_width: AtomicU32::new(0),
    script_loaded: AtomicBool::new(false),
    square: AtomicBool::new(false),
    creating: AtomicBool::new(false),
    auto_closed: AtomicBool::new(false),
    manual_hidden: AtomicBool::new(false),
});

fn settings() -> Settings {
    SHARED.inner.lock().unwrap().settings.clone()
}

fn bar_height() -> u32 {
    SHARED.bar_height.load(Ordering::Relaxed).max(1)
}

fn app_handle() -> Option<AppHandle> {
    SHARED.inner.lock().unwrap().ctx.as_ref().and_then(|c| c.app.clone())
}

fn emit(name: &str, payload: Value) {
    let ctx = SHARED.inner.lock().unwrap().ctx.clone();
    if let Some(ctx) = ctx {
        (ctx.emit)(name, payload);
    }
}

fn ensure_running() -> Result<(), String> {
    if SHARED.running.load(Ordering::Relaxed) {
        Ok(())
    } else {
        Err("Notification Island module is not running".into())
    }
}

// ── Prism activity (other modules) ──────────────────────────────────────

fn module_state(id: &str) -> Value {
    crate::modules::HOST.module(id).map(|m| m.popover_state()).unwrap_or(Value::Null)
}

/// Extract the island's view of the Pomodoro snapshot (`None` when idle).
pub fn pomodoro_info(v: &Value) -> Option<PomodoroInfo> {
    let phase = v.get("phase")?.as_str()?;
    if phase == "idle" {
        return None;
    }
    Some(PomodoroInfo {
        phase: phase.to_string(),
        remaining_secs: v.get("remaining_secs").and_then(Value::as_u64).unwrap_or(0),
        ends_at: v.get("ends_at").and_then(Value::as_u64),
        paused: v.get("paused").and_then(Value::as_bool).unwrap_or(false),
    })
}

/// Extract the island's view of the Keep Awake status (`None` when off).
pub fn keep_awake_info(v: &Value) -> Option<KeepAwakeInfo> {
    let active = v.get("active")?.as_bool()?;
    if !active {
        return None;
    }
    Some(KeepAwakeInfo { active, remaining_secs: v.get("remaining_secs").and_then(Value::as_u64) })
}

fn updates_total(v: &Value) -> u32 {
    v.get("total").and_then(Value::as_u64).unwrap_or(0) as u32
}

fn prism_activity(settings: &Settings) -> (Option<PomodoroInfo>, Option<KeepAwakeInfo>, u32) {
    let pomodoro = if settings.show_timer { pomodoro_info(&module_state("pomodoro")) } else { None };
    let keep_awake = if settings.show_keep_awake { keep_awake_info(&module_state("keep-awake")) } else { None };
    let updates = updates_total(&module_state("updates"));
    (pomodoro, keep_awake, updates)
}

fn window_exists() -> bool {
    app_handle().map(|a| a.get_webview_window(LABEL).is_some()).unwrap_or(false)
}

/// Assemble the current status. Other modules are queried outside our lock.
fn status() -> Status {
    let settings = settings();
    let (pomodoro, keep_awake, updates) = prism_activity(&settings);
    let window = window_exists();
    let now = now_secs();
    let inner = SHARED.inner.lock().unwrap();
    let media = if settings.show_media { inner.media.clone() } else { None };
    let notification = if settings.show_notifications { inner.latest.clone() } else { None };
    let notice_until = inner.notice_until.filter(|t| *t > now && settings.show_notifications && notification.is_some());
    let mut items = active_items(
        notice_until.is_some(),
        media.as_ref().map(|m| m.playing).unwrap_or(false),
        pomodoro.is_some(),
        keep_awake.is_some(),
    );
    let primary = if items.is_empty() { Item::Idle } else { items.remove(0) };
    Status {
        expanded: SHARED.expanded.load(Ordering::Relaxed),
        window,
        bar_height: bar_height(),
        screen_width: SHARED.screen_width.load(Ordering::Relaxed),
        script_loaded: SHARED.script_loaded.load(Ordering::Relaxed),
        script_error: inner.script_error.clone(),
        square: SHARED.square.load(Ordering::Relaxed),
        primary,
        others: items,
        media,
        notification,
        notice_until,
        pomodoro,
        keep_awake,
        updates,
        monitor_error: inner.monitor_error.clone(),
        settings,
    }
}

/// Emit `module:island:state` if the state differs from the last emission
/// (or always, with `force`). Returns the assembled status.
fn publish(force: bool) -> Status {
    let st = status();
    let changed = {
        let mut inner = SHARED.inner.lock().unwrap();
        let changed = force || inner.last.as_ref().map(|l| l.comparable() != st.comparable()).unwrap_or(true);
        if changed {
            inner.last = Some(st.clone());
        }
        changed
    };
    if changed {
        emit(STATE_EVENT, serde_json::to_value(&st).unwrap_or(Value::Null));
    }
    st
}

// ── MPRIS ───────────────────────────────────────────────────────────────

/// Unwrap variants and return the string inside, if it is one.
fn value_str(v: &ZValue) -> Option<String> {
    match v {
        ZValue::Str(s) => Some(s.as_str().to_string()),
        ZValue::ObjectPath(p) => Some(p.as_str().to_string()),
        ZValue::Value(inner) => value_str(inner),
        _ => None,
    }
}

/// `as` or a single `s` (some players send the artist as one string).
fn value_strs(v: &ZValue) -> Vec<String> {
    match v {
        ZValue::Array(a) => a.iter().filter_map(value_str).collect(),
        ZValue::Str(_) => value_str(v).into_iter().collect(),
        ZValue::Value(inner) => value_strs(inner),
        _ => vec![],
    }
}

fn value_i64(v: &ZValue) -> Option<i64> {
    match v {
        ZValue::I64(x) => Some(*x),
        ZValue::U64(x) => i64::try_from(*x).ok(),
        ZValue::I32(x) => Some(i64::from(*x)),
        ZValue::U32(x) => Some(i64::from(*x)),
        ZValue::Value(inner) => value_i64(inner),
        _ => None,
    }
}

/// Look `key` up in an `a{sv}` value (possibly wrapped in a variant).
fn dict_lookup<'a>(v: &'a ZValue<'a>, key: &str) -> Option<&'a ZValue<'a>> {
    match v {
        ZValue::Dict(d) => d.iter().find(|(k, _)| matches!(k, ZValue::Str(s) if s.as_str() == key)).map(|(_, v)| v),
        ZValue::Value(inner) => dict_lookup(inner, key),
        _ => None,
    }
}

fn micros_to_secs(us: i64) -> Option<u64> {
    if us > 0 { Some((us / 1_000_000) as u64) } else { None }
}

/// Build a [`Media`] from the `Player` interface's `GetAll` result.
pub fn media_from_props(player: &str, props: &HashMap<String, OwnedValue>) -> Media {
    let playback = props.get("PlaybackStatus").and_then(|v| value_str(v)).unwrap_or_default();
    let meta = props.get("Metadata").map(|v| &**v);
    let title = meta.and_then(|m| dict_lookup(m, "xesam:title")).and_then(value_str).unwrap_or_default();
    let artist = meta.and_then(|m| dict_lookup(m, "xesam:artist")).map(value_strs).unwrap_or_default().join(", ");
    let art_url = meta.and_then(|m| dict_lookup(m, "mpris:artUrl")).and_then(value_str).filter(|s| !s.is_empty());
    let length_secs = meta.and_then(|m| dict_lookup(m, "mpris:length")).and_then(value_i64).and_then(micros_to_secs);
    let position_secs = props.get("Position").and_then(|v| value_i64(v)).and_then(micros_to_secs);
    Media { title, artist, art_url, playing: playback == "Playing", player: player.to_string(), length_secs, position_secs }
}

fn read_player(conn: &zbus::blocking::Connection, name: &str) -> Option<Media> {
    let reply = conn
        .call_method(Some(name), MPRIS_PATH, Some("org.freedesktop.DBus.Properties"), "GetAll", &(MPRIS_PLAYER,))
        .ok()?;
    let props: HashMap<String, OwnedValue> = reply.body().deserialize().ok()?;
    Some(media_from_props(name, &props))
}

/// The player to show: the first one playing, else the first one found.
fn poll_media(conn: &zbus::blocking::Connection) -> Option<Media> {
    let proxy = zbus::blocking::fdo::DBusProxy::new(conn).ok()?;
    let names: Vec<String> = proxy
        .list_names()
        .ok()?
        .into_iter()
        .map(|n| n.to_string())
        .filter(|n| n.starts_with(MPRIS_PREFIX))
        .collect();
    let mut first = None;
    for name in names {
        let Some(m) = read_player(conn, &name) else { continue };
        if m.playing {
            return Some(m);
        }
        if first.is_none() {
            first = Some(m);
        }
    }
    first
}

fn media_method(action: &str) -> Result<&'static str, String> {
    match action {
        "playpause" => Ok("PlayPause"),
        "next" => Ok("Next"),
        "previous" => Ok("Previous"),
        other => Err(format!("unknown media action `{other}`")),
    }
}

// ── Notification monitor ────────────────────────────────────────────────

/// The `Notify` call body: `(app_name, replaces_id, app_icon, summary,
/// body, actions, hints, expire_timeout)`.
type NotifyBody = (String, u32, String, String, String, Vec<String>, HashMap<String, OwnedValue>, i32);

/// Parse a monitored `Notify` method call; `None` for anything else.
pub fn parse_notify(msg: &zbus::message::Message) -> Option<(String, String, String, String, i32)> {
    let header = msg.header();
    if header.message_type() != zbus::message::Type::MethodCall {
        return None;
    }
    if header.interface().map(|i| i.as_str()) != Some(NOTIFICATIONS_IFACE) || header.member().map(|m| m.as_str()) != Some("Notify") {
        return None;
    }
    let (app_name, _replaces, app_icon, summary, body, _actions, _hints, expire): NotifyBody = msg.body().deserialize().ok()?;
    Some((app_name, app_icon, summary, body, expire))
}

fn strip_markup(s: &str) -> String {
    // Notification bodies may carry a little Pango-style markup.
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    for c in s.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    out.replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&").replace("&quot;", "\"").replace("&apos;", "'")
}

fn record_notification(app_name: String, app_icon: String, summary: String, body: String, expire: i32) {
    let now = now_secs();
    let n = {
        let mut inner = SHARED.inner.lock().unwrap();
        inner.seq += 1;
        let n = Notification {
            id: inner.seq,
            app_name,
            summary,
            body: strip_markup(&body),
            icon: if app_icon.is_empty() { None } else { Some(app_icon) },
            shown_at: now,
            expire,
        };
        inner.history.push_back(n.clone());
        while inner.history.len() > HISTORY_CAP {
            inner.history.pop_front();
        }
        inner.latest = Some(n.clone());
        inner.notice_until = Some(now + inner.settings.notification_secs.max(1));
        n
    };
    emit(NOTIFICATION_EVENT, serde_json::to_value(&n).unwrap_or(Value::Null));
    publish(true);
}

fn set_monitor_error(e: Option<String>) {
    SHARED.inner.lock().unwrap().monitor_error = e;
}

/// Match rule for `Notify` calls on the notification interface.
fn notify_rule() -> zbus::Result<zbus::MatchRule<'static>> {
    Ok(zbus::MatchRule::builder()
        .msg_type(zbus::message::Type::MethodCall)
        .interface(NOTIFICATIONS_IFACE)?
        .member("Notify")?
        .build())
}

/// `Stream::next` without pulling in `futures-util`.
struct Next<'a, S>(&'a mut S);

impl<S: zbus::export::futures_core::Stream + Unpin> std::future::Future for Next<'_, S> {
    type Output = Option<S::Item>;
    fn poll(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<Self::Output> {
        std::pin::Pin::new(&mut *self.0).poll_next(cx)
    }
}

/// Monitor thread body: become a bus monitor for `Notify` and mirror every
/// call until `stop` is set. Runs on its own tokio runtime so the wait for
/// the next message can time out and re-check the stop flag (a blocking
/// `MessageIterator::next` could only be interrupted by the next
/// notification).
fn run_monitor(stop: Arc<AtomicBool>) {
    let rt = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
        Ok(rt) => rt,
        Err(e) => {
            set_monitor_error(Some(format!("runtime: {e}")));
            return;
        }
    };
    rt.block_on(async move {
        let conn = match zbus::Connection::session().await {
            Ok(c) => c,
            Err(e) => {
                set_monitor_error(Some(format!("session bus: {e}")));
                return;
            }
        };
        let rule = match notify_rule() {
            Ok(r) => r,
            Err(e) => {
                set_monitor_error(Some(format!("match rule: {e}")));
                return;
            }
        };
        let proxy = match zbus::fdo::MonitoringProxy::new(&conn).await {
            Ok(p) => p,
            Err(e) => {
                set_monitor_error(Some(format!("monitoring proxy: {e}")));
                return;
            }
        };
        if let Err(e) = proxy.become_monitor(&[rule], 0).await {
            set_monitor_error(Some(format!("BecomeMonitor refused: {e}")));
            return;
        }
        set_monitor_error(None);
        let mut stream = zbus::MessageStream::from(conn);
        while !stop.load(Ordering::Relaxed) {
            match tokio::time::timeout(Duration::from_secs(1), Next(&mut stream)).await {
                Ok(Some(Ok(msg))) => {
                    if let Some((app, icon, summary, body, expire)) = parse_notify(&msg) {
                        record_notification(app, icon, summary, body, expire);
                    }
                }
                Ok(Some(Err(e))) => eprintln!("[island] monitor: {e}"),
                Ok(None) => {
                    set_monitor_error(Some("monitor connection closed".into()));
                    return;
                }
                Err(_timeout) => {}
            }
        }
    });
}

// ── Tick thread ─────────────────────────────────────────────────────────

fn run_tick(stop: Arc<AtomicBool>, generation: u64) {
    let conn = crate::system::dbus::session();
    if conn.is_none() {
        eprintln!("[island] no session bus; media is unavailable");
    }
    let mut idle_since: Option<Instant> = None;
    while !stop.load(Ordering::Relaxed) {
        if settings().show_media {
            let media = conn.as_ref().and_then(poll_media);
            SHARED.inner.lock().unwrap().media = media;
        }
        let st = publish(false);
        idle_tick(&st, &mut idle_since, generation);
        for _ in 0..10 {
            if stop.load(Ordering::Relaxed) {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

/// `hide_when_idle`: close the window after [`IDLE_CLOSE_SECS`] without
/// activity, re-create it as soon as something is active again. The sources
/// (this thread, the monitor) keep running either way.
fn idle_tick(st: &Status, idle_since: &mut Option<Instant>, generation: u64) {
    let Some(app) = app_handle() else { return };
    if !st.settings.hide_when_idle {
        *idle_since = None;
        return;
    }
    let active = st.primary != Item::Idle || st.expanded;
    if active {
        *idle_since = None;
        if SHARED.auto_closed.load(Ordering::Relaxed) && !SHARED.manual_hidden.load(Ordering::Relaxed) && !st.window {
            spawn_create_window(app, st.settings.clone(), generation);
        }
        return;
    }
    let since = *idle_since.get_or_insert_with(Instant::now);
    if st.window && since.elapsed() >= Duration::from_secs(IDLE_CLOSE_SECS) {
        SHARED.auto_closed.store(true, Ordering::Relaxed);
        close_window();
        *idle_since = None;
    }
}

// ── Window ──────────────────────────────────────────────────────────────

fn centre_x(app: &AppHandle, width: i32) -> i32 {
    let (sw, _) = popover::screen_size(app);
    ((sw - width) / 2).max(0)
}

/// Clears `creating` however the creation thread exits.
struct CreatingGuard;
impl Drop for CreatingGuard {
    fn drop(&mut self) {
        SHARED.creating.store(false, Ordering::Relaxed);
    }
}

/// Create the island window on a helper thread: wait for a previous
/// instance (closed by `stop`) to go away, then build it (visible).
fn spawn_create_window(app: AppHandle, settings: Settings, generation: u64) {
    if SHARED.creating.swap(true, Ordering::Relaxed) {
        return;
    }
    let spawned = std::thread::Builder::new().name("prism-island-window".into()).spawn(move || {
        let _guard = CreatingGuard;
        for _ in 0..60 {
            if app.get_webview_window(LABEL).is_none() {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        if SHARED.generation.load(Ordering::Relaxed) != generation {
            return; // stopped (or restarted) meanwhile
        }
        if app.get_webview_window(LABEL).is_some() {
            eprintln!("[island] previous window still open; not creating another");
            return;
        }
        let _ = &settings;
        let (w, h) = (160u32, bar_height());
        if !SHARED.script_loaded.load(Ordering::Relaxed) {
            eprintln!("[island] placement script not loaded; falling back to a KWin forced-position rule");
            popover::force_window_position(RULE_GROUP, TITLE, centre_x(&app, w as i32), 0);
        } else {
            // A forced rule left by an earlier version would override the script.
            popover::remove_rule(RULE_GROUP);
        }
        let square = crate::modules::state::load().popover.square_corners;
        SHARED.square.store(square, Ordering::Relaxed);
        let mut builder = WebviewWindowBuilder::new(&app, LABEL, WebviewUrl::App("/island".into()))
            .title(TITLE)
            .inner_size(f64::from(w), f64::from(h))
            .decorations(false)
            .resizable(true)
            .shadow(false)
            .always_on_top(true)
            .skip_taskbar(true)
            .focused(false);
        builder = if square {
            builder.background_color(Color(0, 0, 0, 255))
        } else {
            builder.transparent(true).background_color(Color(0, 0, 0, 0))
        };
        match builder.build() {
            Ok(_) => {
                SHARED.auto_closed.store(false, Ordering::Relaxed);
                SHARED.expanded.store(false, Ordering::Relaxed);
                publish(true);
            }
            Err(e) => eprintln!("[island] could not create window: {e}"),
        }
    });
    if let Err(e) = spawned {
        SHARED.creating.store(false, Ordering::Relaxed);
        eprintln!("[island] could not spawn window thread: {e}");
    }
}

fn close_window() {
    if let Some(win) = app_handle().and_then(|a| a.get_webview_window(LABEL)) {
        let _ = win.close();
    }
}

// ── KWin placement script ───────────────────────────────────────────────

const SCRIPT_TEMPLATE: &str = r#"// Generated by Prism (Notification Island). Places the island window:
// top of the output that holds the top panel, horizontally centred.
(function () {
  var CAPTION = @@CAPTION@@, SVC = @@SVC@@, PATH = @@PATH@@, IFACE = @@IFACE@@;
  var DEFAULT_BAR = @@BAR@@;
  var lastBar = -1, lastWidth = -1, busy = false, hooked = {}, watched = {};

  function key(w) { return String(w.internalId); }
  function isTarget(w) { return !!w && String(w.caption) === CAPTION; }
  function outputs() {
    var out = [], s = workspace.screens || [];
    for (var i = 0; i < s.length; i++) out.push(s[i].geometry);
    return out;
  }
  function inside(r, px, py) {
    return px >= r.x && px < r.x + r.width && py >= r.y && py < r.y + r.height;
  }

  // The top panel: a horizontal dock window flush (within 24 px) with the
  // top of its output. Without one: height DEFAULT_BAR on the first output.
  function detect() {
    var outs = outputs(), best = null, bestOut = null;
    var list = workspace.windowList();
    for (var i = 0; i < list.length; i++) {
      var w = list[i];
      if (!w || w.dock !== true) continue;
      var g = w.frameGeometry;
      if (!(g.width > g.height)) continue;
      for (var j = 0; j < outs.length; j++) {
        var r = outs[j];
        if (inside(r, g.x + g.width / 2, g.y + g.height / 2) && g.y - r.y <= 24) {
          if (best === null || g.y < best.y) { best = g; bestOut = r; }
        }
      }
    }
    var o = bestOut || outs[0] || { x: 0, y: 0, width: workspace.virtualScreenSize.width, height: workspace.virtualScreenSize.height };
    return { bar: best ? Math.round(best.height) : DEFAULT_BAR, sx: o.x, sy: o.y, sw: o.width };
  }

  function report(d) {
    var sw = Math.round(d.sw);
    if (d.bar === lastBar && sw === lastWidth) return;
    lastBar = d.bar; lastWidth = sw;
    callDBus(SVC, PATH, IFACE, "bar", String(d.bar), String(sw));
  }

  function place(w) {
    if (busy || !isTarget(w)) return;
    var d = detect();
    report(d);
    if (w.keepAbove !== true) w.keepAbove = true;
    if (w.noBorder !== true) w.noBorder = true;
    if (w.skipTaskbar !== true) w.skipTaskbar = true;
    if (w.skipPager !== true) w.skipPager = true;
    if (w.skipSwitcher !== true) w.skipSwitcher = true;
    var g = w.frameGeometry;
    var nx = Math.round(d.sx + (d.sw - g.width) / 2), ny = Math.round(d.sy);
    if (Math.abs(g.x - nx) > 0.5 || Math.abs(g.y - ny) > 0.5) {
      busy = true;
      try { w.frameGeometry = { x: nx, y: ny, width: g.width, height: g.height }; }
      finally { busy = false; }
    }
  }

  function placeAll() {
    var list = workspace.windowList();
    for (var i = 0; i < list.length; i++) if (isTarget(list[i])) place(list[i]);
  }

  function hook(w) {
    if (hooked[key(w)]) return;
    hooked[key(w)] = true;
    w.frameGeometryChanged.connect(function () { place(w); });
  }

  function watch(w) {
    if (!w || watched[key(w)]) return;
    watched[key(w)] = true;
    if (w.captionChanged) w.captionChanged.connect(function () { if (isTarget(w)) { hook(w); place(w); } });
    // A moving/resizing panel changes the bar height we report.
    if (w.dock === true) w.frameGeometryChanged.connect(function () { report(detect()); placeAll(); });
    if (isTarget(w)) { hook(w); place(w); }
  }

  workspace.windowAdded.connect(watch);
  workspace.windowRemoved.connect(function (w) { if (w) { delete hooked[key(w)]; delete watched[key(w)]; } });
  var sigs = ["virtualScreenGeometryChanged", "virtualScreenSizeChanged"];
  for (var s = 0; s < sigs.length; s++) if (workspace[sigs[s]]) workspace[sigs[s]].connect(function () { report(detect()); placeAll(); });

  var all = workspace.windowList();
  for (var i = 0; i < all.length; i++) watch(all[i]);
  report(detect());
})();
"#;

fn js_string(s: &str) -> String {
    // JSON string literals are valid JS; also neutralise U+2028/2029.
    serde_json::to_string(s)
        .unwrap_or_else(|_| "\"\"".into())
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029")
}

/// The placement script for the window captioned `caption`, reporting the
/// panel height to `service`.
pub fn generate_script(service: &str, caption: &str) -> String {
    SCRIPT_TEMPLATE
        .replace("@@CAPTION@@", &js_string(caption))
        .replace("@@SVC@@", &js_string(service))
        .replace("@@PATH@@", &js_string(OBJECT_PATH))
        .replace("@@IFACE@@", &js_string(IFACE))
        .replace("@@BAR@@", &DEFAULT_BAR.to_string())
}

fn script_path() -> Option<std::path::PathBuf> {
    Some(crate::modules::journal::data_dir(MANIFEST.id)?.join("island-place.js"))
}

fn qdbus(args: &[&str]) -> Result<String, String> {
    let out = Command::new("qdbus6").args(args).output().map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

fn load_script(path: &std::path::Path, plugin: &str) -> Result<(), String> {
    let _ = qdbus(&["org.kde.KWin", "/Scripting", "org.kde.kwin.Scripting.unloadScript", plugin]);
    let p = path.to_string_lossy();
    let id = qdbus(&["org.kde.KWin", "/Scripting", "org.kde.kwin.Scripting.loadScript", &p, plugin])?;
    if id.trim().parse::<i64>().map(|n| n < 0).unwrap_or(true) {
        return Err(format!("KWin refused the script (returned {id:?})"));
    }
    qdbus(&["org.kde.KWin", "/Scripting", "org.kde.kwin.Scripting.start"]).map(|_| ())
}

fn unload_script(plugin: &str) {
    let _ = qdbus(&["org.kde.KWin", "/Scripting", "org.kde.kwin.Scripting.unloadScript", plugin]);
}

/// D-Bus object the script calls back into.
struct Service;

#[zbus::interface(name = "org.prism.Island")]
impl Service {
    fn bar(&self, height: String, screen_width: String) {
        let (Ok(h), Ok(w)) = (height.trim().parse::<u32>(), screen_width.trim().parse::<u32>()) else { return };
        let old = SHARED.bar_height.swap(h.clamp(1, MAX_HEIGHT), Ordering::Relaxed);
        SHARED.screen_width.store(w, Ordering::Relaxed);
        if old != h {
            // Off the D-Bus executor: publishing queries other modules.
            std::thread::spawn(|| {
                publish(true);
            });
        }
    }
}

fn serve() -> Result<zbus::blocking::Connection, String> {
    let err = |e: zbus::Error| e.to_string();
    zbus::blocking::connection::Builder::session()
        .map_err(err)?
        .name(SERVICE_NAME)
        .map_err(err)?
        .serve_at(OBJECT_PATH, Service)
        .map_err(err)?
        .build()
        .map_err(err)
}

/// Own the callback name, write the script and load it. Failures are
/// recorded (and the forced-position rule is used instead).
fn setup_placement() -> Option<zbus::blocking::Connection> {
    let result = (|| {
        let conn = serve()?;
        let path = script_path().ok_or("no XDG data dir")?;
        std::fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
        std::fs::write(&path, generate_script(SERVICE_NAME, TITLE)).map_err(|e| e.to_string())?;
        load_script(&path, PLUGIN)?;
        Ok::<_, String>(conn)
    })();
    match result {
        Ok(conn) => {
            SHARED.script_loaded.store(true, Ordering::Relaxed);
            SHARED.inner.lock().unwrap().script_error = None;
            Some(conn)
        }
        Err(e) => {
            eprintln!("[island] placement script failed: {e}");
            SHARED.script_loaded.store(false, Ordering::Relaxed);
            SHARED.inner.lock().unwrap().script_error = Some(e);
            None
        }
    }
}

// ── Module ──────────────────────────────────────────────────────────────

struct Worker {
    stop: Arc<AtomicBool>,
    tick: JoinHandle<()>,
    monitor: JoinHandle<()>,
    /// Owns `org.prism.Island` while the module runs.
    _conn: Option<zbus::blocking::Connection>,
}

#[derive(Default)]
pub struct Island {
    worker: Mutex<Option<Worker>>,
}

impl Module for Island {
    fn manifest(&self) -> &'static ModuleManifest {
        &MANIFEST
    }

    fn start(&self, ctx: &ModuleCtx) -> Result<(), String> {
        self.stop();
        let settings = crate::modules::state::settings_for::<Settings>(MANIFEST.id);
        {
            let mut inner = SHARED.inner.lock().unwrap();
            inner.settings = settings.clone();
            inner.ctx = Some(ctx.clone());
            inner.monitor_error = None;
            inner.script_error = None;
            inner.last = None;
        }
        SHARED.expanded.store(false, Ordering::Relaxed);
        SHARED.auto_closed.store(false, Ordering::Relaxed);
        SHARED.manual_hidden.store(false, Ordering::Relaxed);
        let generation = SHARED.generation.fetch_add(1, Ordering::Relaxed) + 1;

        // No app handle in tests: run headless (no script, no window).
        let conn = if ctx.app.is_some() { setup_placement() } else { None };

        let stop = Arc::new(AtomicBool::new(false));
        let tick = std::thread::Builder::new()
            .name("prism-island".into())
            .spawn({
                let stop = stop.clone();
                move || run_tick(stop, generation)
            })
            .map_err(|e| format!("failed to spawn island thread: {e}"))?;
        let monitor = std::thread::Builder::new()
            .name("prism-island-monitor".into())
            .spawn({
                let stop = stop.clone();
                move || run_monitor(stop)
            })
            .map_err(|e| format!("failed to spawn island monitor thread: {e}"))?;
        *self.worker.lock().unwrap() = Some(Worker { stop, tick, monitor, _conn: conn });
        SHARED.running.store(true, Ordering::Relaxed);

        if let Some(app) = ctx.app.clone() {
            spawn_create_window(app, settings, generation);
        }
        Ok(())
    }

    fn stop(&self) {
        SHARED.generation.fetch_add(1, Ordering::Relaxed);
        let worker = self.worker.lock().unwrap().take();
        if let Some(w) = worker {
            w.stop.store(true, Ordering::Relaxed);
            let _ = w.tick.join();
            let _ = w.monitor.join();
            unload_script(PLUGIN);
        }
        SHARED.script_loaded.store(false, Ordering::Relaxed);
        SHARED.running.store(false, Ordering::Relaxed);
        SHARED.expanded.store(false, Ordering::Relaxed);
        close_window();
    }

    fn popover_state(&self) -> Value {
        serde_json::to_value(status()).unwrap_or(Value::Null)
    }
}

// ── Tauri commands ──────────────────────────────────────────────────────

#[tauri::command]
pub fn island_status() -> Status {
    status()
}

/// Open the card (`true`) or go back to rest (`false`). Only drives the page
/// state; the window size comes from `island_set_size`.
#[tauri::command]
pub fn island_expand(expanded: bool) -> Result<Status, String> {
    ensure_running()?;
    if SHARED.expanded.swap(expanded, Ordering::Relaxed) != expanded {
        publish(true);
    }
    Ok(status())
}

/// Resize the island window (logical px): width 56..=640, height
/// bar height..=320. The KWin script keeps it centred and pinned to the top.
/// Returns the clamped size.
#[tauri::command(async)]
pub fn island_set_size(width: u32, height: u32) -> Result<(u32, u32), String> {
    ensure_running()?;
    let (w, h) = clamp_size(width, height, bar_height());
    if let Some(win) = app_handle().and_then(|a| a.get_webview_window(LABEL)) {
        win.set_size(LogicalSize::new(f64::from(w), f64::from(h))).map_err(|e| e.to_string())?;
    }
    Ok((w, h))
}

/// `playpause` | `next` | `previous` on the player currently shown.
#[tauri::command(async)]
pub fn island_media(action: String) -> Result<(), String> {
    ensure_running()?;
    let method = media_method(&action)?;
    let player = SHARED.inner.lock().unwrap().media.as_ref().map(|m| m.player.clone()).ok_or("no media player")?;
    let conn = crate::system::dbus::session().ok_or("no session bus")?;
    conn.call_method(Some(player.as_str()), MPRIS_PATH, Some(MPRIS_PLAYER), method, &())
        .map(|_| ())
        .map_err(|e| format!("{player}: {method}: {e}"))
}

/// Clear the notification shown on the island (history is kept).
#[tauri::command]
pub fn island_dismiss() -> Status {
    {
        let mut inner = SHARED.inner.lock().unwrap();
        inner.latest = None;
        inner.notice_until = None;
    }
    publish(true);
    status()
}

/// Quick actions delegating to the other modules' commands:
/// `pomodoro_toggle` (start / pause / resume) and `keep_awake_toggle`.
#[tauri::command]
pub fn island_quick(action: String) -> Result<Status, String> {
    use crate::modules_impl::{keep_awake, pomodoro};
    match action.as_str() {
        "pomodoro_toggle" => {
            let snap = module_state("pomodoro");
            let running = snap.get("ends_at").map(|v| !v.is_null()).unwrap_or(false);
            let paused = snap.get("paused").and_then(Value::as_bool).unwrap_or(false);
            if running {
                pomodoro::pomodoro_pause();
            } else if paused {
                pomodoro::pomodoro_resume()?;
            } else {
                pomodoro::pomodoro_start(None, None)?;
            }
        }
        "pomodoro_skip" => {
            pomodoro::pomodoro_skip()?;
        }
        "keep_awake_stop" => {
            keep_awake::keep_awake_stop();
        }
        "keep_awake_toggle" => {
            let active = module_state("keep-awake").get("active").and_then(Value::as_bool).unwrap_or(false);
            if active {
                keep_awake::keep_awake_stop();
            } else {
                let minutes = crate::modules::state::settings_for::<keep_awake::Settings>("keep-awake").default_minutes;
                keep_awake::keep_awake_start(Some(minutes))?;
            }
        }
        other => return Err(format!("unknown quick action `{other}`")),
    }
    publish(true);
    Ok(status())
}

/// Ask the host to show the main window (`prism:open`), optionally at a route.
#[tauri::command]
pub fn island_open_prism(route: Option<String>) {
    emit("prism:open", json!({ "route": route }));
}

/// Show (create) or hide (close) the island window without touching the
/// module. Hidden windows are closed rather than hidden because a window
/// shown after being hidden paints black on Wayland.
#[tauri::command(async)]
pub fn island_visible(visible: bool) -> Result<Status, String> {
    ensure_running()?;
    if visible {
        SHARED.manual_hidden.store(false, Ordering::Relaxed);
        SHARED.auto_closed.store(false, Ordering::Relaxed);
        let app = app_handle().ok_or("no app handle")?;
        if app.get_webview_window(LABEL).is_none() {
            let generation = SHARED.generation.load(Ordering::Relaxed);
            spawn_create_window(app, settings(), generation);
            // Give the helper thread a moment so the returned status reflects it.
            for _ in 0..20 {
                std::thread::sleep(Duration::from_millis(50));
                if window_exists() {
                    break;
                }
            }
        }
    } else {
        SHARED.manual_hidden.store(true, Ordering::Relaxed);
        close_window();
        SHARED.expanded.store(false, Ordering::Relaxed);
        for _ in 0..20 {
            std::thread::sleep(Duration::from_millis(50));
            if !window_exists() {
                break;
            }
        }
    }
    publish(true);
    Ok(status())
}

/// Mirrored notifications, newest last (capped at 20).
#[tauri::command]
pub fn island_history() -> Vec<Notification> {
    SHARED.inner.lock().unwrap().history.iter().cloned().collect()
}

// ── Tests ───────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use zbus::zvariant::Value as ZValue;

    #[test]
    fn settings_defaults_and_overrides() {
        let s: Settings = serde_json::from_value(json!({})).unwrap();
        assert_eq!(s, Settings::default());
        assert_eq!(s.notification_secs, 6);
        assert_eq!(s.collapse_after_secs, 4);
        assert!(s.hover_peek && !s.hide_when_idle);
        let s: Settings = serde_json::from_value(json!({ "outline": true, "hide_when_idle": true, "hover_peek": false })).unwrap();
        assert!(s.outline && s.hide_when_idle && !s.hover_peek);
        assert!(s.show_media);
    }

    #[test]
    fn old_settings_shape_still_parses() {
        // Saved by the floating-card version: `size` and `offset_y` are gone.
        let s: Settings = serde_json::from_value(json!({
            "size": "compact", "offset_y": 12, "outline": true, "show_media": false,
            "show_notifications": true, "show_timer": true, "show_keep_awake": false,
            "notification_secs": 9, "collapse_after_secs": 2
        }))
        .unwrap();
        assert!(s.outline && !s.show_media && !s.show_keep_awake);
        assert_eq!((s.notification_secs, s.collapse_after_secs), (9, 2));
        assert!(s.hover_peek);
        // And through TOML, which is how settings are stored.
        let s2: Settings = toml::from_str("size = \"spacious\"\noffset_y = 3\noutline = true\n").unwrap();
        assert!(s2.outline);
        let back: Settings = toml::from_str(&toml::to_string(&s2).unwrap()).unwrap();
        assert_eq!(back, s2);
    }

    #[test]
    fn primary_item_priority() {
        use Item::*;
        assert_eq!(primary_item(false, false, false, false), Idle);
        assert_eq!(primary_item(true, true, true, true), Notification);
        assert_eq!(primary_item(false, true, true, true), Media);
        assert_eq!(primary_item(false, false, true, true), Pomodoro);
        assert_eq!(primary_item(false, false, false, true), KeepAwake);
        assert_eq!(active_items(true, false, true, true), vec![Notification, Pomodoro, KeepAwake]);
        assert!(active_items(false, false, false, false).is_empty());
        assert_eq!(serde_json::to_value(KeepAwake).unwrap(), "keep_awake");
    }

    #[test]
    fn centre_and_origin_math() {
        let out = Rect { x: 0.0, y: 0.0, w: 2560.0, h: 1440.0 };
        assert_eq!(island_origin(out, 200.0), (1180, 0));
        assert_eq!(island_origin(out, 421.0), (1070, 0)); // .5 rounds up like Math.round
        // Second output to the right, with a y offset.
        let right = Rect { x: 2560.0, y: 40.0, w: 1920.0, h: 1080.0 };
        assert_eq!(island_origin(right, 420.0), (3310, 40));
    }

    #[test]
    fn size_clamping() {
        assert_eq!(clamp_size(10, 5, 32), (56, 32));
        assert_eq!(clamp_size(100, 100, 32), (100, 100));
        assert_eq!(clamp_size(9999, 9999, 32), (640, 320));
        assert_eq!(clamp_size(300, 20, 36), (300, 36));
        assert_eq!(clamp_size(300, 40, 9999), (300, 320)); // absurd bar can't exceed the cap
        assert_eq!(clamp_size(300, 40, 0), (300, 40));
    }

    #[test]
    fn script_generation() {
        let js = generate_script("org.prism.Island", "Prism Island");
        assert!(!js.contains("@@"), "unreplaced placeholder");
        let (mut o, mut c) = (0i32, 0i32);
        for ch in js.lines().filter(|l| !l.trim_start().starts_with("//")).collect::<Vec<_>>().join("\n").chars() {
            match ch {
                '{' => o += 1,
                '}' => c += 1,
                _ => {}
            }
        }
        assert_eq!(o, c, "unbalanced braces");
        let (mut p, mut q) = (0i32, 0i32);
        for ch in js.chars() {
            match ch {
                '(' => p += 1,
                ')' => q += 1,
                _ => {}
            }
        }
        assert_eq!(p, q, "unbalanced parens");
        assert!(js.contains("\"Prism Island\"") && js.contains("\"org.prism.Island\"") && js.contains("\"/island\""));
        assert!(js.contains("frameGeometryChanged") && js.contains("windowAdded") && js.contains("keepAbove"));
        // Hostile caption stays inside its string literal.
        let js = generate_script("svc", "a\"b\\c\n</script>\u{2028}");
        assert!(js.contains(r#""a\"b\\c\n</script>\u2028""#));
        assert!(!js.contains("@@") && !js.contains('\u{2028}'));
    }

    #[test]
    fn script_is_valid_javascript_when_node_is_present() {
        let dir = std::env::temp_dir().join(format!("island-js-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("place.js");
        std::fs::write(&f, generate_script("org.prism.Island", "Prism Island")).unwrap();
        match Command::new("node").arg("--check").arg(&f).output() {
            Ok(o) => assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr)),
            Err(_) => eprintln!("node not found; skipped"),
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    fn props(status: &str, title: &str, artists: Vec<&'static str>, art: &str, length: i64) -> HashMap<String, OwnedValue> {
        let mut meta: HashMap<String, ZValue<'static>> = HashMap::new();
        meta.insert("xesam:title".into(), ZValue::from(title.to_string()));
        meta.insert("xesam:artist".into(), ZValue::from(artists));
        meta.insert("mpris:artUrl".into(), ZValue::from(art.to_string()));
        meta.insert("mpris:length".into(), ZValue::from(length));
        let mut p = HashMap::new();
        p.insert("PlaybackStatus".to_string(), OwnedValue::try_from(ZValue::from(status.to_string())).unwrap());
        p.insert("Metadata".to_string(), OwnedValue::from(meta));
        p.insert("Position".to_string(), OwnedValue::try_from(ZValue::from(65_000_000i64)).unwrap());
        p
    }

    #[test]
    fn media_from_mpris_properties() {
        let p = props("Playing", "Song", vec!["A", "B"], "https://x/art.jpg", 245_000_000);
        let m = media_from_props("org.mpris.MediaPlayer2.test", &p);
        assert!(m.playing);
        assert_eq!(m.title, "Song");
        assert_eq!(m.artist, "A, B");
        assert_eq!(m.art_url.as_deref(), Some("https://x/art.jpg"));
        assert_eq!(m.length_secs, Some(245));
        assert_eq!(m.position_secs, Some(65));
        assert_eq!(m.player, "org.mpris.MediaPlayer2.test");

        let p = props("Paused", "", vec![], "", 0);
        let m = media_from_props("p", &p);
        assert!(!m.playing);
        assert_eq!(m.title, "");
        assert_eq!(m.artist, "");
        assert_eq!(m.art_url, None);
        assert_eq!(m.length_secs, None);

        // Artist as a plain string, title inside an explicit variant.
        let mut meta: HashMap<String, ZValue<'static>> = HashMap::new();
        meta.insert("xesam:artist".into(), ZValue::from("Solo".to_string()));
        meta.insert("xesam:title".into(), ZValue::Value(Box::new(ZValue::from("T".to_string()))));
        let mut p: HashMap<String, OwnedValue> = HashMap::new();
        p.insert("Metadata".into(), OwnedValue::from(meta));
        let m = media_from_props("p", &p);
        assert_eq!(m.artist, "Solo");
        assert_eq!(m.title, "T");
        assert!(!m.playing);
    }

    #[test]
    fn media_actions() {
        assert_eq!(media_method("playpause").unwrap(), "PlayPause");
        assert_eq!(media_method("next").unwrap(), "Next");
        assert_eq!(media_method("previous").unwrap(), "Previous");
        assert!(media_method("stop").is_err());
    }

    #[test]
    fn parses_notify_call_and_ignores_others() {
        let body: NotifyBody = (
            "Mail".into(),
            0,
            "mail-unread".into(),
            "New message".into(),
            "From <b>Bob</b>".into(),
            vec![],
            HashMap::new(),
            5000,
        );
        let msg = zbus::message::Message::method_call("/org/freedesktop/Notifications", "Notify")
            .unwrap()
            .destination("org.freedesktop.Notifications")
            .unwrap()
            .interface(NOTIFICATIONS_IFACE)
            .unwrap()
            .build(&body)
            .unwrap();
        let (app, icon, summary, body, expire) = parse_notify(&msg).expect("parsed");
        assert_eq!(app, "Mail");
        assert_eq!(icon, "mail-unread");
        assert_eq!(summary, "New message");
        assert_eq!(body, "From <b>Bob</b>");
        assert_eq!(expire, 5000);
        assert_eq!(strip_markup(&body), "From Bob");

        let other = zbus::message::Message::method_call("/org/freedesktop/Notifications", "GetCapabilities")
            .unwrap()
            .interface(NOTIFICATIONS_IFACE)
            .unwrap()
            .build(&())
            .unwrap();
        assert!(parse_notify(&other).is_none());
    }

    #[test]
    fn strip_markup_entities() {
        assert_eq!(strip_markup("a &lt;b&gt; &amp; c"), "a <b> & c");
        assert_eq!(strip_markup("<a href=\"x\">link</a>"), "link");
    }

    #[test]
    fn prism_activity_extraction() {
        let idle = json!({ "phase": "idle", "remaining_secs": 1500, "paused": false });
        assert!(pomodoro_info(&idle).is_none());
        let work = json!({ "phase": "work", "remaining_secs": 1477, "ends_at": 1_700_000_000u64, "paused": false });
        let p = pomodoro_info(&work).unwrap();
        assert_eq!(p.phase, "work");
        assert_eq!(p.remaining_secs, 1477);
        assert_eq!(p.ends_at, Some(1_700_000_000));
        assert!(pomodoro_info(&Value::Null).is_none());

        assert!(keep_awake_info(&json!({ "active": false })).is_none());
        let k = keep_awake_info(&json!({ "active": true, "remaining_secs": 90 })).unwrap();
        assert_eq!(k.remaining_secs, Some(90));
        let k = keep_awake_info(&json!({ "active": true, "remaining_secs": null })).unwrap();
        assert_eq!(k.remaining_secs, None);

        assert_eq!(updates_total(&json!({ "total": 7 })), 7);
        assert_eq!(updates_total(&Value::Null), 0);
    }

    #[test]
    fn notification_history_is_capped_and_dismissable() {
        // Headless: no ctx, so emits are no-ops.
        for i in 0..25 {
            record_notification(format!("app{i}"), String::new(), format!("s{i}"), "b".into(), -1);
        }
        let hist = island_history();
        assert_eq!(hist.len(), HISTORY_CAP);
        assert_eq!(hist.last().unwrap().summary, "s24");
        assert_eq!(hist.first().unwrap().summary, "s5");
        let st = status();
        assert_eq!(st.notification.as_ref().map(|n| n.app_name.as_str()), Some("app24"));
        assert!(st.notice_until.is_some());
        let st = island_dismiss();
        assert!(st.notification.is_none());
        assert!(st.notice_until.is_none());
        assert_eq!(island_history().len(), HISTORY_CAP);
    }

    #[test]
    fn change_detection_ignores_position() {
        let s = Settings::default();
        let a = Status {
            expanded: false,
            window: false,
            bar_height: 32,
            screen_width: 2560,
            script_loaded: true,
            script_error: None,
            square: false,
            primary: Item::Media,
            others: vec![],
            media: Some(Media {
                title: "t".into(),
                artist: "a".into(),
                art_url: None,
                playing: true,
                player: "p".into(),
                length_secs: Some(10),
                position_secs: Some(1),
            }),
            notification: None,
            notice_until: None,
            pomodoro: None,
            keep_awake: None,
            updates: 0,
            monitor_error: None,
            settings: s,
        };
        let mut b = a.clone();
        b.media.as_mut().unwrap().position_secs = Some(2);
        assert_eq!(a.comparable(), b.comparable());
        b.media.as_mut().unwrap().playing = false;
        assert_ne!(a.comparable(), b.comparable());
    }

    /// Tries `BecomeMonitor` for `Notify` on a throwaway connection and
    /// reports whether this bus accepts it. Passes either way; nothing is
    /// sent to the notification server.
    #[test]
    fn become_monitor_on_session_bus() {
        if std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_none() {
            eprintln!("become_monitor: skipped (no session bus)");
            return;
        }
        let conn = match zbus::blocking::Connection::session() {
            Ok(c) => c,
            Err(e) => {
                eprintln!("become_monitor: skipped (session bus: {e})");
                return;
            }
        };
        let rule = notify_rule().expect("rule");
        assert_eq!(rule.to_string(), "type='method_call',interface='org.freedesktop.Notifications',member='Notify'");
        let proxy = zbus::blocking::fdo::MonitoringProxy::new(&conn).expect("monitoring proxy");
        match proxy.become_monitor(&[rule], 0) {
            Ok(()) => eprintln!("become_monitor: ACCEPTED on this session bus (Notify mirror will work)"),
            Err(e) => eprintln!("become_monitor: REFUSED on this session bus: {e} (island will report monitor_error)"),
        }
        drop(conn);
    }

    /// The monitor thread must exit promptly on stop even when no
    /// notification ever arrives (the timeout loop, not the next message).
    #[test]
    fn monitor_thread_stops_without_traffic() {
        if std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_none() {
            eprintln!("monitor stop: skipped (no session bus)");
            return;
        }
        let stop = Arc::new(AtomicBool::new(false));
        let h = std::thread::spawn({
            let stop = stop.clone();
            move || run_monitor(stop)
        });
        std::thread::sleep(Duration::from_millis(500));
        stop.store(true, Ordering::Relaxed);
        let started = std::time::Instant::now();
        while !h.is_finished() {
            assert!(started.elapsed() < Duration::from_secs(5), "monitor thread did not stop");
            std::thread::sleep(Duration::from_millis(50));
        }
        let err = SHARED.inner.lock().unwrap().monitor_error.clone();
        eprintln!("monitor stop: thread exited in {:?}; monitor_error = {err:?}", started.elapsed());
    }

    /// MPRIS read-only probe: lists players and reads their properties
    /// without controlling anything. Prints what it found; passes always.
    #[test]
    fn mpris_probe_is_read_only() {
        let Some(conn) = crate::system::dbus::session() else {
            eprintln!("mpris: skipped (no session bus)");
            return;
        };
        match poll_media(&conn) {
            Some(m) => eprintln!("mpris: {} — {} by {} (playing={})", m.player, m.title, m.artist, m.playing),
            None => eprintln!("mpris: no players on the bus"),
        }
    }
}
