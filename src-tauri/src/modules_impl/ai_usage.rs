//! AI Usage tracker: tokens and sessions used by Claude Code, Codex CLI and
//! OpenCode, read from their local logs.
//!
//! Strictly read-only and local. Only token counters, model names, session
//! ids and timestamps are extracted from log lines; message text is parsed
//! transiently (a line has to be deserialised to reach its `usage` object)
//! and never stored. State kept in memory is a set of per-(day, model,
//! session) sums, so memory does not grow with log size.
//!
//! Scanning is incremental: for every `.jsonl` file we remember the byte
//! offset of the last complete line consumed and only parse appended bytes.
//! The first scan runs on the worker thread, never the UI thread.
//!
//! Formats (confirmed on this machine unless noted):
//! * Claude Code `~/.claude/projects/**/*.jsonl`: assistant lines carry
//!   `timestamp`, `sessionId`, `requestId`, `message.id`, `message.model` and
//!   `message.usage.{input_tokens,output_tokens,cache_creation_input_tokens,
//!   cache_read_input_tokens}`. Streaming writes the same message several
//!   times, so lines are de-duplicated on (`message.id`, `requestId`).
//! * Codex `~/.codex/sessions/**/*.jsonl` (NOT present here, written from the
//!   known format): `session_meta.payload.id`, `turn_context.payload.model`,
//!   `event_msg` / `payload.type == "token_count"` with cumulative
//!   `payload.info.total_token_usage`; we count the delta between events.
//! * OpenCode `~/.local/share/opencode/opencode.db`, table `message`, JSON
//!   column `data` with `role`, `modelID`, `cost`, `tokens.{input,output,
//!   reasoning,cache.{read,write}}`, `time.created` (ms); aggregated in SQL
//!   through the `sqlite3` CLI opened `-readonly`.

use crate::modules::{
    Category, Module, ModuleCtx, ModuleManifest, Permission, PopoverWidget,
};
use chrono::{Datelike, Local, NaiveDate, TimeZone};
use once_cell::sync::Lazy;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::io::{BufRead, BufReader, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub static MANIFEST: ModuleManifest = ModuleManifest {
    id: "ai-usage",
    name: "AI Usage",
    description: "Tokens and sessions used by Claude Code, Codex and OpenCode today and this week, from their local logs.",
    category: Category::Tools,
    version: "0.1.0",
    background: true,
    requires: &[],
    permissions: &[Permission::FilesRead(
        "~/.claude/projects, ~/.codex, ~/.local/share/opencode (counts only, never message text)",
    )],
    touches: &[],
    popover: Some(PopoverWidget { tab: Category::Tools, component: "ai-usage" }),
    route: "ai-usage",
};

pub const EVENT: &str = "module:ai-usage:report";

// ── Settings ────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SourceToggles {
    pub claude: bool,
    pub codex: bool,
    pub opencode: bool,
}

