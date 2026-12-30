//! Notes: Markdown files on disk, with a protected default "Commands" note
//! for saved CLI commands.
//!
//! **Commands are copy-only.** Nothing in this module ever executes a saved
//! command: the backend reads, parses and rewrites `Commands.md`, and the UI
//! copies the (placeholder-substituted) text to the clipboard. The user
//! pastes it into a terminal themselves (spec §8.2, "Never auto-executes").
//!
//! Storage: `<data_dir>/<slug>.md`, one file per note, where `data_dir` is
//! `~/.local/share/prism/modules/notes`. `Commands.md` is created on install
//! and cannot be deleted or renamed through the API.
//!
//! `Commands.md` format (fixed — the Launcher module parses the same format
//! independently, so keep [`parse_commands`] and the writer in step):
//!
//! ````markdown
//! ## <title>
//! tags: tag1, tag2
//! <optional one-line description>
//! ```sh
//! <the command, may be multi-line>
//! ```
//! ````
//!
//! Entries are separated by `## ` headings (a `## ` inside a code fence does
//! not start a new entry). The `tags:` line is optional and must follow the
//! title. Placeholders inside a command are written `{{name}}`.

use crate::modules::{journal, Category, Module, ModuleManifest, Permission, PopoverWidget};
use once_cell::sync::Lazy;
use regex::Regex;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

pub static MANIFEST: ModuleManifest = ModuleManifest {
    id: "notes",
    name: "Notes",
    description: "Quick Markdown notes and a saved-commands notebook, stored as plain files.",
    category: Category::Tools,
    version: "0.1.0",
    background: false,
    requires: &[],
    permissions: &[Permission::FilesWrite("~/.local/share/prism/modules/notes")],
    touches: &[],
    popover: Some(PopoverWidget { tab: Category::Tools, component: "notes" }),
    route: "notes",
};

/// Slug (file stem) of the protected commands notebook: `Commands.md`.
pub const COMMANDS_SLUG: &str = "Commands";

/// Written to a fresh `Commands.md`. The HTML comment explains the format
/// without rendering; the `# ` heading is the note title.
const COMMANDS_HEADER: &str = "\
# Commands

<!--
Saved commands. Prism only ever COPIES these to the clipboard; it never runs them.

One entry per `## ` heading:

  ## Title
  tags: tag1, tag2             (optional, right after the title)
  One-line description          (optional)
  ```sh
  the command                   (may span several lines)
  ```

Write placeholders as {{name}}; Prism asks for each value before copying.
-->
";

/// Starter entries (spec §8.2). Editable and deletable; never restored.
const COMMANDS_SEED: &str = "
## Listening ports
tags: network
Which process owns each listening TCP port.
```sh
ss -ltnp
```

## Boot errors
tags: logs, systemd
Errors (priority 3 and worse) from the current boot.
```sh
journalctl -p 3 -xb
```

## User service status
tags: systemd
Status of one of your user-level services.
```sh
systemctl --user status {{unit}}
```

## Disk usage
tags: disk
Free space per mounted filesystem.
```sh
df -h
```
";

#[derive(Default)]
pub struct Notes;

impl Module for Notes {
    fn manifest(&self) -> &'static ModuleManifest {
        &MANIFEST
    }

    /// Seed `Commands.md` if missing. The file lives inside the module's
    /// own data dir, so it needs no journal entry (uninstall without
    /// `keep_settings` removes the whole directory).
    fn install(&self, _j: &mut journal::Journal) -> Result<(), String> {
        let d = dir()?;
        fs::create_dir_all(&d).map_err(|e| e.to_string())?;
        ensure_commands_file(&d)
    }

    fn popover_state(&self) -> Value {
        let d = match dir() {
            Ok(d) => d,
            Err(_) => return Value::Null,
        };
        let commands: Vec<CommandEntry> =
            read_commands_in(&d).unwrap_or_default().into_iter().take(8).collect();
        let notes: Vec<NoteMeta> = list_in(&d).unwrap_or_default().into_iter().take(5).collect();
        json!({ "commands": commands, "notes": notes })
    }
}

