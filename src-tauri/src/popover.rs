//! The tray popover window (spec §4.1) and main-window show/hide plumbing.
//!
//! The popover is created on demand for every click and destroyed when it
//! closes, rather than kept hidden: on Wayland a webview window created
//! invisible and shown later comes up as a black rectangle (the GTK widget
//! is never realized while hidden — observed live on this setup). Creating
//! it visible, with a background colour matching the theme so there is no
//! flash, sidesteps that entirely.
//!
//! Wayland clients cannot position their own windows, so the popover is
//! placed with a KWin window rule (`kwinrulesrc`, forced position, matched
//! by exact title) that is rewritten with the click coordinates from the
//! tray's `Activate(x, y)` and reloaded through `KWin.reconfigure` before
//! the window is created — the same mechanism Prism already uses for
//! window opacity. If Plasma reports (0, 0) the popover falls back to the
//! corner nearest the panel.

use crate::kde::{config, panels, reload};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};
use tauri::window::Color;
use tauri::{AppHandle, Emitter, Manager, Theme, WebviewUrl, WebviewWindowBuilder};

pub const LABEL: &str = "popover";
pub const TITLE: &str = "Prism Popover";
const WIDTH: f64 = 520.0;
const HEIGHT: f64 = 700.0;
const RULE_GROUP: &str = "prism-popover";
const RULES_FILE: &str = "kwinrulesrc";

static LAST_CLOSE: Mutex<Option<Instant>> = Mutex::new(None);
/// Where the next popover window should appear (set by `toggle`, read by the
/// placement script through `org.prism.App.PopoverRect`).
static PENDING_POS: Mutex<(i32, i32)> = Mutex::new((0, 0));
/// The placement script is loaded in KWin; otherwise fall back to a rule.
static SCRIPT_OK: AtomicBool = AtomicBool::new(false);
/// The current popover has been focused at least once. A new Wayland window
/// can report a transient "not focused" before it is activated; closing on
/// that would make the popover flash and vanish.
static GOT_FOCUS: AtomicBool = AtomicBool::new(false);
/// The popover's page has finished loading and reported `popover_ready`.
/// Destroying a webview while its page is still loading aborts WebKit's web
/// process (reproduced: toggling the tray icon twice within ~0.5 s), so
/// closing is deferred until this is set.
static READY: AtomicBool = AtomicBool::new(false);
static CLOSE_PENDING: AtomicBool = AtomicBool::new(false);
/// Mirrors `READY` for `wait_ready`: the KWin placement script keeps the new
/// window fully transparent until this flips, so the unpainted (black) first
/// frame and the move to the tray corner are never visible.
static READY_GATE: (Mutex<bool>, Condvar) = (Mutex::new(false), Condvar::new());

fn set_ready_gate(v: bool) {
    *READY_GATE.0.lock().unwrap() = v;
    READY_GATE.1.notify_all();
}

/// Block (D-Bus handler thread, never the UI thread) until the popover page
/// has painted, or 2 s at most so a failed load can't leave it invisible.
pub fn wait_ready() {
    let guard = READY_GATE.0.lock().unwrap();
    let _ = READY_GATE.1.wait_timeout_while(guard, Duration::from_secs(2), |ready| !*ready);
}

pub fn note_closed() {
    *LAST_CLOSE.lock().unwrap() = Some(Instant::now());
}

fn ensure_rule_registered(rule_group: &str) {
    let rules: Vec<String> = config::read(RULES_FILE, "General", "rules")
        .unwrap_or_default()
        .split(',')
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();
    if !rules.iter().any(|r| r == rule_group) {
        let mut rules = rules;
        rules.push(rule_group.to_string());
        config::write(RULES_FILE, "General", "rules", &rules.join(","));
    }
}

fn write_position_rule(x: i32, y: i32) {
    force_window_position(RULE_GROUP, TITLE, x, y);
}

/// Logical screen size of the primary monitor (falls back to 1920×1080).
pub fn screen_size(app: &AppHandle) -> (i32, i32) {
    app.primary_monitor()
        .ok()
        .flatten()
        .map(|m| {
            let s = m.size();
            let f = m.scale_factor();
            ((s.width as f64 / f) as i32, (s.height as f64 / f) as i32)
        })
        .unwrap_or((1920, 1080))
}

