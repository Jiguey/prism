//! Keybinding Layer (tier 1): per-terminal config writers that make Ctrl+C
//! copy when text is selected and interrupt otherwise, or move copy/paste
//! to Meta+C / Meta+V. Managed blocks, fully revertable via the journal.
//!
//! Spec `modular-architecture.md` §7. Honesty rule: every terminal/mode
//! pair the terminal cannot express is labelled unsupported, never faked.
//!
//! Adapters:
//! - kitty     — managed block appended to `kitty.conf` (later lines win).
//! - WezTerm   — Lua block inserted before the final `return <cfg>` line;
//!               the whole file goes through `Journal::write_file` (backed
//!               up once, restored on uninstall).
//! - Alacritty — managed TOML block (Meta mode only).
//! - Konsole   — nothing in tier 1 (no copy-if-selection action; M0).

use crate::modules::journal::Journal;
use crate::modules::state::settings_for;
use crate::modules::{which, Category, Module, ModuleManifest, Permission, Touch};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

pub static MANIFEST: ModuleManifest = ModuleManifest {
    id: "keybindings",
    name: "Keybinding Layer",
    description: "Fix terminal copy/paste: Smart Ctrl+C, Cmd-style Meta+C/V, or standard, per terminal.",
    category: Category::Input,
    version: "0.1.0",
    background: false,
    requires: &[],
    permissions: &[
        Permission::FilesWrite("~/.config/kitty/kitty.conf (managed block only)"),
        Permission::FilesWrite("~/.config/wezterm/wezterm.lua (managed block, file backed up)"),
        Permission::FilesWrite("~/.config/alacritty/alacritty.toml (managed block only)"),
    ],
    touches: &[
        Touch::File("~/.config/kitty/kitty.conf"),
        Touch::File("~/.config/wezterm/wezterm.lua"),
        Touch::File("~/.config/alacritty/alacritty.toml"),
    ],
    popover: None,
    route: "keybindings",
};

#[derive(Default)]
pub struct KeybindingLayer;

impl Module for KeybindingLayer {
    fn manifest(&self) -> &'static ModuleManifest {
        &MANIFEST
    }
}

// ── Settings ────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Settings {
    /// `smart` | `meta` | `standard`.
    #[serde(default = "default_mode")]
    pub mode: String,
    /// Per-terminal opt-in; a terminal absent from the map is enabled.
    #[serde(default)]
    pub terminals: BTreeMap<String, bool>,
}

fn default_mode() -> String {
    "standard".into()
}

impl Default for Settings {
    fn default() -> Self {
        Self { mode: default_mode(), terminals: BTreeMap::new() }
    }
}

impl Settings {
    fn enabled(&self, terminal: &str) -> bool {
        self.terminals.get(terminal).copied().unwrap_or(true)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Smart,
    Meta,
    Standard,
}

impl Mode {
    fn parse(s: &str) -> Result<Self, String> {
        match s {
            "smart" => Ok(Mode::Smart),
            "meta" => Ok(Mode::Meta),
            "standard" => Ok(Mode::Standard),
            other => Err(format!("unknown mode `{other}` (expected smart, meta or standard)")),
        }
    }
}

// ── Terminal catalogue ──────────────────────────────────────────────────

/// Marker lines for `#`-commented configs (kitty, Alacritty).
pub const HASH_START: &str = "# >>> prism keybindings >>>";
pub const HASH_END: &str = "# <<< prism keybindings <<<";
/// Marker lines for Lua (WezTerm).
pub const LUA_START: &str = "-- >>> prism keybindings >>>";
pub const LUA_END: &str = "-- <<< prism keybindings <<<";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TerminalId {
    Kitty,
    Wezterm,
    Alacritty,
    Konsole,
}

pub struct TerminalDef {
    id: TerminalId,
    key: &'static str,
    name: &'static str,
    binary: &'static str,
    /// Path relative to `~/.config`; `None` = no config adapter in tier 1.
    config_rel: Option<&'static str>,
    supports_smart: bool,
    supports_meta: bool,
    note: &'static str,
}

const TERMINALS: &[TerminalDef] = &[
    TerminalDef {
        id: TerminalId::Kitty,
        key: "kitty",
        name: "kitty",
        binary: "kitty",
        config_rel: Some("kitty/kitty.conf"),
        supports_smart: true,
        supports_meta: true,
        note: "Managed block appended to kitty.conf. Reload with ctrl+shift+f5 or restart kitty.",
    },
    TerminalDef {
        id: TerminalId::Wezterm,
        key: "wezterm",
        name: "WezTerm",
        binary: "wezterm",
        config_rel: Some("wezterm/wezterm.lua"),
        supports_smart: true,
        supports_meta: true,
        note: "Lua block inserted before the final `return <config>` line; WezTerm reloads automatically.",
    },
    TerminalDef {
        id: TerminalId::Alacritty,
        key: "alacritty",
        name: "Alacritty",
        binary: "alacritty",
        config_rel: Some("alacritty/alacritty.toml"),
        supports_smart: false,
        supports_meta: true,
        note: "Smart mode unsupported: Alacritty has no copy-or-interrupt action. Meta mode via a managed TOML block.",
    },
    TerminalDef {
        id: TerminalId::Konsole,
        key: "konsole",
        name: "Konsole",
        binary: "konsole",
        config_rel: None,
        supports_smart: false,
        supports_meta: false,
        note: "Unavailable in Konsole — use kitty or WezTerm for this, or wait for tier 2.",
    },
];

fn def_for(key: &str) -> Result<&'static TerminalDef, String> {
    TERMINALS.iter().find(|t| t.key == key).ok_or_else(|| format!("unknown terminal `{key}`"))
}

