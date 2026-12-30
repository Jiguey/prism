//! Controls: a catalogue of small, safe KDE settings flipped through the
//! official KConfig CLIs. Every write goes through `Journal::set_kconfig`, so
//! the first change per key records the user's original value and uninstall
//! restores it.
//!
//! Keys verified on KDE 6.7 (see per-setting notes): kwin.kcfg (`FocusPolicy`,
//! `Placement`, `AutoRaise`, `ClickRaise`, `TitlebarDoubleClickCommand`),
//! landingpage_kdeglobalssettings.kcfg (`SingleClick`, `AnimationDurationFactor`),
//! and the key names inside `kcm_keyboard.so` (`RepeatDelay`, `RepeatRate`,
//! `NumLock`). Enum value strings for the titlebar action come from libkwin.
//!
//! Dropped (not verifiable on this machine): `ActiveMouseScreen` (no such key in
//! kwin.kcfg or the KCM binaries), the `Shade` titlebar action (absent from
//! libkwin 6.7), tooltips, and every per-device mouse/touchpad option.

use crate::kde::{config, reload};
use crate::modules::journal::{Entry, Journal};
use crate::modules::{Category, Module, ModuleManifest, Permission, PopoverWidget, Requirement, Touch};
use serde::Serialize;
use serde_json::{json, Value};
use std::sync::Mutex;

pub static MANIFEST: ModuleManifest = ModuleManifest {
    id: "controls",
    name: "Controls",
    description: "Switches for mouse, keyboard and window features: focus, raise, titlebar actions, key repeat, single click, animation speed.",
    category: Category::Windows,
    version: "0.1.0",
    background: false,
    requires: &[Requirement::Binary("kwriteconfig6")],
    permissions: &[Permission::FilesWrite("~/.config/kwinrc, kdeglobals and kcminputrc (individual keys)")],
    touches: &[Touch::KConfig("kwinrc"), Touch::KConfig("kdeglobals"), Touch::KConfig("kcminputrc")],
    popover: Some(PopoverWidget { tab: Category::Windows, component: "controls" }),
    route: "controls",
};

#[derive(Default)]
pub struct Controls;

impl Module for Controls {
    fn manifest(&self) -> &'static ModuleManifest {
        &MANIFEST
    }

    fn popover_state(&self) -> Value {
        let items: Vec<Value> = PINNED
            .iter()
            .filter_map(|id| find(id))
            .map(|d| {
                let v = current_value(d, &LiveIo);
                let mut o = json!({ "id": d.id, "label": d.label, "kind": d.kind.name(), "value": v });
                if let Some(c) = d.kind.choices() {
                    o["choices"] = json!(c.iter().map(|(v, l, _)| json!({"value": v, "label": l})).collect::<Vec<_>>());
                }
                if let Kind::Range { min, max, step } = d.kind {
                    o["min"] = json!(min);
                    o["max"] = json!(max);
                    o["step"] = json!(step);
                }
                o
            })
            .collect();
        json!({ "items": items })
    }
}

const PINNED: &[&str] = &["focus-policy", "animation-speed", "single-click", "numlock"];

// ── Catalogue ───────────────────────────────────────────────────────────

#[derive(Clone, Copy, PartialEq)]
pub enum Reload {
    None,
    KWin,
}

#[derive(Clone, Copy)]
pub enum Kind {
    /// Stored as `true`/`false`.
    Bool,
    /// (ui value, label, stored string). Stored strings are what KDE writes.
    Choice(&'static [(&'static str, &'static str, &'static str)]),
    /// Stored as a decimal number.
    Range { min: f64, max: f64, step: f64 },
    Number { min: f64, max: f64, step: f64 },
}

impl Kind {
    fn name(&self) -> &'static str {
        match self {
            Kind::Bool => "bool",
            Kind::Choice(_) => "choice",
            Kind::Range { .. } => "range",
            Kind::Number { .. } => "number",
        }
    }
    fn choices(&self) -> Option<&'static [(&'static str, &'static str, &'static str)]> {
        if let Kind::Choice(c) = self { Some(c) } else { None }
    }
}

pub struct Def {
    pub id: &'static str,
    pub group: &'static str,
    pub label: &'static str,
    pub description: &'static str,
    pub file: &'static str,
    pub kgroup: &'static str,
    pub key: &'static str,
    pub kind: Kind,
    /// UI-side default, used when the key is absent. Always a valid UI value.
    pub default: Dv,
    pub reload: Reload,
    pub needs: Option<&'static str>,
}