/// Write (or update) a KWin rule that forces the window with exactly
/// `title` to `(x, y)`, above other windows, skipping taskbar/pager/
/// switcher, borderless — then reload KWin. Reusable by any Prism window
/// that must sit at a fixed spot on Wayland (popover, island).
pub fn force_window_position(rule_group: &str, title: &str, x: i32, y: i32) {
    let writes: &[(&str, String)] = &[
        ("Description", format!("Prism placement: {title}")),
        ("title", title.into()),
        ("titlematch", "1".into()), // exact
        ("wmclassmatch", "0".into()), // unimportant
        ("types", "1".into()),
        ("position", format!("{x},{y}")),
        ("positionrule", "2".into()), // force
        ("above", "true".into()),
        ("aboverule", "2".into()),
        ("skiptaskbar", "true".into()),
        ("skiptaskbarrule", "2".into()),
        ("skippager", "true".into()),
        ("skippagerrule", "2".into()),
        ("skipswitcher", "true".into()),
        ("skipswitcherrule", "2".into()),
        ("noborder", "true".into()),
        ("noborderrule", "2".into()),
    ];
    for (k, v) in writes {
        config::write(RULES_FILE, rule_group, k, v);
    }
    ensure_rule_registered(rule_group);
    reload::trigger(reload::ReloadTarget::KWinReconfigure);
}

/// Pick where the popover goes for a click at (x, y) in screen coordinates.
fn placement(app: &AppHandle, x: i32, y: i32) -> (i32, i32) {
    let (sw, sh) = screen_size(app);
    let (w, h) = (WIDTH as i32, HEIGHT as i32);
    let margin = 12;

    if x == 0 && y == 0 {
        // No coordinates from the host: corner nearest the first panel.
        let loc = panels::discover_panels().first().map(|p| p.location);
        return match loc {
            Some(panels::PanelLocation::Top) => (sw - w - margin, 48 + margin),
            Some(panels::PanelLocation::Left) => (48 + margin, sh - h - margin),
            Some(panels::PanelLocation::Right) => (sw - w - 48 - margin, sh - h - margin),
            _ => (sw - w - margin, sh - h - 48 - margin),
        };
    }

    let px = (x - w / 2).clamp(margin, (sw - w - margin).max(margin));
    let py = if y > sh / 2 { y - h - 16 } else { y + 32 };
    (px, py.clamp(margin, (sh - h - margin).max(margin)))
}

fn theme_background(app: &AppHandle) -> Color {
    let dark = app
        .get_webview_window("main")
        .and_then(|w| w.theme().ok())
        .map(|t| t == Theme::Dark)
        .unwrap_or(true);
    if dark { Color(28, 28, 30, 255) } else { Color(246, 246, 247, 255) }
}

/// Left-click (menu=false) or right-click (menu=true) on the tray icon.
pub fn toggle(app: &AppHandle, x: i32, y: i32, menu: bool) {
    if let Some(win) = app.get_webview_window(LABEL) {
        request_close(&win);
        return;
    }
    // Clicking the icon while the popover is open first blurs the popover
    // (which closes it) and only then delivers Activate; treat that as
    // "close", not "reopen".
    let just_closed = LAST_CLOSE
        .lock()
        .unwrap()
        .map(|t| t.elapsed() < Duration::from_millis(400))
        .unwrap_or(false);
    if just_closed {
        return;
    }

    let (px, py) = placement(app, x, y);
    *PENDING_POS.lock().unwrap() = (px, py);
    GOT_FOCUS.store(false, Ordering::SeqCst);
    READY.store(false, Ordering::SeqCst);
    set_ready_gate(false);
    CLOSE_PENDING.store(false, Ordering::SeqCst);
    if !SCRIPT_OK.load(Ordering::SeqCst) {
        // No placement script: fall back to a forced-position KWin rule
        // (slower: rewrites ~17 keys and reloads KWin on every open).
        write_position_rule(px, py);
    }

    let url = if menu { "/popover?menu=1" } else { "/popover" };
    // Rounded corners need a transparent window: the page draws the rounded
    // panel and everything outside it stays see-through. `square_corners`
    // (Tray page) falls back to an opaque rectangle if a GPU paints it black.
    let rounded = !crate::modules::state::load().popover.square_corners;
    let mut builder = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App(url.into()))
        .title(TITLE)
        .inner_size(WIDTH, HEIGHT)
        .decorations(false)
        .resizable(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .focused(true);
    builder = if rounded {
        builder.transparent(true).background_color(Color(0, 0, 0, 0))
    } else {
        builder.background_color(theme_background(app))
    };
    let built = builder.build();
    match built {
        Ok(win) => {
            let _ = win.set_focus();
        }
        Err(e) => eprintln!("[popover] could not create window: {e}"),
    }
}

