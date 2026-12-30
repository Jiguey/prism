//! Shared system helpers used by several modules: package manager access,
//! privileged execution, D-Bus probes, notifications. Modules call these
//! rather than shelling out themselves so the permissions page stays truthful.

pub mod dbus;
pub mod notify;
pub mod pkg;

use std::process::Command;

/// Run a command, returning stdout on success or a readable error.
pub fn run(cmd: &str, args: &[&str]) -> Result<String, String> {
    let out = Command::new(cmd)
        .args(args)
        .output()
        .map_err(|e| format!("{cmd}: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        let err = String::from_utf8_lossy(&out.stderr);
        Err(format!("{cmd} {}: {}", args.join(" "), err.trim()))
    }
}

/// Run a command as root through polkit (`pkexec`). The user sees the
/// standard Plasma authentication dialog. Callers must declare
/// `Permission::Privileged` in their manifest.
pub fn run_privileged(cmd: &str, args: &[&str]) -> Result<String, String> {
    let mut all = vec![cmd];
    all.extend_from_slice(args);
    run("pkexec", &all)
}