fn config_path(t: &TerminalDef) -> Option<PathBuf> {
    Some(dirs::config_dir()?.join(t.config_rel?))
}

fn markers(t: &TerminalDef) -> (&'static str, &'static str) {
    match t.id {
        TerminalId::Wezterm => (LUA_START, LUA_END),
        _ => (HASH_START, HASH_END),
    }
}

// ── Snippet generators (pure) ───────────────────────────────────────────

/// Body (without markers) of the kitty block, or `None` if unsupported.
pub fn kitty_body(mode: Mode) -> Option<&'static str> {
    match mode {
        Mode::Smart => Some("map ctrl+c copy_or_interrupt\nmap ctrl+v paste_from_clipboard"),
        Mode::Meta => Some("map super+c copy_to_clipboard\nmap super+v paste_from_clipboard"),
        Mode::Standard => None,
    }
}

/// Body (without markers) of the Alacritty block, or `None` if unsupported.
pub fn alacritty_body(mode: Mode) -> Option<&'static str> {
    match mode {
        Mode::Meta => Some(
            "[[keyboard.bindings]]\nkey = \"C\"\nmods = \"Super\"\naction = \"Copy\"\n\n\
             [[keyboard.bindings]]\nkey = \"V\"\nmods = \"Super\"\naction = \"Paste\"",
        ),
        Mode::Smart | Mode::Standard => None,
    }
}

/// Full WezTerm block including markers; `cfg` is the identifier the
/// user's file returns (usually `config`). `None` if unsupported.
pub fn wezterm_block(mode: Mode, cfg: &str) -> Option<String> {
    let keys = match mode {
        Mode::Smart => format!(
            "  table.insert({cfg}.keys, {{ key = \"c\", mods = \"CTRL\", action = wezterm.action_callback(function(win, pane)\n\
             \x20   local sel = win:get_selection_text_for_pane(pane)\n\
             \x20   if sel ~= \"\" then\n\
             \x20     win:perform_action(act.CopyTo(\"ClipboardAndPrimarySelection\"), pane)\n\
             \x20     win:perform_action(act.ClearSelection, pane)\n\
             \x20   else\n\
             \x20     win:perform_action(act.SendKey({{ key = \"c\", mods = \"CTRL\" }}), pane)\n\
             \x20   end\n\
             \x20 end) }})\n\
             \x20 table.insert({cfg}.keys, {{ key = \"v\", mods = \"CTRL\", action = act.PasteFrom(\"Clipboard\") }})"
        ),
        Mode::Meta => format!(
            "  table.insert({cfg}.keys, {{ key = \"c\", mods = \"SUPER\", action = act.CopyTo(\"ClipboardAndPrimarySelection\") }})\n\
             \x20 table.insert({cfg}.keys, {{ key = \"v\", mods = \"SUPER\", action = act.PasteFrom(\"Clipboard\") }})"
        ),
        Mode::Standard => return None,
    };
    Some(format!(
        "{LUA_START}\n\
         do\n\
         \x20 local wezterm = require(\"wezterm\")\n\
         \x20 local act = wezterm.action\n\
         \x20 {cfg}.keys = {cfg}.keys or {{}}\n\
         {keys}\n\
         end\n\
         {LUA_END}"
    ))
}

