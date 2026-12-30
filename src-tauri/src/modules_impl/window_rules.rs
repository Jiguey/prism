//! Window rules: per-app KWin rules (always on top, opacity, size, ...)
//! written as ordinary entries in `kwinrulesrc`, so they also show up in
//! System Settings → Window Management → Window Rules.
//!
//! Prism only ever writes groups named `prism-rule-<id>`. Every other group
//! in the file is listed read-only. Key writes go through
//! `Journal::set_kconfig` (revert deletes/restores each key). `[General]
//! rules=` is edited directly (not journaled): restoring an old snapshot of
//! it on uninstall would clobber rules the user added meanwhile. Because of
//! that, call [`window_rules_remove_all`] before uninstalling the module; if
//! that is skipped, KWin simply ignores the dangling `rules=` entries.
//!
//! Key names verified against KWin 6.7's `kcm_kwinrules` / `libkwin`
//! binaries: `above`, `below`, `opacityactive`, `opacityinactive`,
//! `skiptaskbar`, `skippager`, `skipswitcher`, `fullscreen`, `noborder`,
//! `size`, `position`, `minimize`, `maximizehoriz`, `maximizevert`,
//! `desktops`, `wmclass`, `wmclasscomplete`, `types`. Match/rule enums
//! (`wmclassmatch`/`titlematch`: 0 unimportant, 1 exact, 2 substring,
//! 3 regex; `<key>rule`: 2 = force) follow KWin's documented values and the
//! rules already in use in this repo. `desktops` values (virtual desktop
//! UUIDs) could not be verified end to end, so the UI does not expose it.

use crate::kde::{config, reload};
use crate::modules::journal::Journal;
use crate::modules::{Category, Module, ModuleManifest, Permission, Requirement, Touch};
use serde::{Deserialize, Serialize};
use std::sync::Mutex;

pub static MANIFEST: ModuleManifest = ModuleManifest {
    id: "window-rules",
    name: "Window rules",
    description: "Per-app rules for KWin: always on top, opacity, initial size and position, skip taskbar, keep on a desktop — written as normal KDE window rules.",
    category: Category::Windows,
    version: "0.1.0",
    background: false,
    requires: &[Requirement::Binary("kwriteconfig6")],
    permissions: &[Permission::FilesWrite(
        "~/.config/kwinrulesrc (only rules whose group starts with prism-rule-)",
    )],
    touches: &[Touch::KConfig("kwinrulesrc")],
    popover: None,
    route: "window-rules",
};

#[derive(Default)]
pub struct WindowRules;

impl Module for WindowRules {
    fn manifest(&self) -> &'static ModuleManifest {
        &MANIFEST
    }
}

/// kwinrulesrc file name; tests never touch the real file.
fn rules_file() -> &'static str {
    "kwinrulesrc"
}

const PREFIX: &str = "prism-rule-";
static WRITE_LOCK: Mutex<()> = Mutex::new(());

// ── Model ───────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Props {
    pub above: Option<bool>,
    pub below: Option<bool>,
    pub opacity_active: Option<u8>,
    pub opacity_inactive: Option<u8>,
    pub skip_taskbar: Option<bool>,
    pub skip_pager: Option<bool>,
    pub skip_switcher: Option<bool>,
    pub fullscreen: Option<bool>,
    pub noborder: Option<bool>,
    pub size: Option<(u32, u32)>,
    pub position: Option<(i32, i32)>,
    pub desktops: Option<Vec<String>>,
    pub minimize: Option<bool>,
    pub maximize_h: Option<bool>,
    pub maximize_v: Option<bool>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rule {
    pub id: String,
    pub name: String,
    pub wmclass: String,
    pub match_title: Option<String>,
    pub enabled: bool,
    pub props: Props,
}