/// "x,y,w,h" for the placement script.
pub fn desired_rect() -> String {
    let (x, y) = *PENDING_POS.lock().unwrap();
    format!("{x},{y},{},{}", WIDTH as i32, HEIGHT as i32)
}

/// Focus changes of the popover window. Closes on blur only after the window
/// has actually been focused once (see `GOT_FOCUS`).
pub fn on_focus(window: &tauri::Window, focused: bool) {
    if focused {
        GOT_FOCUS.store(true, Ordering::SeqCst);
    } else if GOT_FOCUS.load(Ordering::SeqCst) {
        note_closed();
        if let Some(win) = window.app_handle().get_webview_window(LABEL) {
            request_close(&win);
        }
    }
}

/// Close the popover, but never while its page is still loading: hide it at
/// once (so it looks closed) and destroy it when the page reports ready, or
/// after a 4 s safety timeout if it never does.
pub fn request_close(win: &tauri::WebviewWindow) {
    if READY.load(Ordering::SeqCst) {
        let _ = win.close();
        return;
    }
    CLOSE_PENDING.store(true, Ordering::SeqCst);
    let _ = win.hide();
    let w = win.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(4));
        if CLOSE_PENDING.swap(false, Ordering::SeqCst) {
            let _ = w.close();
        }
    });
}

/// Called by the popover page once it has rendered.
#[tauri::command]
pub fn popover_ready(app: AppHandle) {
    READY.store(true, Ordering::SeqCst);
    set_ready_gate(true);
    if CLOSE_PENDING.swap(false, Ordering::SeqCst) {
        if let Some(win) = app.get_webview_window(LABEL) {
            let _ = win.close();
        }
    }
}

/// Remove a forced-position rule from `[General] rules=` (the rule group is
/// left in place, unreferenced and inert). Returns true if it was listed.
/// Needed because a stale forced rule overrides a placement script.
pub fn remove_rule(rule_group: &str) -> bool {
    let rules: Vec<String> = config::read(RULES_FILE, "General", "rules")
        .unwrap_or_default()
        .split(',')
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();
    if !rules.iter().any(|r| r == rule_group) {
        return false;
    }
    let kept: Vec<String> = rules.into_iter().filter(|r| r != rule_group).collect();
    config::write(RULES_FILE, "General", "rules", &kept.join(","));
    reload::trigger(reload::ReloadTarget::KWinReconfigure);
    true
}

const SCRIPT_PLUGIN: &str = "prism-popover-place";

const PLACEMENT_SCRIPT: &str = r#"
// Places the tray popover when it appears: asks Prism where, then pins it
// above the panel and gives it focus. Loaded once at Prism start.
// NOTE: zbus exposes `popover_rect` as `PopoverRect`; callDBus swallows an
// unknown-method error silently, so a wrong name just means "never placed".
(function () {
  var CAP = "Prism Popover";
  var placed = {};
  function apply(win) {
    if (!win || win.caption !== CAP) { return; }
    var key = String(win.internalId);
    if (placed[key]) { return; }
    placed[key] = true;
    // Invisible until the page has painted (PopoverReady blocks until then).
    win.opacity = 0;
    callDBus("org.prism.App", "/app", "org.prism.App", "PopoverRect", function (r) {
      if (!r) { win.opacity = 1; return; }
      var p = String(r).split(",");
      win.keepAbove = true;
      win.noBorder = true;
      win.skipTaskbar = true;
      win.skipPager = true;
      win.skipSwitcher = true;
      win.frameGeometry = {
        x: parseInt(p[0], 10), y: parseInt(p[1], 10),
        width: parseInt(p[2], 10), height: parseInt(p[3], 10)
      };
      workspace.activeWindow = win;
      callDBus("org.prism.App", "/app", "org.prism.App", "PopoverReady", function () {
        win.opacity = 1;
      });
    });
  }
  workspace.windowAdded.connect(function (win) {
    apply(win);
    // The title can arrive after the window is mapped.
    if (win && win.captionChanged) { win.captionChanged.connect(function () { apply(win); }); }
  });
  workspace.windowRemoved.connect(function (win) { delete placed[String(win.internalId)]; });
})();
"#;

