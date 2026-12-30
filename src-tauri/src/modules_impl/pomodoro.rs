//! Pomodoro / focus timer. Background module.
//!
//! The timer itself is a pure state machine ([`Machine`]) driven by an
//! injected clock (`now` in unix seconds, `today` as `YYYY-MM-DD`), so it is
//! unit-testable without threads or notifications. A worker thread ticks it
//! once a second while the module is enabled; on expiry it notifies, bumps
//! the daily counter, emits `module:pomodoro:phase` and auto-starts the next
//! phase when the matching `auto_start_*` setting is on.
//!
//! Completed-work-session counts live in `<data_dir>/stats.json` as a small
//! per-day history (capped at 90 days). A missing or corrupt file is treated
//! as empty.

use crate::modules::{Category, Module, ModuleCtx, ModuleManifest, Permission, PopoverWidget};
use crate::system::notify::{self, Urgency};
use once_cell::sync::Lazy;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub static MANIFEST: ModuleManifest = ModuleManifest {
    id: "pomodoro",
    name: "Pomodoro",
    description: "Focus timer: work sessions and breaks with notifications and a daily session count.",
    category: Category::Tools,
    version: "0.1.0",
    background: true,
    requires: &[],
    permissions: &[Permission::Notifications, Permission::FilesWrite("~/.local/share/prism/modules/pomodoro")],
    touches: &[],
    popover: Some(PopoverWidget { tab: Category::Tools, component: "pomodoro" }),
    route: "pomodoro",
};

/// Days of per-day history kept in `stats.json`.
const HISTORY_DAYS: usize = 90;

/// `stop()` followed by `start()` within this many seconds is a settings
/// reload (`set_module_settings` restarts the module), not the user
/// disabling it: a timer paused by that `stop()` is resumed.
const RESTART_RESUME_WINDOW_SECS: u64 = 5;

// ── Settings ────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub work_mins: u32,
    pub short_break_mins: u32,
    pub long_break_mins: u32,
    /// Work sessions before a long break.
    pub cycles_before_long: u32,
    pub auto_start_breaks: bool,
    pub auto_start_work: bool,
    pub notify: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            work_mins: 25,
            short_break_mins: 5,
            long_break_mins: 15,
            cycles_before_long: 4,
            auto_start_breaks: true,
            auto_start_work: false,
            notify: true,
        }
    }
}

// ── State machine ───────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Idle,
    Work,
    ShortBreak,
    LongBreak,
}