#[derive(Debug, Clone, Serialize)]
pub struct RuleView {
    pub rule: Option<Rule>,
    pub group: String,
    pub description: String,
    pub owned: bool,
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct WindowInfo {
    pub class: String,
    pub title: String,
}

// ── INI model (reading only) ────────────────────────────────────────────

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Ini {
    /// (group name, entries). Nested `[a][b]` groups keep the literal name `a][b`.
    pub groups: Vec<(String, Vec<(String, String)>)>,
}

impl Ini {
    pub fn parse(text: &str) -> Ini {
        let mut ini = Ini::default();
        let mut cur: Option<usize> = None;
        for raw in text.lines() {
            let line = raw.trim_end_matches('\r');
            let t = line.trim();
            if t.is_empty() || t.starts_with('#') || t.starts_with(';') {
                continue;
            }
            if t.starts_with('[') && t.ends_with(']') {
                let name = &t[1..t.len() - 1];
                // later duplicate headers merge into the first
                let idx = match ini.groups.iter().position(|(g, _)| g == name) {
                    Some(i) => i,
                    None => {
                        ini.groups.push((name.to_string(), Vec::new()));
                        ini.groups.len() - 1
                    }
                };
                cur = Some(idx);
                continue;
            }
            if let (Some(i), Some((k, v))) = (cur, line.split_once('=')) {
                ini.groups[i].1.push((k.trim().to_string(), v.to_string()));
            }
        }
        ini
    }

    pub fn serialize(&self) -> String {
        let mut out = String::new();
        for (i, (g, entries)) in self.groups.iter().enumerate() {
            if i > 0 {
                out.push('\n');
            }
            out.push_str(&format!("[{g}]\n"));
            for (k, v) in entries {
                out.push_str(&format!("{k}={v}\n"));
            }
        }
        out
    }

    pub fn get(&self, group: &str, key: &str) -> Option<&str> {
        self.groups
            .iter()
            .find(|(g, _)| g == group)?
            .1
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }

    pub fn group(&self, group: &str) -> Option<&Vec<(String, String)>> {
        self.groups.iter().find(|(g, _)| g == group).map(|(_, e)| e)
    }
}

// ── Pure helpers ────────────────────────────────────────────────────────

pub fn slug(name: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
            dash = false;
        } else if !out.is_empty() && !dash {
            out.push('-');
            dash = true;
        }
    }
    let out = out.trim_end_matches('-').to_string();
    if out.is_empty() { "rule".into() } else { out }
}

fn unique_id(base: &str, taken: &[String]) -> String {
    let mut id = slug(base);
    let mut n = 2;
    while taken.iter().any(|t| *t == id) {
        id = format!("{}-{n}", slug(base));
        n += 1;
    }
    id
}

/// Parse a `rules=` value into entries.
pub fn parse_rules_list(v: &str) -> Vec<String> {
    v.split(',').map(str::trim).filter(|s| !s.is_empty()).map(String::from).collect()
}

pub fn rules_list_add(list: &[String], group: &str) -> Vec<String> {
    let mut l = list.to_vec();
    if !l.iter().any(|g| g == group) {
        l.push(group.to_string());
    }
    l
}

pub fn rules_list_remove(list: &[String], group: &str) -> Vec<String> {
    list.iter().filter(|g| *g != group).cloned().collect()
}

fn b(v: bool) -> String {
    if v { "true" } else { "false" }.into()
}

/// All keys that a Prism rule may own; used to clear stale ones on save.
pub const OWNED_KEYS: &[&str] = &[
    "Description", "wmclass", "wmclassmatch", "wmclasscomplete", "types", "title", "titlematch",
    "above", "below", "opacityactive", "opacityinactive", "skiptaskbar", "skippager",
    "skipswitcher", "fullscreen", "noborder", "size", "position", "desktops", "minimize",
    "maximizehoriz", "maximizevert",
];

