//! Thin wrappers over the official KDE config CLIs (spec §26).
//! Direct file editing is the fallback, not implemented here yet.

use std::process::Command;

pub fn read(file: &str, group: &str, key: &str) -> Option<String> {
    let output = Command::new("kreadconfig6")
        .args(["--file", file, "--group", group, "--key", key])
        .output()
        .ok()?;

    if !output.status.success() {
        return None;
    }

    let value = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if value.is_empty() {
        None
    } else {
        Some(value)
    }
}

pub fn write(file: &str, group: &str, key: &str, value: &str) -> bool {
    Command::new("kwriteconfig6")
        // `--` so a value like "-1" isn't read as an option.
        .args(["--file", file, "--group", group, "--key", key, "--", value])
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

/// Removes a key entirely, restoring KDE's built-in default rather than
/// writing a specific value back — used by restore when the pre-change
/// snapshot recorded "key was unset".
pub fn delete(file: &str, group: &str, key: &str) -> bool {
    Command::new("kwriteconfig6")
        .args(["--file", file, "--group", group, "--key", key, "--delete"])
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

/// One `--group` flag per element for a nested section, e.g. `["PlasmaViews",
/// "Panel 51"]` for `[PlasmaViews][Panel 51]`. A single `--group` argument
/// with an embedded `][` does **not** work — confirmed live, it creates a
/// literal, wrong, single-level section named `PlasmaViews\x5d\x5bPanel 51`
/// instead of descending into the nested one.
fn nested_group_args<'a>(groups: &'a [&'a str]) -> Vec<&'a str> {
    let mut args = Vec::with_capacity(groups.len() * 2);
    for g in groups {
        args.push("--group");
        args.push(g);
    }
    args
}

pub fn read_nested(file: &str, groups: &[&str], key: &str) -> Option<String> {
    let mut args = vec!["--file", file];
    args.extend(nested_group_args(groups));
    args.extend(["--key", key]);
    let output = Command::new("kreadconfig6").args(args).output().ok()?;
    if !output.status.success() {
        return None;
    }
    let value = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if value.is_empty() {
        None
    } else {
        Some(value)
    }
}

pub fn write_nested(file: &str, groups: &[&str], key: &str, value: &str) -> bool {
    let mut args = vec!["--file", file];
    args.extend(nested_group_args(groups));
    args.extend(["--key", key, value]);
    Command::new("kwriteconfig6")
        .args(args)
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

pub fn delete_nested(file: &str, groups: &[&str], key: &str) -> bool {
    let mut args = vec!["--file", file];
    args.extend(nested_group_args(groups));
    args.extend(["--key", key, "--delete"]);
    Command::new("kwriteconfig6")
        .args(args)
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

#[cfg(test)]
mod negative_value_tests {
    use super::*;

    /// A value starting with "-" (the decoration's "follow KWin" border = -1)
    /// must be stored, not rejected as an unknown option.
    #[test]
    fn negative_numbers_can_be_written() {
        if std::process::Command::new("kwriteconfig6").arg("--help").output().is_err() {
            return; // not a KDE machine
        }
        let file = format!("prism-test-negative-{}rc", std::process::id());
        assert!(write(&file, "G", "K", "-1"));
        assert_eq!(read(&file, "G", "K").as_deref(), Some("-1"));
        if let Some(d) = dirs::config_dir() {
            let _ = std::fs::remove_file(d.join(&file));
        }
    }
}