/// Static default value.
#[derive(Clone, Copy)]
pub enum Dv {
    B(bool),
    S(&'static str),
    N(f64),
}

impl Dv {
    fn json(&self) -> Value {
        match self {
            Dv::B(b) => json!(b),
            Dv::S(s) => json!(s),
            Dv::N(n) => json!(n),
        }
    }
}

const FOCUS: &[(&str, &str, &str)] = &[
    ("click", "Click", "0"),
    ("follows", "Follows mouse", "1"),
    ("under", "Under mouse", "2"),
];
// Stored strings are KWin's own action names (libkwin 6.7).
const DBLCLICK: &[(&str, &str, &str)] = &[
    ("maximize", "Maximize", "Maximize"),
    ("maximize-v", "Maximize vertically", "Maximize (vertical only)"),
    ("maximize-h", "Maximize horizontally", "Maximize (horizontal only)"),
    ("minimize", "Minimize", "Minimize"),
    ("lower", "Send to back", "Lower"),
    ("all-desktops", "On all desktops", "OnAllDesktops"),
    ("close", "Close", "Close"),
    ("nothing", "Do nothing", "Nothing"),
];
// `<choice value=...>` strings from kwin.kcfg.
const PLACEMENT: &[(&str, &str, &str)] = &[
    ("Centered", "Centered", "Centered"),
    ("Smart", "Minimal overlap", "Smart"),
    ("Maximizing", "Maximized", "Maximizing"),
    ("UnderMouse", "Under mouse", "UnderMouse"),
    ("ZeroCornered", "Top-left corner", "ZeroCornered"),
    ("Random", "Random", "Random"),
];
// kcm_keyboard: NumLockOn, NumLockOff, NumLockUnchanged (in that order).
const NUMLOCK: &[(&str, &str, &str)] = &[("on", "On", "0"), ("off", "Off", "1"), ("keep", "Leave", "2")];

pub const CATALOGUE: &[Def] = &[
    Def {
        id: "focus-policy", group: "Windows", label: "Focus policy",
        description: "How a window becomes active: by clicking it, when the pointer enters it, or only while the pointer is over it.",
        file: "kwinrc", kgroup: "Windows", key: "FocusPolicy",
        kind: Kind::Choice(FOCUS), default: Dv::S("click"), reload: Reload::KWin, needs: None,
    },
    Def {
        id: "auto-raise", group: "Windows", label: "Raise on hover",
        description: "Raise a window after the pointer rests on it. Only has an effect with a focus policy other than click.",
        file: "kwinrc", kgroup: "Windows", key: "AutoRaise",
        kind: Kind::Bool, default: Dv::B(false), reload: Reload::KWin, needs: None,
    },
    Def {
        id: "click-raise", group: "Windows", label: "Raise on click",
        description: "Clicking inside an active window brings it to the front.",
        file: "kwinrc", kgroup: "Windows", key: "ClickRaise",
        kind: Kind::Bool, default: Dv::B(true), reload: Reload::KWin, needs: None,
    },
    Def {
        id: "titlebar-double-click", group: "Windows", label: "Titlebar double-click",
        description: "What double-clicking a window titlebar does.",
        file: "kwinrc", kgroup: "Windows", key: "TitlebarDoubleClickCommand",
        kind: Kind::Choice(DBLCLICK), default: Dv::S("maximize"), reload: Reload::KWin, needs: None,
    },
    Def {
        id: "window-placement", group: "Windows", label: "New window placement",
        description: "Where new windows appear on the screen.",
        file: "kwinrc", kgroup: "Windows", key: "Placement",
        kind: Kind::Choice(PLACEMENT), default: Dv::S("Centered"), reload: Reload::KWin, needs: None,
    },
    Def {
        id: "key-repeat-delay", group: "Keyboard", label: "Key repeat delay",
        description: "Milliseconds a key is held before it starts repeating.",
        file: "kcminputrc", kgroup: "Keyboard", key: "RepeatDelay",
        kind: Kind::Range { min: 150.0, max: 1000.0, step: 10.0 }, default: Dv::N(600.0), reload: Reload::None,
        needs: Some("KWin reads this on its own; some apps need a restart"),
    },
    Def {
        id: "key-repeat-rate", group: "Keyboard", label: "Key repeat rate",
        description: "Repeats per second while a key is held.",
        file: "kcminputrc", kgroup: "Keyboard", key: "RepeatRate",
        kind: Kind::Range { min: 2.0, max: 60.0, step: 1.0 }, default: Dv::N(25.0), reload: Reload::None,
        needs: Some("KWin reads this on its own; some apps need a restart"),
    },
    Def {
        id: "numlock", group: "Keyboard", label: "NumLock at startup",
        description: "Whether NumLock is switched on or off when you log in, or left as it is.",
        file: "kcminputrc", kgroup: "Keyboard", key: "NumLock",
        kind: Kind::Choice(NUMLOCK), default: Dv::S("keep"), reload: Reload::None,
        needs: Some("Applies at next login"),
    },
    Def {
        id: "single-click", group: "Desktop", label: "Single-click to open",
        description: "Open files and folders with a single click instead of a double click.",
        file: "kdeglobals", kgroup: "KDE", key: "SingleClick",
        kind: Kind::Bool, default: Dv::B(false), reload: Reload::None,
        needs: Some("Applies to newly opened apps"),
    },
    Def {
        id: "animation-speed", group: "Animations", label: "Animation duration",
        description: "Scales every animation: 0 is instant, 1 is the default, higher is slower.",
        file: "kdeglobals", kgroup: "KDE", key: "AnimationDurationFactor",
        kind: Kind::Range { min: 0.0, max: 2.0, step: 0.05 }, default: Dv::N(1.0), reload: Reload::None,
        needs: Some("Applies to newly opened apps and the desktop on next login"),
    },
];

pub fn find(id: &str) -> Option<&'static Def> {
    CATALOGUE.iter().find(|d| d.id == id)
}

