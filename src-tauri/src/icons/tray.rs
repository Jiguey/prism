//! System tray discovery and classification (spec §19).
//!
//! No DBus client crate is in the dependency tree — `busctl` (part of
//! systemd, present on effectively every modern Linux) is used instead,
//! with JSON output for reliable parsing. Verified necessary rather than
//! reusing `qdbus6` (already used elsewhere in this codebase): several real
//! tray items tested here (Discord, Chrome) return an empty
//! `Introspectable.Introspect()` response, which `qdbus6` requires to know
//! how to call `Properties.Get`/`GetAll` at all. `busctl call` with an
//! explicit type signature doesn't need introspection and works against
//! every item tested.
//!
//! Read-only, one-shot discovery for this increment, matching the pattern
//! elsewhere (apps/panels) — not yet the signal-driven live watching spec
//! §19.2/§35 call for (`StatusNotifierItemRegistered`/`Unregistered`
//! signals), which needs a persistent DBus connection this shell-out
//! approach doesn't give. Multi-state name observation (§19.3) also isn't
//! implemented yet for the same reason — it requires watching a given
//! item's `IconName` change over time, not a single snapshot read.
//!
//! **Pixmap-based items can be *previewed*, just not *overridden*.**
//! `PixmapBased` items (Chrome, Discord, qBittorrent, confirmed live) ship
//! their icon as raw `IconPixmap` data (`a(iiay)` — width, height, ARGB32
//! bytes in network byte order) rather than a themed name, so there's
//! genuinely no name for Prism to redirect (spec §29, unchanged). But
//! that raw pixel data *is* real image data Prism already receives over
//! DBus — decoding it into something displayable and handing it to the
//! frontend as a `data:` URI needs no file path, no icon-theme lookup,
//! and critically sidesteps the asset-protocol scope entirely (no
//! `convertFileSrc` involved at all), so it isn't affected by the
//! symlink-canonicalization bug worked around elsewhere in this module.
//! BMP, not PNG, chosen for the encoding specifically because it needs no
//! compression or checksum framing — just a fixed-size header plus the
//! pixel bytes reordered from ARGB to BGRA — so it's hand-writable in a
//! few dozen lines with zero new dependencies, same reasoning already
//! established in this codebase for shelling out to `busctl`/
//! `kiconfinder6` instead of pulling in DBus/icon-lookup crates.

use serde::Serialize;
use serde_json::Value;
use std::process::Command;

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind")]
pub enum TrayIconKind {
    NameBased { icon_name: String },
    PixmapBased,
    /// Reports neither an icon name nor pixmap data. **Not** the same thing
    /// as spec §19.2's "legacy XEmbed" case — genuine XEmbed tray icons
    /// never call `RegisterStatusNotifierItem` in the first place (they use
    /// a completely separate, older X11 tray protocol), so they can't
    /// appear in this list at all yet; that's an undetected gap, not
    /// something this classifier resolves to. `Unknown` here means "this
    /// SNI item registered but its property data is empty/malformed" — not
    /// observed on this system in practice, kept for robustness.
    Unknown,
}

