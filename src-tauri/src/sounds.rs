//! System sound event browser/preview — the audio equivalent of the icon
//! category browsers (`icons::folders`/`icons::mimetypes`): a curated set
//! of well-known event names, resolved against the active sound theme,
//! each previewable with one click, replaceable/resettable the same way
//! `icons::folders`/`icons::mimetypes` override theme-wide icon slots.
//!
//! KDE follows the freedesktop.org sound theme spec: named events (e.g.
//! `audio-volume-change`) resolve to a file under
//! `<sound-theme>/stereo/<event>.oga` (or `.wav`), the exact same
//! name-resolves-through-a-theme-with-fallback shape icon themes use.
//! Confirmed live: `audio-volume-change` — the event the request
//! specifically asked for ("the sound made when clicking the volume up
//! and volume down buttons") — exists in both sound themes installed on
//! this system (`freedesktop`, `ocean`), and every other event name in
//! `SOUND_EVENTS` was checked against the real `freedesktop` theme's own
//! file listing before being added, not guessed.
//!
//! Playback goes through `canberra-gtk-play -i <event>` — libcanberra's
//! own event-sound player, which does the theme+fallback resolution
//! itself (confirmed live: exit 0 and audible for a real event, exit 1
//! with "File or data not found" for a fake one) — rather than resolving
//! a file path ourselves and playing that directly, so preview audio
//! always matches whatever KDE's own components would actually play for
//! that event.
//!
//! **Only one preview plays at a time.** The *current* player's `Child`
//! handle is tracked in a single process-wide slot, which
//! `play_sound_event` kills before starting a new one — clicking any
//! tile always stops whatever was previously playing first.

use crate::backups;
use crate::kde::config;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Mutex, OnceLock};

/// (event id, display label) — order matches the UI. `audio-volume-change`
/// first, per the request.
const SOUND_EVENTS: &[(&str, &str)] = &[
    ("audio-volume-change", "Volume Up/Down"),
    ("bell", "Bell"),
    ("dialog-error", "Error"),
    ("dialog-warning", "Warning"),
    ("dialog-information", "Information"),
    ("complete", "Task Complete"),
    ("message", "New Message"),
    ("message-new-instant", "New Instant Message"),
    ("device-added", "Device Connected"),
    ("device-removed", "Device Disconnected"),
    ("power-plug", "Power Plugged In"),
    ("power-unplug", "Power Unplugged"),
    ("network-connectivity-established", "Network Connected"),
    ("network-connectivity-lost", "Network Disconnected"),
    ("screen-capture", "Screenshot Taken"),
    ("trash-empty", "Trash Emptied"),
    ("service-login", "Login"),
    ("service-logout", "Logout"),
    ("alarm-clock-elapsed", "Alarm"),
    ("camera-shutter", "Camera Shutter"),
    ("phone-incoming-call", "Incoming Call"),
    ("phone-outgoing-calling", "Outgoing Call"),
    ("phone-outgoing-busy", "Line Busy"),
    ("suspend-error", "Suspend Error"),
    ("window-attention", "Window Attention"),
    ("window-question", "Window Question"),
    ("audio-test-signal", "Audio Test Signal"),
];

/// Extensions checked both when *resolving* an event (does a file already
/// exist) and when *overriding* one (which stale variant to remove so
/// exactly one file resolves afterward) — `oga`/`wav` are what this
/// system's two installed sound themes actually use; `ogg`/`mp3` added so
/// a user-picked replacement file doesn't need converting first.
const SOUND_EXTENSIONS: &[&str] = &["oga", "ogg", "wav", "mp3"];

#[derive(Debug, Clone, Serialize)]
pub struct SoundEvent {
    pub id: String,
    pub label: String,
    /// Whether a real file resolves for this event in the active sound
    /// theme (or its fallback) — the frontend should disable/grey out
    /// the preview button rather than let a click silently do nothing.
    pub available: bool,
    /// Whether a Prism-created local override is currently shadowing the
    /// theme's own file for this event — computed by checking for the
    /// local file directly, same as every other override category's
    /// `overridden` field, so it can't drift out of sync with reality.
    pub overridden: bool,
}

fn active_theme_name() -> String {
    config::read("kdeglobals", "Sounds", "Theme")
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "freedesktop".to_string())
}

fn sound_search_roots() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(data_dir) = dirs::data_dir() {
        dirs.push(data_dir.join("sounds"));
    }
    dirs.push(PathBuf::from("/usr/share/sounds"));
    dirs
}

fn local_theme_dir(theme: &str) -> Option<PathBuf> {
    Some(dirs::data_dir()?.join("sounds").join(theme).join("stereo"))
}

/// Whether `event_id` resolves to a real file for `theme`, checking local
/// before system dirs. Falls back to the `freedesktop` theme — the
/// universal base every sound theme is expected to inherit from — if
/// `theme` itself doesn't have it and isn't already `freedesktop`,
/// mirroring icon theme fallback.
fn resolve_sound(theme: &str, event_id: &str) -> bool {
    for root in sound_search_roots() {
        for ext in SOUND_EXTENSIONS {
            if root.join(theme).join("stereo").join(format!("{event_id}.{ext}")).is_file() {
                return true;
            }
        }
    }
    if theme != "freedesktop" {
        return resolve_sound("freedesktop", event_id);
    }
    false
}