fn qdbus_scripting(args: &[&str]) -> Option<String> {
    let out = std::process::Command::new("qdbus6")
        .args(["org.kde.KWin", "/Scripting"])
        .args(args)
        .output()
        .ok()?;
    Some(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// Load the placement script into KWin (off the main thread: three short
/// qdbus6 calls). Safe to call on every start; a stale copy is unloaded first.
pub fn install_placement_script() {
    std::thread::spawn(|| {
        let Some(dir) = dirs::data_dir().map(|d| d.join("prism")) else { return };
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("popover-place.js");
        if std::fs::write(&path, PLACEMENT_SCRIPT).is_err() {
            return;
        }
        let path_s = path.to_string_lossy().into_owned();
        let _ = qdbus_scripting(&["org.kde.kwin.Scripting.unloadScript", SCRIPT_PLUGIN]);
        let id = qdbus_scripting(&["org.kde.kwin.Scripting.loadScript", &path_s, SCRIPT_PLUGIN]);
        let ok = id.as_deref().and_then(|s| s.parse::<i32>().ok()).map(|n| n >= 0).unwrap_or(false);
        if ok {
            let _ = qdbus_scripting(&["org.kde.kwin.Scripting.start"]);
            // A forced-position rule from an older version would override the script.
            remove_rule(RULE_GROUP);
        } else {
            eprintln!("[popover] placement script did not load; using the KWin rule fallback");
        }
        SCRIPT_OK.store(ok, Ordering::SeqCst);
    });
}

pub fn unload_placement_script() {
    let _ = qdbus_scripting(&["org.kde.kwin.Scripting.unloadScript", SCRIPT_PLUGIN]);
}

pub fn hide(app: &AppHandle) {
    if let Some(win) = app.get_webview_window(LABEL) {
        request_close(&win);
    }
}

/// Show and focus the main window, optionally navigating to a route.
pub fn open_main(app: &AppHandle, route: Option<String>) {
    hide(app);
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.show();
        let _ = win.unminimize();
        let _ = win.set_focus();
        if let Some(r) = route {
            let _ = win.emit("prism:navigate", serde_json::json!({ "route": r }));
        }
    }
}

// ── commands ────────────────────────────────────────────────────────────

#[tauri::command]
pub fn popover_hide(app: AppHandle) {
    hide(&app);
}

#[tauri::command]
pub fn open_main_window(app: AppHandle, route: Option<String>) {
    open_main(&app, route);
}

#[tauri::command]
pub fn quit_app(app: AppHandle) {
    unload_placement_script();
    app.exit(0);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The script must call the exact D-Bus method name zbus derives from
    /// `AppIface::popover_rect` (snake_case → PascalCase). KWin's callDBus
    /// reports nothing on an unknown method, so this is easy to get wrong.
    #[test]
    fn placement_script_calls_the_exported_method_name() {
        assert!(PLACEMENT_SCRIPT.contains("\"PopoverRect\""));
        assert!(!PLACEMENT_SCRIPT.contains("\"popoverRect\""));
    }

    #[test]
    fn placement_script_waits_for_ready() {
        assert!(PLACEMENT_SCRIPT.contains("\"PopoverReady\""));
        assert!(PLACEMENT_SCRIPT.contains("win.opacity = 0"));
    }

    #[test]
    fn placement_script_braces_balance() {
        let open = PLACEMENT_SCRIPT.matches('{').count();
        let close = PLACEMENT_SCRIPT.matches('}').count();
        assert_eq!(open, close);
    }

    #[test]
    fn desired_rect_formats_x_y_w_h() {
        *PENDING_POS.lock().unwrap() = (12, 34);
        assert_eq!(desired_rect(), format!("12,34,{},{}", WIDTH as i32, HEIGHT as i32));
    }
}