/// Identifier returned by the last `return <ident>` line of a Lua file.
pub fn final_return_ident(existing: &str) -> Option<String> {
    let re = Regex::new(r"^\s*return\s+([A-Za-z_][A-Za-z0-9_]*)\s*$").unwrap();
    existing
        .lines()
        .rev()
        .find_map(|l| re.captures(l).map(|c| c[1].to_string()))
}

/// Insert `block` immediately before the last line matching
/// `^\s*return\s+<ident>\s*$`. Err if there is no such line.
pub fn insert_before_final_return(existing: &str, block: &str) -> Result<String, String> {
    let re = Regex::new(r"^\s*return\s+([A-Za-z_][A-Za-z0-9_]*)\s*$").unwrap();
    let lines: Vec<&str> = existing.split('\n').collect();
    let idx = lines
        .iter()
        .rposition(|l| re.is_match(l))
        .ok_or("no final `return <config>` line found in wezterm.lua")?;
    let mut out = String::new();
    for (i, l) in lines.iter().enumerate() {
        if i == idx {
            out.push_str(block.trim_end_matches('\n'));
            out.push('\n');
        }
        out.push_str(l);
        if i + 1 < lines.len() {
            out.push('\n');
        }
    }
    Ok(out)
}

/// Remove a marker-delimited block (markers included) from `existing`.
/// Mirrors the journal's `ManagedBlock` revert so standard mode and
/// uninstall produce the same text. Returns the input unchanged if absent.
pub fn strip_block(existing: &str, start: &str, end: &str) -> String {
    match (existing.find(start), existing.find(end)) {
        (Some(s), Some(e)) if e > s => {
            let e_end = e + end.len();
            let tail = existing[e_end..].trim_start_matches('\n');
            format!("{}{}", &existing[..s], tail)
        }
        _ => existing.to_string(),
    }
}

/// Full WezTerm file to create when none exists.
pub fn wezterm_new_file(block: &str) -> String {
    format!(
        "local wezterm = require(\"wezterm\")\nlocal config = wezterm.config_builder()\n{}\nreturn config\n",
        block.trim_end_matches('\n')
    )
}

/// The exact text Prism would write for `terminal` in `mode`, markers
/// included (so it can be pasted by hand). `existing` is the current
/// config text, used only by WezTerm to pick the config identifier.
pub fn snippet_for(t: &TerminalDef, mode: Mode, existing: Option<&str>) -> Result<String, String> {
    let unsupported = |why: &str| Err(format!("{} does not support this mode: {why}", t.name));
    match t.id {
        TerminalId::Kitty => match kitty_body(mode) {
            Some(b) => Ok(format!("{HASH_START}\n{b}\n{HASH_END}")),
            None => Ok(String::new()),
        },
        TerminalId::Alacritty => match (mode, alacritty_body(mode)) {
            (_, Some(b)) => Ok(format!("{HASH_START}\n{b}\n{HASH_END}")),
            (Mode::Standard, None) => Ok(String::new()),
            (Mode::Smart, None) => unsupported("Alacritty has no copy-or-interrupt action"),
            (Mode::Meta, None) => unreachable!(),
        },
        TerminalId::Wezterm => {
            let cfg = existing.and_then(final_return_ident).unwrap_or_else(|| "config".into());
            Ok(wezterm_block(mode, &cfg).unwrap_or_default())
        }
        TerminalId::Konsole => unsupported(t.note),
    }
}

