//! Setup checks: a read-only list of "is this prerequisite in place?" probes
//! that features can depend on, plus the few fixes Prism can apply itself.
//!
//! The one rule that shapes everything here: **a failed check never blocks
//! anything but the feature that needs it.** Checks only report. A feature
//! lists the checks it needs (`FEATURES`); when one is not `Ok` that feature
//! is marked limited and says why, and every other part of Prism keeps
//! working. Nothing in this module refuses to start or hides a page.
//!
//! A check is one of four states:
//!
//! * `Ok` — verified in place;
//! * `NeedsAction` — verified missing or wrong, usually with a `Fix`;
//! * `Unknown` — cannot be verified without admin rights (the firewall's
//!   rules are root-only), so Prism says so instead of guessing;
//! * `Unavailable` — not evaluated because a check it depends on is not `Ok`,
//!   or because the situation is not supported.
//!
//! Fixes that need root go through polkit (`pkexec`), run only when the user
//! clicks the button after reading what will happen, and can all be undone by
//! hand with the command shown beside them.
//!
//! Each probe is split into a command that gathers facts and a pure function
//! that interprets them, so the interpretation is covered by unit tests
//! without a Tailscale, a firewall or a root prompt.

use crate::system::run;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs;
use std::path::PathBuf;

// ── Types ───────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Ok,
    NeedsAction,
    Unknown,
    Unavailable,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Fix {
    pub label: String,
    /// Plain-language account of what will change, shown before it runs.
    pub explain: String,
    /// The exact command, shown and copyable. Doubles as the manual route.
    pub command: String,
    pub needs_admin: bool,
    /// Prism can run it itself (a Fix button). Otherwise it is guidance only.
    pub automatic: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    pub state: State,
    pub detail: String,
    pub fix: Option<Fix>,
}

