//! Clipboard tools: Clean URL (strip tracking params), paste-as-plain-text,
//! auto-clear after a timeout. Background module driven by Klipper's D-Bus
//! interface and `wl-paste --watch`.
//!
//! Mechanics (verified on Plasma 6 Wayland):
//! - Changes: `wl-paste -w echo` prints one line per clipboard change; the
//!   new text is then fetched with `wl-paste -n -t text/plain`.
//! - Writes: `wl-copy` with the text on stdin (offers the usual text mimes).
//! - Klipper (`org.kde.klipper` `/klipper` `org.kde.klipper.klipper`):
//!   `clearClipboardContents()`, `clearClipboardHistory()`,
//!   `getClipboardContents() -> s`.
//!
//! History is in-memory only (last 30 items) on purpose: clipboard contents
//! are sensitive and must not be persisted.

use crate::modules::{
    Category, Module, ModuleCtx, ModuleManifest, Permission, PopoverWidget, Requirement,
};
use once_cell::sync::Lazy;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

pub static MANIFEST: ModuleManifest = ModuleManifest {
    id: "clipboard-tools",
    name: "Clipboard Tools",
    description: "Strip tracking junk from copied URLs, paste as plain text, auto-clear sensitive copies.",
    category: Category::Clipboard,
    version: "0.1.0",
    background: true,
    requires: &[
        Requirement::Wayland(true),
        Requirement::DBus("org.kde.klipper"),
        Requirement::Binary("wl-paste"),
        Requirement::Binary("wl-copy"),
    ],
    permissions: &[Permission::SessionDBus("org.kde.klipper"), Permission::FilesRead("clipboard contents")],
    touches: &[],
    popover: Some(PopoverWidget { tab: Category::Clipboard, component: "clipboard-tools" }),
    route: "clipboard",
};

const HISTORY_MAX: usize = 30;
const CURRENT_MAX_CHARS: usize = 500;
const POPOVER_MAX_CHARS: usize = 120;

// ── Settings ────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub clean_urls: bool,
    /// Seconds after a copy before the clipboard is cleared; 0 = off.
    pub auto_clear_secs: u64,
    /// Display-only hint shown on the settings page.
    pub plain_paste_shortcut_hint: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self { clean_urls: true, auto_clear_secs: 0, plain_paste_shortcut_hint: String::new() }
    }
}

// ── History ─────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize)]
pub struct HistoryItem {
    /// Unix seconds.
    pub ts: i64,
    /// `cleaned` | `cleared` | `plain`.
    pub kind: &'static str,
    pub before: Option<String>,
    pub after: Option<String>,
}

// ── Shared state ────────────────────────────────────────────────────────

#[derive(Default)]
struct Inner {
    settings: Settings,
    ctx: Option<ModuleCtx>,
    running: bool,
    /// Bumped on every observed change; an auto-clear timer only fires if
    /// the generation it was armed for is still current.
    generation: u64,
    /// Last text the module itself wrote; skipped when it comes back
    /// through the watcher so Clean URL cannot loop.
    last_set: Option<String>,
    current: Option<String>,
    history: VecDeque<HistoryItem>,
    watcher: Option<Child>,
}

static INNER: Lazy<Arc<Mutex<Inner>>> = Lazy::new(|| Arc::new(Mutex::new(Inner::default())));

fn now_ts() -> i64 {
    chrono::Utc::now().timestamp()
}

fn truncate_chars(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max).collect();
        out.push('…');
        out
    }
}

/// Record an item, cap history, and notify the UI.
fn record(kind: &'static str, before: Option<String>, after: Option<String>) {
    let item = HistoryItem { ts: now_ts(), kind, before, after };
    let ctx = {
        let mut g = INNER.lock().unwrap();
        g.history.push_front(item.clone());
        while g.history.len() > HISTORY_MAX {
            g.history.pop_back();
        }
        g.ctx.clone()
    };
    if let Some(ctx) = ctx {
        (ctx.emit)("module:clipboard:change", serde_json::to_value(&item).unwrap_or(Value::Null));
    }
}

// ── wl-clipboard / Klipper plumbing ─────────────────────────────────────