// ── Detection / apply ───────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize)]
pub struct TerminalInfo {
    pub id: String,
    pub name: String,
    pub installed: bool,
    pub config_path: Option<String>,
    pub supports_smart: bool,
    pub supports_meta: bool,
    /// The config file currently contains Prism's start marker.
    pub applied: bool,
    pub note: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ApplyResult {
    pub terminal: String,
    pub ok: bool,
    pub message: String,
}

fn info(t: &TerminalDef) -> TerminalInfo {
    let path = config_path(t);
    let (start, _) = markers(t);
    let applied = path
        .as_ref()
        .and_then(|p| fs::read_to_string(p).ok())
        .map(|s| s.contains(start))
        .unwrap_or(false);
    TerminalInfo {
        id: t.key.into(),
        name: t.name.into(),
        installed: which(t.binary),
        config_path: path.map(|p| p.to_string_lossy().into_owned()),
        supports_smart: t.supports_smart,
        supports_meta: t.supports_meta,
        applied,
        note: t.note.into(),
    }
}

/// Apply `mode` to one terminal through the journal. Returns a human
/// message describing what happened.
fn apply_one(j: &mut Journal, t: &TerminalDef, mode: Mode) -> Result<String, String> {
    let path = config_path(t).ok_or_else(|| format!("{}: no config adapter in tier 1", t.name))?;
    let (start, end) = markers(t);
    let existing = fs::read_to_string(&path).ok();

    match t.id {
        TerminalId::Kitty | TerminalId::Alacritty => {
            let body = match t.id {
                TerminalId::Kitty => kitty_body(mode),
                _ => alacritty_body(mode),
            };
            match (mode, body) {
                (Mode::Standard, _) => {
                    let Some(text) = existing else { return Ok("nothing to remove".into()) };
                    if !text.contains(start) {
                        return Ok("nothing to remove".into());
                    }
                    j.write_file(&path, strip_block(&text, start, end).as_bytes())?;
                    Ok(format!("removed Prism block from {}", path.display()))
                }
                (_, Some(body)) => {
                    j.set_managed_block(&path, start, end, body)?;
                    Ok(format!("wrote Prism block to {}", path.display()))
                }
                (_, None) => Err(format!("{}: {}", t.name, t.note)),
            }
        }
        TerminalId::Wezterm => {
            match existing {
                None => {
                    if mode == Mode::Standard {
                        return Ok("nothing to remove".into());
                    }
                    let block = wezterm_block(mode, "config").unwrap();
                    j.write_file(&path, wezterm_new_file(&block).as_bytes())?;
                    Ok(format!("created {} with Prism block", path.display()))
                }
                Some(text) => {
                    let stripped = strip_block(&text, start, end);
                    if mode == Mode::Standard {
                        if stripped == text {
                            return Ok("nothing to remove".into());
                        }
                        j.write_file(&path, stripped.as_bytes())?;
                        return Ok(format!("removed Prism block from {}", path.display()));
                    }
                    let cfg = final_return_ident(&stripped)
                        .ok_or("no final `return <config>` line in wezterm.lua — paste the snippet by hand")?;
                    let block = wezterm_block(mode, &cfg).unwrap();
                    let new = insert_before_final_return(&stripped, &block)?;
                    j.write_file(&path, new.as_bytes())?;
                    Ok(format!("wrote Prism block to {} (before `return {cfg}`)", path.display()))
                }
            }
        }
        TerminalId::Konsole => Err(format!("{}: {}", t.name, t.note)),
    }
}

// ── Tauri commands ──────────────────────────────────────────────────────

#[tauri::command]
pub fn keybindings_detect() -> Vec<TerminalInfo> {
    TERMINALS.iter().map(info).collect()
}

#[tauri::command]
pub fn keybindings_preview(terminal: String, mode: String) -> Result<String, String> {
    let t = def_for(&terminal)?;
    let mode = Mode::parse(&mode)?;
    let existing = config_path(t).and_then(|p| fs::read_to_string(p).ok());
    snippet_for(t, mode, existing.as_deref())
}

#[tauri::command]
pub fn keybindings_apply() -> Result<Vec<ApplyResult>, String> {
    let settings: Settings = settings_for(MANIFEST.id);
    let mode = Mode::parse(&settings.mode)?;
    let mut j = Journal::open(MANIFEST.id)?;
    let mut out = Vec::new();
    for t in TERMINALS {
        if !settings.enabled(t.key) || !which(t.binary) {
            continue;
        }
        if t.config_rel.is_none() {
            // Konsole: never pretend. Report once so the user sees why.
            if mode != Mode::Standard {
                out.push(ApplyResult { terminal: t.key.into(), ok: false, message: t.note.into() });
            }
            continue;
        }
        let r = apply_one(&mut j, t, mode);
        out.push(ApplyResult {
            terminal: t.key.into(),
            ok: r.is_ok(),
            message: r.unwrap_or_else(|e| e),
        });
    }
    Ok(out)
}

#[tauri::command]
pub fn keybindings_revert_all() -> Result<(), String> {
    Journal::open(MANIFEST.id)?.revert_all()
}

// ── Tests (pure functions + temp files; never touch real configs) ───────

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("prism-keybindings-test-{}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        d.join(name)
    }