// ── Types ───────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct NoteMeta {
    /// File stem; `<slug>.md` under the data dir.
    pub slug: String,
    /// First `# ` heading, or the slug when there is none.
    pub title: String,
    /// `true` for `Commands.md`: cannot be deleted or renamed.
    pub protected: bool,
    /// Last modification, Unix seconds.
    pub modified: u64,
    /// File size in bytes.
    pub size: u64,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct CommandEntry {
    /// Slug of the title, made unique within the file (`-2`, `-3`, …).
    pub id: String,
    pub title: String,
    pub tags: Vec<String>,
    pub description: Option<String>,
    /// The command text exactly as written inside the fence. Never executed.
    pub command: String,
    /// `{{name}}` placeholder names in order of first appearance.
    pub placeholders: Vec<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct SearchHit {
    pub slug: String,
    pub title: String,
    /// The first matching line, trimmed around the match.
    pub snippet: String,
}

// ── Paths and helpers ───────────────────────────────────────────────────

fn dir() -> Result<PathBuf, String> {
    journal::data_dir(MANIFEST.id).ok_or_else(|| "no data dir".to_string())
}

/// `~/.local/share/prism/modules/notes/Commands.md`, for other modules
/// (the Launcher) that read the commands notebook.
pub fn commands_path() -> Option<PathBuf> {
    journal::data_dir(MANIFEST.id).map(|d| d.join(format!("{COMMANDS_SLUG}.md")))
}

/// Lowercase, ASCII-alphanumeric words joined by `-`. Empty when the input
/// has no usable characters.
pub fn slugify(s: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for c in s.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
            dash = false;
        } else if !out.is_empty() && !dash {
            out.push('-');
            dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    out
}

/// Refuse anything that could escape the data dir or hit a hidden file.
fn check_slug(slug: &str) -> Result<(), String> {
    if slug.is_empty()
        || slug.starts_with('.')
        || slug.contains('/')
        || slug.contains('\\')
        || slug.contains('\0')
    {
        return Err("invalid note name".into());
    }
    Ok(())
}

fn is_protected(slug: &str) -> bool {
    slug == COMMANDS_SLUG
}

fn note_path(d: &Path, slug: &str) -> Result<PathBuf, String> {
    check_slug(slug)?;
    Ok(d.join(format!("{slug}.md")))
}

/// Temp file in the same directory, then rename: readers (and any sync
/// tool watching the folder) never see a half-written note.
fn write_atomic(path: &Path, content: &str) -> Result<(), String> {
    let parent = path.parent().ok_or("bad path")?;
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let tmp = parent.join(format!(".{name}.tmp-{}", std::process::id()));
    fs::write(&tmp, content).map_err(|e| e.to_string())?;
    fs::rename(&tmp, path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        e.to_string()
    })
}

fn first_heading(content: &str) -> Option<String> {
    content
        .lines()
        .map(str::trim_end)
        .find_map(|l| l.strip_prefix("# ").map(|t| t.trim().to_string()))
        .filter(|t| !t.is_empty())
}

fn meta_for(path: &Path, slug: &str) -> Result<NoteMeta, String> {
    let md = fs::metadata(path).map_err(|e| e.to_string())?;
    let modified = md
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let title = fs::read_to_string(path)
        .ok()
        .and_then(|c| first_heading(&c))
        .unwrap_or_else(|| slug.to_string());
    Ok(NoteMeta { slug: slug.to_string(), title, protected: is_protected(slug), modified, size: md.len() })
}

fn ensure_commands_file(d: &Path) -> Result<(), String> {
    let p = d.join(format!("{COMMANDS_SLUG}.md"));
    if p.is_file() {
        return Ok(());
    }
    write_atomic(&p, &format!("{COMMANDS_HEADER}{COMMANDS_SEED}"))
}

// ── Note operations (directory-parameterised so tests use a temp dir) ───