#[derive(Debug, Clone, Serialize)]
pub struct TrayItem {
    pub id: String,
    pub title: String,
    pub kind: TrayIconKind,
    /// Resolved icon file path for `NameBased` items, via the same batched
    /// `kiconfinder6` lookup the Application Icon Manager uses — `None` for
    /// every other kind, and for a `NameBased` item whose name doesn't
    /// resolve in the active theme chain.
    pub resolved_path: Option<String>,
    /// Decoded `IconPixmap` data as a `data:image/bmp;base64,...` URI, for
    /// `PixmapBased` items only — the frontend should use this directly as
    /// an `<img src>` (no `convertFileSrc` needed, there's no file at all).
    /// `None` for every other kind, or if `IconPixmap` was present but
    /// empty/malformed.
    pub pixmap_data_uri: Option<String>,
    /// A Prism tray-only override exists for this item's icon name.
    pub overridden: bool,
    /// The other icons this app probably swaps between (connected,
    /// disconnected, error…): files next to the current one that share its
    /// name up to the last `-` or `_`. Empty when the icon stands alone.
    pub variants: Vec<TrayVariant>,
    /// Icon names the item reports for attention and overlay states.
    pub attention_icon: Option<String>,
    pub overlay_icon: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct TrayVariant {
    /// The part of the name that tells it apart ("disconnected").
    pub label: String,
    pub path: String,
    /// The theme icon name this file answers to (its file name), when it can
    /// be replaced. `None` for files an app ships by path.
    pub icon_name: Option<String>,
    /// A Prism override exists for `icon_name`.
    pub overridden: bool,
    /// This is the icon the item is showing right now.
    pub current: bool,
}

const IMAGE_EXTS: [&str; 4] = ["svg", "svgz", "png", "xpm"];
const MAX_VARIANTS: usize = 24;

/// Icons that sit beside `current` and share its name up to the last
/// separator. Apps put their state icons together (`state-connected.svg`,
/// `state-disconnected.svg`; `microphone-sensitivity-high/low/muted`), and a
/// running snapshot only sees the one that is showing now, so this is how
/// the others are found without waiting for the app to change state.
fn sibling_variants(current: &std::path::Path) -> Vec<TrayVariant> {
    let Some(dir) = current.parent() else { return Vec::new() };
    let Some(stem) = current.file_stem().and_then(|s| s.to_str()) else { return Vec::new() };
    let stem = stem.strip_suffix("-panel").unwrap_or(stem);
    let prefix = match stem.rfind(['-', '_']) {
        Some(i) => stem[..=i].to_string(),
        None => format!("{stem}-"),
    };
    let alt_prefix = prefix.replacen('-', "_", prefix.matches('-').count());
    let Ok(read) = std::fs::read_dir(dir) else { return Vec::new() };

    let mut out: Vec<TrayVariant> = Vec::new();
    for entry in read.flatten() {
        let path = entry.path();
        let ext_ok = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| IMAGE_EXTS.contains(&e.to_ascii_lowercase().as_str()));
        let Some(name) = path.file_stem().and_then(|s| s.to_str()).map(str::to_string) else { continue };
        if !ext_ok || name.contains('@') || !path.is_file() {
            continue;
        }
        let base = name.strip_suffix("-panel").unwrap_or(&name).to_string();
        let is_current = base == stem;
        if !(is_current || base.starts_with(&prefix) || base.starts_with(&alt_prefix)) {
            continue;
        }
        if out.iter().any(|v| v.label == base.trim_start_matches(&prefix)) && !is_current {
            continue; // same name in another format
        }
        out.push(TrayVariant {
            label: base.strip_prefix(&prefix).unwrap_or(&base).to_string(),
            path: super::discovery::canonicalize_or_self(&path.to_string_lossy()),
            icon_name: None,
            overridden: false,
            current: is_current,
        });
        if out.len() >= MAX_VARIANTS {
            break;
        }
    }
    if out.len() < 2 {
        return Vec::new();
    }
    out.sort_by(|a, b| a.label.cmp(&b.label));
    out
}

fn busctl_json(args: &[&str]) -> Option<Value> {
    let output = Command::new("busctl").args(args).output().ok()?;
    if !output.status.success() {
        return None;
    }
    serde_json::from_slice(&output.stdout).ok()
}