impl Outcome {
    fn ok(detail: impl Into<String>) -> Self {
        Self { state: State::Ok, detail: detail.into(), fix: None }
    }
    fn needs(detail: impl Into<String>, fix: Option<Fix>) -> Self {
        Self { state: State::NeedsAction, detail: detail.into(), fix }
    }
    fn unknown(detail: impl Into<String>, fix: Option<Fix>) -> Self {
        Self { state: State::Unknown, detail: detail.into(), fix }
    }
    fn unavailable(detail: impl Into<String>) -> Self {
        Self { state: State::Unavailable, detail: detail.into(), fix: None }
    }
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct CheckResult {
    pub id: String,
    pub title: String,
    pub state: State,
    pub detail: String,
    pub fix: Option<Fix>,
    pub depends_on: Vec<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct FeatureStatus {
    pub id: String,
    pub name: String,
    pub ready: bool,
    /// Every check the feature depends on, so the UI never needs its own copy
    /// of the catalogue.
    pub needs: Vec<String>,
    /// Ids of the checks that are not `Ok`.
    pub blocked_by: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Report {
    pub checks: Vec<CheckResult>,
    pub features: Vec<FeatureStatus>,
    pub guide_dismissed: bool,
    /// Checks that need the user: `NeedsAction` or `Unknown`. `Unavailable`
    /// ones are held back by another check and are not counted twice.
    pub needs_attention: usize,
}

/// What a probe may know about the user and what Prism has already done.
pub struct Ctx {
    pub user: String,
    /// Fix ids Prism applied, or the user said they did by hand.
    pub applied: Vec<String>,
}

struct Def {
    id: &'static str,
    title: &'static str,
    /// Checks that must be `Ok` first. They must appear earlier in `DEFS`.
    depends_on: &'static [&'static str],
    run: fn(&Ctx) -> Outcome,
}

struct FeatureDef {
    id: &'static str,
    name: &'static str,
    needs: &'static [&'static str],
}

// ── The catalogue ───────────────────────────────────────────────────────

const DEFS: &[Def] = &[
    Def { id: "tailscale-installed", title: "Tailscale is installed", depends_on: &[], run: check_installed },
    Def { id: "tailscale-running", title: "Tailscale is connected", depends_on: &["tailscale-installed"], run: check_running },
    Def {
        id: "tailscale-operator",
        title: "Your user may control Tailscale",
        depends_on: &["tailscale-running"],
        run: check_operator,
    },
    Def {
        id: "firewall-445",
        title: "The firewall allows SMB on Tailscale",
        depends_on: &["tailscale-running"],
        run: check_firewall,
    },
    Def { id: "port-445", title: "Port 445 is free for Prism", depends_on: &["tailscale-running"], run: check_port },
    Def { id: "smbhost-installed", title: "The SMB host is installed", depends_on: &[], run: check_smbhost },
];

const FEATURES: &[FeatureDef] = &[FeatureDef {
    id: "disk-sharing",
    name: "Disk sharing",
    needs: &[
        "tailscale-installed",
        "tailscale-running",
        "tailscale-operator",
        "firewall-445",
        "port-445",
        "smbhost-installed",
    ],
}];

// ── Evaluation ──────────────────────────────────────────────────────────

fn evaluate(defs: &[Def], ctx: &Ctx) -> Vec<CheckResult> {
    let mut results: Vec<CheckResult> = Vec::with_capacity(defs.len());
    for d in defs {
        let blocking: Vec<&str> = d
            .depends_on
            .iter()
            .filter(|dep| results.iter().find(|r| r.id == **dep).map(|r| r.state != State::Ok).unwrap_or(true))
            .copied()
            .collect();
        let outcome = if blocking.is_empty() {
            (d.run)(ctx)
        } else {
            let names: Vec<String> = blocking
                .iter()
                .map(|id| defs.iter().find(|x| x.id == *id).map(|x| x.title.to_string()).unwrap_or_else(|| (*id).to_string()))
                .collect();
            Outcome::unavailable(format!("Waiting on: {}", names.join(", ")))
        };
        results.push(CheckResult {
            id: d.id.to_string(),
            title: d.title.to_string(),
            state: outcome.state,
            detail: outcome.detail,
            fix: outcome.fix,
            depends_on: d.depends_on.iter().map(|s| (*s).to_string()).collect(),
        });
    }
    results
}

fn feature_statuses(features: &[FeatureDef], results: &[CheckResult]) -> Vec<FeatureStatus> {
    features
        .iter()
        .map(|f| {
            let blocked_by: Vec<String> = f
                .needs
                .iter()
                .filter(|id| results.iter().find(|r| r.id == **id).map(|r| r.state != State::Ok).unwrap_or(true))
                .map(|id| (*id).to_string())
                .collect();
            FeatureStatus {
                id: f.id.to_string(),
                name: f.name.to_string(),
                ready: blocked_by.is_empty(),
                needs: f.needs.iter().map(|s| (*s).to_string()).collect(),
                blocked_by,
            }
        })
        .collect()
}

fn needs_attention(results: &[CheckResult]) -> usize {
    results.iter().filter(|r| matches!(r.state, State::NeedsAction | State::Unknown)).count()
}

// ── Saved state: dismissed guide, fixes applied ─────────────────────────

#[derive(Debug, Default, Serialize, Deserialize)]
struct Saved {
    #[serde(default)]
    dismissed_guide: bool,
    #[serde(default)]
    applied: Vec<String>,
}

fn state_path() -> Option<PathBuf> {
    Some(dirs::config_dir()?.join("prism").join("setup.json"))
}

fn load() -> Saved {
    state_path().and_then(|p| fs::read_to_string(p).ok()).and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

fn save(s: &Saved) -> Result<(), String> {
    let path = state_path().ok_or("no config directory")?;
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, serde_json::to_string_pretty(s).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    fs::rename(&tmp, &path).map_err(|e| e.to_string())
}

// ── Probes ──────────────────────────────────────────────────────────────

fn check_installed(_: &Ctx) -> Outcome {
    if !crate::modules::which("tailscale") {
        return Outcome::needs(
            "Tailscale isn't installed. Disk sharing publishes shares on your Tailscale address.",
            Some(Fix {
                label: "Install Tailscale".into(),
                explain: "Installs the Tailscale package from your distribution, then you sign in once.".into(),
                command: "sudo pacman -S tailscale && sudo systemctl enable --now tailscaled".into(),
                needs_admin: true,
                automatic: false,
            }),
        );
    }
    let version = run("tailscale", &["version"])
        .ok()
        .and_then(|o| o.lines().next().map(|l| l.trim().to_string()))
        .filter(|l| !l.is_empty());
    Outcome::ok(match version {
        Some(v) => format!("Tailscale {v}"),
        None => "Tailscale is installed".to_string(),
    })
}

#[derive(Debug, PartialEq, Eq)]
struct TailStatus {
    backend_state: String,
    /// This device carries Tailscale tags, which the SMB host does not support.
    tagged: bool,
    ips: Vec<String>,
}

fn parse_tail_status(json: &str) -> Result<TailStatus, String> {
    let v: Value = serde_json::from_str(json).map_err(|e| format!("tailscale status: {e}"))?;
    let backend_state = v.get("BackendState").and_then(Value::as_str).unwrap_or("").to_string();
    let me = v.get("Self");
    let tagged = me.and_then(|s| s.get("Tags")).and_then(Value::as_array).map(|a| !a.is_empty()).unwrap_or(false);
    let ips = me
        .and_then(|s| s.get("TailscaleIPs"))
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect())
        .unwrap_or_default();
    Ok(TailStatus { backend_state, tagged, ips })
}

fn interpret_running(status: &TailStatus) -> Outcome {
    let up = |label: &str, explain: &str, cmd: &str, admin: bool| {
        Some(Fix { label: label.into(), explain: explain.into(), command: cmd.into(), needs_admin: admin, automatic: false })
    };
    match status.backend_state.as_str() {
        "Running" if status.tagged => Outcome::unavailable(
            "This device is tagged in Tailscale. Disk sharing admits people by their user, so tagged devices aren't supported yet.",
        ),
        "Running" if status.ips.is_empty() => Outcome::needs("Tailscale is running but has no address yet. Wait a moment and re-check.", None),
        "Running" => Outcome::ok(format!("Connected, address {}", status.ips[0])),
        "NeedsLogin" | "NeedsMachineAuth" => Outcome::needs(
            "Tailscale is installed but this device isn't signed in.",
            up("Sign in to Tailscale", "Opens Tailscale's sign-in; Prism never sees your login.", "sudo tailscale up", true),
        ),
        "Stopped" => Outcome::needs(
            "Tailscale is turned off.",
            up("Turn Tailscale on", "Reconnects this device to your tailnet.", "tailscale up", false),
        ),
        "" => Outcome::needs(
            "Tailscale isn't answering. Its background service may not be running.",
            up("Start the Tailscale service", "Starts tailscaled now and at every boot.", "sudo systemctl enable --now tailscaled", true),
        ),
        other => Outcome::needs(format!("Tailscale is {other}. Wait a moment and re-check."), None),
    }
}

fn check_running(_: &Ctx) -> Outcome {
    match run("tailscale", &["status", "--json", "--peers=false"]) {
        Ok(out) => match parse_tail_status(&out) {
            Ok(s) => interpret_running(&s),
            Err(e) => Outcome::unknown(e, None),
        },
        Err(_) => interpret_running(&TailStatus { backend_state: String::new(), tagged: false, ips: vec![] }),
    }
}

fn parse_operator(prefs_json: &str) -> Option<String> {
    let v: Value = serde_json::from_str(prefs_json).ok()?;
    v.get("OperatorUser")?.as_str().map(String::from).filter(|s| !s.is_empty())
}

/// A Linux user name Prism is willing to put on a command line.
fn valid_user(u: &str) -> bool {
    !u.is_empty()
        && u.len() <= 32
        && !u.starts_with('-')
        && u.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
}

fn interpret_operator(current: Option<&str>, user: &str) -> Outcome {
    if current == Some(user) {
        return Outcome::ok(format!("{user} may control Tailscale without root"));
    }
    let detail = match current {
        Some(other) => format!("Tailscale is set to be controlled by {other}, not {user}."),
        None => "Only root can change Tailscale's settings right now, so Prism can't publish a share.".to_string(),
    };
    let fix = valid_user(user).then(|| Fix {
        label: "Allow my user".into(),
        explain: format!(
            "Lets {user} (not only root) control Tailscale: turn it on or off and publish shares. \
             You are asked for your password once. Undo with: sudo tailscale set --operator="
        ),
        command: format!("sudo tailscale set --operator={user}"),
        needs_admin: true,
        automatic: true,
    });
    Outcome::needs(detail, fix)
}

fn check_operator(ctx: &Ctx) -> Outcome {
    let current = run("tailscale", &["debug", "prefs"]).ok().and_then(|o| parse_operator(&o));
    interpret_operator(current.as_deref(), &ctx.user)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Firewall {
    None,
    Ufw,
    Firewalld,
}

fn firewall_kind() -> Firewall {
    let active = |unit: &str| run("systemctl", &["is-active", unit]).map(|o| o.trim() == "active").unwrap_or(false);
    if active("ufw") {
        Firewall::Ufw
    } else if active("firewalld") {
        Firewall::Firewalld
    } else {
        Firewall::None
    }
}

const UFW_RULE: &str = "sudo ufw allow in on tailscale0 to any port 445 proto tcp comment 'prism smb'";

fn interpret_firewall(kind: Firewall, applied: bool) -> Outcome {
    match kind {
        Firewall::None => Outcome::ok("No ufw or firewalld firewall is active, so nothing blocks the port."),
        _ if applied => Outcome::ok("The rule for port 445 on the Tailscale interface was added."),
        Firewall::Ufw => Outcome::unknown(
            "ufw is active. Its rules are readable only by root, so Prism can't tell whether TCP port 445 is open on the Tailscale interface. \
             Adding the rule is harmless if it already exists.",
            Some(Fix {
                label: "Allow SMB on Tailscale".into(),
                explain: "Adds one ufw rule: allow TCP port 445 in on the tailscale0 interface only. Other networks stay closed. \
                          Undo with: sudo ufw delete allow in on tailscale0 to any port 445 proto tcp"
                    .into(),
                command: UFW_RULE.into(),
                needs_admin: true,
                automatic: true,
            }),
        ),
        Firewall::Firewalld => Outcome::unknown(
            "firewalld is active. Prism can't change it yet; allow TCP port 445 on the Tailscale interface yourself.",
            Some(Fix {
                label: "Allow SMB on Tailscale".into(),
                explain: "Open TCP 445 for the tailscale0 interface only, in the zone that interface belongs to.".into(),
                command: "sudo firewall-cmd --permanent --zone=trusted --add-interface=tailscale0 && sudo firewall-cmd --reload".into(),
                needs_admin: true,
                automatic: false,
            }),
        ),
    }
}

fn check_firewall(ctx: &Ctx) -> Outcome {
    interpret_firewall(firewall_kind(), ctx.applied.iter().any(|a| a == "firewall-445"))
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Listener {
    local: String,
    process: Option<String>,
}

/// Listeners on `port` from `ss -ltnpH` output. Process names are only
/// visible for the user's own processes, so most listeners have none.
fn parse_listeners(ss: &str, port: u16) -> Vec<Listener> {
    let suffix = format!(":{port}");
    ss.lines()
        .filter_map(|line| {
            let cols: Vec<&str> = line.split_whitespace().collect();
            let local = *cols.get(3)?;
            if !local.ends_with(&suffix) {
                return None;
            }
            let process = cols
                .iter()
                .find_map(|c| c.strip_prefix("users:((\""))
                .and_then(|rest| rest.split('"').next())
                .map(String::from);
            Some(Listener { local: local.to_string(), process })
        })
        .collect()
}

/// Is this a Tailscale address: `%tailscale0`, 100.64.0.0/10, or fd7a:115c:a1e0::/48.
fn is_tailscale_addr(local: &str) -> bool {
    let host = local.rsplit_once(':').map(|(h, _)| h).unwrap_or(local);
    if host.contains("%tailscale") {
        return true;
    }
    let bare = host.trim_start_matches('[').trim_end_matches(']').split('%').next().unwrap_or("");
    if bare.to_ascii_lowercase().starts_with("fd7a:115c:a1e0:") {
        return true;
    }
    let parts: Vec<u8> = bare.split('.').filter_map(|p| p.parse().ok()).collect();
    parts.len() == 4 && parts[0] == 100 && (64..128).contains(&parts[1])
}

fn interpret_port(listeners: &[Listener], smbhost_running: bool) -> Outcome {
    if listeners.is_empty() {
        return Outcome::ok("Nothing is using port 445.");
    }
    let (tail, other): (Vec<&Listener>, Vec<&Listener>) = listeners.iter().partition(|l| is_tailscale_addr(&l.local));
    if let Some(l) = other.first() {
        let who = l.process.as_deref().map(|p| format!(" ({p})")).unwrap_or_default();
        return Outcome::needs(
            format!(
                "Something else is listening on port 445 at {}{who}, probably Samba or another file server. \
                 Prism's share needs that port on your Tailscale address.",
                l.local
            ),
            Some(Fix {
                label: "Find out what uses it".into(),
                explain: "Shows the program holding the port. Stop it, or turn it off, then re-check. Prism won't stop other services for you.".into(),
                command: "sudo ss -ltnp 'sport = :445'".into(),
                needs_admin: true,
                automatic: false,
            }),
        );
    }
    if !tail.is_empty() && !smbhost_running {
        return Outcome::needs(
            "Port 445 on your Tailscale address is already published by something other than Prism, probably another Tailscale Serve route.",
            Some(Fix {
                label: "See the Serve routes".into(),
                explain: "Lists what Tailscale Serve publishes. Remove the port 445 route there if you don't need it.".into(),
                command: "tailscale serve status".into(),
                needs_admin: false,
                automatic: false,
            }),
        );
    }
    Outcome::ok("Port 445 is used only on your Tailscale address, by Prism's sharing.")
}

fn smbhost_running() -> bool {
    run("pgrep", &["-x", "prism-smbhost"]).is_ok()
}

fn check_port(_: &Ctx) -> Outcome {
    match run("ss", &["-ltnpH"]) {
        Ok(out) => interpret_port(&parse_listeners(&out, 445), smbhost_running()),
        Err(e) => Outcome::unknown(format!("Could not list listening ports: {e}"), None),
    }
}

pub(crate) fn smbhost_path() -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(home) = dirs::home_dir() {
        candidates.push(home.join(".local/bin/prism-smbhost"));
    }
    candidates.push(PathBuf::from("/usr/lib/prism/prism-smbhost"));
    candidates.push(PathBuf::from("/usr/bin/prism-smbhost"));
    candidates.into_iter().find(|p| p.is_file())
}

fn check_smbhost(_: &Ctx) -> Outcome {
    match smbhost_path() {
        Some(p) => Outcome::ok(format!("Found at {}", p.display())),
        None => Outcome::needs(
            "The SMB host (prism-smbhost), the small program that publishes your shares, isn't installed. It ships as a separate package and isn't packaged yet.",
            None,
        ),
    }
}

// ── Report and commands ─────────────────────────────────────────────────

fn current_user() -> String {
    std::env::var("USER")
        .ok()
        .filter(|u| valid_user(u))
        .or_else(|| run("id", &["-un"]).ok().map(|o| o.trim().to_string()).filter(|u| valid_user(u)))
        .unwrap_or_default()
}

/// What stops a feature: `(hard, soft)` check titles. Hard blockers are
/// checks that are verified missing or unavailable; soft ones can't be
/// verified (the firewall without root) and only deserve a warning, so a
/// feature isn't switched off over something Prism simply can't see.
pub(crate) fn feature_blockers(feature: &str) -> (Vec<String>, Vec<String>) {
    // The sharing UI polls this; a full report runs about ten system commands,
    // so reuse a recent one. Fixes and the Setup page still read fresh.
    static RECENT: std::sync::Mutex<Option<(std::time::Instant, Report)>> = std::sync::Mutex::new(None);
    let report = {
        let mut slot = RECENT.lock().unwrap_or_else(|e| e.into_inner());
        match slot.as_ref() {
            Some((at, r)) if at.elapsed() < std::time::Duration::from_secs(5) => r.clone(),
            _ => {
                let fresh = build_report();
                *slot = Some((std::time::Instant::now(), fresh.clone()));
                fresh
            }
        }
    };
    let Some(f) = report.features.iter().find(|f| f.id == feature) else {
        return (vec![format!("unknown feature {feature}")], vec![]);
    };
    let title = |id: &String| report.checks.iter().find(|c| &c.id == id).map(|c| c.title.clone()).unwrap_or_else(|| id.clone());
    let state = |id: &String| report.checks.iter().find(|c| &c.id == id).map(|c| c.state);
    let hard = f.blocked_by.iter().filter(|id| matches!(state(id), Some(State::NeedsAction) | Some(State::Unavailable) | None)).map(title).collect();
    let soft = f.blocked_by.iter().filter(|id| matches!(state(id), Some(State::Unknown))).map(title).collect();
    (hard, soft)
}

fn build_report() -> Report {
    let saved = load();
    let ctx = Ctx { user: current_user(), applied: saved.applied.clone() };
    let checks = evaluate(DEFS, &ctx);
    let features = feature_statuses(FEATURES, &checks);
    let needs_attention = needs_attention(&checks);
    Report { checks, features, guide_dismissed: saved.dismissed_guide, needs_attention }
}

/// Run a blocking job off the UI thread; privileged fixes wait on the user's
/// password prompt and must not freeze the window.
pub(crate) async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(f).await.map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn setup_report() -> Result<Report, String> {
    blocking(build_report).await
}

/// Apply one of the fixes Prism can do itself. Only the ids below are ever
/// run, with arguments Prism builds; nothing from the UI reaches a command.
#[tauri::command]
pub async fn setup_apply_fix(id: String) -> Result<Report, String> {
    blocking(move || -> Result<Report, String> {
        match id.as_str() {
            "tailscale-operator" => {
                let user = current_user();
                if !valid_user(&user) {
                    return Err("Could not tell which user to allow".into());
                }
                crate::system::run_privileged("tailscale", &["set", &format!("--operator={user}")])?;
            }
            "firewall-445" => {
                crate::system::run_privileged(
                    "ufw",
                    &["allow", "in", "on", "tailscale0", "to", "any", "port", "445", "proto", "tcp", "comment", "prism smb"],
                )?;
                let mut s = load();
                if !s.applied.iter().any(|a| a == "firewall-445") {
                    s.applied.push("firewall-445".into());
                }
                save(&s)?;
            }
            _ => return Err("Prism can't apply that fix itself".into()),
        }
        Ok(build_report())
    })
    .await?
}

/// Record that the user did a step by hand (or take that back). Only for
/// checks that can't be verified, so Prism doesn't nag about them forever.
#[tauri::command]
pub async fn setup_mark_done(id: String, done: bool) -> Result<Report, String> {
    blocking(move || -> Result<Report, String> {
        if id != "firewall-445" {
            return Err("That check is verified automatically".into());
        }
        let mut s = load();
        s.applied.retain(|a| a != &id);
        if done {
            s.applied.push(id);
        }
        save(&s)?;
        Ok(build_report())
    })
    .await?
}

#[tauri::command]
pub async fn setup_dismiss_guide(dismissed: bool) -> Result<Report, String> {
    blocking(move || -> Result<Report, String> {
        let mut s = load();
        s.dismissed_guide = dismissed;
        save(&s)?;
        Ok(build_report())
    })
    .await?
}

// ── Tests ───────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx() -> Ctx {
        Ctx { user: "alex".into(), applied: vec![] }
    }