fn has_local_override(theme: &str, event_id: &str) -> bool {
    let Some(dir) = local_theme_dir(theme) else { return false };
    SOUND_EXTENSIONS.iter().any(|ext| dir.join(format!("{event_id}.{ext}")).is_file())
}

pub fn discover_sound_events() -> Vec<SoundEvent> {
    let theme = active_theme_name();
    SOUND_EVENTS
        .iter()
        .map(|(id, label)| SoundEvent {
            id: id.to_string(),
            label: label.to_string(),
            available: resolve_sound(&theme, id),
            overridden: has_local_override(&theme, id),
        })
        .collect()
}

fn current_player() -> &'static Mutex<Option<Child>> {
    static PLAYER: OnceLock<Mutex<Option<Child>>> = OnceLock::new();
    PLAYER.get_or_init(|| Mutex::new(None))
}

/// Kills whatever's currently playing, if anything — shared by both
/// starting a new preview (implicit pause of the old one) and an
/// explicit pause click. `wait()` after `kill()` reaps the process so it
/// doesn't stick around as a zombie.
fn stop_current() {
    if let Ok(mut guard) = current_player().lock() {
        if let Some(mut child) = guard.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// Starts a preview, stopping any other preview already playing first —
/// "if another is clicked, any playing is paused" from the request.
pub fn play_sound_event(event_id: &str) -> Result<(), String> {
    eprintln!("[sounds] play_sound_event({event_id}) called");
    if !SOUND_EVENTS.iter().any(|(id, _)| *id == event_id) {
        return Err(format!("unknown sound event: {event_id}"));
    }
    stop_current();
    let child = Command::new("canberra-gtk-play")
        .args(["-i", event_id])
        .stdin(Stdio::null())
        .spawn()
        .map_err(|e| {
            eprintln!("[sounds] spawn failed: {e}");
            e.to_string()
        })?;
    eprintln!("[sounds] spawned pid={}", child.id());
    *current_player().lock().map_err(|e| e.to_string())? = Some(child);
    Ok(())
}

fn looks_like_audio(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| SOUND_EXTENSIONS.contains(&e.to_lowercase().as_str()))
        .unwrap_or(false)
}

/// Replaces one event's sound, theme-wide — the same Rule-1 shape
/// `icons::folders`/`icons::mimetypes` use (a local file shadowing the
/// active theme's own, via XDG precedence), just for `~/.local/share/
/// sounds/<theme>/stereo/` instead of an icon theme's `<category>/
/// scalable/`. Removes any other-extension variant of this event first
/// (backed up via `backups::snapshot_file`, spec §23) so exactly one file
/// resolves for it afterward — otherwise a `.wav` override could sit
/// alongside a pre-existing `.oga` and leave which one actually plays up
/// to file-lookup order, not the user's choice.
pub fn override_sound_event(event_id: &str, source: &Path) -> Result<(), String> {
    if !SOUND_EVENTS.iter().any(|(id, _)| *id == event_id) {
        return Err(format!("unknown sound event: {event_id}"));
    }
    if !source.is_file() {
        return Err("source file does not exist".to_string());
    }
    if !looks_like_audio(source) {
        return Err("selected file doesn't look like an audio file (expected .oga/.ogg/.wav/.mp3)".to_string());
    }

    let theme = active_theme_name();
    let dir = local_theme_dir(&theme).ok_or("could not resolve local sounds directory")?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;

    for ext in SOUND_EXTENSIONS {
        let existing = dir.join(format!("{event_id}.{ext}"));
        if existing.is_file() {
            backups::snapshot_file(&existing);
            let _ = std::fs::remove_file(&existing);
        }
    }

    let ext = source.extension().and_then(|e| e.to_str()).unwrap_or("oga").to_lowercase();
    let dest = dir.join(format!("{event_id}.{ext}"));
    std::fs::copy(source, &dest).map_err(|e| e.to_string())?;
    Ok(())
}

/// Removes a Prism-created local override, restoring whatever the theme
/// resolves to naturally (its own file, or the `freedesktop` fallback) —
/// same as every other category's Rule-1 reset: delete the local
/// shadowing file(s), nothing to restore-from since XDG precedence
/// reveals the original the moment the local copy is gone.
pub fn reset_sound_event(event_id: &str) -> Result<(), String> {
    let theme = active_theme_name();
    let Some(dir) = local_theme_dir(&theme) else { return Ok(()) };
    for ext in SOUND_EXTENSIONS {
        let _ = std::fs::remove_file(dir.join(format!("{event_id}.{ext}")));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn volume_change_is_first_per_the_request() {
        assert_eq!(SOUND_EVENTS[0].0, "audio-volume-change");
    }

    #[test]
    fn no_duplicate_event_ids() {
        let mut ids: Vec<&str> = SOUND_EVENTS.iter().map(|(id, _)| *id).collect();
        let original_len = ids.len();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), original_len, "duplicate sound event id in SOUND_EVENTS");
    }

    #[test]
    fn play_rejects_unknown_event_ids() {
        assert!(play_sound_event("not-a-real-event").is_err());
    }

    #[test]
    fn override_rejects_unknown_event_ids() {
        assert!(override_sound_event("not-a-real-event", Path::new("/dev/null")).is_err());
    }

    #[test]
    fn override_rejects_non_audio_extensions() {
        assert!(!looks_like_audio(Path::new("icon.svg")));
        assert!(looks_like_audio(Path::new("click.oga")));
        assert!(looks_like_audio(Path::new("click.WAV")));
    }
}