impl Phase {
    pub fn parse(s: &str) -> Option<Phase> {
        match s {
            "idle" => Some(Phase::Idle),
            "work" => Some(Phase::Work),
            "short_break" => Some(Phase::ShortBreak),
            "long_break" => Some(Phase::LongBreak),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct State {
    pub phase: Phase,
    /// What `start()` without an explicit phase begins; after a phase ends
    /// without auto-start this is the phase the cycle calls for next.
    pub next_phase: Phase,
    /// Unix seconds the running phase ends at.
    pub ends_at: Option<u64>,
    /// Seconds left while paused.
    pub paused_remaining: Option<u64>,
    /// Unix seconds the current phase (or the paused one) began.
    pub started_at: Option<u64>,
    /// Full length of the current phase in seconds (progress denominator).
    pub duration_secs: u64,
    pub completed_work_sessions_today: u32,
    /// Work sessions completed since the last long break.
    pub cycle_position: u32,
    /// `YYYY-MM-DD` the daily counter belongs to.
    pub date: String,
}

/// What `Machine::tick` reports when a phase runs out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Expired {
    pub finished: Phase,
    pub next: Phase,
    pub auto_started: bool,
}

/// The pure timer: every method takes the clock as an argument.
pub struct Machine {
    pub settings: Settings,
    pub state: State,
    /// `date -> completed work sessions`, oldest first.
    pub history: BTreeMap<String, u32>,
}

impl Machine {
    pub fn new(settings: Settings, history: BTreeMap<String, u32>, today: &str) -> Self {
        let completed = history.get(today).copied().unwrap_or(0);
        Self {
            settings,
            state: State {
                phase: Phase::Idle,
                next_phase: Phase::Work,
                ends_at: None,
                paused_remaining: None,
                started_at: None,
                duration_secs: 0,
                completed_work_sessions_today: completed,
                cycle_position: 0,
                date: today.to_string(),
            },
            history,
        }
    }

    fn cycles_before_long(&self) -> u32 {
        self.settings.cycles_before_long.max(1)
    }

    /// Length of a phase in seconds per the settings.
    pub fn phase_secs(&self, phase: Phase) -> u64 {
        let mins = match phase {
            Phase::Idle => 0,
            Phase::Work => self.settings.work_mins,
            Phase::ShortBreak => self.settings.short_break_mins,
            Phase::LongBreak => self.settings.long_break_mins,
        };
        u64::from(mins.max(1)) * 60
    }

    /// Reset the daily counter when the date changes.
    pub fn roll_day(&mut self, today: &str) {
        if self.state.date != today {
            self.state.date = today.to_string();
            self.state.completed_work_sessions_today = self.history.get(today).copied().unwrap_or(0);
        }
    }

    pub fn is_running(&self) -> bool {
        self.state.ends_at.is_some()
    }

    pub fn is_paused(&self) -> bool {
        self.state.paused_remaining.is_some()
    }

    /// Begin `phase` (default: `next_phase`) for `minutes` (default: per
    /// settings). Replaces whatever is running.
    pub fn start(&mut self, phase: Option<Phase>, minutes: Option<u32>, now: u64) -> Result<(), String> {
        let phase = phase.unwrap_or(self.state.next_phase);
        if phase == Phase::Idle {
            return Err("cannot start the idle phase".into());
        }
        if phase == Phase::Work && self.state.cycle_position >= self.cycles_before_long() {
            // The long break was skipped by starting work directly.
            self.state.cycle_position = 0;
        }
        let secs = match minutes {
            Some(m) => u64::from(m.max(1)) * 60,
            None => self.phase_secs(phase),
        };
        self.state.phase = phase;
        self.state.next_phase = phase;
        self.state.duration_secs = secs;
        self.state.ends_at = Some(now + secs);
        self.state.paused_remaining = None;
        self.state.started_at = Some(now);
        Ok(())
    }

    pub fn pause(&mut self, now: u64) {
        if let Some(end) = self.state.ends_at {
            self.state.paused_remaining = Some(end.saturating_sub(now));
            self.state.ends_at = None;
        }
    }

    pub fn resume(&mut self, now: u64) {
        if let Some(left) = self.state.paused_remaining {
            self.state.ends_at = Some(now + left);
            self.state.paused_remaining = None;
        }
    }

    /// The phase the cycle calls for after `finished` ran (or was skipped).
    /// Assumes `cycle_position` already reflects any completed work.
    fn next_after(&self, finished: Phase) -> Phase {
        match finished {
            Phase::Work => {
                if self.state.cycle_position >= self.cycles_before_long() {
                    Phase::LongBreak
                } else {
                    Phase::ShortBreak
                }
            }
            _ => Phase::Work,
        }
    }

    /// Abandon the current phase and start the next one. A skipped work
    /// session does not count.
    pub fn skip(&mut self, now: u64) {
        let finished = self.state.phase;
        if finished == Phase::Idle {
            return;
        }
        if finished == Phase::LongBreak {
            self.state.cycle_position = 0;
        }
        let next = self.next_after(finished);
        let _ = self.start(Some(next), None, now);
    }

    /// Back to idle; today's count is kept, the cycle is not.
    pub fn reset(&mut self) {
        self.state.phase = Phase::Idle;
        self.state.next_phase = Phase::Work;
        self.state.ends_at = None;
        self.state.paused_remaining = None;
        self.state.started_at = None;
        self.state.duration_secs = 0;
        self.state.cycle_position = 0;
    }

    fn go_idle(&mut self, next: Phase) {
        self.state.phase = Phase::Idle;
        self.state.next_phase = next;
        self.state.ends_at = None;
        self.state.paused_remaining = None;
        self.state.started_at = None;
        self.state.duration_secs = 0;
    }

    /// Advance the clock. Returns what happened if the running phase ended.
    pub fn tick(&mut self, now: u64, today: &str) -> Option<Expired> {
        self.roll_day(today);
        let end = self.state.ends_at?;
        if now < end {
            return None;
        }
        let finished = self.state.phase;
        match finished {
            Phase::Work => {
                self.state.completed_work_sessions_today += 1;
                self.history.insert(today.to_string(), self.state.completed_work_sessions_today);
                while self.history.len() > HISTORY_DAYS {
                    self.history.pop_first();
                }
                self.state.cycle_position += 1;
            }
            Phase::LongBreak => self.state.cycle_position = 0,
            Phase::ShortBreak => {}
            Phase::Idle => {
                self.go_idle(Phase::Work);
                return None;
            }
        }
        let next = self.next_after(finished);
        let auto = if finished == Phase::Work { self.settings.auto_start_breaks } else { self.settings.auto_start_work };
        if auto {
            let _ = self.start(Some(next), None, now);
        } else {
            self.go_idle(next);
        }
        Some(Expired { finished, next, auto_started: auto })
    }

    /// Seconds left in the current phase; when idle, the length of the
    /// phase that would start next.
    pub fn remaining(&self, now: u64) -> u64 {
        if let Some(end) = self.state.ends_at {
            end.saturating_sub(now)
        } else if let Some(left) = self.state.paused_remaining {
            left
        } else {
            self.phase_secs(self.state.next_phase)
        }
    }

    pub fn snapshot(&self, now: u64, running: bool) -> Snapshot {
        let total_secs = if self.state.phase == Phase::Idle {
            self.phase_secs(self.state.next_phase)
        } else {
            self.state.duration_secs
        };
        Snapshot {
            state: self.state.clone(),
            remaining_secs: self.remaining(now),
            total_secs,
            paused: self.is_paused(),
            running,
            work_mins: self.settings.work_mins,
            cycles_before_long: self.cycles_before_long(),
            settings: self.settings.clone(),
        }
    }
}

/// `popover_state()` / command payload: the state plus what the widget
/// needs without a second round trip.
#[derive(Debug, Clone, Serialize)]
pub struct Snapshot {
    #[serde(flatten)]
    pub state: State,
    pub remaining_secs: u64,
    pub total_secs: u64,
    pub paused: bool,
    /// Whether the module (and so the ticking thread) is running.
    pub running: bool,
    pub work_mins: u32,
    pub cycles_before_long: u32,
    pub settings: Settings,
}

#[derive(Debug, Clone, Serialize)]
pub struct DayStat {
    pub date: String,
    pub sessions: u32,
}

// ── Persistence ─────────────────────────────────────────────────────────

#[derive(Debug, Default, Serialize, Deserialize)]
struct Stats {
    #[serde(default)]
    history: BTreeMap<String, u32>,
}

fn stats_path() -> Option<PathBuf> {
    crate::modules::journal::data_dir(MANIFEST.id).map(|d| d.join("stats.json"))
}

fn load_history() -> BTreeMap<String, u32> {
    stats_path()
        .and_then(|p| fs::read_to_string(p).ok())
        .and_then(|s| serde_json::from_str::<Stats>(&s).ok())
        .map(|s| s.history)
        .unwrap_or_default()
}

fn save_history(history: &BTreeMap<String, u32>) {
    let Some(p) = stats_path() else { return };
    if let Some(parent) = p.parent() {
        if let Err(e) = fs::create_dir_all(parent) {
            eprintln!("[pomodoro] cannot create {}: {e}", parent.display());
            return;
        }
    }
    let stats = Stats { history: history.clone() };
    match serde_json::to_string_pretty(&stats) {
        Ok(s) => {
            if let Err(e) = fs::write(&p, s) {
                eprintln!("[pomodoro] cannot write {}: {e}", p.display());
            }
        }
        Err(e) => eprintln!("[pomodoro] cannot serialize stats: {e}"),
    }
}

// ── Shared runtime state ────────────────────────────────────────────────

fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn today() -> String {
    chrono::Local::now().format("%Y-%m-%d").to_string()
}

/// Lives in a static because commands can't downcast `dyn Module`.
struct Shared {
    machine: Mutex<Machine>,
    running: AtomicBool,
    ctx: Mutex<Option<ModuleCtx>>,
    /// Set by `stop()` when it paused a running timer; see
    /// [`RESTART_RESUME_WINDOW_SECS`].
    paused_by_stop: Mutex<Option<u64>>,
}

static SHARED: Lazy<Shared> = Lazy::new(|| Shared {
    machine: Mutex::new(Machine::new(
        crate::modules::state::settings_for(MANIFEST.id),
        load_history(),
        &today(),
    )),
    running: AtomicBool::new(false),
    ctx: Mutex::new(None),
    paused_by_stop: Mutex::new(None),
});

struct Worker {
    stop: Arc<AtomicBool>,
    handle: JoinHandle<()>,
}

#[derive(Default)]
pub struct Pomodoro {
    worker: Mutex<Option<Worker>>,
}

fn emit_phase(snap: &Snapshot) {
    let ctx = SHARED.ctx.lock().unwrap().clone();
    if let Some(ctx) = ctx {
        (ctx.emit)("module:pomodoro:phase", serde_json::to_value(snap).unwrap_or(Value::Null));
    }
}

fn snapshot_now() -> Snapshot {
    let now = now_secs();
    let mut m = SHARED.machine.lock().unwrap();
    m.roll_day(&today());
    m.snapshot(now, SHARED.running.load(Ordering::Relaxed))
}

fn notification_for(e: &Expired, settings: &Settings) -> (String, String, &'static str) {
    match e.finished {
        Phase::Work => {
            let mins = if e.next == Phase::LongBreak { settings.long_break_mins } else { settings.short_break_mins };
            let kind = if e.next == Phase::LongBreak { "long " } else { "" };
            (
                "Focus session done".into(),
                format!("Take a {mins} min {kind}break{}", if e.auto_started { " — it has started." } else { "." }),
                "chronometer-pause",
            )
        }
        _ => (
            "Break over".into(),
            format!(
                "Back to work{}",
                if e.auto_started { format!(" — {} min focus session started.", settings.work_mins) } else { ".".into() }
            ),
            "chronometer-start",
        ),
    }
}

// ── Worker loop ─────────────────────────────────────────────────────────

fn run(stop: Arc<AtomicBool>) {
    while !stop.load(Ordering::Relaxed) {
        let now = now_secs();
        let day = today();
        let expired = {
            let mut m = SHARED.machine.lock().unwrap();
            m.tick(now, &day).map(|e| {
                let history = if e.finished == Phase::Work { Some(m.history.clone()) } else { None };
                (e, m.settings.clone(), m.snapshot(now, true), history)
            })
        };
        if let Some((e, settings, snap, history)) = expired {
            if let Some(h) = history {
                save_history(&h);
            }
            if settings.notify {
                let (summary, body, icon) = notification_for(&e, &settings);
                if let Err(err) = notify::send(&summary, &body, icon, Urgency::Normal) {
                    eprintln!("[pomodoro] notification failed: {err}");
                }
            }
            emit_phase(&snap);
        }
        std::thread::sleep(Duration::from_secs(1));
    }
}

impl Pomodoro {
    fn stop_worker(&self) {
        let worker = self.worker.lock().unwrap().take();
        if let Some(w) = worker {
            w.stop.store(true, Ordering::Relaxed);
            let _ = w.handle.join();
        }
        SHARED.running.store(false, Ordering::Relaxed);
    }
}

impl Module for Pomodoro {
    fn manifest(&self) -> &'static ModuleManifest {
        &MANIFEST
    }

    fn start(&self, ctx: &ModuleCtx) -> Result<(), String> {
        self.stop_worker();
        *SHARED.ctx.lock().unwrap() = Some(ctx.clone());
        let now = now_secs();
        {
            let mut m = SHARED.machine.lock().unwrap();
            m.settings = crate::modules::state::settings_for(MANIFEST.id);
            m.roll_day(&today());
            if let Some(t) = SHARED.paused_by_stop.lock().unwrap().take() {
                if now.saturating_sub(t) <= RESTART_RESUME_WINDOW_SECS {
                    m.resume(now);
                }
            }
        }
        let stop = Arc::new(AtomicBool::new(false));
        let handle = std::thread::Builder::new()
            .name("prism-pomodoro".into())
            .spawn({
                let stop = stop.clone();
                move || run(stop)
            })
            .map_err(|e| format!("failed to spawn pomodoro thread: {e}"))?;
        *self.worker.lock().unwrap() = Some(Worker { stop, handle });
        SHARED.running.store(true, Ordering::Relaxed);
        Ok(())
    }

    /// Pauses a running timer; state stays in memory.
    fn stop(&self) {
        self.stop_worker();
        let now = now_secs();
        let mut m = SHARED.machine.lock().unwrap();
        if m.is_running() {
            m.pause(now);
            *SHARED.paused_by_stop.lock().unwrap() = Some(now);
        }
    }

    fn popover_state(&self) -> Value {
        serde_json::to_value(snapshot_now()).unwrap_or(Value::Null)
    }
}

// ── Tauri commands ──────────────────────────────────────────────────────

fn ensure_running() -> Result<(), String> {
    if SHARED.running.load(Ordering::Relaxed) {
        Ok(())
    } else {
        Err("pomodoro module is not running".into())
    }
}

#[tauri::command]
pub fn pomodoro_status() -> Snapshot {
    snapshot_now()
}

#[tauri::command]
pub fn pomodoro_start(phase: Option<String>, minutes: Option<u32>) -> Result<Snapshot, String> {
    ensure_running()?;
    let phase = match phase {
        Some(p) => Some(Phase::parse(&p).ok_or_else(|| format!("unknown phase `{p}`"))?),
        None => None,
    };
    let now = now_secs();
    let snap = {
        let mut m = SHARED.machine.lock().unwrap();
        m.roll_day(&today());
        m.start(phase, minutes, now)?;
        m.snapshot(now, true)
    };
    emit_phase(&snap);
    Ok(snap)
}

#[tauri::command]
pub fn pomodoro_pause() -> Snapshot {
    let now = now_secs();
    let snap = {
        let mut m = SHARED.machine.lock().unwrap();
        m.pause(now);
        m.snapshot(now, SHARED.running.load(Ordering::Relaxed))
    };
    emit_phase(&snap);
    snap
}

#[tauri::command]
pub fn pomodoro_resume() -> Result<Snapshot, String> {
    ensure_running()?;
    let now = now_secs();
    let snap = {
        let mut m = SHARED.machine.lock().unwrap();
        m.resume(now);
        m.snapshot(now, true)
    };
    emit_phase(&snap);
    Ok(snap)
}

#[tauri::command]
pub fn pomodoro_skip() -> Result<Snapshot, String> {
    ensure_running()?;
    let now = now_secs();
    let snap = {
        let mut m = SHARED.machine.lock().unwrap();
        m.roll_day(&today());
        m.skip(now);
        m.snapshot(now, true)
    };
    emit_phase(&snap);
    Ok(snap)
}

#[tauri::command]
pub fn pomodoro_reset() -> Snapshot {
    let now = now_secs();
    let snap = {
        let mut m = SHARED.machine.lock().unwrap();
        m.reset();
        m.snapshot(now, SHARED.running.load(Ordering::Relaxed))
    };
    emit_phase(&snap);
    snap
}

/// Per-day completed work sessions, oldest first.
#[tauri::command]
pub fn pomodoro_history() -> Vec<DayStat> {
    SHARED
        .machine
        .lock()
        .unwrap()
        .history
        .iter()
        .map(|(date, sessions)| DayStat { date: date.clone(), sessions: *sessions })
        .collect()
}

// ── Tests ───────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: &str = "2026-11-06";