fn registered_entries() -> Vec<String> {
    let Some(json) = busctl_json(&[
        "--user",
        "--json=short",
        "get-property",
        "org.kde.StatusNotifierWatcher",
        "/StatusNotifierWatcher",
        "org.kde.StatusNotifierWatcher",
        "RegisteredStatusNotifierItems",
    ]) else {
        return Vec::new();
    };

    json["data"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// Splits a `RegisteredStatusNotifierItems` entry into (service, path).
/// Entries are the service and object path concatenated with no separator
/// of their own — split on the first `/`, since DBus service names never
/// contain one but object paths always start with one. Confirmed against
/// three real formats on a live session: `:1.51/StatusNotifierItem`
/// (unique connection name, default path),
/// `org.kde.StatusNotifierItem-foo-123/StatusNotifierItem` (well-known
/// name), and `:1.65/org/ayatana/NotificationItem/tray_id` (unique name,
/// custom Ayatana-compat path).
fn split_service_path(entry: &str) -> Option<(&str, &str)> {
    let idx = entry.find('/')?;
    Some((&entry[..idx], &entry[idx..]))
}

fn query_item(service: &str, path: &str) -> Option<TrayItem> {
    let json = busctl_json(&[
        "--user",
        "--json=short",
        "call",
        service,
        path,
        "org.freedesktop.DBus.Properties",
        "GetAll",
        "s",
        "org.kde.StatusNotifierItem",
    ])?;

    let props = json["data"].as_array()?.first()?;
    let id = props.get("Id")?.get("data")?.as_str()?.to_string();
    let title = props
        .get("Title")
        .and_then(|v| v.get("data"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();

    let icon_name = props
        .get("IconName")
        .and_then(|v| v.get("data"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty());

    // Every real item observed here (name-based or pixmap-based) declares
    // the IconPixmap property, just with an empty array when unused — so
    // "does the array have content" is the real signal, not "does the key
    // exist" (which is true even for pure name-based items in practice).
    // `largest_pixmap_entry`/`argb32_to_bmp_data_uri` do the actual
    // decoding; `pixmap_data_uri.is_some()` doubles as the presence check
    // that `has_pixmap_data` used to be its own separate boolean for.
    let pixmap_data_uri = props
        .get("IconPixmap")
        .and_then(|v| v.get("data"))
        .and_then(Value::as_array)
        .and_then(|entries| largest_pixmap_entry(entries))
        .and_then(|(w, h, bytes)| argb32_to_bmp_data_uri(w, h, &bytes));

    let kind = match icon_name {
        Some(name) => TrayIconKind::NameBased {
            icon_name: name.to_string(),
        },
        None if pixmap_data_uri.is_some() => TrayIconKind::PixmapBased,
        None => TrayIconKind::Unknown,
    };

    Some(TrayItem {
        id,
        title,
        kind,
        resolved_path: None,
        pixmap_data_uri,
        overridden: false,
        variants: Vec::new(),
        attention_icon: props
            .get("AttentionIconName")
            .and_then(|v| v.get("data"))
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty() && *s != "None")
            .map(str::to_string),
        overlay_icon: props
            .get("OverlayIconName")
            .and_then(|v| v.get("data"))
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty() && *s != "None")
            .map(str::to_string),
    })
}

/// Picks the largest (by pixel area) entry out of `IconPixmap`'s `a(iiay)`
/// array — SNI items commonly offer several sizes, and the largest gives
/// the sharpest preview. Each entry is JSON `[width, height, [byte, ...]]`
/// (busctl's `--json=short` flattens the DBus struct straight into a
/// plain 3-element array, confirmed live — no `{"type","data"}` wrapper
/// per field the way a bare `Properties.Get` result has one *around* the
/// whole value).
fn largest_pixmap_entry(entries: &[Value]) -> Option<(i32, i32, Vec<u8>)> {
    entries
        .iter()
        .filter_map(|entry| {
            let arr = entry.as_array()?;
            let w = arr.first()?.as_i64()? as i32;
            let h = arr.get(1)?.as_i64()? as i32;
            let bytes: Vec<u8> = arr
                .get(2)?
                .as_array()?
                .iter()
                .filter_map(|b| b.as_u64().map(|n| n as u8))
                .collect();
            if bytes.len() != (w as usize) * (h as usize) * 4 {
                return None; // malformed/truncated — skip rather than render garbage
            }
            Some((w, h, bytes))
        })
        .max_by_key(|(w, h, _)| w * h)
}

/// Encodes raw ARGB32 pixel bytes (network byte order — A, R, G, B per
/// pixel, row-major top-down; confirmed live against real `IconPixmap`
/// data: `width * height * 4` bytes exactly, no padding) as a minimal
/// uncompressed BMP file, then as a `data:image/bmp;base64,...` URI ready
/// to use directly as an `<img src>`. A negative height in the DIB header
/// signals a top-down bitmap (a standard, universally-supported BMP
/// variant) — used here specifically to avoid needing to reverse row
/// order by hand.
fn argb32_to_bmp_data_uri(width: i32, height: i32, argb: &[u8]) -> Option<String> {
    if width <= 0 || height <= 0 || argb.len() != (width as usize) * (height as usize) * 4 {
        return None;
    }

    let mut pixels = Vec::with_capacity(argb.len());
    for px in argb.chunks_exact(4) {
        let (a, r, g, b) = (px[0], px[1], px[2], px[3]);
        pixels.extend_from_slice(&[b, g, r, a]); // BMP wants BGRA
    }

    const FILE_HEADER_SIZE: u32 = 14;
    const DIB_HEADER_SIZE: u32 = 40;
    let pixel_data_offset = FILE_HEADER_SIZE + DIB_HEADER_SIZE;
    let file_size = pixel_data_offset + pixels.len() as u32;

    let mut bmp = Vec::with_capacity(file_size as usize);
    // BITMAPFILEHEADER
    bmp.extend_from_slice(b"BM");
    bmp.extend_from_slice(&file_size.to_le_bytes());
    bmp.extend_from_slice(&0u16.to_le_bytes()); // reserved
    bmp.extend_from_slice(&0u16.to_le_bytes()); // reserved
    bmp.extend_from_slice(&pixel_data_offset.to_le_bytes());
    // BITMAPINFOHEADER
    bmp.extend_from_slice(&DIB_HEADER_SIZE.to_le_bytes());
    bmp.extend_from_slice(&width.to_le_bytes());
    bmp.extend_from_slice(&(-height).to_le_bytes()); // negative = top-down
    bmp.extend_from_slice(&1u16.to_le_bytes()); // color planes
    bmp.extend_from_slice(&32u16.to_le_bytes()); // bits per pixel
    bmp.extend_from_slice(&0u32.to_le_bytes()); // compression = BI_RGB
    bmp.extend_from_slice(&(pixels.len() as u32).to_le_bytes());
    bmp.extend_from_slice(&0i32.to_le_bytes()); // x pixels per meter
    bmp.extend_from_slice(&0i32.to_le_bytes()); // y pixels per meter
    bmp.extend_from_slice(&0u32.to_le_bytes()); // colors used
    bmp.extend_from_slice(&0u32.to_le_bytes()); // important colors
    bmp.extend_from_slice(&pixels);

    Some(format!("data:image/bmp;base64,{}", base64_encode(&bmp)))
}

/// Hand-rolled rather than a `base64` crate dependency for this one call
/// site — same reasoning as the module doc comment gives for BMP over PNG.
fn base64_encode(data: &[u8]) -> String {
    const ALPHABET: &[u8; 64] =
        b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity((data.len() + 2) / 3 * 4);
    for chunk in data.chunks(3) {
        let b0 = chunk[0];
        let b1 = chunk.get(1).copied().unwrap_or(0);
        let b2 = chunk.get(2).copied().unwrap_or(0);
        let n = ((b0 as u32) << 16) | ((b1 as u32) << 8) | (b2 as u32);
        out.push(ALPHABET[(n >> 18 & 0x3F) as usize] as char);
        out.push(ALPHABET[(n >> 12 & 0x3F) as usize] as char);
        out.push(if chunk.len() > 1 { ALPHABET[(n >> 6 & 0x3F) as usize] as char } else { '=' });
        out.push(if chunk.len() > 2 { ALPHABET[(n & 0x3F) as usize] as char } else { '=' });
    }
    out
}

pub fn discover_tray_items() -> Vec<TrayItem> {
    let mut items: Vec<TrayItem> = registered_entries()
        .iter()
        .filter_map(|entry| {
            let (service, path) = split_service_path(entry)?;
            query_item(service, path)
        })
        .collect();

    // The SNI spec defines IconName as a theme name, but real apps don't
    // always follow that — observed live: Proton VPN and at least one other
    // item put an absolute SVG path there instead (the exact same
    // theme-name-vs-absolute-path split spec §17.1 documents for .desktop
    // Icon= values, just unexpected here since SNI's own spec doesn't
    // sanction it). Route accordingly rather than sending paths through
    // kiconfinder6, which only resolves theme names and would silently
    // fail on a path.
    let theme_names: Vec<&str> = items
        .iter()
        .filter_map(|item| match &item.kind {
            TrayIconKind::NameBased { icon_name } if !icon_name.starts_with('/') => {
                Some(icon_name.as_str())
            }
            _ => None,
        })
        .collect();

    // Some vendored icon themes (confirmed: yet-another-monochrome-icon-set,
    // see icons.md/kde.md) ship a distinctly-drawn, tray-optimized variant
    // under "<name>-panel" specifically because the bare name is *also*
    // claimed by a full-size app icon elsewhere in the same or an inherited
    // theme — but real apps report only the bare name as their SNI
    // IconName (confirmed live: VLC reports "vlc", not "vlc-panel").
    // kiconfinder6 has no context/group parameter to disambiguate that
    // itself (confirmed: `kiconfinder6 --help` takes only a bare icon
    // name) — a same-theme directory Size/MinSize split was tried instead
    // of this and made things worse, since discovery.rs's Apps-page
    // preview shares this exact resolve_theme_icons() call and started
    // picking up the small tray icon too (see build-custom-linux.sh's
    // history). Querying "<name>-panel" preferentially, here only (apps
    // never collides with a "-panel" name), sidesteps the ambiguity
    // entirely instead of relying on theme-file layout to resolve it.
    let panel_names: Vec<String> = theme_names.iter().map(|n| format!("{n}-panel")).collect();
    let mut query: Vec<&str> = Vec::with_capacity(theme_names.len() * 2);
    query.extend(panel_names.iter().map(String::as_str));
    query.extend(theme_names.iter().copied());
    let resolved = super::discovery::resolve_theme_icons(&query);

    for item in &mut items {
        if let TrayIconKind::NameBased { icon_name } = &item.kind {
            item.resolved_path = if icon_name.starts_with('/') {
                std::path::Path::new(icon_name)
                    .is_file()
                    .then(|| super::discovery::canonicalize_or_self(icon_name))
            } else {
                resolved
                    .get(format!("{icon_name}-panel").as_str())
                    .or_else(|| resolved.get(icon_name.as_str()))
                    .cloned()
            };
        }
        if let TrayIconKind::NameBased { icon_name } = &item.kind {
            item.overridden = super::overrides::tray_override_exists(icon_name);
        }
        if let Some(path) = &item.resolved_path {
            item.variants = sibling_variants(std::path::Path::new(path));
            // Only theme-named items can be replaced; their other icons answer
            // to their own file names.
            if matches!(&item.kind, TrayIconKind::NameBased { icon_name } if !icon_name.starts_with('/')) {
                for v in &mut item.variants {
                    let stem = std::path::Path::new(&v.path)
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .map(|s| s.strip_suffix("-panel").unwrap_or(s).to_string());
                    if let Some(name) = stem {
                        v.overridden = super::overrides::tray_override_exists(&name);
                        v.icon_name = Some(name);
                    }
                }
            }
        }
    }

    items
}

#[cfg(test)]
mod tests {
    use super::*;

    /// RFC 4648's own worked examples — standard, not made up.
    #[test]
    fn base64_encode_matches_known_vectors() {
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"foo"), "Zm9v");
        assert_eq!(base64_encode(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn siblings_group_by_prefix_and_mark_the_current_one() {
        let d = std::env::temp_dir().join(format!("prism-tray-variants-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        for f in ["state-connected.svg", "state-disconnected.svg", "state-error.svg", "logo.svg", "copy.svg", "state-error.png"] {
            std::fs::write(d.join(f), "<svg/>").unwrap();
        }
        let v = sibling_variants(&d.join("state-connected.svg"));
        let labels: Vec<_> = v.iter().map(|x| x.label.as_str()).collect();
        assert_eq!(labels, ["connected", "disconnected", "error"]);
        assert_eq!(v.iter().filter(|x| x.current).count(), 1);
        assert!(v.iter().find(|x| x.current).unwrap().path.ends_with("state-connected.svg"));
        // A lone icon has no variants.
        assert!(sibling_variants(&d.join("logo.svg")).is_empty());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn bmp_encodes_a_single_opaque_pixel() {
        let argb = [255u8, 255, 0, 0]; // opaque red: A,R,G,B
        let uri = argb32_to_bmp_data_uri(1, 1, &argb).expect("1x1 should always encode");
        assert!(uri.starts_with("data:image/bmp;base64,"));
    }

    #[test]
    fn bmp_rejects_byte_count_mismatch() {
        // 2x2 needs 16 bytes (4 per pixel), not 4 — malformed/truncated
        // IconPixmap data should be skipped, not rendered as garbage.
        assert!(argb32_to_bmp_data_uri(2, 2, &[0, 0, 0, 0]).is_none());
    }

    #[test]
    fn largest_pixmap_entry_picks_biggest_by_area() {
        let entries = vec![
            serde_json::json!([16, 16, vec![0u8; 16 * 16 * 4]]),
            serde_json::json!([32, 32, vec![0u8; 32 * 32 * 4]]),
        ];
        let (w, h, _) = largest_pixmap_entry(&entries).expect("should find the larger entry");
        assert_eq!((w, h), (32, 32));
    }

    #[test]
    fn largest_pixmap_entry_skips_malformed_entries() {
        // Declares 16x16 but only supplies 4 bytes — must be skipped, not
        // crash or silently decode into garbage pixel data.
        let entries = vec![serde_json::json!([16, 16, vec![0u8; 4]])];
        assert!(largest_pixmap_entry(&entries).is_none());
    }
}

#[cfg(test)]
mod live_tests {
    /// Dev check against the running session: `cargo test live_tray -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn live_tray() {
        for i in super::discover_tray_items() {
            println!("{} | {:?} | {:?} | variants={:?}", i.id, i.kind, i.resolved_path, i.variants.iter().map(|v| (&v.label, v.current)).collect::<Vec<_>>());
        }
    }
}