/// Every `*.md` in the dir: `Commands` first, then most recently modified.
fn list_in(d: &Path) -> Result<Vec<NoteMeta>, String> {
    let rd = match fs::read_dir(d) {
        Ok(rd) => rd,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(e.to_string()),
    };
    let mut out = Vec::new();
    for entry in rd.flatten() {
        let p = entry.path();
        if !p.is_file() || p.extension().and_then(|e| e.to_str()) != Some("md") {
            continue;
        }
        let Some(stem) = p.file_stem().and_then(|s| s.to_str()) else { continue };
        if stem.starts_with('.') {
            continue;
        }
        if let Ok(m) = meta_for(&p, stem) {
            out.push(m);
        }
    }
    out.sort_by(|a, b| {
        b.protected
            .cmp(&a.protected)
            .then(b.modified.cmp(&a.modified))
            .then(a.title.to_lowercase().cmp(&b.title.to_lowercase()))
    });
    Ok(out)
}

fn read_in(d: &Path, slug: &str) -> Result<String, String> {
    let p = note_path(d, slug)?;
    fs::read_to_string(&p).map_err(|e| format!("{slug}: {e}"))
}

fn write_in(d: &Path, slug: &str, content: &str) -> Result<(), String> {
    let p = note_path(d, slug)?;
    write_atomic(&p, content)
}

fn create_in(d: &Path, title: &str) -> Result<NoteMeta, String> {
    let title = title.trim();
    let slug = slugify(title);
    if slug.is_empty() {
        return Err("the title needs at least one letter or digit".into());
    }
    if slug.eq_ignore_ascii_case(COMMANDS_SLUG) {
        return Err("\"Commands\" is reserved for the saved-commands notebook".into());
    }
    let p = note_path(d, &slug)?;
    if p.exists() {
        return Err(format!("a note named \"{slug}\" already exists"));
    }
    write_atomic(&p, &format!("# {title}\n\n"))?;
    meta_for(&p, &slug)
}

fn delete_in(d: &Path, slug: &str) -> Result<(), String> {
    if is_protected(slug) {
        return Err("the Commands notebook cannot be deleted".into());
    }
    let p = note_path(d, slug)?;
    fs::remove_file(&p).map_err(|e| format!("{slug}: {e}"))
}

/// Rename the file and rewrite (or insert) its `# ` title heading.
fn rename_in(d: &Path, slug: &str, new_title: &str) -> Result<NoteMeta, String> {
    if is_protected(slug) {
        return Err("the Commands notebook cannot be renamed".into());
    }
    let new_title = new_title.trim();
    let new_slug = slugify(new_title);
    if new_slug.is_empty() {
        return Err("the title needs at least one letter or digit".into());
    }
    if new_slug.eq_ignore_ascii_case(COMMANDS_SLUG) {
        return Err("\"Commands\" is reserved for the saved-commands notebook".into());
    }
    let from = note_path(d, slug)?;
    let to = note_path(d, &new_slug)?;
    if !from.is_file() {
        return Err(format!("{slug}: not found"));
    }
    if new_slug != slug && to.exists() {
        return Err(format!("a note named \"{new_slug}\" already exists"));
    }
    let content = fs::read_to_string(&from).map_err(|e| e.to_string())?;
    let mut lines: Vec<&str> = content.split_inclusive('\n').collect();
    let heading = format!("# {new_title}\n");
    let new_content = match lines.iter().position(|l| l.starts_with("# ")) {
        Some(i) => {
            lines[i] = &heading;
            lines.concat()
        }
        None => format!("{heading}\n{content}"),
    };
    write_atomic(&to, &new_content)?;
    if new_slug != slug {
        fs::remove_file(&from).map_err(|e| e.to_string())?;
    }
    meta_for(&to, &new_slug)
}

fn search_in(d: &Path, query: &str) -> Result<Vec<SearchHit>, String> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return Ok(vec![]);
    }
    let mut hits = Vec::new();
    for meta in list_in(d)? {
        let Ok(content) = read_in(d, &meta.slug) else { continue };
        let line = content.lines().find(|l| l.to_lowercase().contains(&q));
        let title_match = meta.title.to_lowercase().contains(&q);
        if let Some(l) = line {
            hits.push(SearchHit { slug: meta.slug, title: meta.title, snippet: snippet_of(l, &q) });
        } else if title_match {
            hits.push(SearchHit { slug: meta.slug, title: meta.title, snippet: String::new() });
        }
    }
    Ok(hits)
}