/// Rule → (key, value) pairs of its kwinrulesrc group.
pub fn rule_to_keys(r: &Rule) -> Vec<(String, String)> {
    let mut k: Vec<(String, String)> = vec![
        ("Description".into(), r.name.clone()),
        ("wmclass".into(), r.wmclass.clone()),
        ("wmclassmatch".into(), "2".into()),
        ("wmclasscomplete".into(), "false".into()),
        ("types".into(), "1".into()),
    ];
    if let Some(t) = r.match_title.as_deref().filter(|t| !t.is_empty()) {
        k.push(("title".into(), t.into()));
        k.push(("titlematch".into(), "2".into()));
    }
    let p = &r.props;
    let mut force = |key: &str, val: String| {
        k.push((key.into(), val));
        k.push((format!("{key}rule"), "2".into()));
    };
    if let Some(v) = p.above { force("above", b(v)); }
    if let Some(v) = p.below { force("below", b(v)); }
    if let Some(v) = p.opacity_active { force("opacityactive", v.min(100).to_string()); }
    if let Some(v) = p.opacity_inactive { force("opacityinactive", v.min(100).to_string()); }
    if let Some(v) = p.skip_taskbar { force("skiptaskbar", b(v)); }
    if let Some(v) = p.skip_pager { force("skippager", b(v)); }
    if let Some(v) = p.skip_switcher { force("skipswitcher", b(v)); }
    if let Some(v) = p.fullscreen { force("fullscreen", b(v)); }
    if let Some(v) = p.noborder { force("noborder", b(v)); }
    if let Some((w, h)) = p.size { force("size", format!("{w},{h}")); }
    if let Some((x, y)) = p.position { force("position", format!("{x},{y}")); }
    if let Some(d) = &p.desktops { force("desktops", d.join(",")); }
    if let Some(v) = p.minimize { force("minimize", b(v)); }
    if let Some(v) = p.maximize_h { force("maximizehoriz", b(v)); }
    if let Some(v) = p.maximize_v { force("maximizevert", b(v)); }
    k
}

fn pair<T: std::str::FromStr>(v: &str) -> Option<(T, T)> {
    let (a, b) = v.split_once(',')?;
    Some((a.trim().parse().ok()?, b.trim().parse().ok()?))
}

/// Inverse of [`rule_to_keys`] for an owned group. Only props whose
/// `<key>rule` is 2 (Force) are considered set.
pub fn rule_from_group(id: &str, entries: &[(String, String)], enabled: bool) -> Rule {
    let get = |k: &str| entries.iter().find(|(x, _)| x == k).map(|(_, v)| v.as_str());
    let forced = |k: &str| get(&format!("{k}rule")) == Some("2");
    let boolp = |k: &str| if forced(k) { get(k).map(|v| v == "true") } else { None };
    let props = Props {
        above: boolp("above"),
        below: boolp("below"),
        opacity_active: if forced("opacityactive") { get("opacityactive").and_then(|v| v.parse().ok()) } else { None },
        opacity_inactive: if forced("opacityinactive") { get("opacityinactive").and_then(|v| v.parse().ok()) } else { None },
        skip_taskbar: boolp("skiptaskbar"),
        skip_pager: boolp("skippager"),
        skip_switcher: boolp("skipswitcher"),
        fullscreen: boolp("fullscreen"),
        noborder: boolp("noborder"),
        size: if forced("size") { get("size").and_then(pair) } else { None },
        position: if forced("position") { get("position").and_then(pair) } else { None },
        desktops: if forced("desktops") {
            get("desktops").map(|v| v.split(',').filter(|s| !s.is_empty()).map(String::from).collect())
        } else { None },
        minimize: boolp("minimize"),
        maximize_h: boolp("maximizehoriz"),
        maximize_v: boolp("maximizevert"),
    };
    Rule {
        id: id.to_string(),
        name: get("Description").unwrap_or(id).to_string(),
        wmclass: get("wmclass").unwrap_or("").to_string(),
        match_title: get("title").filter(|t| !t.is_empty()).map(String::from),
        enabled,
        props,
    }
}

/// Build the list view from a parsed file.
pub fn views_from_ini(ini: &Ini) -> Vec<RuleView> {
    let registered = parse_rules_list(ini.get("General", "rules").unwrap_or(""));
    let mut out = Vec::new();
    for (g, entries) in &ini.groups {
        if g == "General" {
            continue;
        }
        let description = entries.iter().find(|(k, _)| k == "Description").map(|(_, v)| v.clone()).unwrap_or_else(|| g.clone());
        // Legacy files list rules by numeric group instead of `rules=`; count
        // a group as enabled if it is registered, or if no list exists at all.
        let enabled = registered.contains(g) || (ini.get("General", "rules").is_none() && !g.starts_with(PREFIX));
        if let Some(id) = g.strip_prefix(PREFIX) {
            out.push(RuleView {
                rule: Some(rule_from_group(id, entries, enabled)),
                group: g.clone(),
                description,
                owned: true,
                enabled,
            });
        } else {
            out.push(RuleView { rule: None, group: g.clone(), description, owned: false, enabled });
        }
    }
    out
}

