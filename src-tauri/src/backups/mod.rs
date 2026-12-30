//! Timestamped backups, taken before every KDE config write (spec §23).
//! One directory per change event, matching the spec's example layout:
//! `~/.config/prism/backups/<timestamp>/`.

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConfigSnapshot {
    pub file: String,
    pub group: String,
    pub key: String,
    /// `None` means the key was unset (at its KDE default) before this
    /// snapshot — restoring it means deleting the key, not writing a value.
    pub previous_value: Option<String>,
}

fn backups_root() -> Option<PathBuf> {
    Some(dirs::config_dir()?.join("prism").join("backups"))
}

fn timestamp() -> String {
    chrono::Utc::now().format("%Y-%m-%d-%H%M%S").to_string()
}

/// Snapshots a KConfig key's current value before Prism changes it.
/// Returns the backup directory on success; `None` means the backup could
/// not be written, and callers must refuse to apply the change rather than
/// write blind (spec §23: backup always precedes apply).
pub fn snapshot_config_key(file: &str, group: &str, key: &str) -> Option<PathBuf> {
    let dir = backups_root()?.join(timestamp());
    fs::create_dir_all(&dir).ok()?;

    let snapshot = ConfigSnapshot {
        file: file.to_string(),
        group: group.to_string(),
        key: key.to_string(),
        previous_value: crate::kde::config::read(file, group, key),
    };

    let path = dir.join(format!("{file}.{group}.{key}.json"));
    fs::write(&path, serde_json::to_string_pretty(&snapshot).ok()?).ok()?;
    Some(dir)
}

/// Same as `snapshot_config_key`, but for a batch of keys that change
/// together (e.g. all the keys of one window rule) — one backup directory
/// for the whole batch rather than one per key, matching the "batch, then
/// invalidate/backup once" pattern spec §17.3 establishes for icon caches.
pub fn snapshot_config_keys(entries: &[(&str, &str, &str)]) -> Option<PathBuf> {
    let dir = backups_root()?.join(timestamp());
    fs::create_dir_all(&dir).ok()?;

    for (file, group, key) in entries {
        let snapshot = ConfigSnapshot {
            file: file.to_string(),
            group: group.to_string(),
            key: key.to_string(),
            previous_value: crate::kde::config::read(file, group, key),
        };
        let path = dir.join(format!("{file}.{group}.{key}.json"));
        fs::write(&path, serde_json::to_string_pretty(&snapshot).ok()?).ok()?;
    }

    Some(dir)
}

/// Finds the most recent snapshot of a specific key, scanning backup
/// directories newest-first (timestamped directory names sort
/// lexicographically). Used by features that need to restore "whatever the
/// user had before Prism touched this", not a hardcoded default.
pub fn latest_snapshot(file: &str, group: &str, key: &str) -> Option<ConfigSnapshot> {
    let root = backups_root()?;
    let mut dirs: Vec<_> = fs::read_dir(&root).ok()?.filter_map(|e| e.ok()).collect();
    dirs.sort_by_key(|e| std::cmp::Reverse(e.file_name()));

    let target_name = format!("{file}.{group}.{key}.json");
    for entry in dirs {
        let candidate = entry.path().join(&target_name);
        if let Ok(contents) = fs::read_to_string(&candidate) {
            if let Ok(snapshot) = serde_json::from_str(&contents) {
                return Some(snapshot);
            }
        }
    }
    None
}

/// Backs up a whole file (not a KConfig key) before Prism overwrites or
/// replaces it — e.g. a `.desktop` override that might clobber something
/// the user had placed there themselves before Prism ever ran. Only writes
/// a backup if the file actually exists; a missing file needs no backup
/// (there's nothing to lose). Returns the backup file's path.
pub fn snapshot_file(path: &Path) -> Option<PathBuf> {
    if !path.is_file() {
        return None;
    }
    let dir = backups_root()?.join(timestamp());
    fs::create_dir_all(&dir).ok()?;
    let name = path.file_name()?;
    let dest = dir.join(name);
    fs::copy(path, &dest).ok()?;
    Some(dest)
}

/// Restores a previously snapshotted key: writes back the recorded value,
/// or deletes the key if it was unset before the snapshot.
pub fn restore(snapshot: &ConfigSnapshot) -> bool {
    match &snapshot.previous_value {
        Some(value) => {
            crate::kde::config::write(&snapshot.file, &snapshot.group, &snapshot.key, value)
        }
        None => crate::kde::config::delete(&snapshot.file, &snapshot.group, &snapshot.key),
    }
}