    fn machine() -> Machine {
        Machine::new(Settings::default(), BTreeMap::new(), DAY)
    }

    fn machine_with(settings: Settings) -> Machine {
        Machine::new(settings, BTreeMap::new(), DAY)
    }

    #[test]
    fn starts_idle_with_work_next() {
        let m = machine();
        assert_eq!(m.state.phase, Phase::Idle);
        assert_eq!(m.state.next_phase, Phase::Work);
        assert_eq!(m.remaining(0), 25 * 60);
        assert_eq!(m.snapshot(0, false).total_secs, 25 * 60);
    }

    #[test]
    fn start_default_is_work_for_work_mins() {
        let mut m = machine();
        m.start(None, None, 1_000).unwrap();
        assert_eq!(m.state.phase, Phase::Work);
        assert_eq!(m.state.ends_at, Some(1_000 + 25 * 60));
        assert_eq!(m.state.started_at, Some(1_000));
        assert_eq!(m.state.duration_secs, 25 * 60);
        assert_eq!(m.remaining(1_100), 25 * 60 - 100);
    }

    #[test]
    fn start_with_minutes_override() {
        let mut m = machine();
        m.start(Some(Phase::Work), Some(45), 0).unwrap();
        assert_eq!(m.state.ends_at, Some(45 * 60));
        assert_eq!(m.state.duration_secs, 45 * 60);
        assert!(m.start(Some(Phase::Idle), None, 0).is_err());
    }