// ── Disk access ─────────────────────────────────────────────────────────

fn read_ini() -> Ini {
    let path = dirs::config_dir().map(|d| d.join(rules_file()));
    path.and_then(|p| std::fs::read_to_string(p).ok()).map(|t| Ini::parse(&t)).unwrap_or_default()
}

fn read_registered() -> Vec<String> {
    parse_rules_list(&config::read(rules_file(), "General", "rules").unwrap_or_default())
}

fn write_registered(list: &[String]) -> Result<(), String> {
    if config::write(rules_file(), "General", "rules", &list.join(",")) { Ok(()) } else { Err("failed to update [General] rules=".into()) }
}

fn apply_save(rule: &Rule, existing_keys: &[String]) -> Result<(), String> {
    let group = format!("{PREFIX}{}", rule.id);
    let keys = rule_to_keys(rule);
    let mut j = Journal::open(MANIFEST.id)?;
    // Drop stale keys (props that were switched off).
    for stale in existing_keys {
        let wanted = keys.iter().any(|(k, _)| k == stale);
        if !wanted && (OWNED_KEYS.contains(&stale.as_str()) || stale.ends_with("rule")) {
            config::delete(rules_file(), &group, stale);
        }
    }
    for (k, v) in &keys {
        j.set_kconfig(rules_file(), &group, k, v)?;
    }
    let reg = read_registered();
    let reg = if rule.enabled { rules_list_add(&reg, &group) } else { rules_list_remove(&reg, &group) };
    write_registered(&reg)?;
    reload::trigger(reload::ReloadTarget::KWinReconfigure);
    Ok(())
}

fn delete_group(ini: &Ini, group: &str) {
    if let Some(entries) = ini.group(group) {
        for (k, _) in entries {
            config::delete(rules_file(), group, k);
        }
    }
}

// ── Commands ────────────────────────────────────────────────────────────

#[tauri::command]
pub fn window_rules_list() -> Vec<RuleView> {
    views_from_ini(&read_ini())
}

#[tauri::command]
pub fn window_rules_save(rule: Rule) -> Result<(), String> {
    let _g = WRITE_LOCK.lock().unwrap();
    let mut rule = rule;
    rule.name = rule.name.trim().to_string();
    rule.wmclass = rule.wmclass.trim().to_string();
    if rule.name.is_empty() {
        return Err("Give the rule a name.".into());
    }
    if rule.wmclass.is_empty() {
        return Err("Choose the application (window class) the rule applies to.".into());
    }
    let ini = read_ini();
    if rule.id.is_empty() {
        let taken: Vec<String> = ini.groups.iter().filter_map(|(g, _)| g.strip_prefix(PREFIX).map(String::from)).collect();
        rule.id = unique_id(&rule.name, &taken);
    } else if slug(&rule.id) != rule.id {
        return Err("Invalid rule id.".into());
    }
    let group = format!("{PREFIX}{}", rule.id);
    let existing: Vec<String> = ini.group(&group).map(|e| e.iter().map(|(k, _)| k.clone()).collect()).unwrap_or_default();
    apply_save(&rule, &existing)
}

#[tauri::command]
pub fn window_rules_delete(id: String) -> Result<(), String> {
    let _g = WRITE_LOCK.lock().unwrap();
    if slug(&id) != id {
        return Err("Invalid rule id.".into());
    }
    let group = format!("{PREFIX}{id}");
    let ini = read_ini();
    write_registered(&rules_list_remove(&read_registered(), &group))?;
    delete_group(&ini, &group);
    reload::trigger(reload::ReloadTarget::KWinReconfigure);
    Ok(())
}

