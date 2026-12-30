//! Per-module change journal (spec §3.2): every system mutation a module
//! makes is appended to `~/.local/state/prism/modules/<id>/journal.jsonl`
//! with enough information to reverse it. Uninstall replays it backwards.
//!
//! This is the only write path modules may use for anything outside their
//! own data directory.

use serde::{Deserialize, Serialize};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Entry {
    /// A file Prism created that did not exist before.
    FileCreated { path: String },
    /// A file Prism overwrote; `backup` holds the original bytes.
    FileReplaced { path: String, backup: String },
    /// A directory Prism created (removed on revert only if empty).
    DirCreated { path: String },
    /// A KConfig key Prism set; `previous` of `None` means it was unset.
    KConfigKey { file: String, group: String, key: String, previous: Option<String> },
    /// A managed block inside a user-owned text file, delimited by markers.
    ManagedBlock { path: String, start_marker: String, end_marker: String },
}

pub struct Journal {
    id: String,
    dir: PathBuf,
    entries: Vec<Entry>,
}

pub fn state_dir(id: &str) -> Option<PathBuf> {
    Some(dirs::state_dir()?.join("prism").join("modules").join(id))
}

pub fn data_dir(id: &str) -> Option<PathBuf> {
    Some(dirs::data_dir()?.join("prism").join("modules").join(id))
}

pub fn remove_data_dir(id: &str) {
    if let Some(d) = data_dir(id) {
        let _ = fs::remove_dir_all(d);
    }
}