// ── Value mapping ───────────────────────────────────────────────────────

fn fmt_num(n: f64) -> String {
    let s = format!("{:.4}", n);
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s.is_empty() || s == "-" { "0".into() } else { s.to_string() }
}

/// UI value -> stored string. Validates against the setting's kind.
pub fn to_stored(d: &Def, v: &Value) -> Result<String, String> {
    match d.kind {
        Kind::Bool => v.as_bool().map(|b| b.to_string()).ok_or_else(|| "expected true or false".to_string()),
        Kind::Choice(cs) => {
            let s = v.as_str().ok_or("expected a choice")?;
            cs.iter().find(|c| c.0 == s).map(|c| c.2.to_string()).ok_or_else(|| format!("unknown choice {s}"))
        }
        Kind::Range { min, max, .. } | Kind::Number { min, max, .. } => {
            let n = v.as_f64().ok_or("expected a number")?;
            if !n.is_finite() || n < min || n > max {
                return Err(format!("value must be between {min} and {max}"));
            }
            Ok(fmt_num(n))
        }
    }
}

/// Stored string -> UI value. `None` stored (key absent) or an unparsable
/// string yields the setting's default.
pub fn from_stored(d: &Def, stored: Option<&str>) -> Value {
    let Some(s) = stored.map(str::trim).filter(|s| !s.is_empty()) else { return d.default.json() };
    match d.kind {
        Kind::Bool => match s.to_ascii_lowercase().as_str() {
            "true" | "1" | "yes" | "on" => json!(true),
            "false" | "0" | "no" | "off" => json!(false),
            _ => d.default.json(),
        },
        Kind::Choice(cs) => {
            if let Some(c) = cs.iter().find(|c| c.2 == s) {
                return json!(c.0);
            }
            // KDE also accepts enum names for the focus policy.
            if d.id == "focus-policy" {
                let by_name = match s {
                    "ClickToFocus" => Some("click"),
                    "FocusFollowsMouse" => Some("follows"),
                    "FocusUnderMouse" | "FocusStrictlyUnderMouse" => Some("under"),
                    _ => None,
                };
                if let Some(v) = by_name { return json!(v); }
            }
            d.default.json()
        }
        Kind::Range { .. } | Kind::Number { .. } => s.parse::<f64>().map(|n| json!(n)).unwrap_or_else(|_| d.default.json()),
    }
}