/// Up to ~120 chars of `line` centred on the (lowercase) match.
fn snippet_of(line: &str, q_lower: &str) -> String {
    const WIDTH: usize = 120;
    let line = line.trim();
    if line.chars().count() <= WIDTH {
        return line.to_string();
    }
    let lower = line.to_lowercase();
    let at = lower.find(q_lower).unwrap_or(0);
    let start_char = lower[..at].chars().count().saturating_sub(WIDTH / 3);
    let s: String = line.chars().skip(start_char).take(WIDTH).collect();
    format!("{}{s}…", if start_char > 0 { "…" } else { "" })
}

// ── Commands.md parsing and editing ─────────────────────────────────────

static PLACEHOLDER_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"\{\{\s*([A-Za-z0-9_.-]+)\s*\}\}").unwrap());

/// Placeholder names in `command`, deduplicated, in order of appearance.
pub fn placeholders_of(command: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    PLACEHOLDER_RE
        .captures_iter(command)
        .map(|c| c[1].to_string())
        .filter(|n| seen.insert(n.clone()))
        .collect()
}

fn is_fence(line: &str) -> bool {
    line.trim_start().starts_with("```")
}

/// A `## ` section as a byte range of the source, title line included.
struct RawEntry<'a> {
    start: usize,
    end: usize,
    lines: Vec<&'a str>,
}

/// Split on top-level `## ` headings, honouring code fences so that a `##`
/// inside a command does not start a new entry. Text before the first
/// heading (the header comment) is not an entry.
fn split_entries(md: &str) -> Vec<RawEntry<'_>> {
    let mut out: Vec<RawEntry> = Vec::new();
    let mut in_fence = false;
    let mut offset = 0;
    for raw in md.split_inclusive('\n') {
        let line = raw.trim_end_matches(['\n', '\r']);
        if !in_fence && line.starts_with("## ") {
            if let Some(prev) = out.last_mut() {
                prev.end = offset;
            }
            out.push(RawEntry { start: offset, end: md.len(), lines: vec![line] });
        } else {
            if is_fence(line) {
                in_fence = !in_fence;
            }
            if let Some(cur) = out.last_mut() {
                cur.lines.push(line);
            }
        }
        offset += raw.len();
    }
    out
}

fn parse_entry(e: &RawEntry<'_>, id: String) -> CommandEntry {
    let title = e.lines[0][3..].trim().to_string();
    let mut body = e.lines[1..].iter().copied().peekable();

    // Optional `tags:` line right after the title (blank lines tolerated).
    let mut tags = Vec::new();
    while matches!(body.peek(), Some(l) if l.trim().is_empty()) {
        body.next();
    }
    if let Some(l) = body.peek() {
        let t = l.trim();
        if t.len() >= 5 && t[..5].eq_ignore_ascii_case("tags:") {
            tags = t[5..]
                .split(',')
                .map(|s| s.trim().trim_start_matches('#').to_string())
                .filter(|s| !s.is_empty())
                .collect();
            body.next();
        }
    }

    // Description: everything up to the opening fence.
    let mut desc_lines = Vec::new();
    let mut command = String::new();
    let mut in_fence = false;
    for l in body {
        if !in_fence {
            if is_fence(l) {
                in_fence = true;
                continue;
            }
            if !l.trim().is_empty() {
                desc_lines.push(l.trim());
            }
        } else {
            if is_fence(l) {
                break; // closing fence; anything after it is ignored
            }
            if !command.is_empty() {
                command.push('\n');
            }
            command.push_str(l);
        }
    }

    let description = if desc_lines.is_empty() { None } else { Some(desc_lines.join(" ")) };
    let placeholders = placeholders_of(&command);
    CommandEntry { id, title, tags, description, command, placeholders }
}

