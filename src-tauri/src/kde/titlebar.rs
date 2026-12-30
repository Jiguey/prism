//! Title bar and window shadow controls for the stock Breeze decoration.
//! Everything lives in `~/.config/breezerc`; KWin re-reads it on reconfigure.
//! Breeze only exposes a 5-step button size (which sets the title bar
//! height) and three shadow settings, so that is all this offers.

use super::config;
use super::reload::{trigger, ReloadTarget};

const FILE: &str = "breezerc";

pub const BUTTON_SIZES: [&str; 5] = ["ButtonTiny", "ButtonSmall", "ButtonDefault", "ButtonLarge", "ButtonVeryLarge"];
pub const SHADOW_SIZES: [&str; 5] = ["ShadowNone", "ShadowSmall", "ShadowMedium", "ShadowLarge", "ShadowVeryLarge"];

#[derive(Debug, Clone, serde::Serialize)]
pub struct TitleBar {
    /// False when the active decoration isn't Breeze (these keys do nothing).
    pub breeze: bool,
    /// 0-4: Tiny … Very large.
    pub button_size: u8,
    /// 0-4: None … Very large.
    pub shadow_size: u8,
    /// 10-100 (Breeze stores 25-255).
    pub shadow_strength: u8,
    /// `#rrggbb`.
    pub shadow_color: String,
}

fn index_of(list: &[&str], value: Option<String>, default: usize) -> u8 {
    value
        .and_then(|v| list.iter().position(|n| *n == v.trim()).or_else(|| v.trim().parse::<usize>().ok().filter(|i| *i < list.len())))
        .unwrap_or(default) as u8
}

/// "r,g,b" (KDE's colour format) → `#rrggbb`.
fn to_hex(rgb: &str) -> Option<String> {
    let p: Vec<u8> = rgb.split(',').map(|n| n.trim().parse().ok()).collect::<Option<_>>()?;
    (p.len() == 3).then(|| format!("#{:02x}{:02x}{:02x}", p[0], p[1], p[2]))
}

fn from_hex(hex: &str) -> Option<String> {
    let h = hex.strip_prefix('#')?;
    if h.len() != 6 || !h.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let n = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok();
    Some(format!("{},{},{}", n(0)?, n(2)?, n(4)?))
}

pub fn get() -> TitleBar {
    let strength: u32 = config::read(FILE, "Common", "ShadowStrength").and_then(|v| v.parse().ok()).unwrap_or(255);
    TitleBar {
        breeze: config::read("kwinrc", "org.kde.kdecoration2", "library").as_deref() == Some("org.kde.breeze"),
        button_size: index_of(&BUTTON_SIZES, config::read(FILE, "Windeco", "ButtonSize"), 2),
        shadow_size: index_of(&SHADOW_SIZES, config::read(FILE, "Common", "ShadowSize"), 3),
        shadow_strength: ((strength.clamp(25, 255) * 100 + 127) / 255).clamp(10, 100) as u8,
        shadow_color: config::read(FILE, "Common", "ShadowColor").and_then(|c| to_hex(&c)).unwrap_or("#000000".into()),
    }
}

pub fn set(button_size: u8, shadow_size: u8, shadow_strength: u8, shadow_color: &str) -> Result<(), String> {
    let (Some(bs), Some(ss)) = (BUTTON_SIZES.get(button_size as usize), SHADOW_SIZES.get(shadow_size as usize)) else {
        return Err("size out of range".into());
    };
    let rgb = from_hex(shadow_color).ok_or_else(|| format!("shadow colour must be #rrggbb, got '{shadow_color}'"))?;
    let strength = (u32::from(shadow_strength.clamp(10, 100)) * 255 / 100).clamp(25, 255).to_string();
    let ok = config::write(FILE, "Windeco", "ButtonSize", bs)
        & config::write(FILE, "Common", "ShadowSize", ss)
        & config::write(FILE, "Common", "ShadowStrength", &strength)
        & config::write(FILE, "Common", "ShadowColor", &rgb);
    if !ok {
        return Err("could not write breezerc".into());
    }
    trigger(ReloadTarget::KWinReconfigure);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_and_enums_round_trip() {
        assert_eq!(to_hex("34,45,50").as_deref(), Some("#222d32"));
        assert_eq!(from_hex("#222d32").as_deref(), Some("34,45,50"));
        assert_eq!(from_hex("222d32"), None);
        assert_eq!(index_of(&BUTTON_SIZES, Some("ButtonLarge".into()), 2), 3);
        assert_eq!(index_of(&BUTTON_SIZES, None, 2), 2);
        assert_eq!(index_of(&SHADOW_SIZES, Some("1".into()), 3), 1);
    }
}