impl Default for SourceToggles {
    fn default() -> Self {
        Self { claude: true, codex: true, opencode: true }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub refresh_mins: u64,
    pub sources: SourceToggles,
}

impl Default for Settings {
    fn default() -> Self {
        Self { refresh_mins: 5, sources: SourceToggles::default() }
    }
}

fn settings() -> Settings {
    crate::modules::state::settings_for::<Settings>(MANIFEST.id)
}

// ── Aggregation model ───────────────────────────────────────────────────

/// Day (days from CE, local calendar), model, session.
type Key = (i32, String, String);

#[derive(Debug, Default, Clone, PartialEq)]
struct Sums {
    input: u64,
    output: u64,
    cache_read: u64,
    cache_write: u64,
    messages: u64,
    cost: f64,
    has_cost: bool,
}

impl Sums {
    fn add(&mut self, o: &Sums) {
        self.input += o.input;
        self.output += o.output;
        self.cache_read += o.cache_read;
        self.cache_write += o.cache_write;
        self.messages += o.messages;
        self.cost += o.cost;
        self.has_cost |= o.has_cost;
    }
}

#[derive(Debug, Default, Clone, Serialize, PartialEq)]
pub struct Totals {
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write: u64,
    /// input + output + cache_read + cache_write.
    pub total: u64,
    pub sessions: u64,
    pub messages: u64,
    pub cost_usd: Option<f64>,
}

#[derive(Debug, Default)]
struct Acc {
    sums: Sums,
    sessions: HashSet<String>,
}

impl Acc {
    fn add(&mut self, session: &str, s: &Sums) {
        self.sums.add(s);
        self.sessions.insert(session.to_string());
    }
    fn totals(&self) -> Totals {
        let s = &self.sums;
        Totals {
            input: s.input,
            output: s.output,
            cache_read: s.cache_read,
            cache_write: s.cache_write,
            total: s.input + s.output + s.cache_read + s.cache_write,
            sessions: self.sessions.len() as u64,
            messages: s.messages,
            cost_usd: if s.has_cost && s.cost > 0.0 { Some(s.cost) } else { None },
        }
    }
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ModelRow {
    pub model: String,
    pub total: u64,
    pub input: u64,
    pub output: u64,
    pub messages: u64,
}

#[derive(Debug, Default, Clone, Serialize)]
pub struct Agg {
    pub today: Totals,
    pub week: Totals,
    pub month: Totals,
    pub all: Totals,
    /// Top 5 models over the last 7 days.
    pub models: Vec<ModelRow>,
    /// Last 14 days, oldest first; index 13 is today.
    pub daily: Vec<u64>,
}

/// Bucket `items` into today / 7 days / 30 days / all time relative to
/// `today` (a local-calendar day number). Pure so it can be tested with an
/// injected clock.
fn aggregate<'a>(items: impl Iterator<Item = (&'a Key, &'a Sums)>, today: i32) -> Agg {
    let (mut t, mut w, mut m, mut a) = (Acc::default(), Acc::default(), Acc::default(), Acc::default());
    let mut models: HashMap<&str, (Sums, u64)> = HashMap::new();
    let mut daily = vec![0u64; 14];
    for ((day, model, session), s) in items {
        let age = today - *day; // 0 = today, negative = future (clock skew)
        a.add(session, s);
        if age < 30 {
            m.add(session, s);
        }
        if age < 7 {
            w.add(session, s);
            let e = models.entry(model.as_str()).or_default();
            e.0.add(s);
        }
        if age == 0 {
            t.add(session, s);
        }
        if (0..14).contains(&age) {
            daily[(13 - age) as usize] += s.input + s.output + s.cache_read + s.cache_write;
        }
    }
    let mut rows: Vec<ModelRow> = models
        .into_iter()
        .map(|(model, (s, _))| ModelRow {
            model: model.to_string(),
            total: s.input + s.output + s.cache_read + s.cache_write,
            input: s.input,
            output: s.output,
            messages: s.messages,
        })
        .collect();
    rows.sort_by(|x, y| y.total.cmp(&x.total).then_with(|| x.model.cmp(&y.model)));
    rows.truncate(5);
    Agg { today: t.totals(), week: w.totals(), month: m.totals(), all: a.totals(), models: rows, daily }
}

/// Compact human number: 1.2M / 340K / 999.
pub fn fmt_tokens(n: u64) -> String {
    fn one(v: f64, unit: &str) -> String {
        if v >= 100.0 {
            format!("{:.0}{unit}", v)
        } else if v >= 10.0 {
            let s = format!("{:.1}", v);
            format!("{}{unit}", s.trim_end_matches('0').trim_end_matches('.'))
        } else {
            let s = format!("{:.2}", v);
            format!("{}{unit}", s.trim_end_matches('0').trim_end_matches('.'))
        }
    }
    match n {
        0..=999 => n.to_string(),
        1_000..=999_499 => one(n as f64 / 1e3, "K"),
        1_000_000..=999_499_999 => one(n as f64 / 1e6, "M"),
        _ => one(n as f64 / 1e9, "B"),
    }
}

// ── Parsing ─────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq)]
struct Ev {
    /// Unix seconds.
    ts: i64,
    session: String,
    model: String,
    input: u64,
    output: u64,
    cache_read: u64,
    cache_write: u64,
    dedupe: Option<u64>,
}

fn u(v: &Value, k: &str) -> u64 {
    v.get(k).and_then(Value::as_u64).unwrap_or(0)
}

fn parse_ts(v: &Value) -> Option<i64> {
    match v {
        Value::String(s) => chrono::DateTime::parse_from_rfc3339(s).ok().map(|d| d.timestamp()),
        Value::Number(n) => {
            let x = n.as_i64()?;
            // Heuristic: >1e11 is milliseconds.
            Some(if x > 100_000_000_000 { x / 1000 } else { x })
        }
        _ => None,
    }
}

fn hash_of<T: Hash>(t: T) -> u64 {
    let mut h = DefaultHasher::new();
    t.hash(&mut h);
    h.finish()
}

/// One Claude Code transcript line. `None` for anything that is not an
/// assistant message with usage.
fn parse_claude_line(line: &str, file_session: &str) -> Option<Ev> {
    let o: Value = serde_json::from_str(line).ok()?;
    let msg = o.get("message")?;
    let usage = msg.get("usage")?;
    let ev = Ev {
        ts: parse_ts(o.get("timestamp")?)?,
        session: o
            .get("sessionId")
            .or_else(|| o.get("session_id"))
            .and_then(Value::as_str)
            .unwrap_or(file_session)
            .to_string(),
        model: msg.get("model").and_then(Value::as_str).unwrap_or("unknown").to_string(),
        input: u(usage, "input_tokens"),
        output: u(usage, "output_tokens"),
        cache_read: u(usage, "cache_read_input_tokens"),
        cache_write: u(usage, "cache_creation_input_tokens"),
        dedupe: msg.get("id").and_then(Value::as_str).map(|id| {
            hash_of((id, o.get("requestId").and_then(Value::as_str).unwrap_or("")))
        }),
    };
    if ev.input + ev.output + ev.cache_read + ev.cache_write == 0 {
        return None;
    }
    Some(ev)
}

#[derive(Debug, Default, Clone)]
struct CodexState {
    session: Option<String>,
    model: Option<String>,
    /// Previous cumulative (input, cached, output).
    prev: (u64, u64, u64),
}

/// One Codex rollout line; updates `st` and yields an event for token_count
/// lines whose cumulative usage grew.
fn parse_codex_line(line: &str, file_session: &str, st: &mut CodexState) -> Option<Ev> {
    let o: Value = serde_json::from_str(line).ok()?;
    let ty = o.get("type").and_then(Value::as_str).unwrap_or("");
    let p = o.get("payload").unwrap_or(&o);
    match ty {
        "session_meta" => {
            if let Some(id) = p.get("id").and_then(Value::as_str) {
                st.session = Some(id.to_string());
            }
            return None;
        }
        "turn_context" => {
            if let Some(m) = p.get("model").and_then(Value::as_str) {
                st.model = Some(m.to_string());
            }
            return None;
        }
        _ => {}
    }
    if p.get("type").and_then(Value::as_str) != Some("token_count") {
        return None;
    }
    let cur = p.get("info")?.get("total_token_usage")?;
    let c = (
        u(cur, "input_tokens"),
        if cur.get("cached_input_tokens").is_some() {
            u(cur, "cached_input_tokens")
        } else {
            u(cur, "cache_read_input_tokens")
        },
        u(cur, "output_tokens"),
    );
    let pv = st.prev;
    // Cumulative counters only grow within a session; a drop means a reset.
    let d = if c.0 >= pv.0 && c.1 >= pv.1 && c.2 >= pv.2 {
        (c.0 - pv.0, c.1 - pv.1, c.2 - pv.2)
    } else {
        c
    };
    st.prev = c;
    if d == (0, 0, 0) {
        return None;
    }
    Some(Ev {
        ts: parse_ts(o.get("timestamp")?)?,
        session: st.session.clone().unwrap_or_else(|| file_session.to_string()),
        model: st.model.clone().unwrap_or_else(|| "unknown".into()),
        // Codex `input_tokens` includes the cached portion.
        input: d.0.saturating_sub(d.1),
        output: d.2,
        cache_read: d.1,
        cache_write: 0,
        dedupe: None,
    })
}

/// Rows from the OpenCode SQL aggregate (`sqlite3 -json`). Each row is
/// already grouped by (session, model, local day).
fn parse_opencode_rows(json: &str) -> Vec<(Key, Sums)> {
    let Ok(Value::Array(rows)) = serde_json::from_str::<Value>(json) else { return vec![] };
    rows.iter()
        .filter_map(|r| {
            let day = NaiveDate::parse_from_str(r.get("d")?.as_str()?, "%Y-%m-%d").ok()?.num_days_from_ce();
            let model = r.get("m").and_then(Value::as_str).unwrap_or("unknown").to_string();
            let session = r.get("s").and_then(Value::as_str).unwrap_or("").to_string();
            let cost = r.get("c").and_then(Value::as_f64);
            Some((
                (day, model, session),
                Sums {
                    input: u(r, "i"),
                    output: u(r, "o"),
                    cache_read: u(r, "cr"),
                    cache_write: u(r, "cw"),
                    messages: u(r, "n"),
                    cost: cost.unwrap_or(0.0),
                    has_cost: cost.is_some(),
                },
            ))
        })
        .collect()
}

const OPENCODE_SQL: &str = "WITH m AS MATERIALIZED (SELECT session_id, time_created, data FROM message WHERE json_valid(data)) \
SELECT session_id AS s, \
 COALESCE(json_extract(data,'$.modelID'),'unknown') AS m, \
 strftime('%Y-%m-%d', COALESCE(json_extract(data,'$.time.created'),time_created)/1000, 'unixepoch','localtime') AS d, \
 COUNT(*) AS n, \
 SUM(COALESCE(json_extract(data,'$.tokens.input'),0)) AS i, \
 SUM(COALESCE(json_extract(data,'$.tokens.output'),0)+COALESCE(json_extract(data,'$.tokens.reasoning'),0)) AS o, \
 SUM(COALESCE(json_extract(data,'$.tokens.cache.read'),0)) AS cr, \
 SUM(COALESCE(json_extract(data,'$.tokens.cache.write'),0)) AS cw, \
 SUM(json_extract(data,'$.cost')) AS c \
FROM m WHERE json_extract(data,'$.role')='assistant' AND json_extract(data,'$.tokens') IS NOT NULL \
GROUP BY 1,2,3";

// ── Store & scanning ────────────────────────────────────────────────────

fn day_of(ts: i64) -> i32 {
    Local
        .timestamp_opt(ts, 0)
        .single()
        .map(|d| d.date_naive().num_days_from_ce())
        .unwrap_or(0)
}

fn today_day() -> i32 {
    Local::now().date_naive().num_days_from_ce()
}

struct FileState {
    offset: u64,
    codex: CodexState,
}

#[derive(Default)]
struct SourceStore {
    found: bool,
    files: HashMap<PathBuf, FileState>,
    buckets: HashMap<Key, Sums>,
    seen: HashSet<u64>,
}

#[derive(Default)]
struct OpenCodeStore {
    found: bool,
    buckets: HashMap<Key, Sums>,
    stamp: Option<(Option<SystemTime>, Option<SystemTime>)>,
    error: Option<String>,
}

#[derive(Default)]
struct Store {
    claude: SourceStore,
    codex: SourceStore,
    opencode: OpenCodeStore,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Claude,
    Codex,
}

fn home() -> Option<PathBuf> {
    dirs::home_dir()
}

fn list_jsonl(root: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(root) else { return };
    for e in rd.flatten() {
        let p = e.path();
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_dir() {
            if depth > 0 {
                list_jsonl(&p, depth - 1, out);
            }
        } else if ft.is_file() && p.extension().is_some_and(|x| x == "jsonl") {
            out.push(p);
        }
    }
}

fn line_matches(kind: Kind, line: &str) -> bool {
    match kind {
        Kind::Claude => line.contains("\"usage\""),
        Kind::Codex => {
            line.contains("token_count") || line.contains("session_meta") || line.contains("turn_context")
        }
    }
}

/// Parse only the bytes appended to `path` since the last scan. Returns
/// `Err(())` when the file shrank (caller rebuilds the source).
fn scan_file(src: &mut SourceStore, path: &Path, kind: Kind) -> Result<(), ()> {
    let Ok(meta) = std::fs::metadata(path) else { return Ok(()) };
    let size = meta.len();
    let st = src.files.entry(path.to_path_buf()).or_insert(FileState { offset: 0, codex: CodexState::default() });
    if size < st.offset {
        return Err(());
    }
    if size == st.offset {
        return Ok(());
    }
    let Ok(mut f) = std::fs::File::open(path) else { return Ok(()) };
    if f.seek(SeekFrom::Start(st.offset)).is_err() {
        return Ok(());
    }
    let file_session = path.file_stem().and_then(|s| s.to_str()).unwrap_or("").to_string();
    let mut r = BufReader::with_capacity(256 * 1024, f);
    let mut buf = Vec::new();
    loop {
        buf.clear();
        let Ok(n) = r.read_until(b'\n', &mut buf) else { break };
        // EOF, or a line still being written: leave it for the next scan.
        if n == 0 || buf.last() != Some(&b'\n') {
            break;
        }
        st.offset += n as u64;
        let line = String::from_utf8_lossy(&buf);
        if !line_matches(kind, &line) {
            continue;
        }
        let ev = match kind {
            Kind::Claude => parse_claude_line(&line, &file_session),
            Kind::Codex => parse_codex_line(&line, &file_session, &mut st.codex),
        };
        let Some(ev) = ev else { continue };
        if let Some(h) = ev.dedupe {
            if !src.seen.insert(h) {
                continue;
            }
        }
        src.buckets.entry((day_of(ev.ts), ev.model, ev.session)).or_default().add(&Sums {
            input: ev.input,
            output: ev.output,
            cache_read: ev.cache_read,
            cache_write: ev.cache_write,
            messages: 1,
            cost: 0.0,
            has_cost: false,
        });
    }
    Ok(())
}

/// Scan `files`; `tick` runs after each file (progress, early stop).
/// Returns false if stopped early.
fn scan_files(src: &mut SourceStore, files: &[PathBuf], kind: Kind, tick: &mut dyn FnMut() -> bool) -> bool {
    for _attempt in 0..2 {
        let mut rebuild = false;
        for p in files {
            if scan_file(src, p, kind).is_err() {
                rebuild = true;
                break;
            }
            if !tick() {
                return false;
            }
        }
        if !rebuild {
            return true;
        }
        // A file was truncated/rotated: counts for it are unknowable, so start over.
        src.files.clear();
        src.buckets.clear();
        src.seen.clear();
    }
    true
}

fn scan_opencode(oc: &mut OpenCodeStore, db: &Path) {
    oc.found = db.is_file();
    if !oc.found {
        return;
    }
    let mt = |p: &Path| std::fs::metadata(p).and_then(|m| m.modified()).ok();
    let wal = PathBuf::from(format!("{}-wal", db.display()));
    let stamp = (mt(db), mt(&wal));
    if oc.stamp == Some(stamp) && oc.error.is_none() {
        return;
    }
    if !crate::modules::which("sqlite3") {
        oc.error = Some("`sqlite3` is not installed, so OpenCode's database cannot be read.".into());
        return;
    }
    match crate::system::run("sqlite3", &["-readonly", "-json", &db.to_string_lossy(), OPENCODE_SQL]) {
        Ok(out) => {
            oc.buckets = parse_opencode_rows(&out).into_iter().collect();
            oc.stamp = Some(stamp);
            oc.error = None;
        }
        Err(e) => oc.error = Some(format!("OpenCode: {}", e.lines().next().unwrap_or("query failed"))),
    }
}

// ── Report ──────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize)]
pub struct SourceReport {
    pub id: &'static str,
    pub name: &'static str,
    pub enabled: bool,
    pub found: bool,
    #[serde(flatten)]
    pub agg: Agg,
}

#[derive(Debug, Clone, Serialize)]
pub struct DayPoint {
    pub date: String,
    pub total: u64,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct Progress {
    pub done: u64,
    pub total: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Report {
    pub scanning: bool,
    pub progress: Progress,
    /// Unix seconds when the last full scan finished.
    pub last_scan: Option<u64>,
    pub sources: Vec<SourceReport>,
    pub overall: Agg,
    pub daily: Vec<DayPoint>,
    pub errors: Vec<String>,
}

fn build_report(store: &Store, set: &Settings, today: i32, scanning: bool, last_scan: Option<u64>) -> Report {
    let defs: [(&'static str, &'static str, bool, bool, &HashMap<Key, Sums>); 3] = [
        ("claude", "Claude Code", set.sources.claude, store.claude.found, &store.claude.buckets),
        ("codex", "Codex CLI", set.sources.codex, store.codex.found, &store.codex.buckets),
        ("opencode", "OpenCode", set.sources.opencode, store.opencode.found, &store.opencode.buckets),
    ];
    let sources: Vec<SourceReport> = defs
        .iter()
        .map(|(id, name, enabled, found, b)| SourceReport {
            id,
            name,
            enabled: *enabled,
            found: *found,
            agg: if *enabled { aggregate(b.iter(), today) } else { Agg { daily: vec![0; 14], ..Default::default() } },
        })
        .collect();
    let overall = aggregate(
        defs.iter().filter(|d| d.2).flat_map(|d| d.4.iter()),
        today,
    );
    let daily = overall
        .daily
        .iter()
        .enumerate()
        .map(|(i, total)| DayPoint {
            date: NaiveDate::from_num_days_from_ce_opt(today - (13 - i as i32))
                .map(|d| d.format("%Y-%m-%d").to_string())
                .unwrap_or_default(),
            total: *total,
        })
        .collect();
    Report {
        scanning,
        progress: Progress { done: PROG_DONE.load(Ordering::Relaxed), total: PROG_TOTAL.load(Ordering::Relaxed) },
        last_scan,
        sources,
        overall,
        daily,
        errors: store.opencode.error.iter().cloned().collect(),
    }
}

// ── Module ──────────────────────────────────────────────────────────────

static STORE: Lazy<Mutex<Store>> = Lazy::new(|| Mutex::new(Store::default()));
static LATEST: Lazy<Mutex<Option<Report>>> = Lazy::new(|| Mutex::new(None));
static CTX: Lazy<Mutex<Option<ModuleCtx>>> = Lazy::new(|| Mutex::new(None));
static SCANNING: AtomicBool = AtomicBool::new(false);
static REFRESH: AtomicBool = AtomicBool::new(false);
static PROG_DONE: AtomicU64 = AtomicU64::new(0);
static PROG_TOTAL: AtomicU64 = AtomicU64::new(0);
static LAST_SCAN: AtomicU64 = AtomicU64::new(0);

fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn publish(report: Report) {
    let payload = serde_json::to_value(&report).unwrap_or(Value::Null);
    *LATEST.lock().unwrap() = Some(report);
    if let Some(ctx) = CTX.lock().unwrap().as_ref() {
        (ctx.emit)(EVENT, payload);
    }
}

fn last_scan() -> Option<u64> {
    match LAST_SCAN.load(Ordering::Relaxed) {
        0 => None,
        n => Some(n),
    }
}

/// One full (incremental) pass over every enabled source.
fn run_scan(set: &Settings, stop: &AtomicBool) {
    let Some(home) = home() else { return };
    SCANNING.store(true, Ordering::Relaxed);
    PROG_DONE.store(0, Ordering::Relaxed);
    let mut store = STORE.lock().unwrap();

    let mut claude_files = vec![];
    let mut codex_files = vec![];
    let claude_root = home.join(".claude/projects");
    let codex_root = home.join(".codex/sessions");
    store.claude.found = claude_root.is_dir();
    store.codex.found = codex_root.is_dir();
    if set.sources.claude && store.claude.found {
        list_jsonl(&claude_root, 4, &mut claude_files);
    }
    if set.sources.codex && store.codex.found {
        list_jsonl(&codex_root, 6, &mut codex_files);
    }
    PROG_TOTAL.store((claude_files.len() + codex_files.len()) as u64 + u64::from(set.sources.opencode), Ordering::Relaxed);

    let mut last_pub = Instant::now();
    let mut completed = true;
    for (kind, files) in [(Kind::Claude, &claude_files), (Kind::Codex, &codex_files)] {
        if files.is_empty() {
            continue;
        }
        let src = if kind == Kind::Claude { &mut store.claude } else { &mut store.codex };
        let mut ticks = 0u32;
        let mut tick = || {
            PROG_DONE.fetch_add(1, Ordering::Relaxed);
            ticks += 1;
            !stop.load(Ordering::Relaxed)
        };
        if !scan_files(src, files, kind, &mut tick) {
            completed = false;
            break;
        }
        if last_pub.elapsed() > Duration::from_secs(1) {
            publish(build_report(&store, set, today_day(), true, last_scan()));
            last_pub = Instant::now();
        }
    }
    if completed && set.sources.opencode {
        scan_opencode(&mut store.opencode, &home.join(".local/share/opencode/opencode.db"));
        PROG_DONE.fetch_add(1, Ordering::Relaxed);
    }
    if completed {
        LAST_SCAN.store(now_secs(), Ordering::Relaxed);
    }
    SCANNING.store(false, Ordering::Relaxed);
    if !stop.load(Ordering::Relaxed) {
        publish(build_report(&store, set, today_day(), false, last_scan()));
    }
}

struct Worker {
    stop: Arc<AtomicBool>,
    handle: JoinHandle<()>,
}

#[derive(Default)]
pub struct AiUsage {
    worker: Mutex<Option<Worker>>,
}

impl Module for AiUsage {
    fn manifest(&self) -> &'static ModuleManifest {
        &MANIFEST
    }

    fn start(&self, ctx: &ModuleCtx) -> Result<(), String> {
        self.stop();
        *CTX.lock().unwrap() = Some(ctx.clone());
        let set = settings();
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let handle = std::thread::Builder::new()
            .name("prism-ai-usage".into())
            .spawn(move || {
                let interval = Duration::from_secs(set.refresh_mins.max(1) * 60);
                loop {
                    if flag.load(Ordering::Relaxed) {
                        return;
                    }
                    run_scan(&set, &flag);
                    let started = Instant::now();
                    while started.elapsed() < interval {
                        if flag.load(Ordering::Relaxed) {
                            return;
                        }
                        if REFRESH.swap(false, Ordering::Relaxed) {
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(250));
                    }
                }
            })
            .map_err(|e| format!("spawn ai-usage worker: {e}"))?;
        *self.worker.lock().unwrap() = Some(Worker { stop, handle });
        Ok(())
    }

    fn stop(&self) {
        if let Some(w) = self.worker.lock().unwrap().take() {
            w.stop.store(true, Ordering::Relaxed);
            if w.handle.is_finished() {
                let _ = w.handle.join();
            }
        }
    }

    fn popover_state(&self) -> Value {
        let scanning = SCANNING.load(Ordering::Relaxed);
        let last = last_scan();
        match LATEST.lock().unwrap().as_ref() {
            Some(r) => popover_from(r, scanning, last),
            None => json!({
                "today_total": 0, "week_total": 0, "today_label": "0", "week_label": "0",
                "sources": [], "daily": [], "scanning": scanning, "last_scan": last,
            }),
        }
    }
}

fn popover_from(r: &Report, scanning: bool, last: Option<u64>) -> Value {
    json!({
        "today_total": r.overall.today.total,
        "week_total": r.overall.week.total,
        "today_label": fmt_tokens(r.overall.today.total),
        "week_label": fmt_tokens(r.overall.week.total),
        "sources": r.sources.iter().map(|s| json!({
            "id": s.id, "name": s.name, "found": s.found && s.enabled,
            "today_total": s.agg.today.total, "week_total": s.agg.week.total,
            "today_label": fmt_tokens(s.agg.today.total), "week_label": fmt_tokens(s.agg.week.total),
        })).collect::<Vec<_>>(),
        "daily": r.overall.daily,
        "scanning": scanning,
        "last_scan": last,
    })
}

// ── Commands ────────────────────────────────────────────────────────────

/// Latest aggregated report, if a scan has published one.
#[tauri::command]
pub fn ai_usage_report() -> Option<Report> {
    LATEST.lock().unwrap().clone()
}

/// Wake the worker for an immediate (incremental) rescan.
#[tauri::command]
pub fn ai_usage_refresh_now() {
    REFRESH.store(true, Ordering::Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn ev_key(day: i32, model: &str, session: &str) -> Key {
        (day, model.into(), session.into())
    }

    fn sums(input: u64, output: u64) -> Sums {
        Sums { input, output, messages: 1, ..Default::default() }
    }

    #[test]
    fn claude_line() {
        let l = r#"{"type":"assistant","timestamp":"2026-10-13T02:00:27.715Z","sessionId":"s1","requestId":"r1","message":{"id":"m1","model":"claude-x","content":[{"type":"text","text":"SECRET"}],"usage":{"input_tokens":2,"output_tokens":343,"cache_creation_input_tokens":11796,"cache_read_input_tokens":16456}}}"#;
        let e = parse_claude_line(l, "file").unwrap();
        assert_eq!((e.input, e.output, e.cache_write, e.cache_read), (2, 343, 11796, 16456));
        assert_eq!(e.session, "s1");
        assert_eq!(e.model, "claude-x");
        assert_eq!(e.ts, 1_791_856_827);
        assert!(e.dedupe.is_some());
        assert!(parse_claude_line("not json", "f").is_none());
        assert!(parse_claude_line(r#"{"type":"user","message":{"content":"hi"}}"#, "f").is_none());
        let zero = r#"{"timestamp":"2026-10-13T02:00:27Z","message":{"usage":{"input_tokens":0,"output_tokens":0}}}"#;
        assert!(parse_claude_line(zero, "f").is_none());
    }

    #[test]
    fn codex_lines() {
        let mut st = CodexState::default();
        assert!(parse_codex_line(r#"{"type":"session_meta","payload":{"id":"abc"}}"#, "f", &mut st).is_none());
        assert!(parse_codex_line(r#"{"type":"turn_context","payload":{"model":"gpt-5"}}"#, "f", &mut st).is_none());
        let a = r#"{"timestamp":"2026-10-13T02:00:27Z","type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":1000,"cached_input_tokens":400,"output_tokens":50,"total_tokens":1050}}}}"#;
        let e = parse_codex_line(a, "f", &mut st).unwrap();
        assert_eq!((e.input, e.cache_read, e.output), (600, 400, 50));
        assert_eq!((e.session.as_str(), e.model.as_str()), ("abc", "gpt-5"));
        // Repeated identical cumulative event adds nothing.
        assert!(parse_codex_line(a, "f", &mut st).is_none());
        let b = a.replace("1000", "1500").replace("\"output_tokens\":50", "\"output_tokens\":80");
        let e = parse_codex_line(&b, "f", &mut st).unwrap();
        assert_eq!((e.input, e.cache_read, e.output), (500, 0, 30));
        // info: null is ignored.
        let n = r#"{"timestamp":"2026-10-13T02:00:27Z","type":"event_msg","payload":{"type":"token_count","info":null}}"#;
        assert!(parse_codex_line(n, "f", &mut st).is_none());
    }

    #[test]
    fn opencode_rows() {
        let j = r#"[{"s":"ses_1","m":"big-pickle","d":"2026-04-06","n":2,"i":65,"o":28,"cr":510,"cw":10591,"c":0.5},
                    {"s":"ses_2","m":null,"d":"bad","n":1,"i":1,"o":1,"cr":0,"cw":0,"c":null}]"#;
        let rows = parse_opencode_rows(j);
        assert_eq!(rows.len(), 1);
        let (k, s) = &rows[0];
        assert_eq!(k.1, "big-pickle");
        assert_eq!((s.input, s.output, s.cache_read, s.cache_write, s.messages), (65, 28, 510, 10591, 2));
        assert!(s.has_cost);
        assert!(parse_opencode_rows("").is_empty());
    }

    #[test]
    fn incremental_offsets() {
        let dir = std::env::temp_dir().join(format!("prism-ai-usage-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("sess.jsonl");
        let line = |id: &str, out: u64| {
            format!(
                "{{\"timestamp\":\"2026-10-13T12:00:00Z\",\"sessionId\":\"s\",\"requestId\":\"{id}\",\"message\":{{\"id\":\"{id}\",\"model\":\"m\",\"usage\":{{\"input_tokens\":1,\"output_tokens\":{out}}}}}}}\n"
            )
        };
        std::fs::write(&path, format!("{}{}", line("a", 10), line("b", 20))).unwrap();
        let mut src = SourceStore::default();
        let files = vec![path.clone()];
        let total = |s: &SourceStore| s.buckets.values().map(|x| x.input + x.output).sum::<u64>();
        assert!(scan_files(&mut src, &files, Kind::Claude, &mut || true));
        assert_eq!(total(&src), 32);
        // Unchanged: nothing re-counted.
        scan_files(&mut src, &files, Kind::Claude, &mut || true);
        assert_eq!(total(&src), 32);
        // Append a new line, a duplicate, and a partial line without newline.
        let mut f = std::fs::OpenOptions::new().append(true).open(&path).unwrap();
        write!(f, "{}{}{}", line("c", 100), line("a", 10), line("d", 5).trim_end()).unwrap();
        drop(f);
        scan_files(&mut src, &files, Kind::Claude, &mut || true);
        assert_eq!(total(&src), 32 + 101);
        // Completing the partial line makes it count exactly once.
        let mut f = std::fs::OpenOptions::new().append(true).open(&path).unwrap();
        writeln!(f).unwrap();
        drop(f);
        scan_files(&mut src, &files, Kind::Claude, &mut || true);
        assert_eq!(total(&src), 32 + 101 + 6);
        // Truncation triggers a rebuild from scratch.
        std::fs::write(&path, line("z", 7)).unwrap();
        scan_files(&mut src, &files, Kind::Claude, &mut || true);
        assert_eq!(total(&src), 8);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn date_bucketing_with_injected_clock() {
        let today = NaiveDate::from_ymd_opt(2026, 11, 7).unwrap().num_days_from_ce();
        let mut b: HashMap<Key, Sums> = HashMap::new();
        b.insert(ev_key(today, "a", "s1"), sums(10, 0));
        b.insert(ev_key(today - 6, "a", "s2"), sums(0, 20)); // still in 7d
        b.insert(ev_key(today - 7, "b", "s3"), sums(100, 0)); // 30d only
        b.insert(ev_key(today - 29, "b", "s3"), sums(1000, 0));
        b.insert(ev_key(today - 30, "b", "s4"), sums(10000, 0)); // all-time only
        let a = aggregate(b.iter(), today);
        assert_eq!(a.today.total, 10);
        assert_eq!(a.week.total, 30);
        assert_eq!(a.week.sessions, 2);
        assert_eq!(a.month.total, 1130);
        assert_eq!(a.month.sessions, 3);
        assert_eq!(a.all.total, 11130);
        assert_eq!(a.all.sessions, 4);
        assert_eq!(a.models.len(), 1); // only "a" within 7 days
        assert_eq!(a.models[0].model, "a");
        assert_eq!(a.daily.len(), 14);
        assert_eq!(a.daily[13], 10);
        assert_eq!(a.daily[7], 20);
        assert_eq!(a.daily.iter().sum::<u64>(), 30 + 100);
        assert_eq!(a.today.cost_usd, None);
    }

    #[test]
    fn number_formatting() {
        assert_eq!(fmt_tokens(0), "0");
        assert_eq!(fmt_tokens(999), "999");
        assert_eq!(fmt_tokens(1_000), "1K");
        assert_eq!(fmt_tokens(1_234), "1.23K");
        assert_eq!(fmt_tokens(340_000), "340K");
        assert_eq!(fmt_tokens(1_200_000), "1.2M");
        assert_eq!(fmt_tokens(8_400_000), "8.4M");
        assert_eq!(fmt_tokens(12_345_678), "12.3M");
        assert_eq!(fmt_tokens(2_500_000_000), "2.5B");
    }

    /// Prints aggregate totals only. Run: cargo test live_totals -- --ignored --nocapture
    #[test]
    #[ignore]
    fn live_totals() {
        let set = Settings::default();
        run_scan(&set, &AtomicBool::new(false));
        let store = STORE.lock().unwrap();
        let r = build_report(&store, &set, today_day(), false, last_scan());
        for s in &r.sources {
            println!(
                "{:<12} found={} today={} week={} month={} all={} sessions(all)={} msgs(all)={}",
                s.name, s.found, s.agg.today.total, s.agg.week.total, s.agg.month.total,
                s.agg.all.total, s.agg.all.sessions, s.agg.all.messages
            );
        }
        println!("daily: {:?}", r.overall.daily);
        println!("errors: {:?}", r.errors);
    }
}