fn unique_ids(titles: &[String]) -> Vec<String> {
    let mut seen: HashSet<String> = HashSet::new();
    titles
        .iter()
        .map(|t| {
            let base = match slugify(t) {
                s if s.is_empty() => "command".to_string(),
                s => s,
            };
            let mut id = base.clone();
            let mut n = 2;
            while !seen.insert(id.clone()) {
                id = format!("{base}-{n}");
                n += 1;
            }
            id
        })
        .collect()
}

/// Parse a `Commands.md` document into entries (see the module docs for
/// the format). Never executes anything; pure text processing.
pub fn parse_commands(markdown: &str) -> Vec<CommandEntry> {
    let raw = split_entries(markdown);
    let titles: Vec<String> = raw.iter().map(|e| e.lines[0][3..].trim().to_string()).collect();
    let ids = unique_ids(&titles);
    raw.iter().zip(ids).map(|(e, id)| parse_entry(e, id)).collect()
}

fn read_commands_in(d: &Path) -> Result<Vec<CommandEntry>, String> {
    let p = d.join(format!("{COMMANDS_SLUG}.md"));
    if !p.is_file() {
        return Ok(vec![]);
    }
    let md = fs::read_to_string(&p).map_err(|e| e.to_string())?;
    Ok(parse_commands(&md))
}

/// Serialise one entry in the fixed format.
fn format_entry(title: &str, tags: &[String], description: Option<&str>, command: &str) -> String {
    let mut s = format!("## {}\n", title.trim());
    let tags: Vec<&str> = tags.iter().map(|t| t.trim().trim_start_matches('#')).filter(|t| !t.is_empty()).collect();
    if !tags.is_empty() {
        s.push_str(&format!("tags: {}\n", tags.join(", ")));
    }
    if let Some(d) = description.map(str::trim).filter(|d| !d.is_empty()) {
        s.push_str(&d.replace('\n', " "));
        s.push('\n');
    }
    s.push_str("```sh\n");
    s.push_str(command.trim_matches('\n'));
    s.push_str("\n```\n");
    s
}

fn add_command_in(
    d: &Path,
    title: &str,
    tags: &[String],
    description: Option<&str>,
    command: &str,
) -> Result<(), String> {
    let title = title.trim();
    if title.is_empty() {
        return Err("the command needs a title".into());
    }
    if title.contains('\n') {
        return Err("the title must be a single line".into());
    }
    if command.trim().is_empty() {
        return Err("the command is empty".into());
    }
    if command.contains("```") {
        return Err("the command may not contain ```".into());
    }
    if let Some(desc) = description {
        if is_fence(desc) || desc.trim_start().starts_with("## ") {
            return Err("the description may not start with ``` or ##".into());
        }
    }
    fs::create_dir_all(d).map_err(|e| e.to_string())?;
    ensure_commands_file(d)?;
    let p = d.join(format!("{COMMANDS_SLUG}.md"));
    let mut md = fs::read_to_string(&p).map_err(|e| e.to_string())?;
    if !md.is_empty() && !md.ends_with('\n') {
        md.push('\n');
    }
    if !md.is_empty() && !md.ends_with("\n\n") {
        md.push('\n');
    }
    md.push_str(&format_entry(title, tags, description, command));
    write_atomic(&p, &md)
}

fn delete_command_in(d: &Path, id: &str) -> Result<(), String> {
    let p = d.join(format!("{COMMANDS_SLUG}.md"));
    let md = fs::read_to_string(&p).map_err(|e| e.to_string())?;
    let raw = split_entries(&md);
    let titles: Vec<String> = raw.iter().map(|e| e.lines[0][3..].trim().to_string()).collect();
    let ids = unique_ids(&titles);
    let idx = ids.iter().position(|i| i == id).ok_or_else(|| format!("no command with id \"{id}\""))?;
    let e = &raw[idx];
    let mut out = String::with_capacity(md.len());
    out.push_str(&md[..e.start]);
    out.push_str(&md[e.end..]);
    // Collapse the blank-line run left behind by the removal.
    while out.contains("\n\n\n") {
        out = out.replace("\n\n\n", "\n\n");
    }
    write_atomic(&p, &out)
}