fn values_equal(a: &Value, b: &Value) -> bool {
    match (a.as_f64(), b.as_f64()) {
        (Some(x), Some(y)) => (x - y).abs() < 1e-6,
        _ => a == b,
    }
}

// ── IO seams ────────────────────────────────────────────────────────────

/// Reads the live config. Tests substitute a fixture.
pub trait ReadIo {
    fn read(&self, file: &str, group: &str, key: &str) -> Option<String>;
}

/// Writes config. The real impl goes through the journal; tests record calls.
pub trait WriteIo {
    fn set(&mut self, file: &str, group: &str, key: &str, value: &str) -> Result<(), String>;
    fn delete(&mut self, file: &str, group: &str, key: &str) -> Result<(), String>;
    /// Journal entries, to find the recorded original of a key.
    fn entries(&self) -> Vec<Entry>;
}

struct LiveIo;
impl ReadIo for LiveIo {
    fn read(&self, file: &str, group: &str, key: &str) -> Option<String> {
        config::read(file, group, key)
    }
}

struct JournalIo(Journal);
impl WriteIo for JournalIo {
    fn set(&mut self, file: &str, group: &str, key: &str, value: &str) -> Result<(), String> {
        self.0.set_kconfig(file, group, key, value)
    }
    fn delete(&mut self, file: &str, group: &str, key: &str) -> Result<(), String> {
        if config::delete(file, group, key) { Ok(()) } else { Err(format!("failed to delete {file}/{group}/{key}")) }
    }
    fn entries(&self) -> Vec<Entry> {
        self.0.entries().to_vec()
    }
}

fn current_value(d: &Def, io: &dyn ReadIo) -> Value {
    from_stored(d, io.read(d.file, d.kgroup, d.key).as_deref())
}

// ── Pure planning ───────────────────────────────────────────────────────

/// The (file, group, key, value) tuple handed to `Journal::set_kconfig`.
pub fn plan_set(d: &Def, v: &Value) -> Result<(String, String, String, String), String> {
    let stored = to_stored(d, v)?;
    Ok((d.file.into(), d.kgroup.into(), d.key.into(), stored))
}

#[derive(Debug, PartialEq)]
pub enum ResetAction {
    /// Restore a recorded original value.
    Write(String),
    /// Original was unset: remove the key.
    Delete,
    /// Prism never touched this key: write the KDE default through the
    /// journal (so the pre-reset value is recorded).
    WriteDefault(String),
}

pub fn plan_reset(d: &Def, entries: &[Entry]) -> Result<ResetAction, String> {
    for e in entries {
        if let Entry::KConfigKey { file, group, key, previous } = e {
            if file == d.file && group == d.kgroup && key == d.key {
                return Ok(match previous {
                    Some(p) => ResetAction::Write(p.clone()),
                    None => ResetAction::Delete,
                });
            }
        }
    }
    Ok(ResetAction::WriteDefault(to_stored(d, &d.default.json())?))
}

pub fn apply_set(d: &Def, v: &Value, io: &mut dyn WriteIo) -> Result<(), String> {
    let (f, g, k, s) = plan_set(d, v)?;
    io.set(&f, &g, &k, &s)
}

pub fn apply_reset(d: &Def, io: &mut dyn WriteIo) -> Result<(), String> {
    match plan_reset(d, &io.entries())? {
        ResetAction::Write(p) => io.set_raw(d, &p),
        ResetAction::Delete => io.delete(d.file, d.kgroup, d.key),
        ResetAction::WriteDefault(s) => io.set(d.file, d.kgroup, d.key, &s),
    }
}

/// Restoring writes the recorded string verbatim; `Journal::set_kconfig`
/// already has an entry for the key so it will not re-record.
trait RawSet {
    fn set_raw(&mut self, d: &Def, s: &str) -> Result<(), String>;
}
impl<T: WriteIo + ?Sized> RawSet for T {
    fn set_raw(&mut self, d: &Def, s: &str) -> Result<(), String> {
        self.set(d.file, d.kgroup, d.key, s)
    }
}

fn after_write(d: &Def) {
    if d.reload == Reload::KWin {
        let _ = reload::trigger(reload::ReloadTarget::KWinReconfigure);
    }
}

// ── Commands ────────────────────────────────────────────────────────────

#[derive(Serialize)]
pub struct Choice {
    pub value: String,
    pub label: String,
}

