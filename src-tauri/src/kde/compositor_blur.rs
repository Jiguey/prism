//! The **actual** root cause of the "blur" artifact reported live in the
//! panel/dock transparency feature, found 2026-08-27 after `panel_theme`'s
//! SVG-side fixes (protecting `mask-*` and `shadow-*` elements, then a
//! dedicated Blur/Haze slider scaling `shadow-*` down to 0) still didn't
//! make it go away: KWin's own `blur` compositor effect renders real
//! Gaussian blur behind any translucent panel, entirely independent of
//! `panel_theme`'s SVG opacity work — confirmed by force-unloading it live
//! and comparing screenshots (wallpaper stars went from soft/hazy to
//! sharp and crisp through the same panel, same SVG, same opacity).
//!
//! **Why the earlier "disable Blur in Desktop Effects" attempt looked like
//! it did nothing**: writing `kwinrc`'s `[Plugins] blurEnabled=false` and
//! sending KWin's generic `org.kde.KWin.reconfigure()` signal does *not*
//! reliably unload an already-loaded effect — confirmed live, `blur`
//! stayed in `org.kde.kwin.Effects.loadedEffects` afterward regardless.
//! The config file and the live compositor state can simply disagree.
//! `org.kde.kwin.Effects.unloadEffect`/`loadEffect` (this module) act on
//! the running compositor immediately; `kwinrc` is still written too so
//! the setting survives a KWin restart.
//!
//! **Graduated strength, not just on/off.** KWin's blur effect config
//! plugin (`kwin_blur_config.so`) confirmed real, KConfigXT-backed
//! `BlurStrength`/`NoiseStrength` integer settings behind an actual
//! slider in its own UI (`strings` on the plugin shows `kcfg_BlurStrength`
//! wired to `QAbstractSlider::setMinimum`/`setMaximum`) — not guessed.
//! The exact compiled-in min/max/default couldn't be read as text (no
//! shipped `.kcfg` file on this system, values are compiled into the
//! plugin), so verified empirically instead: wrote `BlurStrength` to `1`
//! then `15`, took a screenshot after each with `reconfigureEffect`, and
//! pixel-diffed them. Differences landed almost entirely inside the
//! translucent panel strip (~3% of pixels) and were essentially absent
//! from the opaque browser chrome directly below it — the right control
//! group, confirming this is a real, live-adjustable lever and not a
//! no-op. `1..=15` is used as the working range based on that test.

use std::process::Command;

const EFFECT_NAME: &str = "blur";
const MAX_BLUR_STRENGTH: u8 = 15;
/// KWin's own compiled-in default when `BlurStrength` has never been
/// written — used as `get_strength_percent`'s fallback so a theme Prism
/// has never touched reads back a sensible mid-range percent rather than
/// 0. Not independently confirmed as an exact literal (no shipped kcfg to
/// read it from), but matches this system's own visually-unremarkable
/// out-of-the-box blur before any Prism changes.
const DEFAULT_BLUR_STRENGTH: u8 = 5;

fn qdbus(args: &[&str]) -> Result<String, String> {
    let output = Command::new("qdbus6").args(args).output().map_err(|e| e.to_string())?;
    if !output.status.success() {
        return Err(format!(
            "qdbus6 {args:?} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

/// Whether KWin's blur effect is loaded **right now** — the live truth,
/// not just what `kwinrc` says (they can disagree, see module doc).
pub fn is_loaded() -> bool {
    qdbus(&[
        "org.kde.KWin",
        "/Effects",
        "org.kde.kwin.Effects.isEffectLoaded",
        EFFECT_NAME,
    ])
    .map(|s| s == "true")
    .unwrap_or(false)
}

/// Enables or disables KWin's blur-behind-translucent-surfaces effect,
/// both persistently (`kwinrc`, survives a KWin restart) and live
/// (explicit load/unload over DBus — `reconfigure()` alone was confirmed
/// live not to unload an already-loaded effect).
pub fn set_enabled(enabled: bool) -> Result<(), String> {
    if !crate::kde::config::write(
        "kwinrc",
        "Plugins",
        "blurEnabled",
        if enabled { "true" } else { "false" },
    ) {
        return Err("kwriteconfig6 failed writing kwinrc [Plugins] blurEnabled".to_string());
    }

    let method = if enabled { "loadEffect" } else { "unloadEffect" };
    qdbus(&[
        "org.kde.KWin",
        "/Effects",
        &format!("org.kde.kwin.Effects.{method}"),
        EFFECT_NAME,
    ])?;
    Ok(())
}

/// Sets the blur radius as a 0-100 percent, mapped onto KWin's own
/// `1..=MAX_BLUR_STRENGTH` scale (floored at 1 for any `percent > 0` so a
/// small nonzero percent doesn't round down to a no-op strength — 0 is
/// reserved for "effect fully unloaded", handled by `set_enabled`
/// instead). Writes `kwinrc` and sends `reconfigureEffect` — unlike
/// load/unload, changing an *already-loaded* effect's own config value
/// does take effect live via this signal (confirmed empirically, see
/// module doc); it's only the load state itself that `reconfigure()`
/// doesn't touch.
pub fn set_strength(percent: u8) -> Result<(), String> {
    let percent = percent.min(100);
    let scaled = (percent as u32 * MAX_BLUR_STRENGTH as u32 + 50) / 100;
    let strength = if percent > 0 { scaled.max(1) } else { 0 }.min(MAX_BLUR_STRENGTH as u32) as u8;

    if !crate::kde::config::write("kwinrc", "Effect-blur", "BlurStrength", &strength.to_string()) {
        return Err("kwriteconfig6 failed writing kwinrc [Effect-blur] BlurStrength".to_string());
    }
    qdbus(&[
        "org.kde.KWin",
        "/Effects",
        "org.kde.kwin.Effects.reconfigureEffect",
        EFFECT_NAME,
    ])?;
    Ok(())
}

/// Current blur radius as a 0-100 percent, the inverse of `set_strength`.
/// Falls back to `DEFAULT_BLUR_STRENGTH` (not 0) when `BlurStrength` has
/// never been written — an untouched theme still has *some* default blur
/// radius once the effect is loaded, not none.
pub fn get_strength_percent() -> u8 {
    let strength: u8 = crate::kde::config::read("kwinrc", "Effect-blur", "BlurStrength")
        .and_then(|s| s.parse().ok())
        .unwrap_or(DEFAULT_BLUR_STRENGTH);
    ((strength as u32 * 100 + (MAX_BLUR_STRENGTH as u32 / 2)) / MAX_BLUR_STRENGTH as u32).min(100) as u8
}