    #[test]
    fn kitty_snippets() {
        assert_eq!(kitty_body(Mode::Smart).unwrap(), "map ctrl+c copy_or_interrupt\nmap ctrl+v paste_from_clipboard");
        assert_eq!(kitty_body(Mode::Meta).unwrap(), "map super+c copy_to_clipboard\nmap super+v paste_from_clipboard");
        assert!(kitty_body(Mode::Standard).is_none());
    }

    #[test]
    fn alacritty_honesty() {
        assert!(alacritty_body(Mode::Smart).is_none());
        let b = alacritty_body(Mode::Meta).unwrap();
        assert!(b.contains("[[keyboard.bindings]]"));
        assert!(b.contains("action = \"Copy\"") && b.contains("action = \"Paste\""));
        let t = def_for("alacritty").unwrap();
        let err = snippet_for(t, Mode::Smart, None).unwrap_err();
        assert!(err.contains("copy-or-interrupt"), "{err}");
        let k = def_for("konsole").unwrap();
        assert!(snippet_for(k, Mode::Meta, None).unwrap_err().contains("Unavailable in Konsole"));
    }

    #[test]
    fn wezterm_block_shape() {
        let b = wezterm_block(Mode::Smart, "cfg").unwrap();
        assert!(b.starts_with(LUA_START));
        assert!(b.ends_with(LUA_END));
        assert!(b.contains("cfg.keys = cfg.keys or {}"));
        assert!(b.contains("get_selection_text_for_pane"));
        assert!(b.contains("act.SendKey({ key = \"c\", mods = \"CTRL\" })"));
        assert!(b.contains("act.PasteFrom(\"Clipboard\")"));
        let m = wezterm_block(Mode::Meta, "config").unwrap();
        assert!(m.contains("mods = \"SUPER\", action = act.CopyTo(\"ClipboardAndPrimarySelection\")"));
        assert!(!m.contains("CTRL"));
        assert!(wezterm_block(Mode::Standard, "config").is_none());
    }

    #[test]
    fn final_return_detection() {
        let lua = "local wezterm = require('wezterm')\nlocal config = {}\nlocal function f()\n  return 1\nend\nreturn config\n";
        assert_eq!(final_return_ident(lua).as_deref(), Some("config"));
        assert_eq!(final_return_ident("x = 1\n  return   my_cfg  \n").as_deref(), Some("my_cfg"));
        assert!(final_return_ident("return { a = 1 }\n").is_none());
        assert!(final_return_ident("").is_none());
    }

    #[test]
    fn insert_before_last_return_only() {
        let lua = "local config = {}\nlocal function f()\n  return val\nend\nreturn config\n";
        let out = insert_before_final_return(lua, "BLOCK\n").unwrap();
        assert_eq!(out, "local config = {}\nlocal function f()\n  return val\nend\nBLOCK\nreturn config\n");
        assert!(insert_before_final_return("return { 1 }\n", "B").is_err());
        // Preserves a file with no trailing newline.
        let out = insert_before_final_return("a\nreturn c", "B").unwrap();
        assert_eq!(out, "a\nB\nreturn c");
    }