#[derive(Serialize)]
pub struct Setting {
    pub id: String,
    pub group: String,
    pub label: String,
    pub description: String,
    pub kind: String,
    pub value: Value,
    pub default: Value,
    pub choices: Option<Vec<Choice>>,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub step: Option<f64>,
    pub changed: bool,
    pub needs: Option<String>,
}

pub fn list_with(io: &dyn ReadIo) -> Vec<Setting> {
    CATALOGUE
        .iter()
        .map(|d| {
            let value = current_value(d, io);
            let default = d.default.json();
            let (min, max, step) = match d.kind {
                Kind::Range { min, max, step } | Kind::Number { min, max, step } => (Some(min), Some(max), Some(step)),
                _ => (None, None, None),
            };
            Setting {
                id: d.id.into(),
                group: d.group.into(),
                label: d.label.into(),
                description: d.description.into(),
                kind: d.kind.name().into(),
                changed: !values_equal(&value, &default),
                value,
                default,
                choices: d.kind.choices().map(|c| c.iter().map(|x| Choice { value: x.0.into(), label: x.1.into() }).collect()),
                min,
                max,
                step,
                needs: d.needs.map(Into::into),
            }
        })
        .collect()
}

static LOCK: Mutex<()> = Mutex::new(());

#[tauri::command]
pub fn controls_list() -> Vec<Setting> {
    list_with(&LiveIo)
}

#[tauri::command]
pub fn controls_set(id: String, value: Value) -> Result<(), String> {
    let _g = LOCK.lock().unwrap();
    let d = find(&id).ok_or_else(|| format!("unknown setting {id}"))?;
    let mut io = JournalIo(Journal::open("controls")?);
    apply_set(d, &value, &mut io)?;
    after_write(d);
    Ok(())
}

#[tauri::command]
pub fn controls_reset(id: String) -> Result<(), String> {
    let _g = LOCK.lock().unwrap();
    let d = find(&id).ok_or_else(|| format!("unknown setting {id}"))?;
    let mut io = JournalIo(Journal::open("controls")?);
    apply_reset(d, &mut io)?;
    after_write(d);
    Ok(())
}