/// Current clipboard as text; `None` when empty or not text.
fn read_text() -> Option<String> {
    let out = Command::new("wl-paste")
        .args(["-n", "-t", "text/plain"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    String::from_utf8(out.stdout).ok()
}

fn write_text(text: &str) -> Result<(), String> {
    {
        INNER.lock().unwrap().last_set = Some(text.to_string());
    }
    let mut child = Command::new("wl-copy")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("wl-copy: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(text.as_bytes()).map_err(|e| format!("wl-copy stdin: {e}"))?;
    }
    // wl-copy forks a background server and the parent returns immediately.
    let status = child.wait().map_err(|e| format!("wl-copy: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("wl-copy exited with {status}"))
    }
}

fn klipper_call(method: &str) -> Result<(), String> {
    let conn = crate::system::dbus::session().ok_or("no session bus")?;
    let proxy = zbus::blocking::Proxy::new(&conn, "org.kde.klipper", "/klipper", "org.kde.klipper.klipper")
        .map_err(|e| e.to_string())?;
    proxy.call::<_, _, ()>(method, &()).map_err(|e| e.to_string())
}

fn clear_clipboard() -> Result<(), String> {
    if klipper_call("clearClipboardContents").is_ok() {
        return Ok(());
    }
    let status = Command::new("wl-copy")
        .arg("--clear")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|e| format!("wl-copy --clear: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err("could not clear the clipboard".into())
    }
}

// ── Clean URL ───────────────────────────────────────────────────────────

const TRACKING_KEYS: &[&str] = &[
    "fbclid", "gclid", "dclid", "gbraid", "wbraid", "msclkid", "mc_cid", "mc_eid", "igshid", "si",
    "feature", "ref", "ref_src", "_hsenc", "_hsmi", "mkt_tok", "yclid", "twclid", "ttclid",
    "s_kwcid", "ocid", "spm", "vero_id", "oly_anon_id", "oly_enc_id",
];

fn is_tracking_key(key: &str) -> bool {
    let k = key.to_ascii_lowercase();
    k.starts_with("utm_") || TRACKING_KEYS.contains(&k.as_str())
}

fn param_key(pair: &str) -> &str {
    pair.split('=').next().unwrap_or(pair)
}

/// Strip tracking parameters from a single http(s) URL. Returns `None` when
/// the input is not a lone URL or nothing changed.
pub fn clean_url(input: &str) -> Option<String> {
    let url = input.trim();
    if url.is_empty() || url.chars().any(char::is_whitespace) {
        return None;
    }
    let scheme_end = url.find("://")?;
    let scheme = &url[..scheme_end];
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
        return None;
    }
    let rest = &url[scheme_end + 3..];

    // Split off fragment, then query.
    let (rest, fragment) = match rest.find('#') {
        Some(i) => (&rest[..i], Some(&rest[i + 1..])),
        None => (rest, None),
    };
    let (host_path, query) = match rest.find('?') {
        Some(i) => (&rest[..i], Some(&rest[i + 1..])),
        None => (rest, None),
    };
    let (authority, path) = match host_path.find('/') {
        Some(i) => (&host_path[..i], &host_path[i..]),
        None => (host_path, ""),
    };
    if authority.is_empty() {
        return None;
    }
    let host = authority
        .rsplit('@')
        .next()
        .unwrap_or(authority)
        .split(':')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    let bare_host = host.strip_prefix("www.").unwrap_or(&host);

    let cleaned = if bare_host.starts_with("amazon.") || bare_host.ends_with(".amazon.com") {
        // Keep only `/dp/<ASIN>`; drop everything after it.
        match path.find("/dp/") {
            Some(i) => {
                let after = &path[i + 4..];
                let asin: String = after.chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
                if asin.is_empty() {
                    rebuild(scheme, authority, path, filter_query(query, |k| !is_tracking_key(k)), fragment)
                } else {
                    format!("{scheme}://{authority}{}/dp/{asin}", &path[..i])
                }
            }
            None => rebuild(scheme, authority, path, filter_query(query, |k| !is_tracking_key(k)), fragment),
        }
    } else if (bare_host == "youtube.com" || bare_host == "m.youtube.com") && path == "/watch" {
        rebuild(scheme, authority, path, filter_query(query, |k| matches!(k, "v" | "t" | "list")), fragment)
    } else {
        rebuild(scheme, authority, path, filter_query(query, |k| !is_tracking_key(k)), fragment)
    };

    if cleaned == url {
        None
    } else {
        Some(cleaned)
    }
}

fn filter_query(query: Option<&str>, keep: impl Fn(&str) -> bool) -> Option<String> {
    let q = query?;
    let kept: Vec<&str> = q.split('&').filter(|p| !p.is_empty() && keep(param_key(p))).collect();
    if kept.is_empty() {
        None
    } else {
        Some(kept.join("&"))
    }
}

fn rebuild(scheme: &str, authority: &str, path: &str, query: Option<String>, fragment: Option<&str>) -> String {
    let mut s = format!("{scheme}://{authority}{path}");
    if let Some(q) = query {
        s.push('?');
        s.push_str(&q);
    }
    if let Some(f) = fragment {
        s.push('#');
        s.push_str(f);
    }
    s
}

// ── Watcher ─────────────────────────────────────────────────────────────

/// Handle one clipboard change notification from `wl-paste -w`.
fn on_change() {
    let text = read_text();

    let (settings, generation) = {
        let mut g = INNER.lock().unwrap();
        if !g.running {
            return;
        }
        // Our own write coming back: just note it as current, don't re-process.
        if text.is_some() && g.last_set == text {
            g.last_set = None;
            g.current = text;
            return;
        }
        g.current = text.clone();
        g.generation += 1;
        (g.settings.clone(), g.generation)
    };

    let Some(text) = text else { return };
    if text.trim().is_empty() {
        return;
    }

    if settings.clean_urls {
        if let Some(cleaned) = clean_url(&text) {
            if write_text(&cleaned).is_ok() {
                INNER.lock().unwrap().current = Some(cleaned.clone());
                record("cleaned", Some(text.trim().to_string()), Some(cleaned));
            }
        }
    }

    if settings.auto_clear_secs > 0 {
        arm_auto_clear(settings.auto_clear_secs, generation);
    }
}

fn arm_auto_clear(secs: u64, generation: u64) {
    thread::spawn(move || {
        thread::sleep(Duration::from_secs(secs));
        let still_current = {
            let g = INNER.lock().unwrap();
            g.running && g.generation == generation
        };
        if !still_current {
            return;
        }
        if clear_clipboard().is_ok() {
            INNER.lock().unwrap().current = None;
            record("cleared", None, None);
        }
    });
}

fn spawn_watcher() -> Result<Child, String> {
    let mut child = Command::new("wl-paste")
        .args(["-w", "echo"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("wl-paste --watch: {e}"))?;
    let stdout = child.stdout.take().ok_or("wl-paste: no stdout")?;
    thread::spawn(move || {
        let reader = BufReader::new(stdout);
        // `wl-paste -w` fires once immediately for the existing selection
        // (verified); skip it so a restart never re-processes old content.
        let mut first = true;
        for line in reader.lines() {
            if line.is_err() {
                break;
            }
            if !INNER.lock().unwrap().running {
                break;
            }
            if first {
                first = false;
                continue;
            }
            on_change();
        }
    });
    Ok(child)
}

// ── Module ──────────────────────────────────────────────────────────────

#[derive(Default)]
pub struct ClipboardTools;

impl Module for ClipboardTools {
    fn manifest(&self) -> &'static ModuleManifest {
        &MANIFEST
    }

    fn start(&self, ctx: &ModuleCtx) -> Result<(), String> {
        // The host restarts us after a settings change, so re-read here.
        let settings: Settings = crate::modules::state::settings_for(MANIFEST.id);
        {
            let mut g = INNER.lock().unwrap();
            if let Some(mut old) = g.watcher.take() {
                let _ = old.kill();
                let _ = old.wait();
            }
            g.settings = settings;
            g.ctx = Some(ctx.clone());
            g.running = true;
            g.generation += 1;
            g.current = read_text();
        }
        let child = spawn_watcher()?;
        INNER.lock().unwrap().watcher = Some(child);
        Ok(())
    }

    fn stop(&self) {
        let mut g = INNER.lock().unwrap();
        g.running = false;
        g.generation += 1;
        if let Some(mut child) = g.watcher.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    fn popover_state(&self) -> Value {
        let g = INNER.lock().unwrap();
        json!({
            "current": g.current.as_deref().map(|s| truncate_chars(s.trim(), POPOVER_MAX_CHARS)),
            "clean_urls": g.settings.clean_urls,
            "auto_clear_secs": g.settings.auto_clear_secs,
            "last": g.history.front(),
        })
    }
}

// ── Tauri commands ──────────────────────────────────────────────────────

/// Current clipboard text, truncated for display.
#[tauri::command]
pub fn clipboard_current() -> Result<String, String> {
    let text = read_text().ok_or("clipboard is empty or not text")?;
    INNER.lock().unwrap().current = Some(text.clone());
    Ok(truncate_chars(&text, CURRENT_MAX_CHARS))
}

/// Session history (newest first), in memory only.
#[tauri::command]
pub fn clipboard_history() -> Vec<HistoryItem> {
    INNER.lock().unwrap().history.iter().cloned().collect()
}

/// Clean the current clipboard URL on demand; returns the cleaned URL if
/// anything changed.
#[tauri::command]
pub fn clipboard_clean_now() -> Result<Option<String>, String> {
    let text = read_text().ok_or("clipboard is empty or not text")?;
    let Some(cleaned) = clean_url(&text) else { return Ok(None) };
    write_text(&cleaned)?;
    INNER.lock().unwrap().current = Some(cleaned.clone());
    record("cleaned", Some(text.trim().to_string()), Some(cleaned.clone()));
    Ok(Some(cleaned))
}

/// Re-copy the clipboard as plain text only (drops rich mime types).
#[tauri::command]
pub fn clipboard_make_plain() -> Result<(), String> {
    let text = read_text().ok_or("clipboard is empty or not text")?;
    write_text(&text)?;
    INNER.lock().unwrap().current = Some(text.clone());
    record("plain", Some(truncate_chars(&text, CURRENT_MAX_CHARS)), None);
    Ok(())
}

#[tauri::command]
pub fn clipboard_clear_now() -> Result<(), String> {
    clear_clipboard()?;
    {
        let mut g = INNER.lock().unwrap();
        g.current = None;
        g.generation += 1;
    }
    record("cleared", None, None);
    Ok(())
}

/// Clear Klipper's whole history (and the current clipboard with it).
#[tauri::command]
pub fn clipboard_clear_history() -> Result<(), String> {
    klipper_call("clearClipboardHistory")?;
    {
        let mut g = INNER.lock().unwrap();
        g.current = None;
        g.generation += 1;
    }
    record("cleared", None, Some("Klipper history".into()));
    Ok(())
}

// ── Tests ───────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::clean_url;

    #[test]
    fn strips_utm_and_fbclid() {
        assert_eq!(
            clean_url("https://example.com/post?utm_source=x&utm_medium=y&fbclid=abc&id=7").as_deref(),
            Some("https://example.com/post?id=7")
        );
    }

    #[test]
    fn drops_question_mark_when_nothing_left() {
        assert_eq!(
            clean_url("https://example.com/a?utm_campaign=z").as_deref(),
            Some("https://example.com/a")
        );
    }

    #[test]
    fn keeps_fragment_and_untouched_params() {
        assert_eq!(
            clean_url("https://example.com/a?page=2&gclid=1#section").as_deref(),
            Some("https://example.com/a?page=2#section")
        );
    }

    #[test]
    fn unchanged_url_returns_none() {
        assert_eq!(clean_url("https://example.com/a?page=2"), None);
        assert_eq!(clean_url("https://example.com/"), None);
    }

    #[test]
    fn non_url_or_multiline_returns_none() {
        assert_eq!(clean_url("hello world"), None);
        assert_eq!(clean_url("https://a.com/?utm_x=1 https://b.com/?utm_y=2"), None);
        assert_eq!(clean_url("ftp://example.com/?utm_source=1"), None);
        assert_eq!(clean_url(""), None);
    }

    #[test]
    fn trims_surrounding_whitespace() {
        assert_eq!(
            clean_url("  https://example.com/a?utm_source=n  ").as_deref(),
            Some("https://example.com/a")
        );
    }

    #[test]
    fn amazon_cuts_after_asin() {
        assert_eq!(
            clean_url("https://www.amazon.com/Some-Product-Name/dp/B08N5WRWNW/ref=sr_1_3?crid=ABC&keywords=x&sr=8-3").as_deref(),
            Some("https://www.amazon.com/Some-Product-Name/dp/B08N5WRWNW")
        );
        assert_eq!(
            clean_url("https://www.amazon.com/dp/B08N5WRWNW"),
            None
        );
    }

    #[test]
    fn youtube_watch_keeps_only_v_t_list() {
        assert_eq!(
            clean_url("https://www.youtube.com/watch?v=dQw4w9WgXcQ&feature=share&si=abc&t=42&list=PL1&pp=xyz").as_deref(),
            Some("https://www.youtube.com/watch?v=dQw4w9WgXcQ&t=42&list=PL1")
        );
    }

    #[test]
    fn utm_prefix_is_case_insensitive() {
        assert_eq!(
            clean_url("http://example.com/?UTM_Source=a&Ref=b&q=1").as_deref(),
            Some("http://example.com/?q=1")
        );
    }
}