    #[test]
    fn parses_tailscale_status() {
        let json = r#"{"BackendState":"Running","Self":{"TailscaleIPs":["100.64.0.2","fd7a::1"],"Tags":null}}"#;
        let s = parse_tail_status(json).unwrap();
        assert_eq!(s.backend_state, "Running");
        assert!(!s.tagged);
        assert_eq!(s.ips[0], "100.64.0.2");
        assert!(parse_tail_status("not json").is_err());
    }

    #[test]
    fn running_states_are_interpreted() {
        let st = |state: &str, tagged: bool, ips: &[&str]| TailStatus {
            backend_state: state.into(),
            tagged,
            ips: ips.iter().map(|s| s.to_string()).collect(),
        };
        assert_eq!(interpret_running(&st("Running", false, &["100.1.1.1"])).state, State::Ok);
        assert_eq!(interpret_running(&st("Running", true, &["100.1.1.1"])).state, State::Unavailable);
        assert_eq!(interpret_running(&st("Running", false, &[])).state, State::NeedsAction);
        assert_eq!(interpret_running(&st("NeedsLogin", false, &[])).state, State::NeedsAction);
        assert!(interpret_running(&st("NeedsLogin", false, &[])).fix.is_some());
        assert_eq!(interpret_running(&st("", false, &[])).state, State::NeedsAction);
    }