    #[test]
    fn pause_and_resume_keep_remaining() {
        let mut m = machine();
        m.start(None, None, 0).unwrap();
        m.pause(100);
        assert_eq!(m.state.ends_at, None);
        assert_eq!(m.state.paused_remaining, Some(25 * 60 - 100));
        assert_eq!(m.remaining(5_000), 25 * 60 - 100);
        assert!(m.tick(10_000, DAY).is_none(), "a paused timer never expires");
        m.resume(10_000);
        assert_eq!(m.state.ends_at, Some(10_000 + 25 * 60 - 100));
        assert_eq!(m.state.paused_remaining, None);
        // No-ops when not applicable.
        m.resume(10_001);
        assert_eq!(m.state.ends_at, Some(10_000 + 25 * 60 - 100));
        let mut idle = machine();
        idle.pause(0);
        assert_eq!(idle.state.paused_remaining, None);
    }

    #[test]
    fn tick_before_expiry_is_quiet() {
        let mut m = machine();
        m.start(None, None, 0).unwrap();
        assert_eq!(m.tick(25 * 60 - 1, DAY), None);
        assert_eq!(m.state.completed_work_sessions_today, 0);
    }

    #[test]
    fn work_expiry_counts_and_auto_starts_short_break() {
        let mut m = machine();
        m.start(None, None, 0).unwrap();
        let e = m.tick(25 * 60, DAY).unwrap();
        assert_eq!(e, Expired { finished: Phase::Work, next: Phase::ShortBreak, auto_started: true });
        assert_eq!(m.state.completed_work_sessions_today, 1);
        assert_eq!(m.state.cycle_position, 1);
        assert_eq!(m.history.get(DAY), Some(&1));
        assert_eq!(m.state.phase, Phase::ShortBreak);
        assert_eq!(m.state.ends_at, Some(25 * 60 + 5 * 60));
        // Expiry is one-shot.
        assert_eq!(m.tick(25 * 60, DAY), None);
    }

