//! Global window opacity via a KWin window rule (spec §9.1).
//!
//! There is no single global "all windows" opacity key in KWin — the real
//! mechanism (the same one System Settings → Window Rules uses) is a rule
//! written to `kwinrulesrc`, matched against windows by class/type, with
//! `opacityactive`/`opacityinactive` value keys.
//!
//! **Status: experimental.** The write mechanism is confirmed to persist
//! correctly (writes and reads back via `kwriteconfig6`/`kreadconfig6`,
//! `KWin.reconfigure` accepts it without error), but the exact semantics of
//! `opacityactiverule`/`opacityinactiverule` (`2` is used here for what's
//! believed to be "Force", based on common community `kwinrulesrc`
//! examples — no `.kcfg` schema was available on the test system to confirm
//! the enum) have not been visually confirmed. See docs/kde.md. Treat the
//! resulting UI control as "try it and see", not a guaranteed-working
//! feature, until that's nailed down.

use crate::backups;
use crate::kde::config;
use serde::{Deserialize, Serialize};

const FILE: &str = "kwinrulesrc";
/// Stable rule group name so re-applying updates Prism's one rule in place
/// instead of accumulating duplicates on every change.
const GROUP: &str = "prism-window-opacity";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WindowOpacityState {
    pub active: u8,
    pub inactive: u8,
    /// Whether Prism's rule is currently registered in `[General] rules=`.
    /// `false` means both sliders are effectively 100 — no rule needed.
    pub enabled: bool,
}

fn read_general_rules() -> Vec<String> {
    config::read(FILE, "General", "rules")
        .unwrap_or_default()
        .split(',')
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

fn write_general_rules(rules: &[String]) -> bool {
    config::write(FILE, "General", "rules", &rules.join(","))
}

pub fn get_state() -> WindowOpacityState {
    let active = config::read(FILE, GROUP, "opacityactive")
        .and_then(|v| v.parse().ok())
        .unwrap_or(100);
    let inactive = config::read(FILE, GROUP, "opacityinactive")
        .and_then(|v| v.parse().ok())
        .unwrap_or(100);
    let enabled = read_general_rules().iter().any(|r| r == GROUP);

    WindowOpacityState {
        active,
        inactive,
        enabled,
    }
}

const RULE_KEYS: &[&str] = &[
    "Description",
    "wmclassmatch",
    "types",
    "opacityactive",
    "opacityactiverule",
    "opacityinactive",
    "opacityinactiverule",
];

/// Sets active/inactive opacity (0-100). Values of 100/100 disable and
/// remove the rule entirely, keeping kwinrulesrc clean when unused.
pub fn set(active: u8, inactive: u8) -> Result<(), String> {
    let active = active.min(100);
    let inactive = inactive.min(100);

    if active == 100 && inactive == 100 {
        return reset();
    }

    let snapshot_keys: Vec<(&str, &str, &str)> =
        RULE_KEYS.iter().map(|k| (FILE, GROUP, *k)).collect();
    backups::snapshot_config_keys(&snapshot_keys)
        .ok_or_else(|| "could not create backup, refusing to write".to_string())?;

    let writes: &[(&str, String)] = &[
        ("Description", "Prism global window opacity".to_string()),
        // wmclassmatch=0 ("Unimportant") — don't filter by window class,
        // apply to every window matching `types` instead.
        ("wmclassmatch", "0".to_string()),
        // types=1 — NET::Normal only, so this doesn't also catch panels/
        // docks (NET::Dock), which have their own unresolved gap.
        ("types", "1".to_string()),
        ("opacityactive", active.to_string()),
        ("opacityactiverule", "2".to_string()),
        ("opacityinactive", inactive.to_string()),
        ("opacityinactiverule", "2".to_string()),
    ];

    for (key, value) in writes {
        if !config::write(FILE, GROUP, key, value) {
            return Err(format!("kwriteconfig6 failed writing {key}"));
        }
    }

    let mut rules = read_general_rules();
    if !rules.iter().any(|r| r == GROUP) {
        rules.push(GROUP.to_string());
    }
    if !write_general_rules(&rules) {
        return Err("failed to register rule in [General] rules=".to_string());
    }

    Ok(())
}

/// Removes Prism's opacity rule entirely — used both by `set(100, 100)` and
/// as an explicit Reset action (spec §25).
pub fn reset() -> Result<(), String> {
    let snapshot_keys: Vec<(&str, &str, &str)> =
        RULE_KEYS.iter().map(|k| (FILE, GROUP, *k)).collect();
    backups::snapshot_config_keys(&snapshot_keys)
        .ok_or_else(|| "could not create backup, refusing to write".to_string())?;

    let rules: Vec<String> = read_general_rules().into_iter().filter(|r| r != GROUP).collect();
    if !write_general_rules(&rules) {
        return Err("failed to unregister rule from [General] rules=".to_string());
    }

    for key in RULE_KEYS {
        config::delete(FILE, GROUP, key);
    }

    Ok(())
}