    #[test]
    fn strip_block_roundtrip() {
        let before = "a\nb\n";
        let block = format!("{HASH_START}\nmap x\n{HASH_END}\n");
        let with = format!("{before}{block}c\n");
        assert_eq!(strip_block(&with, HASH_START, HASH_END), "a\nb\nc\n");
        assert_eq!(strip_block(before, HASH_START, HASH_END), before);
        // Wezterm: strip then re-insert is idempotent.
        let lua = "local config = {}\nreturn config\n";
        let b = wezterm_block(Mode::Smart, "config").unwrap();
        let once = insert_before_final_return(lua, &b).unwrap();
        let stripped = strip_block(&once, LUA_START, LUA_END);
        assert_eq!(stripped, lua);
        let twice = insert_before_final_return(&stripped, &wezterm_block(Mode::Meta, "config").unwrap()).unwrap();
        assert_eq!(twice.matches(LUA_START).count(), 1);
        assert!(twice.contains("SUPER") && !twice.contains("get_selection"));
    }

    #[test]
    fn wezterm_file_flow_in_tempdir() {
        let p = tmp("wezterm.lua");
        let _ = fs::remove_file(&p);
        // No file: create template.
        let block = wezterm_block(Mode::Smart, "config").unwrap();
        fs::write(&p, wezterm_new_file(&block)).unwrap();
        let text = fs::read_to_string(&p).unwrap();
        assert!(text.starts_with("local wezterm = require(\"wezterm\")\nlocal config = wezterm.config_builder()\n"));
        assert!(text.ends_with("return config\n"));
        assert_eq!(final_return_ident(&text).as_deref(), Some("config"));
        // Re-apply in another mode: strip then re-insert.
        let stripped = strip_block(&text, LUA_START, LUA_END);
        let cfg = final_return_ident(&stripped).unwrap();
        let new = insert_before_final_return(&stripped, &wezterm_block(Mode::Meta, &cfg).unwrap()).unwrap();
        fs::write(&p, &new).unwrap();
        let text = fs::read_to_string(&p).unwrap();
        assert_eq!(text.matches(LUA_START).count(), 1);
        assert!(text.contains("SUPER"));
        // Standard: strip.
        fs::write(&p, strip_block(&text, LUA_START, LUA_END)).unwrap();
        assert_eq!(fs::read_to_string(&p).unwrap(), "local wezterm = require(\"wezterm\")\nlocal config = wezterm.config_builder()\nreturn config\n");
        let _ = fs::remove_file(&p);
    }

    #[test]
    fn kitty_block_text_in_tempdir() {
        // Mirrors Journal::set_managed_block's text transform (append at end,
        // replace in place) without touching the real journal/state dir.
        fn upsert(existing: &str, body: &str) -> String {
            let block = format!("{HASH_START}\n{body}\n{HASH_END}\n");
            match (existing.find(HASH_START), existing.find(HASH_END)) {
                (Some(s), Some(e)) if e > s => {
                    let tail = existing[e + HASH_END.len()..].trim_start_matches('\n');
                    format!("{}{}{}", &existing[..s], block, tail)
                }
                _ => {
                    let mut out = existing.to_string();
                    if !out.is_empty() && !out.ends_with('\n') { out.push('\n'); }
                    out.push_str(&block);
                    out
                }
            }
        }
        let p = tmp("kitty.conf");
        fs::write(&p, "font_size 12").unwrap();
        let t = fs::read_to_string(&p).unwrap();
        fs::write(&p, upsert(&t, kitty_body(Mode::Smart).unwrap())).unwrap();
        let t = fs::read_to_string(&p).unwrap();
        assert_eq!(t, format!("font_size 12\n{HASH_START}\nmap ctrl+c copy_or_interrupt\nmap ctrl+v paste_from_clipboard\n{HASH_END}\n"));
        fs::write(&p, upsert(&t, kitty_body(Mode::Meta).unwrap())).unwrap();
        let t = fs::read_to_string(&p).unwrap();
        assert_eq!(t.matches(HASH_START).count(), 1);
        assert!(t.contains("super+c") && !t.contains("ctrl+c"));
        assert_eq!(strip_block(&t, HASH_START, HASH_END), "font_size 12\n");
        let _ = fs::remove_file(&p);
    }

    #[test]
    fn settings_defaults() {
        let s: Settings = serde_json::from_value(serde_json::json!({})).unwrap();
        assert_eq!(s.mode, "standard");
        assert!(s.enabled("kitty"));
        let s: Settings = serde_json::from_value(serde_json::json!({"mode":"smart","terminals":{"kitty":false}})).unwrap();
        assert!(!s.enabled("kitty") && s.enabled("wezterm"));
        assert!(Mode::parse("bogus").is_err());
    }
}