    #[test]
    fn break_expiry_goes_idle_when_auto_start_work_off() {
        let mut m = machine();
        m.start(Some(Phase::ShortBreak), None, 0).unwrap();
        let e = m.tick(5 * 60, DAY).unwrap();
        assert_eq!(e, Expired { finished: Phase::ShortBreak, next: Phase::Work, auto_started: false });
        assert_eq!(m.state.phase, Phase::Idle);
        assert_eq!(m.state.next_phase, Phase::Work);
        assert_eq!(m.state.ends_at, None);
        assert_eq!(m.state.completed_work_sessions_today, 0);
        // `start()` with no phase picks up the pending next phase.
        m.start(None, None, 1_000).unwrap();
        assert_eq!(m.state.phase, Phase::Work);
    }

    #[test]
    fn work_expiry_goes_idle_with_break_next_when_auto_start_breaks_off() {
        let mut m = machine_with(Settings { auto_start_breaks: false, ..Settings::default() });
        m.start(None, None, 0).unwrap();
        let e = m.tick(25 * 60, DAY).unwrap();
        assert!(!e.auto_started);
        assert_eq!(m.state.phase, Phase::Idle);
        assert_eq!(m.state.next_phase, Phase::ShortBreak);
        assert_eq!(m.remaining(25 * 60), 5 * 60);
    }