impl Journal {
    pub fn open(id: &str) -> Result<Self, String> {
        let dir = state_dir(id).ok_or("no state dir")?;
        let file = dir.join("journal.jsonl");
        let entries = fs::read_to_string(&file)
            .map(|s| s.lines().filter_map(|l| serde_json::from_str(l).ok()).collect())
            .unwrap_or_default();
        Ok(Self { id: id.to_string(), dir, entries })
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub fn ensure_dirs(&self) -> Result<(), String> {
        fs::create_dir_all(&self.dir).map_err(|e| e.to_string())?;
        if let Some(d) = data_dir(&self.id) {
            fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    fn append(&mut self, e: Entry) -> Result<(), String> {
        fs::create_dir_all(&self.dir).map_err(|e| e.to_string())?;
        let mut f = OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.dir.join("journal.jsonl"))
            .map_err(|e| e.to_string())?;
        writeln!(f, "{}", serde_json::to_string(&e).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
        self.entries.push(e);
        Ok(())
    }

    fn backup_path(&self, path: &Path) -> PathBuf {
        let stamp = chrono::Utc::now().format("%Y%m%d%H%M%S%3f");
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        self.dir.join("backups").join(format!("{stamp}-{name}"))
    }

    /// Write `contents` to `path`, journaling whether the file existed.
    pub fn write_file(&mut self, path: &Path, contents: &[u8]) -> Result<(), String> {
        if path.is_file() {
            // Only journal the *first* replacement so revert restores the
            // pre-Prism original, not an intermediate Prism write.
            let p = path.to_string_lossy().into_owned();
            let already = self.entries.iter().any(|e| matches!(e,
                Entry::FileReplaced { path: q, .. } | Entry::FileCreated { path: q } if *q == p));
            if !already {
                let backup = self.backup_path(path);
                fs::create_dir_all(backup.parent().unwrap()).map_err(|e| e.to_string())?;
                fs::copy(path, &backup).map_err(|e| e.to_string())?;
                self.append(Entry::FileReplaced { path: p, backup: backup.to_string_lossy().into_owned() })?;
            }
        } else {
            if let Some(parent) = path.parent() {
                self.create_dir_all(parent)?;
            }
            self.append(Entry::FileCreated { path: path.to_string_lossy().into_owned() })?;
        }
        fs::write(path, contents).map_err(|e| e.to_string())
    }

    /// Create every missing ancestor, journaling each one Prism creates.
    pub fn create_dir_all(&mut self, dir: &Path) -> Result<(), String> {
        let mut missing = Vec::new();
        let mut cur = Some(dir);
        while let Some(d) = cur {
            if d.exists() { break; }
            missing.push(d.to_path_buf());
            cur = d.parent();
        }
        for d in missing.into_iter().rev() {
            fs::create_dir(&d).map_err(|e| e.to_string())?;
            self.append(Entry::DirCreated { path: d.to_string_lossy().into_owned() })?;
        }
        Ok(())
    }

    /// Set a KConfig key, journaling the previous value once.
    pub fn set_kconfig(&mut self, file: &str, group: &str, key: &str, value: &str) -> Result<(), String> {
        let already = self.entries.iter().any(|e| matches!(e,
            Entry::KConfigKey { file: f, group: g, key: k, .. } if f == file && g == group && k == key));
        if !already {
            let previous = crate::kde::config::read(file, group, key);
            self.append(Entry::KConfigKey {
                file: file.into(), group: group.into(), key: key.into(), previous,
            })?;
        }
        if crate::kde::config::write(file, group, key, value) { Ok(()) } else { Err(format!("failed to write {file}/{group}/{key}")) }
    }

    /// Insert or replace a marker-delimited block in a user-owned text file
    /// (e.g. a terminal config). Revert removes exactly the block.
    pub fn set_managed_block(&mut self, path: &Path, start: &str, end: &str, body: &str) -> Result<(), String> {
        let existing = fs::read_to_string(path).unwrap_or_default();
        let block = format!("{start}\n{body}\n{end}\n");
        let new = match (existing.find(start), existing.find(end)) {
            (Some(s), Some(e)) if e > s => {
                let e_end = e + end.len();
                let tail = existing[e_end..].trim_start_matches('\n');
                format!("{}{}{}", &existing[..s], block, tail)
            }
            _ => {
                let mut out = existing.clone();
                if !out.is_empty() && !out.ends_with('\n') { out.push('\n'); }
                out.push_str(&block);
                out
            }
        };
        let p = path.to_string_lossy().into_owned();
        let already = self.entries.iter().any(|e| matches!(e,
            Entry::ManagedBlock { path: q, .. } if *q == p));
        if !path.exists() {
            if let Some(parent) = path.parent() { self.create_dir_all(parent)?; }
            self.append(Entry::FileCreated { path: p.clone() })?;
        } else if !already {
            self.append(Entry::ManagedBlock { path: p, start_marker: start.into(), end_marker: end.into() })?;
        }
        fs::write(path, new).map_err(|e| e.to_string())
    }

    /// Replay the journal in reverse and truncate it.
    pub fn revert_all(&mut self) -> Result<(), String> {
        let mut errors = Vec::new();
        for e in self.entries.iter().rev() {
            if let Err(err) = revert(e) {
                errors.push(err);
            }
        }
        self.entries.clear();
        let _ = fs::remove_file(self.dir.join("journal.jsonl"));
        let _ = fs::remove_dir_all(self.dir.join("backups"));
        if errors.is_empty() { Ok(()) } else { Err(errors.join("; ")) }
    }
}

fn revert(e: &Entry) -> Result<(), String> {
    match e {
        Entry::FileCreated { path } => {
            let p = Path::new(path);
            if p.exists() { fs::remove_file(p).map_err(|e| format!("{path}: {e}"))?; }
            Ok(())
        }
        Entry::FileReplaced { path, backup } => {
            fs::copy(backup, path).map(|_| ()).map_err(|e| format!("{path}: {e}"))
        }
        Entry::DirCreated { path } => {
            let _ = fs::remove_dir(path); // only if empty, by design
            Ok(())
        }
        Entry::KConfigKey { file, group, key, previous } => {
            let ok = match previous {
                Some(v) => crate::kde::config::write(file, group, key, v),
                None => crate::kde::config::delete(file, group, key),
            };
            if ok { Ok(()) } else { Err(format!("could not restore {file}/{group}/{key}")) }
        }
        Entry::ManagedBlock { path, start_marker, end_marker } => {
            let Ok(existing) = fs::read_to_string(path) else { return Ok(()) };
            if let (Some(s), Some(e)) = (existing.find(start_marker.as_str()), existing.find(end_marker.as_str())) {
                if e > s {
                    let e_end = e + end_marker.len();
                    let tail = existing[e_end..].trim_start_matches('\n');
                    let new = format!("{}{}", &existing[..s], tail);
                    fs::write(path, new).map_err(|e| format!("{path}: {e}"))?;
                }
            }
            Ok(())
        }
    }
}