// ── Tests ───────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    struct Fixture(HashMap<String, String>);
    impl ReadIo for Fixture {
        fn read(&self, f: &str, g: &str, k: &str) -> Option<String> {
            self.0.get(&format!("{f}/{g}/{k}")).cloned()
        }
    }

    #[derive(Default)]
    struct Stub {
        sets: Vec<(String, String, String, String)>,
        dels: Vec<(String, String, String)>,
        ents: Vec<Entry>,
    }
    impl WriteIo for Stub {
        fn set(&mut self, f: &str, g: &str, k: &str, v: &str) -> Result<(), String> {
            self.sets.push((f.into(), g.into(), k.into(), v.into()));
            Ok(())
        }
        fn delete(&mut self, f: &str, g: &str, k: &str) -> Result<(), String> {
            self.dels.push((f.into(), g.into(), k.into()));
            Ok(())
        }
        fn entries(&self) -> Vec<Entry> {
            self.ents.clone()
        }
    }

    #[test]
    fn catalogue_sanity() {
        let mut ids: Vec<_> = CATALOGUE.iter().map(|d| d.id).collect();
        let n = ids.len();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), n);
        for d in CATALOGUE {
            // Default must be a valid UI value that maps to a stored string and back.
            let s = to_stored(d, &d.default.json()).unwrap_or_else(|e| panic!("{}: {e}", d.id));
            assert!(values_equal(&from_stored(d, Some(&s)), &d.default.json()), "{}", d.id);
            assert!(values_equal(&from_stored(d, None), &d.default.json()));
            assert!(!d.file.is_empty() && !d.kgroup.is_empty() && !d.key.is_empty());
        }
        for p in PINNED {
            assert!(find(p).is_some());
        }
    }

    #[test]
    fn mapping_round_trips() {
        for d in CATALOGUE {
            match d.kind {
                Kind::Bool => {
                    for b in [true, false] {
                        let s = to_stored(d, &json!(b)).unwrap();
                        assert_eq!(from_stored(d, Some(&s)), json!(b));
                    }
                    assert!(to_stored(d, &json!("x")).is_err());
                }
                Kind::Choice(cs) => {
                    for c in cs {
                        let s = to_stored(d, &json!(c.0)).unwrap();
                        assert_eq!(s, c.2);
                        assert_eq!(from_stored(d, Some(&s)), json!(c.0));
                    }
                    assert!(to_stored(d, &json!("nope")).is_err());
                    assert_eq!(from_stored(d, Some("garbage")), d.default.json());
                }
                Kind::Range { min, max, .. } | Kind::Number { min, max, .. } => {
                    for n in [min, max, (min + max) / 2.0] {
                        let s = to_stored(d, &json!(n)).unwrap();
                        assert!(values_equal(&from_stored(d, Some(&s)), &json!(n)), "{} {s}", d.id);
                    }
                    assert!(to_stored(d, &json!(max + 1.0)).is_err());
                }
            }
        }
        let f = find("focus-policy").unwrap();
        assert_eq!(from_stored(f, Some("FocusFollowsMouse")), json!("follows"));
        assert_eq!(to_stored(find("animation-speed").unwrap(), &json!(0.17677)).unwrap(), "0.1768");
        assert_eq!(to_stored(find("animation-speed").unwrap(), &json!(0)).unwrap(), "0");
    }

    #[test]
    fn list_defaults_and_changed() {
        let fx = Fixture(HashMap::from([
            ("kdeglobals/KDE/AnimationDurationFactor".to_string(), "0.17677669529663687".to_string()),
            ("kwinrc/Windows/FocusPolicy".to_string(), "1".to_string()),
        ]));
        let l = list_with(&fx);
        let a = l.iter().find(|s| s.id == "animation-speed").unwrap();
        assert!(a.changed);
        let f = l.iter().find(|s| s.id == "focus-policy").unwrap();
        assert_eq!((f.value.clone(), f.changed), (json!("follows"), true));
        let c = l.iter().find(|s| s.id == "click-raise").unwrap();
        assert_eq!((c.value.clone(), c.changed), (json!(true), false));
        assert_eq!(l.len(), CATALOGUE.len());
    }

    #[test]
    fn set_write_path() {
        let d = find("focus-policy").unwrap();
        assert_eq!(
            plan_set(d, &json!("under")).unwrap(),
            ("kwinrc".into(), "Windows".into(), "FocusPolicy".into(), "2".into())
        );
        let mut st = Stub::default();
        apply_set(find("auto-raise").unwrap(), &json!(true), &mut st).unwrap();
        assert_eq!(st.sets, vec![("kwinrc".into(), "Windows".into(), "AutoRaise".into(), "true".into())]);
        assert!(apply_set(d, &json!("bogus"), &mut st).is_err());
        assert_eq!(st.sets.len(), 1);
    }

    fn entry(file: &str, group: &str, key: &str, prev: Option<&str>) -> Entry {
        Entry::KConfigKey { file: file.into(), group: group.into(), key: key.into(), previous: prev.map(Into::into) }
    }

    #[test]
    fn reset_logic() {
        let d = find("focus-policy").unwrap();
        let ents = vec![
            entry("kwinrc", "Windows", "AutoRaise", Some("true")),
            entry("kwinrc", "Windows", "FocusPolicy", Some("1")),
        ];
        assert_eq!(plan_reset(d, &ents).unwrap(), ResetAction::Write("1".into()));
        let ents = vec![entry("kwinrc", "Windows", "FocusPolicy", None)];
        assert_eq!(plan_reset(d, &ents).unwrap(), ResetAction::Delete);
        assert_eq!(plan_reset(d, &[]).unwrap(), ResetAction::WriteDefault("0".into()));

        let mut st = Stub { ents, ..Default::default() };
        apply_reset(d, &mut st).unwrap();
        assert_eq!(st.dels, vec![("kwinrc".to_string(), "Windows".to_string(), "FocusPolicy".to_string())]);
        assert!(st.sets.is_empty());
        let mut st = Stub { ents: vec![entry("kwinrc", "Windows", "FocusPolicy", Some("2"))], ..Default::default() };
        apply_reset(d, &mut st).unwrap();
        assert_eq!(st.sets[0].3, "2");
    }

    /// Read-only: prints the current values on this machine.
    #[test]
    #[ignore]
    fn live_read_only() {
        for s in list_with(&LiveIo) {
            println!("{:<24} value={} default={} changed={}", s.id, s.value, s.default, s.changed);
        }
    }
}