#[tauri::command]
pub fn window_rules_set_enabled(id: String, enabled: bool) -> Result<(), String> {
    let _g = WRITE_LOCK.lock().unwrap();
    let group = format!("{PREFIX}{id}");
    if read_ini().group(&group).is_none() {
        return Err("No such rule.".into());
    }
    let reg = read_registered();
    let reg = if enabled { rules_list_add(&reg, &group) } else { rules_list_remove(&reg, &group) };
    write_registered(&reg)?;
    reload::trigger(reload::ReloadTarget::KWinReconfigure);
    Ok(())
}

/// Remove every Prism-owned rule. Call before uninstalling the module.
#[tauri::command]
pub fn window_rules_remove_all() -> Result<(), String> {
    let _g = WRITE_LOCK.lock().unwrap();
    let ini = read_ini();
    let reg: Vec<String> = read_registered().into_iter().filter(|g| !g.starts_with(PREFIX)).collect();
    write_registered(&reg)?;
    for (g, _) in &ini.groups {
        if g.starts_with(PREFIX) {
            delete_group(&ini, g);
        }
    }
    reload::trigger(reload::ReloadTarget::KWinReconfigure);
    Ok(())
}

/// Running windows via KWin's krunner `WindowsRunner`. It exposes only the
/// title and the app icon name, so `class` is the icon name — usually the
/// same as the app id / window class (a guess; the UI also takes free text).
#[tauri::command]
pub fn window_rules_windows() -> Vec<WindowInfo> {
    let out = std::process::Command::new("qdbus6")
        .args(["--literal", "org.kde.KWin", "/WindowsRunner", "org.kde.krunner1.Match", ""])
        .output();
    let Ok(out) = out else { return Vec::new() };
    if !out.status.success() {
        return Vec::new();
    }
    parse_runner(&String::from_utf8_lossy(&out.stdout))
}

pub fn parse_runner(s: &str) -> Vec<WindowInfo> {
    let mut v: Vec<WindowInfo> = Vec::new();
    for chunk in s.split("(sssida{sv}) ").skip(1) {
        if !chunk.contains("Activate running window") {
            continue;
        }
        let mut strs = Vec::new();
        let mut rest = chunk;
        while strs.len() < 3 {
            let Some(a) = rest.find('"') else { break };
            let after = &rest[a + 1..];
            let Some(e) = after.find("\", ").or_else(|| after.find('"')) else { break };
            strs.push(after[..e].to_string());
            rest = &after[e + 1..];
        }
        if strs.len() == 3 && !strs[2].is_empty() && !v.iter().any(|w| w.class == strs[2] && w.title == strs[1]) {
            v.push(WindowInfo { class: strs[2].clone(), title: strs[1].clone() });
        }
    }
    v
}