// ── Tauri commands ──────────────────────────────────────────────────────

#[tauri::command]
pub fn notes_list() -> Result<Vec<NoteMeta>, String> {
    list_in(&dir()?)
}

#[tauri::command]
pub fn notes_read(slug: String) -> Result<String, String> {
    read_in(&dir()?, &slug)
}

#[tauri::command]
pub fn notes_write(slug: String, content: String) -> Result<(), String> {
    write_in(&dir()?, &slug, &content)
}

#[tauri::command]
pub fn notes_create(title: String) -> Result<NoteMeta, String> {
    create_in(&dir()?, &title)
}

#[tauri::command]
pub fn notes_delete(slug: String) -> Result<(), String> {
    delete_in(&dir()?, &slug)
}

#[tauri::command]
pub fn notes_rename(slug: String, new_title: String) -> Result<NoteMeta, String> {
    rename_in(&dir()?, &slug, &new_title)
}

/// Parsed entries of `Commands.md`. Read-only; nothing is executed.
#[tauri::command]
pub fn notes_commands() -> Result<Vec<CommandEntry>, String> {
    read_commands_in(&dir()?)
}

#[tauri::command]
pub fn notes_add_command(
    title: String,
    tags: Vec<String>,
    description: Option<String>,
    command: String,
) -> Result<(), String> {
    add_command_in(&dir()?, &title, &tags, description.as_deref(), &command)
}

#[tauri::command]
pub fn notes_delete_command(id: String) -> Result<(), String> {
    delete_command_in(&dir()?, &id)
}

#[tauri::command]
pub fn notes_search(query: String) -> Result<Vec<SearchHit>, String> {
    search_in(&dir()?, &query)
}

// ── Tests ───────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static N: AtomicUsize = AtomicUsize::new(0);

    fn tmp() -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "prism-notes-test-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    const SAMPLE: &str = "# Commands\n\n<!-- header -->\n\n\