    #[test]
    fn operator_is_read_from_prefs() {
        assert_eq!(parse_operator(r#"{"OperatorUser":"alex"}"#).as_deref(), Some("alex"));
        assert_eq!(parse_operator(r#"{"OperatorUser":""}"#), None);
        assert_eq!(parse_operator(r#"{"WantRunning":true}"#), None);
        assert_eq!(parse_operator("garbage"), None);
    }

    #[test]
    fn operator_check_offers_a_fix_only_for_a_safe_user_name() {
        assert_eq!(interpret_operator(Some("alex"), "alex").state, State::Ok);
        let o = interpret_operator(None, "alex");
        assert_eq!(o.state, State::NeedsAction);
        assert!(o.fix.as_ref().unwrap().automatic);
        assert!(o.fix.unwrap().command.contains("--operator=alex"));
        assert!(interpret_operator(None, "bad name; rm").fix.is_none());
        assert!(interpret_operator(Some("other"), "alex").detail.contains("other"));
    }

    #[test]
    fn user_names_are_validated() {
        assert!(valid_user("alex.b_c-d"));
        assert!(!valid_user(""));
        assert!(!valid_user("-rf"));
        assert!(!valid_user("a b"));
        assert!(!valid_user("x;y"));
        assert!(!valid_user(&"a".repeat(33)));
    }

    #[test]
    fn firewall_states() {
        assert_eq!(interpret_firewall(Firewall::None, false).state, State::Ok);
        let ufw = interpret_firewall(Firewall::Ufw, false);
        assert_eq!(ufw.state, State::Unknown);
        assert!(ufw.fix.as_ref().unwrap().automatic);
        assert!(ufw.fix.unwrap().command.contains("tailscale0"));
        assert_eq!(interpret_firewall(Firewall::Ufw, true).state, State::Ok);
        let fw = interpret_firewall(Firewall::Firewalld, false);
        assert_eq!(fw.state, State::Unknown);
        assert!(!fw.fix.unwrap().automatic, "firewalld is guidance only");
    }

    #[test]
    fn listeners_are_parsed_from_ss() {
        let ss = "LISTEN 0 4096 100.64.0.2%tailscale0:445 0.0.0.0:*\n\
                  LISTEN 0 4096 [fd7a:115c:a1e0::453a:a7a]%tailscale0:445 [::]:*\n\
                  LISTEN 0 128 0.0.0.0:22 0.0.0.0:*\n\
                  LISTEN 0 50 0.0.0.0:4450 0.0.0.0:* users:((\"x\",pid=1,fd=3))\n\
                  LISTEN 0 50 *:445 *:* users:((\"smbd\",pid=7,fd=3))\n";
        let l = parse_listeners(ss, 445);
        assert_eq!(l.len(), 3, "port 4450 and 22 must not match");
        assert_eq!(l[2].process.as_deref(), Some("smbd"));
        assert!(parse_listeners("", 445).is_empty());
    }

    #[test]
    fn tailscale_addresses_are_recognised() {
        assert!(is_tailscale_addr("100.64.0.2%tailscale0:445"));
        assert!(is_tailscale_addr("100.64.0.2:445"));
        assert!(is_tailscale_addr("100.127.0.1:445"));
        assert!(is_tailscale_addr("[fd7a:115c:a1e0::453a:a7a]%tailscale0:445"));
        assert!(!is_tailscale_addr("100.128.0.1:445"));
        assert!(!is_tailscale_addr("100.63.0.1:445"));
        assert!(!is_tailscale_addr("0.0.0.0:445"));
        assert!(!is_tailscale_addr("*:445"));
        assert!(!is_tailscale_addr("192.168.1.5:445"));
    }

    #[test]
    fn port_445_conflicts_are_told_apart() {
        let tail = Listener { local: "100.64.0.2%tailscale0:445".into(), process: None };
        let samba = Listener { local: "0.0.0.0:445".into(), process: Some("smbd".into()) };
        assert_eq!(interpret_port(&[], false).state, State::Ok);
        assert_eq!(interpret_port(&[tail.clone()], true).state, State::Ok, "Prism's own route");
        assert_eq!(interpret_port(&[tail.clone()], false).state, State::NeedsAction, "someone else's Serve");
        let o = interpret_port(&[tail, samba], true);
        assert_eq!(o.state, State::NeedsAction);
        assert!(o.detail.contains("smbd"));
    }

    fn fake_ok(_: &Ctx) -> Outcome {
        Outcome::ok("fine")
    }
    fn fake_bad(_: &Ctx) -> Outcome {
        Outcome::needs("broken", None)
    }
    fn fake_must_not_run(_: &Ctx) -> Outcome {
        panic!("a check ran although its dependency failed");
    }

    #[test]
    fn a_failed_check_holds_back_only_what_depends_on_it() {
        let defs = [
            Def { id: "a", title: "A", depends_on: &[], run: fake_bad },
            Def { id: "b", title: "B", depends_on: &["a"], run: fake_must_not_run },
            Def { id: "c", title: "C", depends_on: &[], run: fake_ok },
            Def { id: "d", title: "D", depends_on: &["c"], run: fake_ok },
        ];
        let r = evaluate(&defs, &ctx());
        assert_eq!(r[0].state, State::NeedsAction);
        assert_eq!(r[1].state, State::Unavailable);
        assert!(r[1].detail.contains("A"));
        assert_eq!(r[2].state, State::Ok);
        assert_eq!(r[3].state, State::Ok, "an unrelated check is unaffected");
        assert_eq!(needs_attention(&r), 1, "the held-back one isn't counted twice");
    }

    #[test]
    fn a_dependency_missing_from_the_list_blocks() {
        let defs = [Def { id: "x", title: "X", depends_on: &["nope"], run: fake_must_not_run }];
        assert_eq!(evaluate(&defs, &ctx())[0].state, State::Unavailable);
    }

    #[test]
    fn features_report_exactly_what_blocks_them() {
        let defs = [
            Def { id: "a", title: "A", depends_on: &[], run: fake_bad },
            Def { id: "c", title: "C", depends_on: &[], run: fake_ok },
        ];
        let r = evaluate(&defs, &ctx());
        let features = [
            FeatureDef { id: "needs-a", name: "Needs A", needs: &["a", "c"] },
            FeatureDef { id: "needs-c", name: "Needs C", needs: &["c"] },
            FeatureDef { id: "needs-ghost", name: "Ghost", needs: &["ghost"] },
        ];
        let s = feature_statuses(&features, &r);
        assert!(!s[0].ready);
        assert_eq!(s[0].blocked_by, vec!["a"]);
        assert_eq!(s[0].needs, vec!["a", "c"], "the full list, not only what fails");
        assert!(s[1].ready, "a feature with all its checks ok is ready regardless of others");
        assert!(!s[2].ready, "an unknown check can't be assumed fine");
    }

    /// Developer aid: `cargo test --lib live_report -- --ignored --nocapture`
    /// prints what the probes say about the machine running the test. Read-only.
    #[test]
    #[ignore = "reads this machine's real Tailscale, firewall and ports"]
    fn live_report() {
        let r = build_report();
        for c in &r.checks {
            println!("[{:?}] {} — {}", c.state, c.title, c.detail);
            if let Some(f) = &c.fix {
                println!("      fix: {} (automatic: {}) -> {}", f.label, f.automatic, f.command);
            }
        }
        for f in &r.features {
            println!("feature {}: ready={} blocked_by={:?}", f.id, f.ready, f.blocked_by);
        }
        println!("needs_attention={}", r.needs_attention);
    }

    #[test]
    fn the_real_catalogue_is_consistent() {
        for (i, d) in DEFS.iter().enumerate() {
            for dep in d.depends_on {
                let at = DEFS.iter().position(|x| x.id == *dep).unwrap_or_else(|| panic!("{} depends on unknown {dep}", d.id));
                assert!(at < i, "{} must come after its dependency {dep}", d.id);
            }
        }
        for f in FEATURES {
            for need in f.needs {
                assert!(DEFS.iter().any(|d| d.id == *need), "feature {} needs unknown check {need}", f.id);
            }
        }
        let mut ids: Vec<&str> = DEFS.iter().map(|d| d.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), DEFS.len(), "duplicate check id");
    }
}