    #[test]
    fn long_break_after_cycles_before_long_then_cycle_resets() {
        let mut m = machine_with(Settings { auto_start_work: true, ..Settings::default() });
        let mut now = 0;
        for i in 1..=3 {
            m.start(Some(Phase::Work), None, now).unwrap();
            now += 25 * 60;
            let e = m.tick(now, DAY).unwrap();
            assert_eq!(e.next, Phase::ShortBreak, "session {i}");
            assert_eq!(m.state.cycle_position, i);
            now += 5 * 60;
            let e = m.tick(now, DAY).unwrap();
            assert_eq!(e.finished, Phase::ShortBreak);
            assert_eq!(m.state.phase, Phase::Work, "auto-started work");
        }
        now += 25 * 60;
        let e = m.tick(now, DAY).unwrap();
        assert_eq!(e.next, Phase::LongBreak);
        assert_eq!(m.state.phase, Phase::LongBreak);
        assert_eq!(m.state.cycle_position, 4);
        assert_eq!(m.state.ends_at, Some(now + 15 * 60));
        now += 15 * 60;
        let e = m.tick(now, DAY).unwrap();
        assert_eq!(e.finished, Phase::LongBreak);
        assert_eq!(m.state.cycle_position, 0);
        assert_eq!(m.state.completed_work_sessions_today, 4);
    }