## Listening ports\ntags: network, #ss\nWhich process owns a port.\n```sh\nss -ltnp\n```\n\n\
## No tags\n```sh\necho {{a}} {{ b }} {{a}}\n## not a heading\n```\n\n\
## Listening ports\n```sh\nss -ltnp | grep {{port}}\n```\ntrailing text\n";

    #[test]
    fn slugify_basic() {
        assert_eq!(slugify("Hello, World!"), "hello-world");
        assert_eq!(slugify("  --x--  "), "x");
        assert_eq!(slugify("!!!"), "");
    }

    #[test]
    fn parse_entries_tags_placeholders_and_fenced_headings() {
        let c = parse_commands(SAMPLE);
        assert_eq!(c.len(), 3);
        assert_eq!(c[0].id, "listening-ports");
        assert_eq!(c[0].title, "Listening ports");
        assert_eq!(c[0].tags, vec!["network", "ss"]);
        assert_eq!(c[0].description.as_deref(), Some("Which process owns a port."));
        assert_eq!(c[0].command, "ss -ltnp");
        assert!(c[0].placeholders.is_empty());

        assert_eq!(c[1].id, "no-tags");
        assert!(c[1].tags.is_empty());
        assert_eq!(c[1].description, None);
        assert_eq!(c[1].command, "echo {{a}} {{ b }} {{a}}\n## not a heading");
        assert_eq!(c[1].placeholders, vec!["a", "b"]);

        assert_eq!(c[2].id, "listening-ports-2");
        assert_eq!(c[2].placeholders, vec!["port"]);
    }

    #[test]
    fn parse_empty_and_headerless() {
        assert!(parse_commands("").is_empty());
        assert!(parse_commands("# just a title\nno entries\n").is_empty());
        let c = parse_commands("## Only heading\n");
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].command, "");
    }

    #[test]
    fn add_then_delete_round_trip() {
        let d = tmp();
        add_command_in(&d, "Disk", &["disk".into(), "#fs".into()], Some("Free space"), "df -h\n").unwrap();
        add_command_in(&d, "Disk", &[], None, "du -sh {{dir}}").unwrap();
        let c = read_commands_in(&d).unwrap();
        // Seed entries come first, then the two we added.
        let ours: Vec<&CommandEntry> = c.iter().filter(|e| e.title == "Disk").collect();
        assert_eq!(ours.len(), 2);
        assert_eq!(ours[0].id, "disk");
        assert_eq!(ours[0].tags, vec!["disk", "fs"]);
        assert_eq!(ours[0].description.as_deref(), Some("Free space"));
        assert_eq!(ours[0].command, "df -h");
        assert_eq!(ours[1].id, "disk-2");
        assert_eq!(ours[1].placeholders, vec!["dir"]);

        // The written text matches the fixed format exactly.
        let md = fs::read_to_string(d.join("Commands.md")).unwrap();
        assert!(md.contains("## Disk\ntags: disk, fs\nFree space\n```sh\ndf -h\n```\n"));

        delete_command_in(&d, "disk").unwrap();
        let c = read_commands_in(&d).unwrap();
        let ours: Vec<&CommandEntry> = c.iter().filter(|e| e.title == "Disk").collect();
        assert_eq!(ours.len(), 1);
        assert_eq!(ours[0].id, "disk");
        assert_eq!(ours[0].command, "du -sh {{dir}}");
        assert!(delete_command_in(&d, "nope").is_err());
        assert!(!fs::read_to_string(d.join("Commands.md")).unwrap().contains("\n\n\n"));
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn add_command_validation() {
        let d = tmp();
        assert!(add_command_in(&d, "", &[], None, "x").is_err());
        assert!(add_command_in(&d, "t", &[], None, "  ").is_err());
        assert!(add_command_in(&d, "t", &[], None, "echo ```").is_err());
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn notes_crud_and_protection() {
        let d = tmp();
        ensure_commands_file(&d).unwrap();
        let m = create_in(&d, "Shopping List").unwrap();
        assert_eq!(m.slug, "shopping-list");
        assert_eq!(m.title, "Shopping List");
        assert!(!m.protected);
        assert!(create_in(&d, "shopping list").is_err(), "duplicate slug refused");
        assert!(create_in(&d, "commands").is_err(), "reserved name refused");
        assert!(create_in(&d, "???").is_err());

        write_in(&d, "shopping-list", "# Shopping List\n\nmilk\n").unwrap();
        assert_eq!(read_in(&d, "shopping-list").unwrap(), "# Shopping List\n\nmilk\n");
        assert!(read_in(&d, "../etc/passwd").is_err());
        assert!(write_in(&d, ".hidden", "x").is_err());

        let list = list_in(&d).unwrap();
        assert_eq!(list[0].slug, COMMANDS_SLUG);
        assert!(list[0].protected);
        assert_eq!(list[1].slug, "shopping-list");

        let hits = search_in(&d, "MILK").unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].snippet, "milk");
        assert!(search_in(&d, "   ").unwrap().is_empty());

        let r = rename_in(&d, "shopping-list", "Groceries").unwrap();
        assert_eq!(r.slug, "groceries");
        assert_eq!(read_in(&d, "groceries").unwrap(), "# Groceries\n\nmilk\n");
        assert!(!d.join("shopping-list.md").exists());
        assert!(rename_in(&d, COMMANDS_SLUG, "x").is_err());
        assert!(delete_in(&d, COMMANDS_SLUG).is_err());

        delete_in(&d, "groceries").unwrap();
        assert_eq!(list_in(&d).unwrap().len(), 1);
        // No temp files left behind.
        assert!(fs::read_dir(&d).unwrap().flatten().all(|e| !e.file_name().to_string_lossy().contains(".tmp-")));
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn seed_parses() {
        let c = parse_commands(&format!("{COMMANDS_HEADER}{COMMANDS_SEED}"));
        assert_eq!(c.len(), 4);
        assert_eq!(c[2].placeholders, vec!["unit"]);
    }
}