// ── Tests ───────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE: &str = "[608b86fb-2446-40d4-9fbc-fedaac8000ef]\nDescription=Window settings for org.kde.konsole\ntitle=~ : zsh — Konsole\ntypes=1\nwmclass=konsole org.kde.konsole\nwmclasscomplete=true\nwmclassmatch=1\n\n[General]\ncount=1\nrules=prism-popover,prism-rule-term\n\n[prism-popover]\nDescription=Prism placement: Prism Popover\nabove=true\naboverule=2\nposition=2023,50\npositionrule=2\n\n[prism-rule-term]\nDescription=Terminal\nwmclass=konsole\nwmclassmatch=2\nopacityactive=80\nopacityactiverule=2\nabove=true\naboverule=2\nsize=800,600\nsizerule=2\n\n[Odd][Nested]\nfoo[$e]=bar=baz\n";

    #[test]
    fn ini_round_trip() {
        let ini = Ini::parse(FIXTURE);
        assert_eq!(ini.groups.len(), 5);
        assert_eq!(ini.get("Odd][Nested", "foo[$e]"), Some("bar=baz"));
        let again = Ini::parse(&ini.serialize());
        assert_eq!(ini, again);
        assert_eq!(ini.serialize().trim_end(), FIXTURE.trim_end());
    }

    #[test]
    fn views_split_owned() {
        let v = views_from_ini(&Ini::parse(FIXTURE));
        assert_eq!(v.len(), 4);
        let k = v.iter().find(|x| x.group.starts_with("608b")).unwrap();
        assert!(!k.owned && !k.enabled && k.rule.is_none());
        let pop = v.iter().find(|x| x.group == "prism-popover").unwrap();
        assert!(!pop.owned && pop.enabled);
        let t = v.iter().find(|x| x.owned).unwrap();
        let r = t.rule.as_ref().unwrap();
        assert_eq!(r.id, "term");
        assert_eq!(r.props.opacity_active, Some(80));
        assert_eq!(r.props.above, Some(true));
        assert_eq!(r.props.size, Some((800, 600)));
        assert!(t.enabled);
    }

    #[test]
    fn rule_keys_round_trip() {
        let r = Rule {
            id: "x".into(),
            name: "X".into(),
            wmclass: "firefox".into(),
            match_title: Some("Picture".into()),
            enabled: true,
            props: Props {
                above: Some(true),
                skip_taskbar: Some(false),
                opacity_inactive: Some(60),
                position: Some((-10, 20)),
                size: Some((640, 480)),
                maximize_h: Some(true),
                ..Default::default()
            },
        };
        let keys = rule_to_keys(&r);
        let get = |k: &str| keys.iter().find(|(x, _)| x == k).map(|(_, v)| v.as_str());
        assert_eq!(get("wmclassmatch"), Some("2"));
        assert_eq!(get("wmclasscomplete"), Some("false"));
        assert_eq!(get("types"), Some("1"));
        assert_eq!(get("aboverule"), Some("2"));
        assert_eq!(get("position"), Some("-10,20"));
        assert_eq!(get("maximizehorizrule"), Some("2"));
        assert_eq!(get("titlematch"), Some("2"));
        assert_eq!(get("below"), None);
        assert_eq!(rule_from_group("x", &keys, true), r);
    }

    #[test]
    fn ini_to_rule_via_temp_file() {
        let r = Rule { id: "t".into(), name: "T".into(), wmclass: "c".into(), enabled: true, props: Props { fullscreen: Some(true), ..Default::default() }, ..Default::default() };
        let ini = Ini { groups: vec![("prism-rule-t".into(), rule_to_keys(&r))] };
        let dir = std::env::temp_dir().join(format!("prism-wr-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("kwinrulesrc");
        std::fs::write(&p, ini.serialize()).unwrap();
        let back = Ini::parse(&std::fs::read_to_string(&p).unwrap());
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(back, ini);
    }

    #[test]
    fn rules_list_merge_remove() {
        let l = parse_rules_list("a, b ,,c");
        assert_eq!(l, ["a", "b", "c"]);
        assert_eq!(rules_list_add(&l, "b"), l);
        assert_eq!(rules_list_add(&l, "d"), ["a", "b", "c", "d"]);
        assert_eq!(rules_list_remove(&l, "b"), ["a", "c"]);
        assert!(parse_rules_list("").is_empty());
    }

    #[test]
    fn slugging() {
        assert_eq!(slug("Firefox PiP!"), "firefox-pip");
        assert_eq!(slug("  --  "), "rule");
        assert_eq!(slug("Ünï X"), "n-x");
        assert_eq!(unique_id("A b", &["a-b".into()]), "a-b-2");
    }

    #[test]
    fn runner_parse() {
        let s = "[Argument: a(sssida{sv}) {[Argument: (sssida{sv}) \"0_{x}\", \"Virtual Machine Manager\", \"virt-manager\", 100, 0.8, [Argument: a{sv} {\"subtext\" = [Variant(QString): \"Activate running window on Desktop 1\"]}]], [Argument: (sssida{sv}) \"8_y\", \"Research\", \"user-desktop\", 100, 0.8, [Argument: a{sv} {\"subtext\" = [Variant(QString): \"Switch to desktop Research\"]}]]}]";
        let w = parse_runner(s);
        assert_eq!(w.len(), 1);
        assert_eq!(w[0].class, "virt-manager");
        assert_eq!(w[0].title, "Virtual Machine Manager");
    }
}