    #[test]
    fn starting_work_instead_of_long_break_resets_cycle() {
        let mut m = machine_with(Settings { auto_start_breaks: false, ..Settings::default() });
        m.state.cycle_position = 4;
        m.start(Some(Phase::Work), None, 0).unwrap();
        assert_eq!(m.state.cycle_position, 0);
    }

    #[test]
    fn skip_moves_on_without_counting() {
        let mut m = machine();
        m.start(None, None, 0).unwrap();
        m.skip(60);
        assert_eq!(m.state.phase, Phase::ShortBreak);
        assert_eq!(m.state.started_at, Some(60));
        assert_eq!(m.state.completed_work_sessions_today, 0);
        assert_eq!(m.state.cycle_position, 0);
        m.skip(120);
        assert_eq!(m.state.phase, Phase::Work);
        // Skipping a long break clears the cycle.
        m.state.cycle_position = 4;
        m.skip(200);
        assert_eq!(m.state.phase, Phase::LongBreak);
        m.skip(300);
        assert_eq!(m.state.phase, Phase::Work);
        assert_eq!(m.state.cycle_position, 0);
        // Skip while idle does nothing.
        let mut idle = machine();
        idle.skip(0);
        assert_eq!(idle.state.phase, Phase::Idle);
    }

    #[test]
    fn reset_keeps_todays_count() {
        let mut m = machine();
        m.start(None, None, 0).unwrap();
        m.tick(25 * 60, DAY).unwrap();
        assert_eq!(m.state.phase, Phase::ShortBreak);
        m.reset();
        assert_eq!(m.state.phase, Phase::Idle);
        assert_eq!(m.state.next_phase, Phase::Work);
        assert_eq!(m.state.ends_at, None);
        assert_eq!(m.state.paused_remaining, None);
        assert_eq!(m.state.cycle_position, 0);
        assert_eq!(m.state.completed_work_sessions_today, 1);
        assert_eq!(m.history.get(DAY), Some(&1));
    }

    #[test]
    fn day_rollover_resets_counter_but_keeps_history() {
        let mut m = machine();
        m.start(None, None, 0).unwrap();
        m.tick(25 * 60, DAY).unwrap();
        assert_eq!(m.state.completed_work_sessions_today, 1);
        m.roll_day("2026-11-07");
        assert_eq!(m.state.date, "2026-11-07");
        assert_eq!(m.state.completed_work_sessions_today, 0);
        assert_eq!(m.history.get(DAY), Some(&1));
        // A work session finishing on the new day counts for that day.
        m.reset();
        m.start(None, None, 100_000).unwrap();
        m.tick(100_000 + 25 * 60, "2026-11-07").unwrap();
        assert_eq!(m.state.completed_work_sessions_today, 1);
        assert_eq!(m.history.get("2026-11-07"), Some(&1));
        assert_eq!(m.history.get(DAY), Some(&1));
    }

    #[test]
    fn loads_todays_count_from_history() {
        let mut h = BTreeMap::new();
        h.insert(DAY.to_string(), 3);
        h.insert("2026-11-05".to_string(), 7);
        let m = Machine::new(Settings::default(), h, DAY);
        assert_eq!(m.state.completed_work_sessions_today, 3);
    }

    #[test]
    fn history_is_capped_oldest_first() {
        let mut h = BTreeMap::new();
        for i in 0..HISTORY_DAYS {
            h.insert(format!("2020-01-{:02}x{i:03}", i % 28 + 1), 1);
        }
        let mut m = Machine::new(Settings::default(), h, DAY);
        m.start(None, None, 0).unwrap();
        m.tick(25 * 60, DAY).unwrap();
        assert_eq!(m.history.len(), HISTORY_DAYS);
        assert_eq!(m.history.get(DAY), Some(&1));
        assert!(!m.history.contains_key("2020-01-01x000"), "oldest entry dropped");
    }

    #[test]
    fn corrupt_stats_json_is_empty_history() {
        assert!(serde_json::from_str::<Stats>("{not json").is_err());
        let s: Stats = serde_json::from_str("{}").unwrap();
        assert!(s.history.is_empty());
        let s: Stats = serde_json::from_str(r#"{"history":{"2026-11-06":2}}"#).unwrap();
        assert_eq!(s.history.get("2026-11-06"), Some(&2));
    }

    #[test]
    fn snapshot_shape() {
        let mut m = machine();
        m.start(None, None, 0).unwrap();
        let v = serde_json::to_value(m.snapshot(60, true)).unwrap();
        assert_eq!(v["phase"], "work");
        assert_eq!(v["next_phase"], "work");
        assert_eq!(v["remaining_secs"], 25 * 60 - 60);
        assert_eq!(v["total_secs"], 25 * 60);
        assert_eq!(v["work_mins"], 25);
        assert_eq!(v["cycles_before_long"], 4);
        assert_eq!(v["running"], true);
        assert_eq!(v["paused"], false);
        assert_eq!(v["settings"]["auto_start_breaks"], true);
        assert_eq!(Phase::parse("short_break"), Some(Phase::ShortBreak));
        assert_eq!(Phase::parse("nope"), None);
    }

    #[test]
    fn notification_text() {
        let s = Settings::default();
        let (summary, body, _) =
            notification_for(&Expired { finished: Phase::Work, next: Phase::ShortBreak, auto_started: true }, &s);
        assert_eq!(summary, "Focus session done");
        assert_eq!(body, "Take a 5 min break — it has started.");
        let (summary, body, _) =
            notification_for(&Expired { finished: Phase::Work, next: Phase::LongBreak, auto_started: false }, &s);
        assert_eq!(summary, "Focus session done");
        assert_eq!(body, "Take a 15 min long break.");
        let (summary, body, _) =
            notification_for(&Expired { finished: Phase::ShortBreak, next: Phase::Work, auto_started: false }, &s);
        assert_eq!(summary, "Break over");
        assert_eq!(body, "Back to work.");
    }
}
