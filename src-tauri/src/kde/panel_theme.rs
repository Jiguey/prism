//! Panel/dock background transparency by editing the *active* Plasma
//! theme's own file in place — not a separate Prism-owned theme.
//!
//! Vanilla Plasma has no percentage anywhere for panel opacity — confirmed
//! by reading Plasma's own shell source
//! (`/usr/share/plasma/shells/org.kde.plasma.desktop/contents/views/
//! Panel.qml`): `panelOpacity` there is a QML property fed by a 3-state
//! mode (`Adaptive`/`Opaque`/`Translucent`, `PanelConfiguration.qml`), not
//! a persisted value a user can set continuously. That 3-state mode lives
//! at `[PlasmaViews][Panel <containment id>] PanelOpacityMode` in
//! `plasma-org.kde.plasma.desktop-appletsrc` (0=Adaptive 1=Opaque
//! 2=Translucent) — confirmed by finding where `PanelConfiguration.qml`
//! writes `panel.opacityMode`.
//!
//! The one place a real number exists: the active desktop theme's
//! `translucent/widgets/panel-background.svgz` bakes a literal
//! `opacity:0.55` into 9 identical style attributes (one per panel edge/
//! corner variant).
//!
//! **First approach (reverted 2026-08-26): a separate generated "Prism"
//! theme, activated via `plasmarc [Theme] name`.** Confirmed live this
//! broke KDE's own "Configure Panel" dropdown even once made a full copy
//! of a complete theme — switching *which* theme is active at all turned
//! out to be the wrong axis of the problem, not just "make the copy more
//! complete." **Current approach: never touch `plasmarc [Theme] name` at
//! all.** Instead, edit `panel-background.svgz` belonging to whichever
//! theme is *already* active, in place — if that theme only provides the
//! file at the system level (`/usr/share/...`), write a local override at
//! the same relative path under `~/.local/share/...` instead (XDG
//! precedence shadows it without touching system files, spec §29), same
//! pattern the user's own pre-existing local `default` theme override
//! already uses. No theme ever gets activated or deactivated by this
//! module — only `PanelOpacityMode` and this one file change.
//!
//! One file for every panel, but not one opacity: Plasma has no per-panel
//! background themes, yet KSvg picks tiles by the panel's edge prefix
//! (`north-`/`south-`/`east-`/`west-`, falling back to the unprefixed
//! set). The unprefixed set carries the main Transparency and serves every
//! panel that isn't targeted. For the panels the user ticked in "Corner
//! radius & border", Prism writes `<edge>-*` copies of the frame, and with
//! a separate edge opacity those copies are carved from a differently
//! scaled baseline (`build_panel_svg`) and stamped `data-prism-opacity`.
//! Limits: two panels on one edge share a frame; Blur/Haze is shared
//! (KWin blur is global); and, as always, only Translucent mode reads this
//! file.
//!
//! **The same file also carries the panel's shape** (added 2026-09-07):
//! corner radius and border are geometry edits to the visible 9-patch
//! tiles in this very SVG — see `Tile`'s doc comment, including why the
//! `mask-*` groups were the wrong lever. Every control here
//! (Transparency, Blur/Haze, Corner radius, Border) is rewritten from
//! the pristine baseline in one pass by `apply_panel_style`, so applying
//! any one of them never clobbers another's value.

use crate::backups;
use crate::kde::config;
use std::fs;
use std::io::Write;
use std::path::PathBuf;

/// KDE's own 3-state panel background mode (`PanelOpacityMode`,
/// `PanelConfiguration.qml`'s dropdown) — Opaque/Adaptive need no file
/// changes at all, Translucent is the only mode `set_panel_opacity`'s
/// percentage actually affects.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PanelMode {
    Opaque,
    Translucent,
    Adaptive,
}

pub(super) fn local_theme_root() -> Option<PathBuf> {
    Some(dirs::data_dir()?.join("plasma").join("desktoptheme"))
}

pub(super) fn system_theme_root() -> PathBuf {
    PathBuf::from("/usr/share/plasma/desktoptheme")
}

pub(super) fn active_theme_name() -> String {
    config::read("plasmarc", "Theme", "name").unwrap_or_else(|| "default".to_string())
}

/// Not every theme uses the same layout. Some (system `default`, Breeze's
/// fallback) split panel backgrounds per opacity mode into
/// `translucent/widgets/...`, `opaque/widgets/...`, `solid/widgets/...`
/// subdirectories. Others (confirmed live: Amethyst.Haze) have no such
/// split at all — a single flat `widgets/panel-background.svgz` is used
/// for every mode, with the different states encoded as different SVG
/// elements/opacities within that one file instead. Checked in this order
/// since `translucent/...` is the more specific match when a theme has
/// it; silently falling back to a *different theme's* file (the old bug)
/// happened because this list used to have only the first entry, so a
/// theme using the flat layout looked like it had no file at all.
const REL_PATH_CANDIDATES: &[&str] = &[
    "translucent/widgets/panel-background.svgz",
    "widgets/panel-background.svgz",
];

/// Where the *effective* file for a theme name currently lives — local
/// override first (XDG precedence), then system; trying each layout
/// convention in `REL_PATH_CANDIDATES` order. Returns the relative path
/// that matched too, since callers need it to know where to write.
fn find_panel_background(theme_name: &str) -> Option<(PathBuf, &'static str)> {
    for rel in REL_PATH_CANDIDATES {
        if let Some(root) = local_theme_root() {
            let candidate = root.join(theme_name).join(rel);
            if candidate.is_file() {
                return Some((candidate, rel));
            }
        }
        let candidate = system_theme_root().join(theme_name).join(rel);
        if candidate.is_file() {
            return Some((candidate, rel));
        }
    }
    None
}

/// Which theme name actually supplies `panel-background.svgz` right now,
/// and via which of `REL_PATH_CANDIDATES` — the active theme itself, or
/// Plasma's own fallback-to-`default` when the active theme doesn't ship
/// one under *either* layout convention (confirmed live: neither
/// `breeze-dark` nor `breeze-light` has this file at all, under any
/// path).
fn owning_theme() -> Option<(String, &'static str)> {
    let active = active_theme_name();
    if let Some((_, rel)) = find_panel_background(&active) {
        return Some((active, rel));
    }
    find_panel_background("default").map(|(_, rel)| ("default".to_string(), rel))
}

/// The file to actually read from (current effective content) and the
/// file to write to (always the local path for the owning theme, at
/// whichever relative path it actually uses — if the effective one is
/// already local, these are the same path; if it's a system file, the
/// write target is the not-yet-existing local override that will shadow
/// it).
fn source_and_target() -> Result<(PathBuf, PathBuf), String> {
    let (theme_name, rel) = owning_theme()
        .ok_or("could not find a panel-background.svgz anywhere (checked the active theme and the default fallback, under both layout conventions)")?;
    let (source, _) = find_panel_background(&theme_name)
        .ok_or_else(|| format!("resolved theme '{theme_name}' but couldn't re-find its file"))?;
    let target = local_theme_root()
        .ok_or("could not resolve local plasma desktoptheme directory")?
        .join(&theme_name)
        .join(rel);
    Ok((source, target))
}

/// Shells out to `gzip` rather than adding a compression crate — same
/// reasoning already established in this codebase for `busctl` over a
/// DBus crate and the mtime-touch trick over `filetime`.
pub(super) fn gunzip(path: &PathBuf) -> Result<String, String> {
    let output = std::process::Command::new("gzip")
        .args(["-dc"])
        .arg(path)
        .output()
        .map_err(|e| e.to_string())?;
    if !output.status.success() {
        return Err("gzip -dc failed".to_string());
    }
    String::from_utf8(output.stdout).map_err(|e| e.to_string())
}

pub(super) fn gzip_write(path: &PathBuf, contents: &str) -> Result<(), String> {
    use std::process::Stdio;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let mut child = std::process::Command::new("gzip")
        .arg("-c")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    child
        .stdin
        .take()
        .ok_or("no stdin handle")?
        .write_all(contents.as_bytes())
        .map_err(|e| e.to_string())?;
    let output = child.wait_with_output().map_err(|e| e.to_string())?;
    if !output.status.success() {
        return Err("gzip -c failed".to_string());
    }
    fs::write(path, output.stdout).map_err(|e| e.to_string())
}

/// Which independent slider (if any) controls a given byte range of the
/// SVG. `Mask` is never scaled by anything — it's the FrameSvg pixel
/// *shape*, not a visual layer (see `classify_ranges` doc). `Shadow` is
/// the soft drop-shadow gradient family, scaled by its own "Blur/Haze"
/// factor (added 2026-08-27, see module doc). Everything else (`Visual`)
/// is the actual panel fill/highlight layers, scaled by the main
/// Transparency factor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Channel {
    Mask,
    Shadow,
    Visual,
}

/// Scales every `opacity`/`fill-opacity`/`stop-opacity` value found in the
/// file (both the CSS-style-string form, `style="opacity:0.6;..."`, and
/// the plain XML-attribute form, `opacity=".33"` — confirmed live both
/// forms are actually used, in different files: the system `default`
/// theme uses the XML-attribute form, Amethyst.Haze uses CSS-style
/// strings) — by `visual_factor` for ordinary fill/highlight layers, by
/// `blur_factor` for the `shadow-*` gradient family, and never at all for
/// `mask-*` elements.
///
/// Replaced an earlier version (2026-08-26) that only rewrote elements
/// matching the exact literal `opacity:0.NN;fill:currentColor` — correct
/// for `default`'s simple single-layer design, but silently a no-op for
/// themes like Amethyst.Haze whose panel background is a layered
/// composite (a dark base fill, a separate white highlight overlay, a
/// gradient) where only one minor decorative element happens to use
/// `currentColor`. Scaling *every* opacity value proportionally (rather
/// than setting one specific element to a fixed target) preserves each
/// theme's own relative layering — a 0.9 element stays proportionally
/// more opaque than a 0.55 one — while still making the whole composite
/// more or less see-through as `visual_factor` moves toward 0.
///
/// **Never scales elements whose `id` starts with `mask-`.** Confirmed
/// live (2026-08-27) that Amethyst.Haze (and presumably other themes
/// using the same FrameSvg convention) ships a `mask-top`/`mask-center`/
/// `mask-topleft`/etc. group — solid black, always `opacity:1;fill:
/// #000000;fill-opacity:1` in every pristine theme observed — that
/// defines the panel's actual pixel *shape* (rounded corners, hit-
/// testing), completely separate from the visual background layers.
/// Scaling it down turns a sharp clip boundary into a partially
/// transparent one, which the compositor renders as a soft/blurred edge.
///
/// **`shadow-*` elements get their own `blur_factor` instead of being
/// scaled with everything else.** A soft drop-shadow simulated with a
/// `linearGradient` fill at very low opacity (`shadow-bottom`,
/// `shadow-topright`, etc. — 14 elements). Originally these were also
/// fully protected (never scaled) after confirming they were the *other*
/// source of the "blur" artifact alongside `mask-*`: as the solid base
/// fill scales down, this already-soft gradient layer's *relative*
/// visual weight grows and starts dominating the composite. But even
/// with both fixes live, the user still reported a hazy/soft look —
/// confirmed by inspecting the live written file that both `mask-*`
/// (opacity stayed exactly 1) and `shadow-*` (opacity stayed exactly at
/// its pristine 0.0889713) were correctly untouched, so the softness
/// isn't a scaling bug at all — it's this theme's own layered-gradient
/// design (the theme is literally named "Amethyst.Haze") becoming more
/// visually prominent, relative to the fading solid base, exactly as
/// designed. Rather than fight that, it's exposed as its own control:
/// `blur_factor` lets the shadow layer be scaled down independently of
/// the panel's own transparency instead of being pinned at its original
/// weight forever.
fn rewrite_opacity(svg: &str, visual_factor: f32, blur_factor: f32) -> String {
    let ranges = classify_ranges(svg);

    let re = regex::Regex::new(
        r#"(?x)
        (opacity|fill-opacity|stop-opacity)   # property name (capture 1)
        \s*
        (=\s*"([0-9]*\.?[0-9]+)"              # XML attribute form: ="0.33" (capture 3)
        |
        :\s*([0-9]*\.?[0-9]+))                # CSS style-string form: :0.6 (capture 4)
        "#,
    )
    .expect("static regex");

    let mut out = String::with_capacity(svg.len());
    let mut last_end = 0;
    for m in re.find_iter(svg) {
        out.push_str(&svg[last_end..m.start()]);
        let channel = ranges
            .iter()
            .find(|(s, e, _)| m.start() >= *s && m.end() <= *e)
            .map(|(_, _, c)| *c)
            .unwrap_or(Channel::Visual);
        if channel == Channel::Mask {
            out.push_str(m.as_str()); // pixel-shape clip — never touched
        } else {
            let factor = if channel == Channel::Shadow { blur_factor } else { visual_factor };
            let caps = re.captures(m.as_str()).expect("re-match");
            let prop = &caps[1];
            let (original, is_attr) = match (caps.get(3), caps.get(4)) {
                (Some(c), _) => (c.as_str(), true),
                (_, Some(c)) => (c.as_str(), false),
                _ => unreachable!(),
            };
            let value: f32 = original.parse().unwrap_or(1.0);
            let scaled = (value * factor).clamp(0.0, 1.0);
            if is_attr {
                out.push_str(&format!(r#"{prop}="{scaled:.4}""#));
            } else {
                out.push_str(&format!("{prop}:{scaled:.4}"));
            }
        }
        last_end = m.end();
    }
    out.push_str(&svg[last_end..]);
    out
}

/// Effective alpha (`opacity` x `fill-opacity`/`stop-opacity`, missing = 1)
/// of the main fill tile in the pristine baseline — the reference the
/// per-edge transparency is measured against. Falls back to the first
/// Visual element that has any opacity, then to 1.
pub(super) fn reference_alpha(svg: &str) -> f32 {
    let tag_re = regex::Regex::new(r"<[^<>]*>").expect("static regex");
    let alpha_of = |text: &str| -> Option<f32> {
        tag_re.find_iter(text).find_map(|t| {
            let props = tag_opacity_props(t.as_str());
            (!props.is_empty()).then(|| props.iter().map(|p| p.value).product::<f32>())
        })
    };
    let from_center = element_range(svg, "center").and_then(|(s, e)| alpha_of(&svg[s..e]));
    let ranges = classify_ranges(svg);
    let first_visual = || {
        tag_re.find_iter(svg).find_map(|t| {
            if ranges.iter().any(|(s, e, _)| t.start() >= *s && t.end() <= *e) {
                return None;
            }
            let props = tag_opacity_props(t.as_str());
            (!props.is_empty()).then(|| props.iter().map(|p| p.value).product::<f32>())
        })
    };
    from_center.or_else(first_visual).filter(|a| *a > 0.0).unwrap_or(1.0)
}

struct OpacityProp {
    /// "opacity" | "fill-opacity" | "stop-opacity"
    name: String,
    value: f32,
    /// Byte span of the whole `name="v"` / `name:v` match within the tag.
    span: (usize, usize),
    is_attr: bool,
}

fn tag_opacity_props(tag: &str) -> Vec<OpacityProp> {
    let re = regex::Regex::new(
        r#"(opacity|fill-opacity|stop-opacity)\s*(?:=\s*"([0-9]*\.?[0-9]+)"|:\s*([0-9]*\.?[0-9]+))"#,
    )
    .expect("static regex");
    re.captures_iter(tag)
        .filter_map(|c| {
            let m = c.get(0)?;
            if tag[..m.start()].ends_with('-') {
                return None; // stroke-opacity etc.: not a fill alpha
            }
            let (v, is_attr) = match (c.get(2), c.get(3)) {
                (Some(v), _) => (v, true),
                (_, Some(v)) => (v, false),
                _ => return None,
            };
            Some(OpacityProp { name: c[1].to_string(), value: v.as_str().parse().ok()?, span: (m.start(), m.end()), is_attr })
        })
        .collect()
}

/// The main fill colour of a frame background: the `fill` hex on the
/// `center` element, lower-cased (`#rrggbb`). `None` when the theme paints
/// it some other way (a stylesheet class, a gradient), which Prism can't
/// recolour safely.
pub(super) fn base_fill_hex(svg: &str) -> Option<String> {
    let range = element_range(svg, "center")?;
    let tag = opening_tag(&svg[range.0..range.1]);
    let re = regex::Regex::new(r#"(?i)fill\s*[:=]\s*"?(#[0-9a-f]{6})\b"#).ok()?;
    Some(re.captures(tag)?.get(1)?.as_str().to_lowercase())
}

/// Repaints the frame's main fill: every flat `fill` of the colour the
/// `center` element has becomes `new_hex`, outside the shadow and mask
/// layers. Highlights (white slivers at low alpha), gradients and opacity
/// are left exactly as the theme has them, so it still reads as that
/// theme, just tinted. Unchanged when the base colour can't be read.
pub(super) fn recolor_base_fill(svg: &str, new_hex: &str) -> String {
    let Some(old) = base_fill_hex(svg) else { return svg.to_string() };
    let new_hex = new_hex.to_lowercase();
    if old == new_hex {
        return svg.to_string();
    }
    let fill_re = regex::Regex::new(&format!(r#"(?i)(fill\s*[:=]\s*"?){}\b"#, regex::escape(&old))).expect("escaped literal");
    let ranges = classify_ranges(svg);
    let tag_re = regex::Regex::new(r"<[^<>]*>").expect("static regex");
    let mut out = String::with_capacity(svg.len());
    let mut last = 0;
    for t in tag_re.find_iter(svg) {
        if ranges.iter().any(|(s, e, _)| t.start() >= *s && t.end() <= *e) {
            continue;
        }
        let tag = t.as_str();
        if !fill_re.is_match(tag) {
            continue;
        }
        out.push_str(&svg[last..t.start()]);
        out.push_str(&fill_re.replace_all(tag, |c: &regex::Captures| format!("{}{}", &c[1], new_hex)));
        last = t.end();
    }
    out.push_str(&svg[last..]);
    out
}

/// Draws `border` inside the outer edge of a frame's eight tiles (the
/// unprefixed set a popup background uses), the same way a panel border is
/// drawn. `None` when a tile isn't in a shape Prism understands; the file
/// is then better left alone than half-edited.
pub(super) fn border_frame(svg: &str, border: &BorderSpec) -> Option<String> {
    let border = border.sanitized().filter(|b| b.width > 0)?;
    let mut out = svg.to_string();
    for tile in Tile::ALL {
        // A corner that is a `<use>` of another one (Amethyst.Haze mirrors
        // its top-left into the rest) is painted from that tile's own
        // elements, so the border drawn there already follows it.
        if tile.is_corner() && is_use_element(&out, &tile_id(tile, "")) {
            continue;
        }
        out = if tile.is_corner() && tile_view(&out, tile, "").is_none() {
            corner_arc_border(&out, tile, &border)?
        } else {
            restyle_tile(&out, tile, "", 0.0, Some(&border))?
        };
    }
    Some(out)
}

fn is_use_element(svg: &str, id: &str) -> bool {
    element_range(svg, id).and_then(|(s, e)| tag_name_at(&svg[s..e], 0).map(|n| n == "use")).unwrap_or(false)
}

/// Numbers in a path `d` string, in order (commands skipped).
fn path_numbers(d: &str) -> Vec<f64> {
    let re = regex::Regex::new(r"-?\d+\.?\d*(?:[eE]-?\d+)?").expect("static regex");
    re.find_iter(d).filter_map(|m| m.as_str().parse().ok()).collect()
}

/// Bounding box of the points a simple path visits (`M C L H V` and their
/// relative forms, `Z`). `None` for any other command, which Prism then
/// declines to draw a border on rather than guess.
fn simple_path_bbox(d: &str) -> Option<(f64, f64, f64, f64)> {
    let cmd_re = regex::Regex::new(r"([MmCcLlHhVvZz])([^MmCcLlHhVvZzAaSsQqTt]*)").ok()?;
    if d.chars().any(|c| matches!(c, 'A' | 'a' | 'S' | 's' | 'Q' | 'q' | 'T' | 't')) {
        return None;
    }
    let (mut cx, mut cy) = (0.0f64, 0.0f64);
    let (mut minx, mut miny, mut maxx, mut maxy) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    let mut note = |x: f64, y: f64| {
        minx = minx.min(x);
        maxx = maxx.max(x);
        miny = miny.min(y);
        maxy = maxy.max(y);
    };
    for c in cmd_re.captures_iter(d) {
        let n = path_numbers(&c[2]);
        let rel = c[1].chars().next()?.is_ascii_lowercase();
        match c[1].to_ascii_uppercase().as_str() {
            "M" | "L" => {
                for p in n.chunks_exact(2) {
                    (cx, cy) = if rel { (cx + p[0], cy + p[1]) } else { (p[0], p[1]) };
                    note(cx, cy);
                }
            }
            "H" => {
                for v in n {
                    cx = if rel { cx + v } else { v };
                    note(cx, cy);
                }
            }
            "V" => {
                for v in n {
                    cy = if rel { cy + v } else { v };
                    note(cx, cy);
                }
            }
            "C" => {
                for p in n.chunks_exact(6) {
                    let (bx, by) = (cx, cy);
                    for q in p.chunks_exact(2) {
                        let (x, y) = if rel { (bx + q[0], by + q[1]) } else { (q[0], q[1]) };
                        note(x, y);
                    }
                    (cx, cy) = if rel { (bx + p[4], by + p[5]) } else { (p[4], p[5]) };
                }
            }
            _ => {}
        }
    }
    (minx <= maxx).then_some((minx, miny, maxx, maxy))
}

/// A corner tile that is a single rounded fill path (`M start C … end`,
/// then straight sides) gets its border as a stroked copy of that arc, set
/// half a border-width inside it and run out to the tile's edges so it
/// meets the edge tiles' bands. `None` for any corner that isn't that shape.
fn corner_arc_border(svg: &str, tile: Tile, border: &BorderSpec) -> Option<String> {
    let id = tile_id(tile, "");
    let (start, end) = element_range(svg, &id)?;
    let text = &svg[start..end];
    if tag_name_at(text, 0)? != "g" {
        return None;
    }
    let tag_re = regex::Regex::new(r"<path\b[^>]*>").ok()?;
    let path_tag = tag_re.find(text)?.as_str();
    let d = attr(path_tag, "d")?;
    let transform = attr(path_tag, "transform").map(str::to_string);
    if let Some(t) = &transform {
        if !parse_transform(t)?.is_upright() {
            return None;
        }
    }

    let arc_re = regex::Regex::new(r"^\s*M\s*([^CcMm]+)C\s*([^A-Za-z]+)").ok()?;
    let caps = arc_re.captures(d)?;
    let m = path_numbers(&caps[1]);
    let c = path_numbers(&caps[2]);
    if m.len() != 2 || c.len() < 6 {
        return None;
    }
    let (s, p1, p2, e) = ((m[0], m[1]), (c[0], c[1]), (c[2], c[3]), (c[4], c[5]));
    let (minx, miny, maxx, maxy) = simple_path_bbox(d)?;

    // The arc's centre is the corner of the s/e rectangle on the inner side.
    let outer = match tile {
        Tile::TopLeft => (s.0.min(e.0), s.1.min(e.1)),
        Tile::TopRight => (s.0.max(e.0), s.1.min(e.1)),
        Tile::BottomLeft => (s.0.min(e.0), s.1.max(e.1)),
        Tile::BottomRight => (s.0.max(e.0), s.1.max(e.1)),
        _ => return None,
    };
    let dist = |a: (f64, f64), b: (f64, f64)| ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt();
    let cands = [(s.0, e.1), (e.0, s.1)];
    let ctr = if dist(cands[0], outer) >= dist(cands[1], outer) { cands[0] } else { cands[1] };
    let (rs, re_) = (dist(ctr, s), dist(ctr, e));
    if rs < 1.0 || (rs - re_).abs() > rs * 0.05 {
        return None;
    }
    let bw = (border.width as f64).min(rs * 0.9);
    let k = (rs - bw / 2.0) / rs;
    let inset = |q: (f64, f64)| (ctr.0 + (q.0 - ctr.0) * k, ctr.1 + (q.1 - ctr.1) * k);
    let (si, p1i, p2i, ei) = (inset(s), inset(p1), inset(p2), inset(e));

    // Run each end straight out to the tile's own edge, away from the other end.
    let run = |p: (f64, f64), other: (f64, f64), pi: (f64, f64)| -> Option<(f64, f64)> {
        if (p.0 - ctr.0).abs() < 1e-3 {
            Some((if p.0 >= other.0 { maxx } else { minx }, pi.1))
        } else if (p.1 - ctr.1).abs() < 1e-3 {
            Some((pi.0, if p.1 >= other.1 { maxy } else { miny }))
        } else {
            None
        }
    };
    let (xs, xe) = (run(s, e, si)?, run(e, s, ei)?);
    let g = |q: (f64, f64)| format!("{:.4},{:.4}", q.0, q.1);
    let arc_d = format!("M {} L {} C {} {} {} L {}", g(xs), g(si), g(p1i), g(p2i), g(ei), g(xe));
    let band = format!(
        r#"<path id="{BORDER_ID_PREFIX}{id}-arc" data-prism-border="{w}|{color}|{op}"{tr} style="fill:none;stroke:{color};stroke-opacity:{alpha:.4};stroke-width:{bw:.4}" d="{arc_d}" />"#,
        w = border.width,
        color = border.color,
        op = border.opacity,
        tr = transform.map(|t| format!(r#" transform="{t}""#)).unwrap_or_default(),
        alpha = border.opacity as f64 / 100.0,
    );
    let close = text.rfind("</g>")?;
    let mut new_text = text.to_string();
    new_text.insert_str(close, &band);
    let mut out = svg.to_string();
    out.replace_range(start..end, &new_text);
    Some(out)
}

/// Whether a frame's tiles can take a border at all (read off the pristine file).
pub(super) fn frame_takes_border(svg: &str) -> bool {
    let probe = BorderSpec { width: 1, color: "#ffffff".into(), opacity: 100 };
    border_frame(svg, &probe).is_some()
}

/// Largest border the frame's tiles can hold, in SVG units.
pub(super) fn frame_max_border(svg: &str) -> u8 {
    Tile::ALL
        .iter()
        .filter_map(|t| {
            let v = tile_view(svg, *t, "")?;
            Some(t.inward_extent(&v.base()?.in_band_space))
        })
        .fold(f64::MAX, f64::min)
        .min(12.0)
        .floor()
        .max(0.0) as u8
}

/// Like `rewrite_opacity`, but sets the Visual channel to an *absolute*
/// look instead of scaling down: `target_alpha` (1 = solid, 0 = clear) is
/// the effective alpha of the main fill tile (`reference_alpha`), and every
/// other Visual element keeps its baseline proportion to it, clamped at 1.
/// The multiplier `s = target / reference` may exceed 1, so it is applied
/// to ONE property per element (`opacity` if present, else the fill/stop
/// one), clamped, with any clamped remainder pushed onto the other so the
/// effective alpha still reaches `min(1, s x baseline)`. Shadow follows
/// `blur_factor` and Mask is untouched, exactly as in `rewrite_opacity`.
pub(super) fn rewrite_opacity_absolute(svg: &str, target_alpha: f32, blur_factor: f32) -> String {
    let s_mul = target_alpha.clamp(0.0, 1.0) / reference_alpha(svg);
    let base = rewrite_opacity(svg, 1.0, blur_factor);
    let ranges = classify_ranges(&base);
    let tag_re = regex::Regex::new(r"<[^<>]*>").expect("static regex");
    let fmt = |p: &OpacityProp, v: f32| {
        if p.is_attr { format!(r#"{}="{:.4}""#, p.name, v) } else { format!("{}:{:.4}", p.name, v) }
    };

    let mut out = String::with_capacity(base.len());
    let mut last = 0;
    for t in tag_re.find_iter(&base) {
        if ranges.iter().any(|(s, e, _)| t.start() >= *s && t.end() <= *e) {
            continue; // Mask / Shadow: handled (or deliberately not) above
        }
        let tag = t.as_str();
        let props = tag_opacity_props(tag);
        let primary = props.iter().position(|p| p.name == "opacity").or(if props.is_empty() { None } else { Some(0) });
        let Some(pi) = primary else { continue };
        let other = props.iter().enumerate().find(|(i, _)| *i != pi).map(|(i, _)| i);
        let a_primary = props[pi].value;
        let a_other = other.map(|i| props[i].value).unwrap_or(1.0);
        let target = (a_primary * a_other * s_mul).min(1.0);
        let new_primary = (a_primary * s_mul).min(1.0);
        let new_other = if new_primary > 0.0 { (target / new_primary).min(1.0) } else { a_other };

        let mut edits: Vec<(usize, usize, String)> = vec![(props[pi].span.0, props[pi].span.1, fmt(&props[pi], new_primary))];
        if let Some(oi) = other {
            edits.push((props[oi].span.0, props[oi].span.1, fmt(&props[oi], new_other)));
        }
        edits.sort_by_key(|(s, _, _)| std::cmp::Reverse(*s));
        let mut new_tag = tag.to_string();
        for (s, e, text) in edits {
            new_tag.replace_range(s..e, &text);
        }
        out.push_str(&base[last..t.start()]);
        out.push_str(&new_tag);
        last = t.end();
    }
    out.push_str(&base[last..]);
    out
}

/// Byte ranges of every element whose `id` attribute starts with `mask-`
/// or `shadow-`, tagged with which `Channel` it belongs to (the whole
/// element, from its opening `<` to its closing `>`/`/>` — including any
/// children, if it's a `<g>` wrapping a child shape rather than a bare
/// self-closing element).
fn classify_ranges(svg: &str) -> Vec<(usize, usize, Channel)> {
    let id_re =
        regex::Regex::new(r#"id\s*=\s*"(mask|shadow)-[a-zA-Z0-9_-]*""#).expect("static regex");
    let mut ranges = Vec::new();

    for id_match in id_re.find_iter(svg) {
        let channel = if svg[id_match.start()..id_match.end()].contains("\"mask-") {
            Channel::Mask
        } else {
            Channel::Shadow
        };
        if let Some((start, end)) = enclosing_element_range(svg, id_match.start(), id_match.end()) {
            ranges.push((start, end, channel));
        }
    }

    ranges
}

pub(super) fn log(msg: &str) {
    // Plain stderr, not a log crate — visible directly in the `pnpm tauri
    // dev` output this project already tails during live testing, no new
    // infrastructure needed. Added 2026-08-26 after multiple silent-
    // failure rounds on this exact module where nothing but re-inspecting
    // files by hand after the fact showed what actually happened.
    eprintln!("[panel_theme] {msg}");
}

fn set_panel_opacity_modes(mode_value: &str) -> Result<(), String> {
    for panel in crate::kde::panels::discover_panels() {
        let panel_group = format!("Panel {}", panel.id);
        let groups = ["PlasmaViews", panel_group.as_str()];
        log(&format!("writing PanelOpacityMode={mode_value} for panel {}", panel.id));
        if !config::write_nested(
            "plasma-org.kde.plasma.desktop-appletsrc",
            &groups,
            "PanelOpacityMode",
            mode_value,
        ) {
            return Err(format!("kwriteconfig6 failed writing PanelOpacityMode for panel {}", panel.id));
        }
    }
    Ok(())
}

/// A dedicated, **theme-keyed** pristine baseline — deliberately not the
/// shared `backups::snapshot_file` tree searched by filename alone.
/// Confirmed live (2026-08-27) that was a real bug: `panel-background.svgz`
/// is the same basename across every theme, so a filename-only lookup
/// picked up a completely different theme's backup as if it were the
/// current theme's original — Amethyst.Haze's real file had an untouched
/// mtime from days earlier while 14 same-named backups from *other*
/// themes existed in the shared tree. One fixed, idempotent file per
/// theme name sidesteps the collision entirely.
fn pristine_baseline_path(theme_name: &str) -> Option<PathBuf> {
    let safe_name: String = theme_name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') { c } else { '_' })
        .collect();
    Some(
        dirs::config_dir()?
            .join("prism")
            .join("cache")
            .join("panel_theme_pristine")
            .join(format!("{safe_name}.svgz")),
    )
}

/// Shared core for every panel control: rewrites the active theme's
/// `panel-background.svgz` from its pristine baseline using *all* of
/// them at once in a single pass, so no control's Apply ever clobbers
/// another's last-set value. `opacity_percent` (0-100, 0 = fully opaque)
/// drives the main Transparency slider's `Visual` channel;
/// `blur_percent` (0-100, 0 = shadow layer fully hidden, 100 = original
/// pristine weight) drives the separate Blur/Haze slider's `Shadow`
/// channel; `corner_radius` and `border` reshape the visible 9-patch
/// tiles (see `Tile`'s doc comment). Every `set_panel_*` is a thin
/// wrapper that reads the *other* controls' current values first, so
/// moving one never resets another back to its default.
fn apply_panel_style(
    opacity_percent: u8,
    blur_percent: u8,
    corner_radius: u8,
    border: &BorderSpec,
    edge_opacity_percent: Option<u8>,
    edge_colors: &[EdgeColor],
    edges: &[PanelEdge],
) -> Result<(), String> {
    let opacity_percent = opacity_percent.min(100);
    let blur_percent = blur_percent.min(100);
    let visual_factor = (100 - opacity_percent) as f32 / 100.0;
    let blur_factor = blur_percent as f32 / 100.0;

    let (theme_name, _) = owning_theme()
        .ok_or("could not find a panel-background.svgz anywhere (checked the active theme and the default fallback, under both layout conventions)")?;
    let (source, target) = source_and_target()?;
    log(&format!(
        "theme={theme_name} opacity_percent={opacity_percent} blur_percent={blur_percent} corner_radius={corner_radius} border={border:?} edge_opacity={edge_opacity_percent:?} edges={edges:?} visual_factor={visual_factor:.4} blur_factor={blur_factor:.4} source={} target={}",
        source.display(),
        target.display()
    ));

    let baseline_path = pristine_baseline_path(&theme_name)
        .ok_or("could not resolve pristine-baseline cache path")?;

    // Establish (or reuse) the pristine baseline — copy the *source* (the
    // real effective file, before any Prism edit) the first time only,
    // then always read the baseline to scale from *that* copy, never from
    // target's current (possibly already-scaled) content. Also goes
    // through the normal spec §23 backup path for the general undo audit
    // trail, even though scaling itself no longer relies on it (that
    // shared, filename-keyed tree is what caused the theme-mixup bug this
    // replaces).
    if baseline_path.is_file() {
        log(&format!("reusing existing pristine baseline: {}", baseline_path.display()));
    } else {
        backups::snapshot_file(&source);
        if let Some(parent) = baseline_path.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        fs::copy(&source, &baseline_path).map_err(|e| e.to_string())?;
        log(&format!("captured new pristine baseline for '{theme_name}': {}", baseline_path.display()));
    }

    let baseline_svg = gunzip(&baseline_path)?;
    let before_sample = first_opacity_value(&baseline_svg, Channel::Visual);
    let before_shadow_sample = first_opacity_value(&baseline_svg, Channel::Shadow);
    let sampled = rewrite_opacity(&baseline_svg, visual_factor, blur_factor);
    let after_sample = first_opacity_value(&sampled, Channel::Visual);
    let after_shadow_sample = first_opacity_value(&sampled, Channel::Shadow);
    log(&format!(
        "sample visual opacity: baseline={before_sample:?} -> written={after_sample:?}; sample shadow opacity: baseline={before_shadow_sample:?} -> written={after_shadow_sample:?}"
    ));

    let rewritten = build_panel_svg(
        &baseline_svg,
        opacity_percent,
        blur_percent,
        corner_radius,
        border,
        edge_opacity_percent,
        edge_colors,
        edges,
    );

    gzip_write(&target, &rewritten)?;

    // Two distinct caches, both confirmed live to cause stale/garbled
    // rendering if skipped (the pixelation bug on `default`, now the
    // "blur"-looking artifact on Amethyst.Haze): kbuildsycoca6 indexes
    // *which* KPackage resources exist (needed the first time a new local
    // override file appears at all); plasma_theme_<name>.kcache is a
    // completely separate, larger cache of the *rendered* SVG content
    // itself, keyed by theme name, that doesn't get invalidated just by
    // the source file's mtime changing. Both cleared unconditionally —
    // cheap, idempotent, and a whole class of bug simpler than trying to
    // detect which one actually needs it this time.
    let sycoca_status = std::process::Command::new("kbuildsycoca6").status();
    log(&format!("kbuildsycoca6 status: {sycoca_status:?}"));

    if let Some(cache_file) = theme_render_cache_path(&theme_name) {
        let removed = fs::remove_file(&cache_file);
        log(&format!("removed theme render cache {}: {:?}", cache_file.display(), removed.is_ok()));
    }

    set_panel_opacity_modes("2") // Translucent — the only mode that reads this file at all
}

/// Sets panel/dock **transparency** (0-100, 0 = fully opaque, 100 = fully
/// see-through), preserving whatever Blur/Haze level is currently set.
/// Edits the active theme's own `panel-background.svgz` in place (or
/// creates a local override shadowing the system copy, never touching
/// `/usr/share` — spec §29) rather than activating a separate theme.
/// Writes config only — does **not** restart the Plasma shell itself
/// (spec §24.2 rule 1: only ever from the explicit, user-warned "Restart
/// desktop shell" action).
pub fn set_panel_opacity(percent: u8) -> Result<(), String> {
    apply_panel_style(
        percent,
        get_panel_blur(),
        get_panel_corner_radius(),
        &get_panel_border(),
        get_panel_edge_opacity(),
        &get_panel_edge_colors(),
        &target_edges(),
    )
}

/// Sets the **Blur/Haze** level (0-100, 0 = no blur at all, 100 =
/// KWin's own strongest blur radius) independently of the main
/// Transparency slider.
///
/// Two separate mechanisms, both driven by this one slider:
/// 1. The SVG `shadow-*` layer (see `rewrite_opacity`'s doc comment) —
///    scaled proportionally, same as always. Subtle, cosmetic.
/// 2. **The actual fix** (`compositor_blur`, added 2026-08-27 after
///    confirming live that fixing #1 alone did *not* remove the reported
///    haze): KWin's own `blur` compositor effect renders real Gaussian
///    blur behind translucent panels, completely independent of the SVG.
///    At 0% it's force-unloaded live. Above 0%, it's loaded and its own
///    `BlurStrength` is set proportionally — confirmed via a pixel-diffed
///    screenshot test that this is a real, live-adjustable radius and
///    not a no-op (see `compositor_blur`'s doc comment).
pub fn set_panel_blur(percent: u8) -> Result<(), String> {
    apply_panel_style(
        get_panel_opacity(),
        percent,
        get_panel_corner_radius(),
        &get_panel_border(),
        get_panel_edge_opacity(),
        &get_panel_edge_colors(),
        &target_edges(),
    )?;
    crate::kde::compositor_blur::set_enabled(percent > 0)?;
    if percent > 0 {
        crate::kde::compositor_blur::set_strength(percent)?;
    }
    Ok(())
}

/// Sets the panel/dock **corner radius** in SVG user units (≈ px at 1×;
/// 0 = the theme's own square corners, up to
/// `panel_shape_info().max_radius`) — see `Tile`'s doc comment for the
/// mechanism and for why it's the visible tiles, not the `mask-*`
/// groups. Preserves every other panel control's current value, same
/// pattern as `set_panel_opacity`/`set_panel_blur`.
pub fn set_panel_corner_radius(radius: u8, edges: Vec<PanelEdge>) -> Result<(), String> {
    apply_panel_style(
        get_panel_opacity(),
        get_panel_blur(),
        radius.min(MAX_CORNER_RADIUS_PX),
        &get_panel_border(),
        get_panel_edge_opacity(),
        &get_panel_edge_colors(),
        &edges,
    )
}

/// Hard ceiling for the panel/dock corner radius, in px, whatever the
/// theme's tiles could technically take. Larger radii stop looking like a
/// rounded panel and start eating the content.
pub const MAX_CORNER_RADIUS_PX: u8 = 30;

/// The radius limit a theme's corner tiles allow (`tile_limit`, in SVG
/// units), capped at [`MAX_CORNER_RADIUS_PX`].
fn cap_radius(tile_limit: f64) -> u8 {
    tile_limit.floor().clamp(0.0, f64::from(MAX_CORNER_RADIUS_PX)) as u8
}

/// Sets the panel/dock **border** — width in SVG user units (≈ px at
/// 1×; 0 removes it), `#rrggbb` colour, and its own 0-100 opacity.
/// Preserves every other panel control's current value.
pub fn set_panel_border(border: BorderSpec, edges: Vec<PanelEdge>) -> Result<(), String> {
    if border.width > 0 && border.sanitized().is_none() {
        return Err(format!("border colour must be a #rrggbb literal, got '{}'", border.color));
    }
    apply_panel_style(
        get_panel_opacity(),
        get_panel_blur(),
        get_panel_corner_radius(),
        &border,
        get_panel_edge_opacity(),
        &get_panel_edge_colors(),
        &edges,
    )
}

/// Gives the targeted panels (`edges`, the ones the shape applies to) their
/// own **transparency** (0-100, 0 = solid), independent of the main
/// Transparency slider; `None` makes them follow the main slider again.
/// Works through the same edge-prefixed frames as the shape (see
/// `build_panel_svg`); Blur/Haze stays shared. Preserves every other
/// control's current value.
pub fn set_panel_edge_opacity(percent: Option<u8>, edges: Vec<PanelEdge>) -> Result<(), String> {
    apply_panel_style(
        get_panel_opacity(),
        get_panel_blur(),
        get_panel_corner_radius(),
        &get_panel_border(),
        percent.map(|p| p.min(100)),
        &get_panel_edge_colors(),
        &edges,
    )
}

/// A panel's own background colour (`#rrggbb`).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct EdgeColor {
    pub edge: PanelEdge,
    pub color: String,
}

/// Gives individual panels their own **background colour**. Only panels in
/// `edges` (the ones the shape applies to) can carry one; a panel left out
/// of `colors` follows the theme's colour. Preserves every other control.
pub fn set_panel_edge_colors(colors: Vec<EdgeColor>, edges: Vec<PanelEdge>) -> Result<(), String> {
    let re = regex::Regex::new(r"^#[0-9a-fA-F]{6}$").expect("static regex");
    if let Some(bad) = colors.iter().find(|c| !re.is_match(&c.color)) {
        return Err(format!("background colour must be a #rrggbb literal, got '{}'", bad.color));
    }
    let colors: Vec<EdgeColor> = colors
        .into_iter()
        .filter(|c| edges.contains(&c.edge))
        .map(|c| EdgeColor { edge: c.edge, color: c.color.to_lowercase() })
        .collect();
    apply_panel_style(
        get_panel_opacity(),
        get_panel_blur(),
        get_panel_corner_radius(),
        &get_panel_border(),
        get_panel_edge_opacity(),
        &colors,
        &edges,
    )
}

/// Each panel's own colour as last written, read off the markers.
pub fn get_panel_edge_colors() -> Vec<EdgeColor> {
    let Ok((_, target)) = source_and_target() else { return Vec::new() };
    let Ok(svg) = gunzip(&target) else { return Vec::new() };
    edge_colors_from(&svg)
}

/// The separate transparency the targeted edges currently have, `None`
/// when they follow the main Transparency.
pub fn get_panel_edge_opacity() -> Option<u8> {
    let (_, target) = source_and_target().ok()?;
    edge_opacity_from(&gunzip(&target).ok()?)
}

/// Which edges the shape currently applies to — read back off the
/// markers so Transparency/Blur, which have nothing to say about
/// targeting, re-apply the shape exactly where it already is instead of
/// dropping or spreading it.
fn target_edges() -> Vec<PanelEdge> {
    let Ok((_, target)) = source_and_target() else { return Vec::new() };
    let Ok(svg) = gunzip(&target) else { return Vec::new() };
    shaped_edges(&svg)
}

/// The border currently written into the active theme's panel
/// background — width 0 (no border) for a theme Prism has never
/// written, or one it can't reshape.
pub fn get_panel_border() -> BorderSpec {
    let Ok((_, target)) = source_and_target() else { return BorderSpec::default() };
    let Ok(svg) = gunzip(&target) else { return BorderSpec::default() };
    border_from(&svg)
}

/// Radius currently carved into the active theme's corner tiles,
/// measured against the pristine baseline (see `corner_radius_between`)
/// — 0 for a theme Prism has never written, or one it can't carve.
pub fn get_panel_corner_radius() -> u8 {
    let Ok((_, target)) = source_and_target() else { return 0 };
    let Ok(svg) = gunzip(&target) else { return 0 };
    radius_from(&svg)
}

/// Current Blur/Haze percent. Reads straight from `compositor_blur` —
/// that's the real, confirmed-working lever now (see `set_panel_blur`'s
/// doc comment); the SVG `shadow-*` ratio used to be the only signal
/// here but was never what actually made the panel look hazy, so it's no
/// longer part of the readback. 0 when KWin's blur effect isn't loaded
/// at all; otherwise `compositor_blur::get_strength_percent()`.
pub fn get_panel_blur() -> u8 {
    if !crate::kde::compositor_blur::is_loaded() {
        return 0;
    }
    crate::kde::compositor_blur::get_strength_percent()
}

// ---------------------------------------------------------------------
// Panel shape — corner radius and border, carved into the theme's own
// visible 9-patch tiles.
// ---------------------------------------------------------------------

/// SVG's 2×3 affine: `x' = a·x + c·y + e`, `y' = b·x + d·y + f`.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Affine {
    a: f64,
    b: f64,
    c: f64,
    d: f64,
    e: f64,
    f: f64,
}

const EPS: f64 = 1e-6;

impl Affine {
    const IDENTITY: Affine = Affine { a: 1.0, b: 0.0, c: 0.0, d: 1.0, e: 0.0, f: 0.0 };

    /// `outer ∘ inner` — a point in `inner`'s space mapped out through
    /// both, i.e. what you get by nesting an `inner`-transformed element
    /// inside an `outer`-transformed one.
    fn compose(outer: Affine, inner: Affine) -> Affine {
        Affine {
            a: outer.a * inner.a + outer.c * inner.b,
            b: outer.b * inner.a + outer.d * inner.b,
            c: outer.a * inner.c + outer.c * inner.d,
            d: outer.b * inner.c + outer.d * inner.d,
            e: outer.a * inner.e + outer.c * inner.f + outer.e,
            f: outer.b * inner.e + outer.d * inner.f + outer.f,
        }
    }

    fn apply(&self, p: (f64, f64)) -> (f64, f64) {
        (self.a * p.0 + self.c * p.1 + self.e, self.b * p.0 + self.d * p.1 + self.f)
    }

    fn is_identity(&self) -> bool {
        (self.a - 1.0).abs() < EPS
            && self.b.abs() < EPS
            && self.c.abs() < EPS
            && (self.d - 1.0).abs() < EPS
            && self.e.abs() < EPS
            && self.f.abs() < EPS
    }

    /// Maps axis-aligned rectangles to axis-aligned rectangles — true
    /// for any multiple of a 90° rotation combined with scaling and
    /// translation, false for a general rotation or a skew (where a
    /// bounding box would silently be the wrong shape).
    fn keeps_rects_axis_aligned(&self) -> bool {
        (self.b.abs() < EPS && self.c.abs() < EPS) || (self.a.abs() < EPS && self.d.abs() < EPS)
    }

    /// No rotation, no flip — so "up" in this space is still "up" on
    /// screen, which is what lets a tile's *name* (`top`, `bottomleft`,
    /// …) decide which of its sides faces out of the panel.
    fn is_upright(&self) -> bool {
        self.b.abs() < EPS && self.c.abs() < EPS && self.a > 0.0 && self.d > 0.0
    }
}

/// Parses an SVG `transform` list. `skewX`/`skewY` (and anything
/// unrecognised) return `None` so the caller fails closed rather than
/// mis-placing geometry.
fn parse_transform(s: &str) -> Option<Affine> {
    let re = regex::Regex::new(r"([a-zA-Z]+)\s*\(([^)]*)\)").ok()?;
    let mut out = Affine::IDENTITY;
    let mut saw_any = false;
    for caps in re.captures_iter(s) {
        saw_any = true;
        let args: Vec<f64> = caps[2]
            .split(|c: char| c == ',' || c.is_whitespace())
            .filter(|t| !t.is_empty())
            .map(|t| t.parse::<f64>())
            .collect::<Result<_, _>>()
            .ok()?;
        let m = match (&caps[1], args.len()) {
            ("translate", 1) => Affine { e: args[0], ..Affine::IDENTITY },
            ("translate", 2) => Affine { e: args[0], f: args[1], ..Affine::IDENTITY },
            ("scale", 1) => Affine { a: args[0], d: args[0], ..Affine::IDENTITY },
            ("scale", 2) => Affine { a: args[0], d: args[1], ..Affine::IDENTITY },
            ("rotate", 1) | ("rotate", 3) => {
                let (sin, cos) = args[0].to_radians().sin_cos();
                let r = Affine { a: cos, b: sin, c: -sin, d: cos, e: 0.0, f: 0.0 };
                if args.len() == 3 {
                    let to = Affine { e: args[1], f: args[2], ..Affine::IDENTITY };
                    let back = Affine { e: -args[1], f: -args[2], ..Affine::IDENTITY };
                    Affine::compose(Affine::compose(to, r), back)
                } else {
                    r
                }
            }
            ("matrix", 6) => Affine { a: args[0], b: args[1], c: args[2], d: args[3], e: args[4], f: args[5] },
            _ => return None,
        };
        out = Affine::compose(out, m);
    }
    if saw_any {
        Some(out)
    } else {
        // An attribute that parsed to nothing at all (e.g. `transform=""`)
        // is identity, not a failure.
        Some(Affine::IDENTITY)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Rect {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

impl Rect {
    fn transformed(&self, m: &Affine) -> Rect {
        let pts = [
            m.apply((self.x, self.y)),
            m.apply((self.x + self.w, self.y)),
            m.apply((self.x, self.y + self.h)),
            m.apply((self.x + self.w, self.y + self.h)),
        ];
        let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
        for (px, py) in pts {
            x0 = x0.min(px);
            y0 = y0.min(py);
            x1 = x1.max(px);
            y1 = y1.max(py);
        }
        Rect { x: x0, y: y0, w: x1 - x0, h: y1 - y0 }
    }
}

/// Cubic-bezier control-point offset that best approximates a quarter
/// circle (4/3·(√2−1)).
const KAPPA: f64 = 0.552_284_749_8;

/// One of the nine FrameSvg tiles Prism reshapes. The name is not just a
/// label: it says which side (or corner) of the tile faces *out* of the
/// panel, which is the side the border hugs and the corner that gets
/// rounded.
///
/// **Why these and not the `mask-*` groups.** First attempt (2026-09-07,
/// replaced the same day) scaled the bezier corner inside the theme's
/// `mask-*` groups — they're a ready-made parametric quarter-circle, so
/// they looked like the obvious lever. Confirmed live it does nothing
/// visible: after a full `plasmashell --replace` the dock's corners were
/// pixel-identical (the user checked a before/after crop). The `mask-*`
/// groups are the FrameSvg *hit-region* mask, not what's painted. What's
/// painted is this unprefixed set — and in Amethyst.Haze each corner is
/// a plain 12×12 `<rect>` with no curve at all, which is why the theme
/// ships square corners in the first place. So there's no radius to
/// *scale*: the tile has to be carved (base square → path with one
/// rounded outer corner), and decorative highlight slivers riding its
/// outer edges get trimmed back by the same radius so they don't poke
/// out past the curve. Confirmed live 2026-09-07 that carving these
/// *does* round the dock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tile {
    TopLeft,
    Top,
    TopRight,
    Left,
    Right,
    BottomLeft,
    Bottom,
    BottomRight,
}

impl Tile {
    const CORNERS: [Tile; 4] = [Tile::TopLeft, Tile::TopRight, Tile::BottomLeft, Tile::BottomRight];
    const ALL: [Tile; 8] = [
        Tile::TopLeft,
        Tile::Top,
        Tile::TopRight,
        Tile::Left,
        Tile::Right,
        Tile::BottomLeft,
        Tile::Bottom,
        Tile::BottomRight,
    ];

    fn id(self) -> &'static str {
        match self {
            Tile::TopLeft => "topleft",
            Tile::Top => "top",
            Tile::TopRight => "topright",
            Tile::Left => "left",
            Tile::Right => "right",
            Tile::BottomLeft => "bottomleft",
            Tile::Bottom => "bottom",
            Tile::BottomRight => "bottomright",
        }
    }

    fn is_corner(self) -> bool {
        Tile::CORNERS.contains(&self)
    }

    /// The tile's outer corner point — only meaningful for corners.
    fn outer_corner(self, r: &Rect) -> (f64, f64) {
        match self {
            Tile::TopLeft => (r.x, r.y),
            Tile::TopRight => (r.x + r.w, r.y),
            Tile::BottomLeft => (r.x, r.y + r.h),
            Tile::BottomRight => (r.x + r.w, r.y + r.h),
            _ => (r.x, r.y),
        }
    }

    /// How thick the tile is in the direction the border grows inward —
    /// the cap on border width for this tile.
    fn inward_extent(self, r: &Rect) -> f64 {
        match self {
            Tile::Top | Tile::Bottom => r.h,
            Tile::Left | Tile::Right => r.w,
            _ => r.w.min(r.h),
        }
    }

    /// Which of the tile's sides face out of the panel — one for an edge
    /// tile, two for a corner.
    fn outer_sides(self) -> &'static [Side] {
        match self {
            Tile::Top => &[Side::Top],
            Tile::Bottom => &[Side::Bottom],
            Tile::Left => &[Side::Left],
            Tile::Right => &[Side::Right],
            Tile::TopLeft => &[Side::Top, Side::Left],
            Tile::TopRight => &[Side::Top, Side::Right],
            Tile::BottomLeft => &[Side::Bottom, Side::Left],
            Tile::BottomRight => &[Side::Bottom, Side::Right],
        }
    }

    /// The tile's painted area once a border of `bw` is carved out of
    /// it — pulled in from the outer sides only, so the panel's own
    /// background stops where the border begins instead of sitting
    /// underneath it. That's what lets a semi-transparent border show
    /// the wallpaper rather than just tinting the panel fill.
    fn fill_area(self, b: Rect, bw: f64) -> Rect {
        let mut r = b;
        for side in self.outer_sides() {
            match side {
                Side::Top => {
                    r.y += bw;
                    r.h -= bw;
                }
                Side::Bottom => r.h -= bw,
                Side::Left => {
                    r.x += bw;
                    r.w -= bw;
                }
                Side::Right => r.w -= bw,
            }
        }
        r
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Side {
    Top,
    Bottom,
    Left,
    Right,
}

/// A `<rect>` found inside a tile: where it sits in the source text, its
/// coordinates as written, and those coordinates mapped into the space
/// the tile's added band will be written in.
#[derive(Debug, Clone, Copy)]
struct TileRect {
    range: (usize, usize),
    /// As written — the space its own `d`/`x`/`y` live in.
    local: Rect,
    /// `local` mapped into the band space.
    in_band_space: Rect,
    /// Band space and local space are the same, so this rect can be
    /// rewritten in place (needed for corner carving).
    direct: bool,
}

/// Byte range of the whole element carrying exactly `id="<id>"` — a
/// self-closing tag, or an opening tag through its matching close.
pub(super) fn element_range(svg: &str, id: &str) -> Option<(usize, usize)> {
    let id_attr = format!(r#"id="{id}""#);
    let id_pos = svg.find(&id_attr)?;
    enclosing_element_range(svg, id_pos, id_pos + id_attr.len())
}

/// Given the byte range of an `id="..."` attribute, the range of the
/// element that carries it: from its opening `<` to the end of its own
/// `/>` if it self-closes, otherwise to its matching close tag,
/// depth-counted on the tag name so nested same-named children (a `<g>`
/// inside a `<g>`) don't end it early. Malformed/unclosed input
/// protects to EOF rather than under-covering.
fn enclosing_element_range(svg: &str, id_start: usize, id_end: usize) -> Option<(usize, usize)> {
    let tag_start = svg[..id_start].rfind('<')?;
    let after_id = &svg[id_end..];
    let next_lt = after_id.find('<').unwrap_or(after_id.len());
    let this_tag_close = after_id[..next_lt].find('>')?;
    let self_closes = after_id[..this_tag_close].trim_end().ends_with('/');
    let tag_end_abs = id_end + this_tag_close + 1;
    if self_closes {
        return Some((tag_start, tag_end_abs));
    }

    let tag_name = tag_name_at(svg, tag_start)?;
    let close_pat = format!("</{tag_name}>");
    let mut depth = 1;
    let mut pos = tag_end_abs;
    loop {
        let next_open = find_open_tag(&svg[pos..], tag_name).map(|i| pos + i);
        let next_close = svg[pos..].find(close_pat.as_str()).map(|i| pos + i);
        match (next_open, next_close) {
            (Some(o), Some(c)) if o < c => {
                depth += 1;
                pos = o + 1 + tag_name.len();
            }
            (_, Some(c)) => {
                depth -= 1;
                pos = c + close_pat.len();
                if depth == 0 {
                    return Some((tag_start, pos));
                }
            }
            _ => return Some((tag_start, svg.len())),
        }
    }
}

fn tag_name_at(svg: &str, tag_start: usize) -> Option<&str> {
    svg.get(tag_start + 1..)?
        .split(|c: char| c.is_whitespace() || c == '>' || c == '/')
        .next()
        .filter(|n| !n.is_empty())
}

/// `<name` followed by something that can't continue a tag name — so
/// looking for `<g` doesn't stop at `<glyph` or `<gradient`.
fn find_open_tag(hay: &str, name: &str) -> Option<usize> {
    let pat = format!("<{name}");
    let mut from = 0;
    while let Some(i) = hay[from..].find(&pat) {
        let at = from + i;
        let boundary =
            hay[at + pat.len()..].chars().next().map_or(true, |c| c.is_whitespace() || c == '>' || c == '/');
        if boundary {
            return Some(at);
        }
        from = at + pat.len();
    }
    None
}

/// Value of a plain (non-namespaced, whitespace-preceded) attribute on a
/// single tag's text — so `x` doesn't match `rx` or `sodipodi:x`.
fn attr<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let re = regex::Regex::new(&format!(r#"\s{name}\s*=\s*"([^"]*)""#)).ok()?;
    re.captures(tag)?.get(1).map(|m| m.as_str())
}

fn num_attr(tag: &str, name: &str) -> Option<f64> {
    attr(tag, name)?.trim().parse().ok()
}

fn tag_transform(tag: &str) -> Option<Affine> {
    match attr(tag, "transform") {
        Some(t) => parse_transform(t),
        None => Some(Affine::IDENTITY),
    }
}

/// Just an element's own opening tag, out of text that may be the whole
/// element including children — reading an attribute off the latter
/// would happily pick up a *child's* value (the bug that had a `<g
/// id="bottom">` with no transform of its own inherit its rotated
/// child's).
fn opening_tag(text: &str) -> &str {
    let mut in_quote = false;
    for (i, ch) in text.char_indices() {
        match ch {
            '"' => in_quote = !in_quote,
            '>' if !in_quote => return &text[..=i],
            _ => {}
        }
    }
    text
}

/// A tile as Prism works with it: the byte range of the whole element,
/// whether it's already a group (so a band can be appended inside) or a
/// bare shape (so it has to be wrapped first), and its `<rect>`s.
struct TileView {
    range: (usize, usize),
    is_group: bool,
    rects: Vec<TileRect>,
}

impl TileView {
    /// The tile's base square — the largest rect in it; anything else is
    /// a decorative sliver.
    fn base_index(&self) -> Option<usize> {
        self.rects
            .iter()
            .enumerate()
            .max_by(|a, b| {
                let (x, y) = (a.1.in_band_space, b.1.in_band_space);
                (x.w * x.h).partial_cmp(&(y.w * y.h)).unwrap_or(std::cmp::Ordering::Equal)
            })
            .map(|(i, _)| i)
    }

    fn base(&self) -> Option<TileRect> {
        Some(self.rects[self.base_index()?])
    }
}

/// Reads one tile out of `svg`. `None` when it isn't in a shape Prism
/// understands — missing, no rects, or a transform that would make a
/// bounding box the wrong answer (a skew or a non-right-angle rotation).
/// Callers treat `None` as "this theme is unsupported" and leave the
/// whole file alone rather than half-editing it.
///
/// "Band space" is where an added border band gets written: the group's
/// own inner space for a `<g>` tile, or the parent's space for a bare
/// shape (which is what the wrapper group introduced by
/// `wrap_bare_tile` provides). So a bare shape's own `transform` counts
/// toward the mapping and a group's does not.
fn tile_view(svg: &str, tile: Tile, prefix: &str) -> Option<TileView> {
    let range = element_range(svg, &tile_id(tile, prefix))?;
    let text = &svg[range.0..range.1];
    let name = tag_name_at(text, 0)?;
    let is_group = name == "g";

    // Band space has to share the screen's idea of "up", or the tile's
    // *name* stops telling us which of its sides faces out of the panel.
    // For a group that means its own transform must not rotate or mirror
    // (Amethyst.Haze's corner groups are plain `translate`s); for a bare
    // shape the band lands in the parent's space, which every tile shares
    // — so the only assumption left is that the layer holding all nine of
    // them is itself upright, which a mirrored panel design would have to
    // break to violate.
    if is_group && !tag_transform(opening_tag(text))?.is_upright() {
        return None;
    }

    let mut rects = Vec::new();
    if !is_group {
        if name != "rect" {
            return None;
        }
        let own = tag_transform(opening_tag(text))?;
        let local = Rect {
            x: num_attr(text, "x").unwrap_or(0.0),
            y: num_attr(text, "y").unwrap_or(0.0),
            w: num_attr(text, "width")?,
            h: num_attr(text, "height")?,
        };
        if !own.keeps_rects_axis_aligned() {
            return None;
        }
        rects.push(TileRect {
            range: (0, text.len()),
            local,
            in_band_space: local.transformed(&own),
            direct: own.is_identity(),
        });
        return Some(TileView { range, is_group, rects });
    }

    // A group: walk its children, composing transforms down from the
    // group's own inner space (its own transform deliberately excluded —
    // see the doc comment).
    let tag_re = regex::Regex::new(r"<[^>]*>").ok()?;
    let mut stack: Vec<Affine> = vec![Affine::IDENTITY];
    for m in tag_re.find_iter(text) {
        let tag = m.as_str();
        if m.start() == 0 {
            continue; // the group's own opening tag
        }
        if tag.starts_with("<!") || tag.starts_with("<?") {
            continue;
        }
        if tag.starts_with("</") {
            if stack.len() > 1 {
                stack.pop();
            }
            continue;
        }
        let Some(name) = tag_name_at(tag, 0) else { continue };
        let own = tag_transform(tag)?;
        let cumulative = Affine::compose(*stack.last()?, own);
        let self_closing = tag.trim_end().ends_with("/>");
        if name == "rect" {
            if !cumulative.keeps_rects_axis_aligned() {
                return None;
            }
            let local = Rect {
                x: num_attr(tag, "x").unwrap_or(0.0),
                y: num_attr(tag, "y").unwrap_or(0.0),
                w: num_attr(tag, "width")?,
                h: num_attr(tag, "height")?,
            };
            rects.push(TileRect {
                range: (m.start(), m.end()),
                local,
                in_band_space: local.transformed(&cumulative),
                direct: cumulative.is_identity(),
            });
        }
        if !self_closing {
            stack.push(cumulative);
        }
    }
    if rects.is_empty() {
        return None;
    }
    Some(TileView { range, is_group, rects })
}

/// The base square re-traced as a closed path with its outer corner
/// rounded by `r` and the other three left square. Always *starts* at
/// the point `r` along an edge from the outer corner — that's what
/// `corner_radius_between` measures to read the radius back later.
fn corner_path_d(b: Rect, tile: Tile, r: f64) -> String {
    let k = KAPPA * r;
    let (x, y, w, h) = (b.x, b.y, b.w, b.h);
    let parts: Vec<String> = match tile {
        Tile::TopRight => vec![
            format!("M {:.4},{:.4}", x + w, y + r),
            format!("V {:.4}", y + h),
            format!("H {:.4}", x),
            format!("V {:.4}", y),
            format!("H {:.4}", x + w - r),
            format!("C {:.4},{:.4} {:.4},{:.4} {:.4},{:.4}", x + w - r + k, y, x + w, y + r - k, x + w, y + r),
        ],
        Tile::BottomRight => vec![
            format!("M {:.4},{:.4}", x + w - r, y + h),
            format!("H {:.4}", x),
            format!("V {:.4}", y),
            format!("H {:.4}", x + w),
            format!("V {:.4}", y + h - r),
            format!(
                "C {:.4},{:.4} {:.4},{:.4} {:.4},{:.4}",
                x + w,
                y + h - r + k,
                x + w - r + k,
                y + h,
                x + w - r,
                y + h
            ),
        ],
        Tile::BottomLeft => vec![
            format!("M {:.4},{:.4}", x, y + h - r),
            format!("V {:.4}", y),
            format!("H {:.4}", x + w),
            format!("V {:.4}", y + h),
            format!("H {:.4}", x + r),
            format!("C {:.4},{:.4} {:.4},{:.4} {:.4},{:.4}", x + r - k, y + h, x, y + h - r + k, x, y + h - r),
        ],
        // TopLeft, and the never-reached non-corner arms.
        _ => vec![
            format!("M {:.4},{:.4}", x + r, y),
            format!("H {:.4}", x + w),
            format!("V {:.4}", y + h),
            format!("H {:.4}", x),
            format!("V {:.4}", y + r),
            format!("C {:.4},{:.4} {:.4},{:.4} {:.4},{:.4}", x, y + r - k, x + r - k, y, x + r, y),
        ],
    };
    format!("{} Z", parts.join(" "))
}

/// The border band hugging a corner tile's rounded outer corner: the
/// region between the outer boundary at radius `r` and the same
/// boundary pushed `bw` inward. Degenerates to a clean L-shaped band
/// when `r` is 0, and the inner corner squares off on its own once `bw`
/// grows past `r`.
fn corner_band_d(b: Rect, tile: Tile, r: f64, bw: f64) -> String {
    let ri = (r - bw).max(0.0);
    let (k, ki) = (KAPPA * r, KAPPA * ri);
    let (x, y, w, h) = (b.x, b.y, b.w, b.h);
    let parts: Vec<String> = match tile {
        Tile::TopRight => vec![
            format!("M {:.4},{:.4}", x, y),
            format!("H {:.4}", x + w - r),
            format!("C {:.4},{:.4} {:.4},{:.4} {:.4},{:.4}", x + w - r + k, y, x + w, y + r - k, x + w, y + r),
            format!("V {:.4}", y + h),
            format!("H {:.4}", x + w - bw),
            format!("V {:.4}", y + bw + ri),
            format!(
                "C {:.4},{:.4} {:.4},{:.4} {:.4},{:.4}",
                x + w - bw,
                y + bw + ri - ki,
                x + w - bw - ri + ki,
                y + bw,
                x + w - bw - ri,
                y + bw
            ),
            format!("H {:.4}", x),
        ],
        Tile::BottomRight => vec![
            format!("M {:.4},{:.4}", x + w, y),
            format!("V {:.4}", y + h - r),
            format!(
                "C {:.4},{:.4} {:.4},{:.4} {:.4},{:.4}",
                x + w,
                y + h - r + k,
                x + w - r + k,
                y + h,
                x + w - r,
                y + h
            ),
            format!("H {:.4}", x),
            format!("V {:.4}", y + h - bw),
            format!("H {:.4}", x + w - bw - ri),
            format!(
                "C {:.4},{:.4} {:.4},{:.4} {:.4},{:.4}",
                x + w - bw - ri + ki,
                y + h - bw,
                x + w - bw,
                y + h - bw - ri + ki,
                x + w - bw,
                y + h - bw - ri
            ),
            format!("V {:.4}", y),
        ],
        Tile::BottomLeft => vec![
            format!("M {:.4},{:.4}", x, y),
            format!("V {:.4}", y + h - r),
            format!("C {:.4},{:.4} {:.4},{:.4} {:.4},{:.4}", x, y + h - r + k, x + r - k, y + h, x + r, y + h),
            format!("H {:.4}", x + w),
            format!("V {:.4}", y + h - bw),
            format!("H {:.4}", x + bw + ri),
            format!(
                "C {:.4},{:.4} {:.4},{:.4} {:.4},{:.4}",
                x + bw + ri - ki,
                y + h - bw,
                x + bw,
                y + h - bw - ri + ki,
                x + bw,
                y + h - bw - ri
            ),
            format!("V {:.4}", y),
        ],
        // TopLeft, and the never-reached non-corner arms.
        _ => vec![
            format!("M {:.4},{:.4}", x + w, y),
            format!("H {:.4}", x + r),
            format!("C {:.4},{:.4} {:.4},{:.4} {:.4},{:.4}", x + r - k, y, x, y + r - k, x, y + r),
            format!("V {:.4}", y + h),
            format!("H {:.4}", x + bw),
            format!("V {:.4}", y + bw + ri),
            format!(
                "C {:.4},{:.4} {:.4},{:.4} {:.4},{:.4}",
                x + bw,
                y + bw + ri - ki,
                x + bw + ri - ki,
                y + bw,
                x + bw + ri,
                y + bw
            ),
            format!("H {:.4}", x + w),
        ],
    };
    format!("{} Z", parts.join(" "))
}

/// The border band along a straight edge tile's outer side.
fn edge_band_rect(b: Rect, tile: Tile, bw: f64) -> Rect {
    match tile {
        Tile::Top => Rect { x: b.x, y: b.y, w: b.w, h: bw },
        Tile::Bottom => Rect { x: b.x, y: b.y + b.h - bw, w: b.w, h: bw },
        Tile::Left => Rect { x: b.x, y: b.y, w: bw, h: b.h },
        Tile::Right => Rect { x: b.x + b.w - bw, y: b.y, w: bw, h: b.h },
        _ => b,
    }
}

/// A decorative sliver pulled clear of a `bw`-wide border, so it sits
/// just inside the band rather than underneath it (where a
/// semi-transparent band would show it through).
///
/// Which way it moves depends on how the sliver lies against the side
/// in question. A side it *faces* — the bottom edge, for a horizontal
/// line riding it — pushes the whole sliver inward. A side its own
/// length runs *into* — the left edge, for that same full-width line —
/// can't push it anywhere without overhanging the far end of the tile,
/// so that end is trimmed back instead.
fn inset_sliver(s: Rect, base: Rect, tile: Tile, bw: f64) -> Rect {
    let horizontal = s.w >= s.h;
    let mut t = s;
    for side in tile.outer_sides() {
        match side {
            Side::Top if (s.y - base.y).abs() < EPS => {
                if horizontal {
                    t.y += bw;
                } else {
                    t.y += bw;
                    t.h -= bw;
                }
            }
            Side::Bottom if ((s.y + s.h) - (base.y + base.h)).abs() < EPS => {
                if horizontal {
                    t.y -= bw;
                } else {
                    t.h -= bw;
                }
            }
            Side::Left if (s.x - base.x).abs() < EPS => {
                if horizontal {
                    t.x += bw;
                    t.w -= bw;
                } else {
                    t.x += bw;
                }
            }
            Side::Right if ((s.x + s.w) - (base.x + base.w)).abs() < EPS => {
                if horizontal {
                    t.w -= bw;
                } else {
                    t.x -= bw;
                }
            }
            _ => {}
        }
    }
    t.w = t.w.max(0.0);
    t.h = t.h.max(0.0);
    t
}

/// A fill Prism can safely re-express in a different coordinate space: a
/// flat colour. A `url(#gradient)` fill may be pinned to user-space
/// coordinates, so moving the shape out from under its own transform
/// would slide the gradient across it — those tiles are left alone
/// instead of quietly recoloured.
fn has_solid_fill(tag: &str) -> bool {
    !attr(tag, "fill").unwrap_or("").contains("url(") && !attr(tag, "style").unwrap_or("").contains("url(")
}

/// `tag` restated as a plain rect at `r`, in band space — its own
/// `transform` dropped, since `r` is already the post-transform
/// geometry.
fn rect_at(tag: &str, r: Rect) -> String {
    with_attrs_before_close(
        &strip_transform(&strip_geometry(tag)),
        &format!(r#"x="{:.4}" y="{:.4}" width="{:.4}" height="{:.4}""#, r.x, r.y, r.w, r.h),
    )
}

/// `tag` restated as a `<path>` with geometry `d`, in band space.
fn path_at(tag: &str, d: &str) -> String {
    let stripped = strip_transform(&strip_geometry(tag)).replacen("<rect", "<path", 1);
    with_attrs_before_close(&stripped, &format!(r#"d="{d}""#))
}

fn strip_transform(tag: &str) -> String {
    let re = regex::Regex::new(r#"\stransform\s*=\s*"[^"]*""#).expect("static regex");
    re.replace_all(tag, "").into_owned()
}

/// A decorative sliver that reaches the outer corner, pulled back by `r`
/// along its long axis so it stops where the curve begins. `None` when
/// it doesn't touch the outer corner at all (leave it alone).
fn trim_sliver(s: Rect, outer: (f64, f64), r: f64) -> Option<Rect> {
    let touches = outer.0 >= s.x - EPS
        && outer.0 <= s.x + s.w + EPS
        && outer.1 >= s.y - EPS
        && outer.1 <= s.y + s.h + EPS;
    if !touches {
        return None;
    }
    let mut t = s;
    if s.h >= s.w {
        let cut = r.min(s.h);
        if (outer.1 - s.y).abs() < EPS {
            t.y += cut;
        }
        t.h -= cut;
    } else {
        let cut = r.min(s.w);
        if (outer.0 - s.x).abs() < EPS {
            t.x += cut;
        }
        t.w -= cut;
    }
    Some(t)
}

/// `tag` with any `x`/`y`/`width`/`height` attributes removed.
fn strip_geometry(tag: &str) -> String {
    let re = regex::Regex::new(r#"\s(?:x|y|width|height)\s*=\s*"[^"]*""#).expect("static regex");
    re.replace_all(tag, "").into_owned()
}

fn with_attrs_before_close(tag: &str, attrs: &str) -> String {
    match tag.rfind("/>") {
        Some(i) => format!("{} {}{}", tag[..i].trim_end(), attrs, &tag[i..]),
        None => tag.to_string(),
    }
}

/// The panel's outline: thickness in SVG user units (≈ px at 1×), an
/// `#rrggbb` colour, and its own opacity. Width 0 means no border at
/// all and nothing is added to the file.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct BorderSpec {
    pub width: u8,
    pub color: String,
    /// 0-100.
    pub opacity: u8,
}

impl Default for BorderSpec {
    fn default() -> Self {
        BorderSpec { width: 0, color: "#ffffff".to_string(), opacity: 60 }
    }
}

impl BorderSpec {
    /// Rejects a colour that isn't a plain `#rrggbb` literal rather than
    /// letting arbitrary text through into a file Plasma parses.
    pub(super) fn sanitized(&self) -> Option<BorderSpec> {
        let re = regex::Regex::new(r"^#[0-9a-fA-F]{6}$").ok()?;
        if !re.is_match(&self.color) {
            return None;
        }
        Some(BorderSpec { width: self.width, color: self.color.to_lowercase(), opacity: self.opacity.min(100) })
    }
}

/// Marks the elements Prism adds, and records the settings that produced
/// them so `border_from` can read them back without re-deriving anything
/// from geometry.
const BORDER_ID_PREFIX: &str = "prism-border-";

fn band_element(id: &str, spec: &BorderSpec, geometry: &str) -> String {
    format!(
        r#"<path id="{BORDER_ID_PREFIX}{id}" data-prism-border="{w}|{color}|{op}" style="fill:{color};fill-opacity:{alpha:.4};stroke:none" d="{geometry}" />"#,
        w = spec.width,
        color = spec.color,
        op = spec.opacity,
        alpha = spec.opacity as f64 / 100.0,
    )
}

/// Wraps a bare shape tile in a `<g>` that takes over its id, so a band
/// can be appended as a sibling *inside* the tile — FrameSvg renders an
/// element's own subtree, so a band added outside it would never be
/// painted. The wrapper's bounding box is unchanged (the band is always
/// inside the base shape), which matters because that box is what
/// Plasma measures the 9-patch from.
fn wrap_bare_tile(text: &str, id: &str) -> String {
    let inner = text.replacen(&format!(r#"id="{id}""#), &format!(r#"id="{id}-fill""#), 1);
    format!(r#"<g id="{id}">{inner}</g>"#)
}

/// Reshapes one tile: rounds its outer corner (corner tiles only) and
/// adds the border band. Returns the whole document with that tile
/// replaced, or `None` if the tile isn't in a shape Prism understands.
fn restyle_tile(svg: &str, tile: Tile, prefix: &str, radius: f64, border: Option<&BorderSpec>) -> Option<String> {
    let id = tile_id(tile, prefix);
    let view = tile_view(svg, tile, prefix)?;
    let text = &svg[view.range.0..view.range.1];
    let base_idx = view.base_index()?;
    let base = view.rects[base_idx].in_band_space;

    let r = if tile.is_corner() { radius.clamp(0.0, base.w.min(base.h)) } else { 0.0 };
    let bw = border.map(|b| (b.width as f64).clamp(0.0, tile.inward_extent(&base))).unwrap_or(0.0);
    if r <= 0.0 && bw <= 0.0 {
        return Some(svg.to_string());
    }

    let mut new_text = text.to_string();
    let outer = tile.outer_corner(&base);

    for (i, tr) in view.rects.iter().enumerate().rev() {
        let tag = &text[tr.range.0..tr.range.1];
        let replacement = if i == base_idx {
            // The base square shrinks away from the outer sides by the
            // border width, so the band isn't painted over the panel's
            // own fill — and its corner radius shrinks with it, keeping
            // the fill's curve concentric with the band's.
            let fill = tile.fill_area(base, bw);
            if tile.is_corner() {
                // The applied radius is recorded rather than left to be
                // re-derived from the path: once the fill is inset by the
                // border width its curve is no longer the panel's own
                // outer radius, so measuring it back off the geometry
                // reads short by exactly that inset.
                with_attrs_before_close(
                    &path_at(tag, &corner_path_d(fill, tile, (r - bw).max(0.0))),
                    &format!(r#"data-prism-radius="{r:.4}""#),
                )
            } else {
                rect_at(tag, fill)
            }
        } else {
            let trimmed = if tile.is_corner() { trim_sliver(tr.in_band_space, outer, r) } else { None };
            let moved = inset_sliver(trimmed.unwrap_or(tr.in_band_space), base, tile, bw);
            if moved == tr.in_band_space {
                continue; // nothing to do — leave the tag exactly as it was
            }
            rect_at(tag, moved)
        };
        // Restating a shape in band space means dropping its own
        // transform, which is only safe for a flat fill.
        if !tr.direct && !has_solid_fill(tag) {
            return None;
        }
        new_text.replace_range(tr.range.0..tr.range.1, &replacement);
    }

    if bw > 0.0 {
        let spec = border?;
        let geometry = if tile.is_corner() {
            corner_band_d(base, tile, r, bw)
        } else {
            let band = edge_band_rect(base, tile, bw);
            format!(
                "M {:.4},{:.4} H {:.4} V {:.4} H {:.4} Z",
                band.x,
                band.y,
                band.x + band.w,
                band.y + band.h,
                band.x
            )
        };
        let band = band_element(&id, spec, &geometry);
        if !view.is_group {
            new_text = wrap_bare_tile(&new_text, &id);
        }
        let close = new_text.rfind("</g>")?;
        new_text.insert_str(close, &band);
    }

    Some(format!("{}{}{}", &svg[..view.range.0], new_text, &svg[view.range.1..]))
}

/// Which screen edge a panel sits on — and, crucially, the element-id
/// prefix Plasma looks that panel's background up under.
///
/// Confirmed against Plasma's own shell source
/// (`.../org.kde.plasma.desktop/contents/views/Panel.qml`, `adjustPrefix()`):
/// it sets `prefix = [pre, ""]` where `pre` is `north`/`south`/`east`/
/// `west` for the top/bottom/right/left edge, and KSvg picks the first
/// prefix whose `<prefix>-center` element exists, falling back to the
/// unprefixed set. Amethyst.Haze ships a full `west-*` set and nothing
/// else, which is exactly why a top taskbar and a bottom dock both land
/// on the unprefixed elements — and why editing those styled *both*.
///
/// So per-panel styling is: give the edges the user picked their own
/// prefixed copy of the tiles and carve only those, leaving the
/// unprefixed set pristine for every other panel to keep falling back
/// to. An edge that stops being targeted needs no cleanup — each apply
/// rebuilds from the pristine baseline, so its prefixed set simply
/// isn't emitted again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PanelEdge {
    North,
    South,
    East,
    West,
}

impl PanelEdge {
    const ALL: [PanelEdge; 4] = [PanelEdge::North, PanelEdge::South, PanelEdge::East, PanelEdge::West];

    fn prefix(self) -> &'static str {
        match self {
            PanelEdge::North => "north",
            PanelEdge::South => "south",
            PanelEdge::East => "east",
            PanelEdge::West => "west",
        }
    }

    fn from_location(location: &crate::kde::panels::PanelLocation) -> Option<PanelEdge> {
        use crate::kde::panels::PanelLocation as L;
        match location {
            L::Top => Some(PanelEdge::North),
            L::Bottom => Some(PanelEdge::South),
            L::Left => Some(PanelEdge::West),
            L::Right => Some(PanelEdge::East),
            _ => None,
        }
    }
}

/// The unprefixed element ids that make up one complete frame: the nine
/// tiles, the `hint-*` elements FrameSvg reads margins and insets from,
/// and the `shadow-*`/`mask-*` families. Deliberately matched by name
/// rather than by "everything in the layer", so a theme's *other*
/// variant sets (`west-*`, `thick-*`, `floating-*`) aren't swept in.
fn frame_element_ids(svg: &str) -> Vec<String> {
    let id_re = regex::Regex::new(r#"id="([^"]+)""#).expect("static regex");
    let part_re = regex::Regex::new(
        r"^(center|top|bottom|left|right|topleft|topright|bottomleft|bottomright|(shadow|mask|hint)-.*)$",
    )
    .expect("static regex");
    let mut ids = Vec::new();
    for caps in id_re.captures_iter(svg) {
        let id = &caps[1];
        if part_re.is_match(id) && !ids.iter().any(|seen: &String| seen == id) {
            ids.push(id.to_string());
        }
    }
    ids
}

/// Whether `svg` already provides a frame under `prefix` — the same
/// check KSvg makes before choosing it (`hasElementPrefix`).
fn has_prefixed_frame(svg: &str, prefix: &str) -> bool {
    svg.contains(&format!(r#"id="{prefix}-center""#))
}

/// Copies the whole unprefixed frame to `<prefix>-*`, inserting each
/// copy right after the element it came from so it keeps the same
/// parent (and therefore the same coordinate space — FrameSvg renders
/// elements by id, so the copies sitting on top of the originals is
/// harmless; nothing ever renders the document as a whole).
///
/// Every id *inside* a copied subtree is prefixed too, since duplicate
/// ids would be ambiguous, and `xlink:href` references to elements that
/// were themselves copied are repointed at the copy so a `<use>` of
/// `#mask-topleft` doesn't reach back into the pristine set.
fn clone_frame_set(svg: &str, prefix: &str) -> Option<String> {
    let ids = frame_element_ids(svg);
    if ids.is_empty() {
        return None;
    }
    let cloned: std::collections::HashSet<&str> = ids.iter().map(|s| s.as_str()).collect();

    let mut ranges: Vec<(usize, usize)> = Vec::new();
    for id in &ids {
        ranges.push(element_range(svg, id)?);
    }
    // Insert from the back so earlier offsets stay valid.
    ranges.sort_by_key(|(start, _)| std::cmp::Reverse(*start));

    let id_re = regex::Regex::new(r#"id="([^"]+)""#).expect("static regex");
    let href_re = regex::Regex::new(r##"href="#([^"]+)""##).expect("static regex");

    let mut out = svg.to_string();
    for (start, end) in ranges {
        let original = &svg[start..end];
        let renamed = id_re.replace_all(original, |c: &regex::Captures| format!(r#"id="{prefix}-{}""#, &c[1]));
        let repointed = href_re.replace_all(&renamed, |c: &regex::Captures| {
            if cloned.contains(&c[1]) {
                format!(r##"href="#{prefix}-{}""##, &c[1])
            } else {
                format!(r##"href="#{}""##, &c[1])
            }
        });
        out.insert_str(end, &repointed);
    }
    Some(out)
}

/// The edges whose prefixed frame Prism has shaped — read straight off
/// the markers it writes, so the UI can show what's actually applied
/// rather than trusting a remembered setting.
fn shaped_edges(svg: &str) -> Vec<PanelEdge> {
    PanelEdge::ALL
        .into_iter()
        .filter(|edge| {
            let prefix = edge.prefix();
            element_range(svg, &format!("{prefix}-{}", Tile::TopLeft.id()))
                .map(|(s, e)| svg[s..e].contains("data-prism-"))
                .unwrap_or(false)
                || svg.contains(&format!(r#"id="{BORDER_ID_PREFIX}{prefix}-"#))
        })
        .collect()
}

/// A tile's element id under an edge prefix — the bare name when
/// `prefix` is empty (the fallback set every unstyled panel uses).
fn tile_id(tile: Tile, prefix: &str) -> String {
    if prefix.is_empty() {
        tile.id().to_string()
    } else {
        format!("{prefix}-{}", tile.id())
    }
}

/// Applies corner radius and border to the frame each targeted edge
/// uses, cloning the unprefixed tiles into that edge's own prefixed set
/// first so panels on *other* edges keep falling back to the untouched
/// original (see `PanelEdge`). All-or-nothing: if any tile isn't
/// understood the input comes back unchanged, so an unsupported theme's
/// Transparency/Blur sliders keep working even though these two
/// silently can't. `panel_shape_info` is the explicit check the frontend
/// uses to decide whether to show the controls at all instead of
/// pretending they did something.
fn rewrite_panel_shape(svg: &str, radius: u8, border: Option<&BorderSpec>, edges: &[PanelEdge]) -> String {
    shape_edges(svg, radius, border, edges, false).unwrap_or_else(|| svg.to_string())
}

/// The engine behind `rewrite_panel_shape`. `force_frames` makes it emit
/// the prefixed frame for every targeted edge even when radius is 0 and
/// there's no border (nothing to restyle — the copies are then identical
/// to the originals), which a per-edge opacity needs. `None` means a tile
/// wasn't in a shape Prism understands (or no frame could be built).
fn shape_edges(
    svg: &str,
    radius: u8,
    border: Option<&BorderSpec>,
    edges: &[PanelEdge],
    force_frames: bool,
) -> Option<String> {
    let border = border.and_then(|b| b.sanitized()).filter(|b| b.width > 0);
    if edges.is_empty() || (!force_frames && radius == 0 && border.is_none()) {
        return Some(svg.to_string());
    }

    let mut out = svg.to_string();
    for edge in edges {
        let prefix = edge.prefix();
        if !has_prefixed_frame(&out, prefix) {
            match clone_frame_set(&out, prefix) {
                Some(next) => out = next,
                None => {
                    log(&format!("panel shape: couldn't build a `{prefix}-` frame for this theme, leaving it alone"));
                    return None;
                }
            }
        }
        let mut radius = radius.min(MAX_CORNER_RADIUS_PX);
        if radius > 0 {
            if let Some(native) = native_corner(&out, prefix) {
                if f64::from(radius) > native {
                    match enlarge_corners(&out, prefix, f64::from(radius)) {
                        Some(next) => out = next,
                        None => radius = native.floor() as u8, // can't enlarge: stay within the theme's corners
                    }
                }
            }
        }
        for tile in Tile::ALL {
            // Corners are the only tiles the radius touches; the border
            // wants all eight.
            if !tile.is_corner() && border.is_none() {
                continue;
            }
            match restyle_tile(&out, tile, prefix, radius as f64, border.as_ref()) {
                Some(next) => out = next,
                None => {
                    log(&format!(
                        "panel shape: `{}` tile isn't in a shape Prism can reshape, leaving every tile alone",
                        tile_id(tile, prefix)
                    ));
                    return None;
                }
            }
        }
    }
    Some(out)
}

/// Top-level frame elements under `prefix-` in `svg` (`south-center`,
/// `south-shadow-top`, ...), outermost only: an element nested inside
/// another listed one is carried along with it.
fn prefixed_frame_ranges(svg: &str, prefix: &str) -> Vec<(String, usize, usize)> {
    let id_re = regex::Regex::new(r#"id="([^"]+)""#).expect("static regex");
    let part_re = regex::Regex::new(
        r"^(center|top|bottom|left|right|topleft|topright|bottomleft|bottomright|(shadow|mask|hint)-.*)$",
    )
    .expect("static regex");
    let lead = format!("{prefix}-");
    let mut found: Vec<(String, usize, usize)> = Vec::new();
    for caps in id_re.captures_iter(svg) {
        let id = &caps[1];
        let Some(rest) = id.strip_prefix(&lead) else { continue };
        if !part_re.is_match(rest) || found.iter().any(|(seen, _, _)| seen == id) {
            continue;
        }
        if let Some((s, e)) = element_range(svg, id) {
            found.push((id.to_string(), s, e));
        }
    }
    let all = found.clone();
    found.retain(|(_, s, e)| !all.iter().any(|(_, os, oe)| (os, oe) != (s, e) && os <= s && e <= oe));
    found
}

/// Adds `name="value"` to an element's opening tag.
fn stamp_attr(element: &str, name: &str, value: &str) -> String {
    let name_end = element[1..]
        .find(|c: char| c.is_whitespace() || c == '>' || c == '/')
        .map(|i| i + 1)
        .unwrap_or(element.len());
    format!(r#"{} {name}="{value}"{}"#, &element[..name_end], &element[name_end..])
}

/// Adds `data-prism-opacity="<percent>"` to an element's opening tag.
fn stamp_opacity(element: &str, percent: u8) -> String {
    stamp_attr(element, "data-prism-opacity", &percent.to_string())
}

/// The transparency (0-100) Prism last gave the targeted edges' own
/// frame, read off the `data-prism-opacity` marker. `None` when the
/// edges just follow the main Transparency (no marker).
fn edge_opacity_from(svg: &str) -> Option<u8> {
    let re = regex::Regex::new(r#"data-prism-opacity="(\d+)""#).expect("static regex");
    re.captures(svg).and_then(|c| c[1].parse::<u16>().ok()).map(|p| p.min(100) as u8)
}

/// Per-panel colours Prism last wrote, read off `data-prism-color` markers
/// on each edge's prefixed frame.
fn edge_colors_from(svg: &str) -> Vec<EdgeColor> {
    let re = regex::Regex::new(r##"data-prism-color="(#[0-9a-fA-F]{6})""##).expect("static regex");
    let mut out = Vec::new();
    for edge in PanelEdge::ALL {
        for (_, s, e) in prefixed_frame_ranges(svg, edge.prefix()) {
            if let Some(c) = re.captures(&svg[s..e]) {
                out.push(EdgeColor { edge, color: c[1].to_lowercase() });
                break;
            }
        }
    }
    out
}

/// Builds the final panel-background document from the pristine
/// `baseline`: main Transparency/Blur over the whole file, then the shape
/// on the targeted edges. A targeted edge with its own transparency
/// (`edge_opacity_percent`) and/or its own colour (`edge_colors`) has its
/// prefixed frames carved from a copy of the baseline built with those
/// (same blur) and spliced over their counterparts in the main document,
/// so every other panel — which falls back to the unprefixed set — keeps
/// the main look. With neither this is exactly the single-opacity pipeline.
fn build_panel_svg(
    baseline: &str,
    opacity_percent: u8,
    blur_percent: u8,
    corner_radius: u8,
    border: &BorderSpec,
    edge_opacity_percent: Option<u8>,
    edge_colors: &[EdgeColor],
    edges: &[PanelEdge],
) -> String {
    let visual_factor = (100 - opacity_percent.min(100)) as f32 / 100.0;
    let blur_factor = blur_percent.min(100) as f32 / 100.0;
    let main = rewrite_opacity(baseline, visual_factor, blur_factor);
    let edge_percent = edge_opacity_percent.map(|p| p.min(100));
    let colour_of = |edge: PanelEdge| edge_colors.iter().find(|c| c.edge == edge).map(|c| c.color.as_str());
    let customised = |edge: PanelEdge| edge_percent.is_some() || colour_of(edge).is_some();

    if edges.is_empty() || !edges.iter().any(|e| customised(*e)) {
        return rewrite_panel_shape(&main, corner_radius, Some(border), edges);
    }

    let Some(mut out) = shape_edges(&main, corner_radius, Some(border), edges, true) else {
        // Unsupported theme: same graceful fallback as the plain pipeline.
        return rewrite_panel_shape(&main, corner_radius, Some(border), edges);
    };

    for edge in edges.iter().copied().filter(|e| customised(*e)) {
        let colour = colour_of(edge);
        let source = match colour {
            Some(c) => recolor_base_fill(baseline, c),
            None => baseline.to_string(),
        };
        let edge_svg = match edge_percent {
            Some(p) => rewrite_opacity_absolute(&source, (100 - p) as f32 / 100.0, blur_factor),
            None => rewrite_opacity(&source, visual_factor, blur_factor),
        };
        let Some(edge_out) = shape_edges(&edge_svg, corner_radius, Some(border), &[edge], true) else {
            return rewrite_panel_shape(&main, corner_radius, Some(border), edges);
        };
        let mut swaps: Vec<(usize, usize, String)> = Vec::new();
        for (id, s, e) in prefixed_frame_ranges(&edge_out, edge.prefix()) {
            let Some((ms, me)) = element_range(&out, &id) else { continue };
            let mut text = edge_out[s..e].to_string();
            if let Some(p) = edge_percent {
                text = stamp_opacity(&text, p);
            }
            if let Some(c) = colour {
                text = stamp_attr(&text, "data-prism-color", &c.to_lowercase());
            }
            swaps.push((ms, me, text));
        }
        swaps.sort_by_key(|(s, _, _)| std::cmp::Reverse(*s));
        for (s, e, text) in swaps {
            out.replace_range(s..e, &text);
        }
    }
    out
}

/// What the active theme's tiles allow. Read off the pristine baseline,
/// since a file Prism has already written no longer has the plain
/// `<rect>`s these measurements come from.
#[derive(Debug, Clone, serde::Serialize)]
pub struct PanelShapeInfo {
    pub supported: bool,
    /// Largest corner radius the tiles can take, in SVG user units
    /// (≈ px at 1× scale). 0 when unsupported.
    pub max_radius: u8,
    /// Largest border width, likewise. 0 when unsupported.
    pub max_border: u8,
    /// One entry per panel that can be targeted independently.
    pub targets: Vec<PanelTarget>,
    /// The edges the shape is applied to right now.
    pub applied_to: Vec<PanelEdge>,
    /// The separate transparency the targeted panels have right now
    /// (`None` = they follow the main Transparency).
    pub edge_opacity: Option<u8>,
    /// Panels with their own background colour right now.
    pub edge_colors: Vec<EdgeColor>,
    /// The theme's own background colour (`None` when this theme paints it
    /// in a way Prism can't recolour, which hides the colour controls).
    pub base_color: Option<String>,
}

/// A panel the shape controls can be pointed at, named the way the user
/// thinks of it rather than by screen edge.
#[derive(Debug, Clone, serde::Serialize)]
pub struct PanelTarget {
    pub edge: PanelEdge,
    pub label: String,
    /// Hosts the Icons-Only Task Manager — Prism's "Dock" (spec §11).
    pub is_dock: bool,
}

fn panel_shape_limits(svg: &str) -> Option<(u8, u8)> {
    let mut max_radius = f64::MAX;
    let mut max_border = f64::MAX;
    for tile in Tile::ALL {
        let view = tile_view(svg, tile, "")?;
        let base = view.base()?;
        if tile.is_corner() {
            max_radius = max_radius.min(base.local.w).min(base.local.h);
        }
        max_border = max_border.min(tile.inward_extent(&base.in_band_space));
    }
    // A radius bigger than the theme's own corner tiles is made by
    // enlarging the tiles (`enlarge_corners`), so the tiles no longer cap it.
    let _ = max_radius;
    Some((MAX_CORNER_RADIUS_PX, max_border.floor().clamp(0.0, 255.0) as u8))
}

/// The theme's own corner tile size (SVG units) for the frame under `prefix`.
fn native_corner(svg: &str, prefix: &str) -> Option<f64> {
    let mut size = f64::MAX;
    for tile in Tile::CORNERS {
        let view = tile_view(svg, tile, prefix)?;
        let base = view.base()?;
        size = size.min(base.local.w).min(base.local.h);
    }
    Some(size)
}

/// Re-lays the `prefix-` frame with `r`×`r` corner tiles (and edge tiles `r`
/// thick) so a radius larger than the theme's own corners can be carved.
/// Each tile becomes one flat rect in the centre tile's colour/opacity; the
/// theme's thin highlight slivers on the tiles are dropped. Tiles are
/// rendered by id, so their overlapping the rest of the document is harmless.
fn enlarge_corners(svg: &str, prefix: &str, r: f64) -> Option<String> {
    let center_id = format!("{prefix}-center");
    let (cs, ce) = element_range(svg, &center_id)?;
    let ctext = &svg[cs..ce];
    if tag_name_at(ctext, 0)? != "rect" || !tag_transform(opening_tag(ctext))?.is_identity() {
        return None;
    }
    let (cx, cy, cw, ch) = (
        num_attr(ctext, "x")?,
        num_attr(ctext, "y")?,
        num_attr(ctext, "width")?,
        num_attr(ctext, "height")?,
    );
    let style = regex::Regex::new(r#"style="([^"]*)""#).ok()?.captures(opening_tag(ctext))?[1].to_string();
    let rects = [
        (Tile::TopLeft, cx - r, cy - r, r, r),
        (Tile::Top, cx, cy - r, cw, r),
        (Tile::TopRight, cx + cw, cy - r, r, r),
        (Tile::Left, cx - r, cy, r, ch),
        (Tile::Right, cx + cw, cy, r, ch),
        (Tile::BottomLeft, cx - r, cy + ch, r, r),
        (Tile::Bottom, cx, cy + ch, cw, r),
        (Tile::BottomRight, cx + cw, cy + ch, r, r),
    ];
    let mut out = svg.to_string();
    for (tile, x, y, w, h) in rects {
        let id = tile_id(tile, prefix);
        let (s, e) = element_range(&out, &id)?;
        let new = format!(r#"<rect id="{id}" x="{x}" y="{y}" width="{w}" height="{h}" style="{style}" />"#);
        out.replace_range(s..e, &new);
    }
    Some(out)
}

/// The corner radius Prism last carved into `svg`, read straight back
/// off the `data-prism-radius` marker. A file Prism has never carved
/// (or one carved back to square) reads as 0.
fn radius_from(svg: &str) -> u8 {
    let re = regex::Regex::new(r#"data-prism-radius="([\d.]+)""#).expect("static regex");
    re.captures(svg)
        .and_then(|c| c[1].parse::<f64>().ok())
        .map(|r| r.round().clamp(0.0, 255.0) as u8)
        .unwrap_or(0)
}

/// The border Prism last wrote into `svg`, read straight back off the
/// `data-prism-border` marker rather than re-derived from geometry.
pub(super) fn border_from(svg: &str) -> BorderSpec {
    let re = regex::Regex::new(r#"data-prism-border="(\d+)\|(#[0-9a-fA-F]{6})\|(\d+)""#).expect("static regex");
    let Some(caps) = re.captures(svg) else { return BorderSpec { width: 0, ..Default::default() } };
    BorderSpec {
        width: caps[1].parse().unwrap_or(0),
        color: caps[2].to_lowercase(),
        opacity: caps[3].parse().unwrap_or(100),
    }
}

/// The untouched panel background to reason about tile geometry from —
/// the pristine baseline once Prism has ever written this theme,
/// otherwise the effective file on disk.
fn pristine_or_source_svg() -> Option<String> {
    let (theme_name, _) = owning_theme()?;
    let (source, _) = source_and_target().ok()?;
    let baseline = pristine_baseline_path(&theme_name).filter(|p| p.is_file());
    gunzip(&baseline.unwrap_or(source)).ok()
}

/// Whether — and how far — the *currently active* theme's tiles can be
/// reshaped. Per-theme, not per-Plasma-version, so it can't live in the
/// static `capability_map` gaps table.
pub fn panel_shape_info() -> PanelShapeInfo {
    let limits = pristine_or_source_svg().and_then(|svg| panel_shape_limits(&svg));
    let mut targets: Vec<PanelTarget> = Vec::new();
    for panel in crate::kde::panels::discover_panels() {
        let Some(edge) = PanelEdge::from_location(&panel.location) else { continue };
        // Two panels on one edge share a frame, so they share an entry.
        if targets.iter().any(|t| t.edge == edge) {
            continue;
        }
        let is_dock = panel.icontasks_applet_id.is_some();
        targets.push(PanelTarget {
            edge,
            label: if is_dock { "Dock" } else { "Taskbar" }.to_string(),
            is_dock,
        });
    }
    PanelShapeInfo {
        supported: limits.is_some(),
        max_radius: limits
            .map(|l| match crate::kde::dock_size::smallest_panel_height() {
                // The two corners on one side can't be taller than the panel.
                Some(h) => l.0.min((h / 2).min(255) as u8),
                None => l.0,
            })
            .unwrap_or(0),
        max_border: limits.map(|l| l.1).unwrap_or(0),
        targets,
        applied_to: target_edges(),
        edge_opacity: get_panel_edge_opacity(),
        edge_colors: get_panel_edge_colors(),
        base_color: pristine_or_source_svg().and_then(|svg| base_fill_hex(&svg)),
    }
}

/// Plasma's own rendered-SVG-content cache for a given theme name —
/// distinct from, and much larger than, the KPackage resource index
/// `kbuildsycoca6` maintains. `~/.cache/plasma_theme_<name>.kcache`.
pub(super) fn theme_render_cache_path(theme_name: &str) -> Option<PathBuf> {
    Some(dirs::cache_dir()?.join(format!("plasma_theme_{theme_name}.kcache")))
}

/// First `opacity:`/`opacity="` numeric value found belonging to the
/// given `Channel` — a cheap, human-readable sample for log lines and the
/// basis for both `get_panel_opacity` (`Channel::Visual`) and
/// `get_panel_blur` (`Channel::Shadow`)'s ratio-against-baseline
/// calculations. Confirmed live the first `opacity` match in document
/// order for a pristine Amethyst.Haze file lands on `id="base"`, a
/// `Visual` element — not `mask-`/`shadow-` — so `Channel::Visual`'s scan
/// doesn't need special-casing to skip the file's very first match.
fn first_opacity_value(svg: &str, channel: Channel) -> Option<String> {
    let re = regex::Regex::new(r#"opacity[:="]+([0-9]*\.?[0-9]+)"#).ok()?;
    let ranges = classify_ranges(svg);
    let found_match = re.find_iter(svg).find(|m| {
        let found = ranges
            .iter()
            .find(|(s, e, _)| m.start() >= *s && m.end() <= *e)
            .map(|(_, _, c)| *c)
            .unwrap_or(Channel::Visual);
        found == channel
    });
    let result = found_match
        .and_then(|m| re.captures(m.as_str()))
        .map(|c| c[1].to_string());
    result
}

/// Sets the panel to Opaque or Adaptive mode — KDE's own two built-in
/// modes, neither of which reads `panel-background.svgz` at all (Opaque
/// paints solid regardless; Adaptive uses Plasma's own window-touching
/// logic), so this only ever writes `PanelOpacityMode`.
pub fn set_panel_mode(mode: PanelMode) -> Result<(), String> {
    let value = match mode {
        PanelMode::Opaque => "1",
        PanelMode::Adaptive => "0",
        PanelMode::Translucent => {
            return Err("set_panel_mode only handles Opaque/Adaptive — use set_panel_opacity for Translucent".to_string());
        }
    };
    set_panel_opacity_modes(value)
}

/// Current mode, read from the first panel found (spec's shared-across-
/// panels constraint means they should all agree — see module doc).
/// Defaults to Adaptive, Plasma's own default when the key is unset.
pub fn get_panel_mode() -> PanelMode {
    let Some(panel) = crate::kde::panels::discover_panels().into_iter().next() else {
        return PanelMode::Adaptive;
    };
    let panel_group = format!("Panel {}", panel.id);
    let groups = ["PlasmaViews", panel_group.as_str()];
    let value = config::read_nested(
        "plasma-org.kde.plasma.desktop-appletsrc",
        &groups,
        "PanelOpacityMode",
    );
    match value.as_deref() {
        Some("1") => PanelMode::Opaque,
        Some("2") => PanelMode::Translucent,
        _ => PanelMode::Adaptive,
    }
}

/// Restores whichever theme file Prism last backed up (spec §23's normal
/// undo path — no theme to revert since none is ever activated by this
/// module) and clears `PanelOpacityMode` on every panel (back to Plasma's
/// own Adaptive default). If nothing was ever backed up (Translucent was
/// never actually applied), this only clears the mode.
pub fn reset_panel_opacity() -> Result<(), String> {
    if let Some((theme_name, _)) = owning_theme() {
        if let Ok((_, target)) = source_and_target() {
            if let Some(baseline_path) = pristine_baseline_path(&theme_name) {
                if baseline_path.is_file() {
                    fs::copy(&baseline_path, &target).map_err(|e| e.to_string())?;
                    log(&format!("restored pristine baseline for '{theme_name}' from {}", baseline_path.display()));
                    // Also drop the baseline itself — a future Apply
                    // should re-capture fresh from whatever's on disk
                    // *now* (post-reset), not keep scaling from this one
                    // forever.
                    let _ = fs::remove_file(&baseline_path);
                }
            }
        }
    }
    for panel in crate::kde::panels::discover_panels() {
        let panel_group = format!("Panel {}", panel.id);
        let groups = ["PlasmaViews", panel_group.as_str()];
        config::delete_nested(
            "plasma-org.kde.plasma.desktop-appletsrc",
            &groups,
            "PanelOpacityMode",
        );
    }
    Ok(())
}

/// Current transparency (0 = opaque, 100 = fully see-through). Computed as
/// a *ratio* against the pristine baseline (`pristine_baseline_path`,
/// theme-keyed) rather than assuming the baseline was always exactly
/// `opacity:1.0` — since `rewrite_opacity` scales every value
/// proportionally, a theme whose original design already used e.g.
/// `opacity:0.55` needs that 0.55 treated as "100% of original," not "55%
/// transparent" on some absolute scale. Themes Prism has never touched
/// (no baseline captured yet) have nothing to compare against, so read as
/// 0 (opaque/unset) — matching `set_panel_opacity`'s own "no override"
/// case.
pub fn get_panel_opacity() -> u8 {
    let Some((theme_name, _)) = owning_theme() else { return 0 };
    let Some((_, target)) = source_and_target().ok() else { return 0 };
    let Some(baseline_path) = pristine_baseline_path(&theme_name) else { return 0 };
    if !baseline_path.is_file() {
        return 0;
    }

    let (Ok(baseline_svg), Ok(current_svg)) = (gunzip(&baseline_path), gunzip(&target)) else {
        return 0;
    };
    let (Some(baseline), Some(current)) = (
        first_opacity_value(&baseline_svg, Channel::Visual).and_then(|s| s.parse::<f32>().ok()),
        first_opacity_value(&current_svg, Channel::Visual).and_then(|s| s.parse::<f32>().ok()),
    ) else {
        return 0;
    };
    if baseline <= 0.0 {
        return 0;
    }
    let percent = (1.0 - current / baseline) * 100.0;
    percent.round().clamp(0.0, 100.0) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Live-verification harness for this module — deliberately
    /// `#[ignore]`d (run one at a time with `--ignored --exact`), since
    /// they write real config on whatever machine runs them, and what
    /// they actually prove only shows up in a screenshot after a
    /// `plasmashell --replace`.
    ///
    /// Kept rather than thrown away because the unit tests alone were
    /// not enough here: the first corner-radius implementation
    /// (2026-09-07) passed a full green suite while doing nothing
    /// visible at all — it was editing the `mask-*` hit-region groups
    /// instead of the painted tiles (see `Tile`'s doc comment). Only a
    /// before/after crop of the real dock caught it. Any future change
    /// to tile geometry should be checked the same way.
    /// Dev check: writes the real theme carved at radius 22 to $PANEL_OUT.
    #[test]
    #[ignore]
    fn live_dump_big_radius() {
        let Ok(out) = std::env::var("PANEL_OUT") else { return };
        let base = pristine_or_source_svg().expect("theme");
        let svg = build_panel_svg(&base, 0, 100, 22, &BorderSpec { width: 0, ..Default::default() }, None, &[], &[PanelEdge::South]);
        std::fs::write(out, svg).unwrap();
    }

    #[test]
    #[ignore]
    fn live_set_corner_radius_max() {
        let info = panel_shape_info();
        assert!(info.supported, "active theme should be reshapeable");
        set_panel_corner_radius(info.max_radius, vec![PanelEdge::South]).expect("apply should succeed");
    }

    #[test]
    #[ignore]
    fn live_set_corner_radius_zero() {
        set_panel_corner_radius(0, vec![PanelEdge::South]).expect("apply should succeed");
    }

    #[test]
    #[ignore]
    fn live_set_border() {
        set_panel_border(
            BorderSpec { width: 2, color: "#ff2d95".to_string(), opacity: 100 },
            vec![PanelEdge::South],
        )
        .expect("apply should succeed");
    }

    #[test]
    #[ignore]
    fn live_reset() {
        reset_panel_opacity().expect("reset should succeed");
    }

    /// Synthetic SVG mirroring the real structure that broke live: a
    /// visual layer using the CSS-style-string opacity form, an XML-
    /// attribute-form opacity elsewhere, and a `mask-*` group (the exact
    /// shape/pattern confirmed in Amethyst.Haze's real `panel-
    /// background.svgz` — self-closing `<rect>` child, `opacity:1;fill:
    /// #000000;fill-opacity:1`) that must never be touched.
    fn sample_svg() -> &'static str {
        r##"<svg>
  <rect id="visual-base" style="opacity:0.55;fill:#100e11;fill-opacity:0.998"/>
  <rect id="visual-highlight" opacity=".33" fill="currentColor"/>
  <g id="mask-top" transform="matrix(1 0 0 1 0 0)">
    <rect id="rect1" style="opacity:1;fill:#000000;fill-opacity:1;stroke:none"/>
  </g>
  <rect id="mask-center" style="fill:#000000;fill-opacity:1" x="0" y="0"/>
  <path id="shadow-bottom" style="opacity:0.0889713;fill:url(#grad1);fill-opacity:1"/>
</svg>"##
    }

    #[test]
    fn scales_visual_layers_proportionally() {
        let out = rewrite_opacity(sample_svg(), 0.5, 1.0);
        assert!(out.contains("opacity:0.2750"), "base layer should scale 0.55 * 0.5, got: {out}");
        assert!(out.contains(r#"opacity="0.1650""#), "highlight should scale .33 * 0.5, got: {out}");
    }

    #[test]
    fn never_touches_mask_elements() {
        let out = rewrite_opacity(sample_svg(), 0.0, 0.0); // most aggressive case on both factors
        assert!(
            out.contains(r#"style="opacity:1;fill:#000000;fill-opacity:1;stroke:none""#),
            "mask-top's child rect must stay exactly as-is even at factor 0, got: {out}"
        );
        assert!(
            out.contains(r#"style="fill:#000000;fill-opacity:1""#),
            "mask-center (bare self-closing rect, no <g> wrapper) must stay untouched, got: {out}"
        );
    }

    #[test]
    fn shadow_elements_follow_the_blur_factor_not_the_visual_one() {
        // The bug found *after* fixing masks alone: a soft drop-shadow
        // gradient layer that must scale with its own Blur/Haze factor,
        // completely independent of the main Transparency factor.
        let unaffected_by_visual = rewrite_opacity(sample_svg(), 0.0, 1.0);
        assert!(
            unaffected_by_visual.contains("opacity:0.0890"),
            "shadow-bottom should stay ~unchanged (blur factor 1.0) even when the visual factor drops to 0, got: {unaffected_by_visual}"
        );

        let scaled_by_blur = rewrite_opacity(sample_svg(), 1.0, 0.5);
        assert!(
            scaled_by_blur.contains("opacity:0.0445"),
            "shadow-bottom should scale 0.0889713 * 0.5 when the blur factor drops, got: {scaled_by_blur}"
        );
    }

    #[test]
    fn scaling_is_idempotent_from_pristine_baseline() {
        // The real bug this guards against: repeated Applies must each be
        // an *absolute* percentage relative to the untouched original,
        // never compounding on top of a previous Apply's output.
        let baseline = sample_svg();
        let at_50 = rewrite_opacity(baseline, 0.5, 0.5);
        let at_50_again = rewrite_opacity(baseline, 0.5, 0.5);
        assert_eq!(at_50, at_50_again, "scaling the same baseline by the same factors twice must be identical");
    }

    #[test]
    fn classify_ranges_covers_group_bare_and_shadow_forms() {
        let ranges = classify_ranges(sample_svg());
        assert_eq!(
            ranges.len(),
            3,
            "expected <g id=\"mask-top\">, bare mask-center, and shadow-bottom, got: {ranges:?}"
        );
        let mask_count = ranges.iter().filter(|(_, _, c)| *c == Channel::Mask).count();
        let shadow_count = ranges.iter().filter(|(_, _, c)| *c == Channel::Shadow).count();
        assert_eq!(mask_count, 2, "mask-top and mask-center should both classify as Mask, got: {ranges:?}");
        assert_eq!(shadow_count, 1, "shadow-bottom should classify as Shadow, got: {ranges:?}");
    }

    /// All nine tiles exactly as they appear in Amethyst.Haze's live
    /// `panel-background.svgz` (2026-09-07): bare `topleft`/`left` rects,
    /// groups with one highlight sliver each, a `bottomright` whose base
    /// square sits inside a *nested* `<g>` (what
    /// `enclosing_element_range`'s depth count has to survive), and
    /// `top`/`bottom` written as `rotate(90)` rects (what the `Affine`
    /// composition has to survive).
    fn real_tiles() -> &'static str {
        r##"<svg>
    <rect style="opacity:0.6750;fill:#100e11" id="topleft" width="12" height="12" x="22" y="53" />
    <rect transform="rotate(90)" id="top" width="12" height="20" x="53" y="-54" style="opacity:0.6750;fill:#100e11" />
    <g id="topright" transform="translate(-30,-100)">
      <rect style="opacity:0.6750;fill:#100e11" id="rect4167-3" width="12" height="12" x="84" y="153" />
      <rect style="opacity:0.9000;fill:#ffffff" id="rect4173-5" width="1" height="12" x="95" y="153" />
    </g>
    <rect style="opacity:0.6750;fill:#100e11" id="left" width="12" height="20" x="22" y="65" />
    <g id="right" transform="translate(-30,-100)">
      <rect style="opacity:0.6750;fill:#100e11" id="rect4171-2" width="12" height="20" x="84" y="165" />
      <rect style="opacity:0.9000;fill:#ffffff" id="rect4292-7" width="1" height="20" x="95" y="165" />
    </g>
    <g id="bottomright" transform="translate(-30,-100)">
      <rect style="opacity:0.9000;fill:#ffffff" id="rect4313-3" width="1" height="12" x="95" y="185" />
      <g id="g2001">
        <rect style="opacity:0.6750;fill:#100e11" id="rect4169-9" width="12" height="12" x="84" y="185" />
        <rect style="opacity:0.5400;fill:#ffffff" id="rect1237" width="12" height="1" x="84" y="196" />
      </g>
    </g>
    <g id="bottomleft">
      <rect style="opacity:0.6750;fill:#100e11" id="bottomleft_" width="12" height="12" x="22" y="85" />
      <rect style="opacity:0.5400;fill:#ffffff" id="rect1214" width="12" height="1" x="22" y="96" />
    </g>
    <g id="bottom">
      <rect transform="rotate(90)" id="bottom_" width="12" height="20" x="85" y="-54" style="opacity:0.6750;fill:#100e11" />
    </g>
    <rect id="center" width="20" height="20" x="34" y="65" style="opacity:0.6750;fill:#100e11" />
    <rect id="hint-top-margin" width="4" height="6" x="40" y="53" style="fill:#ff00ff" />
    <g id="mask-topleft"><path d="m 140,6 c -6.09399,0 -11,4.906013 -11,11 h 11 z" id="path972" /></g>
    <use xlink:href="#mask-topleft" id="mask-topright" transform="matrix(-1,0,0,1,268,0)" />
</svg>"##
    }

    /// Every test targets the bottom edge, so the tiles it inspects are
    /// the `south-*` copies -- the unprefixed originals are supposed to
    /// come through untouched.
    const EDGE: [PanelEdge; 1] = [PanelEdge::South];
    const PRE: &str = "south";

    fn tile_text(svg: &str, tile: Tile) -> &str {
        let (s, e) = element_range(svg, &tile_id(tile, PRE)).expect("styled tile should be found");
        &svg[s..e]
    }

    fn shape(svg: &str, radius: u8, border: Option<&BorderSpec>) -> String {
        rewrite_panel_shape(svg, radius, border, &EDGE)
    }

    fn carve(svg: &str, radius: u8) -> String {
        shape(svg, radius, None)
    }

    fn sample_border() -> BorderSpec {
        BorderSpec { width: 2, color: "#ff2d95".to_string(), opacity: 80 }
    }

    // ---- transforms -------------------------------------------------

    #[test]
    fn rotate_90_maps_a_rect_to_its_axis_aligned_place() {
        let m = parse_transform("rotate(90)").expect("should parse");
        // The `top` tile: written rotated, actually sits above `center`.
        let placed = Rect { x: 53.0, y: -54.0, w: 12.0, h: 20.0 }.transformed(&m);
        assert!((placed.x - 34.0).abs() < 1e-6 && (placed.y - 53.0).abs() < 1e-6, "{placed:?}");
        assert!((placed.w - 20.0).abs() < 1e-6 && (placed.h - 12.0).abs() < 1e-6, "{placed:?}");
        assert!(m.keeps_rects_axis_aligned() && !m.is_upright());
    }

    #[test]
    fn a_skew_is_rejected_rather_than_guessed_at() {
        assert_eq!(parse_transform("skewX(10)"), None);
        assert_eq!(parse_transform("translate(3,4)"), Some(Affine { e: 3.0, f: 4.0, ..Affine::IDENTITY }));
    }

    // ---- limits -----------------------------------------------------

    // ---- per-edge targeting ------------------------------------------

    #[test]
    fn the_unprefixed_set_is_left_pristine_so_other_panels_fall_back_to_it() {
        // The whole point: a bottom dock gets `south-*`, and the top
        // taskbar keeps resolving to these untouched originals.
        let out = shape(real_tiles(), 8, Some(&sample_border()));
        for tile in Tile::ALL {
            let (s, e) = element_range(&out, tile.id()).expect("original should still be there");
            let (bs, be) = element_range(real_tiles(), tile.id()).unwrap();
            assert_eq!(&out[s..e], &real_tiles()[bs..be], "{} was modified in place", tile.id());
        }
        assert!(!out.contains(r#"id="prism-border-topleft""#), "no band on the unprefixed set");
    }

    #[test]
    fn only_the_targeted_edge_gets_a_frame_of_its_own() {
        let out = shape(real_tiles(), 8, Some(&sample_border()));
        assert!(has_prefixed_frame(&out, "south"), "south frame should exist");
        assert!(!has_prefixed_frame(&out, "north"), "an untargeted edge gets nothing");
        assert_eq!(shaped_edges(&out), vec![PanelEdge::South]);
    }

    #[test]
    fn two_targets_each_get_their_own_frame() {
        let out = rewrite_panel_shape(real_tiles(), 4, Some(&sample_border()), &[PanelEdge::North, PanelEdge::South]);
        assert!(has_prefixed_frame(&out, "north") && has_prefixed_frame(&out, "south"));
        assert_eq!(shaped_edges(&out), vec![PanelEdge::North, PanelEdge::South]);
    }

    #[test]
    fn cloning_prefixes_child_ids_and_repoints_internal_references() {
        // Duplicate ids would be ambiguous, and a `<use>` left pointing at
        // the pristine element would reach back out of the copy.
        let out = carve(real_tiles(), 4);
        assert!(out.contains(r#"id="south-center""#), "the frame's centre must be copied");
        assert!(out.contains(r#"id="south-hint-top-margin""#), "margin hints must be copied");
        assert!(out.contains(r#"id="south-mask-topright""#) && out.contains(r##"href="#south-mask-topleft""##));
        // …while the original still points at the original.
        assert!(out.contains(r##"xlink:href="#mask-topleft" id="mask-topright""##));
    }

    #[test]
    fn an_edge_the_theme_already_ships_is_styled_in_place_rather_than_cloned() {
        // Amethyst.Haze ships a real `west-*` set; targeting the left edge
        // should carve that, not bury it under a copy of the unprefixed one.
        let with_west = clone_frame_set(real_tiles(), "west").expect("should build a west set");
        let out = rewrite_panel_shape(&with_west, 5, None, &[PanelEdge::West]);
        assert_eq!(out.matches(r#"id="west-center""#).count(), 1, "should not have been cloned over");
        let (s, e) = element_range(&out, "west-topleft").unwrap();
        assert!(out[s..e].contains(r#"d="M 27.0000,53.0000"#), "the theme's own tile should be carved: {}", &out[s..e]);
    }

    #[test]
    fn no_target_means_no_change_at_all() {
        assert_eq!(rewrite_panel_shape(real_tiles(), 8, Some(&sample_border()), &[]), real_tiles());
    }

    #[test]
    fn limits_come_from_the_smallest_tile() {
        assert_eq!(panel_shape_limits(real_tiles()), Some((30, 12)));
    }

    #[test]
    fn a_mirrored_tile_group_is_refused_rather_than_bordered_on_the_wrong_side() {
        // A theme that builds `topright` by flipping `topleft` would put
        // that tile's outer edge on the opposite side from where its name
        // says, so Prism declines instead of drawing the band inward.
        let mirrored = real_tiles().replace(
            r#"<g id="topright" transform="translate(-30,-100)">"#,
            r#"<g id="topright" transform="matrix(-1,0,0,1,180,-100)">"#,
        );
        assert_eq!(panel_shape_limits(&mirrored), None);
        assert_eq!(shape(&mirrored, 6, Some(&sample_border())), mirrored);
    }

    #[test]
    fn an_unparseable_tile_makes_the_whole_theme_unsupported() {
        let skewed = real_tiles().replace(r#"id="left""#, r#"id="left" transform="skewX(10)""#);
        assert_eq!(panel_shape_limits(&skewed), None);
        assert_eq!(shape(&skewed, 6, Some(&sample_border())), skewed);

        let missing = real_tiles().replace(r#"id="bottomleft""#, r#"id="something-else""#);
        assert_eq!(panel_shape_limits(&missing), None);
        assert_eq!(carve(&missing, 6), missing);
    }

    // ---- corner radius ----------------------------------------------

    #[test]
    fn bare_topleft_rect_becomes_a_one_corner_rounded_path() {
        let out = carve(real_tiles(), 6);
        let tile = tile_text(&out, Tile::TopLeft);
        assert!(tile.starts_with("<path"), "base rect should become a path, got: {tile}");
        assert!(tile.contains(r#"id="south-topleft""#) && tile.contains("fill:#100e11"), "id/style must survive: {tile}");
        assert!(!tile.contains("width="), "rect geometry attrs must be stripped: {tile}");
        // Starts r along the top edge from the outer corner (22,53), runs
        // the three square corners, then curves back.
        assert!(
            tile.contains(r#"d="M 28.0000,53.0000 H 34.0000 V 65.0000 H 22.0000 V 59.0000 C"#),
            "unexpected path: {tile}"
        );
    }

    #[test]
    fn topright_sliver_is_pulled_down_past_the_curve() {
        let out = carve(real_tiles(), 4);
        let tile = tile_text(&out, Tile::TopRight);
        // outer corner is (96,153): base path starts 4 down the right edge…
        assert!(tile.contains(r#"d="M 96.0000,157.0000 V 165.0000"#), "base: {tile}");
        // …and the 1×12 sliver on that edge now starts at y=157, 8 tall.
        assert!(
            tile.contains(r#"id="south-rect4173-5" x="95.0000" y="157.0000" width="1.0000" height="8.0000""#),
            "sliver: {tile}"
        );
        assert!(tile.contains(r#"transform="translate(-30,-100)""#), "group transform untouched: {tile}");
    }

    #[test]
    fn bottomright_trims_both_slivers_through_the_nested_group() {
        let out = carve(real_tiles(), 5);
        let tile = tile_text(&out, Tile::BottomRight);
        assert!(tile.contains(r#"id="south-rect4313-3" x="95.0000" y="185.0000" width="1.0000" height="7.0000""#), "{tile}");
        assert!(tile.contains(r#"id="south-rect1237" x="84.0000" y="196.0000" width="7.0000" height="1.0000""#), "{tile}");
        assert!(tile.contains(r#"id="south-rect4169-9""#) && tile.contains(r#"d="M 91.0000,197.0000 H 84.0000"#), "{tile}");
        assert!(tile.contains(r#"<g id="south-g2001">"#), "nested group must survive: {tile}");
    }

    #[test]
    fn bottomleft_sliver_is_pulled_right() {
        let out = carve(real_tiles(), 3);
        let tile = tile_text(&out, Tile::BottomLeft);
        assert!(tile.contains(r#"id="south-rect1214" x="25.0000" y="96.0000" width="9.0000" height="1.0000""#), "{tile}");
        assert!(tile.contains(r#"d="M 22.0000,94.0000 V 85.0000"#), "{tile}");
    }

    #[test]
    fn radius_is_clamped_to_the_tile_size() {
        let out = carve(real_tiles(), 200);
        let tile = tile_text(&out, Tile::TopLeft);
        assert!(tile.contains(r#"data-prism-radius="30.0000""#), "r should clamp to the 30 px ceiling: {tile}");
    }

    #[test]
    fn radius_never_touches_the_straight_edge_tiles() {
        let out = carve(real_tiles(), 6);
        for tile in [Tile::Top, Tile::Bottom, Tile::Left, Tile::Right] {
            let styled = tile_text(&out, tile);
            let pristine = {
                let (s, e) = element_range(real_tiles(), tile.id()).unwrap();
                &real_tiles()[s..e]
            };
            // Same markup, just re-identified under the edge prefix.
            assert_eq!(styled.replace(&format!("{PRE}-"), ""), pristine, "{} changed", tile.id());
        }
    }

    #[test]
    fn radius_zero_and_no_border_leave_the_file_byte_identical() {
        assert_eq!(carve(real_tiles(), 0), real_tiles());
    }

    #[test]
    fn radius_reads_back_from_prisms_own_output() {
        for r in [0u8, 3, 7, 12] {
            assert_eq!(radius_from(&carve(real_tiles(), r)), r);
        }
    }

    #[test]
    fn a_sliver_that_does_not_reach_the_outer_corner_is_left_alone() {
        let s = Rect { x: 25.0, y: 56.0, w: 6.0, h: 1.0 };
        assert_eq!(trim_sliver(s, (22.0, 53.0), 4.0), None);
    }

    #[test]
    fn reshaping_is_idempotent_from_baseline() {
        let a = shape(real_tiles(), 8, Some(&sample_border()));
        let b = shape(real_tiles(), 8, Some(&sample_border()));
        assert_eq!(a, b);
    }

    // ---- border -----------------------------------------------------

    #[test]
    fn border_bands_land_inside_all_eight_tiles() {
        let out = shape(real_tiles(), 0, Some(&sample_border()));
        for tile in Tile::ALL {
            let text = tile_text(&out, tile);
            assert!(
                text.contains(&format!(r#"id="{BORDER_ID_PREFIX}{}""#, tile_id(tile, PRE))),
                "{} has no band: {text}",
                tile.id()
            );
            assert!(text.contains("fill:#ff2d95;fill-opacity:0.8000"), "{}: {text}", tile.id());
        }
    }

    #[test]
    fn a_bare_tile_is_wrapped_so_its_band_renders_with_it() {
        // FrameSvg renders an element's own subtree, so the band has to be
        // *inside* the element Plasma looks up by id.
        let out = shape(real_tiles(), 0, Some(&sample_border()));
        let tile = tile_text(&out, Tile::TopLeft);
        assert!(tile.starts_with(r#"<g id="south-topleft">"#), "should be wrapped: {tile}");
        assert!(tile.contains(r#"id="south-topleft-fill""#), "base keeps its own id: {tile}");
        assert!(tile.contains(r#"id="prism-border-south-topleft""#), "{tile}");
    }

    #[test]
    fn the_top_edge_band_is_written_in_the_wrappers_space_not_the_rotated_rects() {
        let out = shape(real_tiles(), 0, Some(&sample_border()));
        let tile = tile_text(&out, Tile::Top);
        // `top` sits at x 34..54, y 53..65 once its rotate(90) is applied;
        // its outer side is the top, so a 2px band spans y 53..55.
        assert!(
            tile.contains(r#"d="M 34.0000,53.0000 H 54.0000 V 55.0000 H 34.0000 Z""#),
            "unexpected top band: {tile}"
        );
        // The base rect is restated in that same space (its rotate(90) is
        // baked into the numbers and dropped), pulled down clear of the
        // band so the band isn't painted over the panel's own fill.
        assert!(!tile.contains("rotate(90)"), "the rotation should be baked in, not left dangling: {tile}");
        assert!(
            tile.contains(r#"x="34.0000" y="55.0000" width="20.0000" height="10.0000""#),
            "fill should start below the band: {tile}"
        );
    }

    #[test]
    fn each_edge_band_hugs_that_tiles_outer_side() {
        let out = shape(real_tiles(), 0, Some(&sample_border()));
        // left tile spans x 22..34, y 65..85 → band on its left edge
        assert!(tile_text(&out, Tile::Left).contains(r#"d="M 22.0000,65.0000 H 24.0000 V 85.0000 H 22.0000 Z""#));
        // right tile spans x 84..96 in its group's space → band on the right
        assert!(tile_text(&out, Tile::Right).contains(r#"d="M 94.0000,165.0000 H 96.0000 V 185.0000 H 94.0000 Z""#));
        // bottom tile spans x 34..54, y 85..97 → band on the bottom
        assert!(tile_text(&out, Tile::Bottom).contains(r#"d="M 34.0000,95.0000 H 54.0000 V 97.0000 H 34.0000 Z""#));
    }

    #[test]
    fn a_square_corner_band_is_an_l_shape() {
        let out = shape(real_tiles(), 0, Some(&sample_border()));
        let tile = tile_text(&out, Tile::TopLeft);
        // Outer edge out along the top, down the left, then back inside.
        assert!(
            tile.contains("M 34.0000,53.0000 H 22.0000 C 22.0000,53.0000 22.0000,53.0000 22.0000,53.0000 V 65.0000 H 24.0000 V 55.0000"),
            "unexpected square band: {tile}"
        );
    }

    #[test]
    fn a_rounded_corner_band_follows_the_curve_on_both_sides() {
        let out = shape(real_tiles(), 6, Some(&sample_border()));
        let tile = tile_text(&out, Tile::TopLeft);
        // outer arc at r=6 from (28,53) to (22,59); inner at ri=4 from
        // (24,59) back to (28,55).
        assert!(tile.contains("M 34.0000,53.0000 H 28.0000 C"), "outer start: {tile}");
        assert!(tile.contains("22.0000,59.0000 V 65.0000 H 24.0000 V 59.0000 C"), "inner return: {tile}");
        assert!(tile.contains("28.0000,55.0000 H 34.0000 Z"), "inner finish: {tile}");
    }

    #[test]
    fn the_fill_pulls_back_so_a_translucent_border_shows_the_wallpaper() {
        // The band must not be painted *over* the panel's own
        // background, or lowering its opacity just tints the panel
        // instead of seeing through it.
        let out = shape(real_tiles(), 0, Some(&sample_border()));
        // left tile spans x 22..34: fill now starts 2px in, at x=24.
        assert!(
            tile_text(&out, Tile::Left).contains(r#"x="24.0000" y="65.0000" width="10.0000" height="20.0000""#),
            "{}",
            tile_text(&out, Tile::Left)
        );
        // bottom tile spans y 85..97: fill stops 2px short, at y=95.
        assert!(
            tile_text(&out, Tile::Bottom).contains(r#"x="34.0000" y="85.0000" width="20.0000" height="10.0000""#),
            "{}",
            tile_text(&out, Tile::Bottom)
        );
    }

    #[test]
    fn a_corner_fill_is_inset_on_both_outer_sides_and_keeps_its_curve_concentric() {
        let out = shape(real_tiles(), 6, Some(&sample_border()));
        let tile = tile_text(&out, Tile::TopLeft);
        // Tile is 22,53 12×12; a 2px border leaves the fill at 24,55
        // 10×10 with radius 6−2 = 4, so its path starts at 24+4 = 28.
        assert!(tile.contains(r#"d="M 28.0000,55.0000 H 34.0000 V 65.0000 H 24.0000 V 59.0000 C"#), "{tile}");
        assert!(tile.contains(r#"data-prism-radius="6.0000""#), "{tile}");
    }

    #[test]
    fn an_outer_edge_highlight_is_pushed_in_behind_the_border() {
        // Otherwise the theme's own 1px line sits *under* a translucent
        // band and shows through it.
        let out = shape(real_tiles(), 0, Some(&sample_border()));
        // bottomleft's highlight rides the bottom edge at y=96 → pushed
        // up to 94, and trimmed at the left where the side band runs.
        assert!(
            tile_text(&out, Tile::BottomLeft)
                .contains(r#"id="south-rect1214" x="24.0000" y="94.0000" width="10.0000" height="1.0000""#),
            "{}",
            tile_text(&out, Tile::BottomLeft)
        );
        // right's highlight rides the right edge at x=95 → x=93.
        assert!(
            tile_text(&out, Tile::Right).contains(r#"id="south-rect4292-7" x="93.0000" y="165.0000""#),
            "{}",
            tile_text(&out, Tile::Right)
        );
    }

    #[test]
    fn a_gradient_filled_tile_is_refused_rather_than_slid_out_from_under_its_gradient() {
        // Restating a shape in band space drops its transform, which
        // would move a user-space gradient across it.
        let gradient = real_tiles().replace(
            r##"id="top" width="12" height="20" x="53" y="-54" style="opacity:0.6750;fill:#100e11""##,
            r##"id="top" width="12" height="20" x="53" y="-54" style="opacity:0.6750;fill:url(#grad1)""##,
        );
        assert_eq!(shape(&gradient, 0, Some(&sample_border())), gradient);
    }

    #[test]
    fn border_width_is_clamped_to_the_tile_thickness() {
        let fat = BorderSpec { width: 200, ..sample_border() };
        let out = shape(real_tiles(), 0, Some(&fat));
        // 12px thick tiles → the band fills the whole `top` tile.
        assert!(tile_text(&out, Tile::Top).contains(r#"d="M 34.0000,53.0000 H 54.0000 V 65.0000 H 34.0000 Z""#));
    }

    #[test]
    fn width_zero_adds_nothing_at_all() {
        let off = BorderSpec { width: 0, ..sample_border() };
        assert_eq!(shape(real_tiles(), 0, Some(&off)), real_tiles());
        let carved_only = shape(real_tiles(), 5, Some(&off));
        assert!(!carved_only.contains(BORDER_ID_PREFIX));
        assert_eq!(carved_only, carve(real_tiles(), 5));
    }

    #[test]
    fn a_colour_that_is_not_a_hex_literal_is_refused() {
        let bad = BorderSpec { width: 2, color: "red; </style><script>".to_string(), opacity: 100 };
        assert_eq!(bad.sanitized(), None);
        assert_eq!(shape(real_tiles(), 0, Some(&bad)), real_tiles());
    }

    #[test]
    fn border_reads_back_from_prisms_own_output() {
        let spec = sample_border();
        let out = shape(real_tiles(), 4, Some(&spec));
        assert_eq!(border_from(&out), spec);
        // and a file with no band at all reads as "no border"
        assert_eq!(border_from(real_tiles()).width, 0);
    }

    #[test]
    fn radius_still_reads_back_with_a_border_present() {
        // Regression: the radius used to be measured off the carved
        // path's start point, which the border's fill inset moves — so a
        // 7px radius behind a 2px border read back as 7.28.
        for bw in [0u8, 1, 2, 5] {
            let spec = BorderSpec { width: bw, ..sample_border() };
            let out = shape(real_tiles(), 7, Some(&spec));
            assert_eq!(radius_from(&out), 7, "with a {bw}px border");
        }
    }
    // ---- separate edge opacity ----------------------------------------

    #[test]
    fn edge_color_round_trips_and_leaves_other_panels_alone() {
        let base = edge_fixture();
        let old = base_fill_hex(&base).expect("fixture has a flat centre fill");
        let new = if old == "#123456" { "#654321" } else { "#123456" };
        let c = [EdgeColor { edge: PanelEdge::South, color: new.to_string() }];
        let out = build_panel_svg(&base, 20, 100, 3, &no_border(), None, &c, &EDGE);
        assert_eq!(edge_colors_from(&out), c.to_vec());
        // The unprefixed (taskbar) frame keeps the theme's colour.
        assert_eq!(base_fill_hex(&out).as_deref(), Some(old.as_str()));
        // No colour, no marker; and the opacity marker stays absent too.
        let plain = build_panel_svg(&base, 20, 100, 3, &no_border(), None, &[], &EDGE);
        assert!(edge_colors_from(&plain).is_empty());
        assert_eq!(edge_opacity_from(&out), None);
    }

    fn edge_fixture() -> String {
        real_tiles().replace(
            "</svg>",
            r##"<rect id="shadow-top" width="20" height="4" style="opacity:0.0890;fill:#000000"/>
</svg>"##,
        )
    }

    fn opacities(svg: &str, id: &str) -> Vec<f32> {
        let (s, e) = element_range(svg, id).unwrap_or_else(|| panic!("{id} missing"));
        let re = regex::Regex::new(r"opacity:([0-9.]+)").unwrap();
        re.captures_iter(&svg[s..e]).map(|c| c[1].parse().unwrap()).collect()
    }

    fn near(a: &[f32], b: &[f32]) {
        assert_eq!(a.len(), b.len(), "{a:?} vs {b:?}");
        for (x, y) in a.iter().zip(b) {
            assert!((x - y).abs() < 2e-4, "{a:?} vs {b:?}");
        }
    }

    fn no_border() -> BorderSpec {
        BorderSpec { width: 0, ..Default::default() }
    }

    #[test]
    fn no_edge_opacity_is_byte_identical_to_the_single_opacity_pipeline() {
        let base = edge_fixture();
        for (op, blur, r, border) in [(10u8, 100u8, 8u8, sample_border()), (40, 50, 0, no_border()), (0, 0, 5, no_border())] {
            let old = rewrite_panel_shape(
                &rewrite_opacity(&base, (100 - op) as f32 / 100.0, blur as f32 / 100.0),
                r,
                Some(&border),
                &EDGE,
            );
            assert_eq!(build_panel_svg(&base, op, blur, r, &border, None, &[], &EDGE), old);
        }
        // Some(..) with no targeted edge has nothing to attach to either.
        assert_eq!(
            build_panel_svg(&base, 10, 100, 8, &sample_border(), Some(0), &[], &[]),
            build_panel_svg(&base, 10, 100, 8, &sample_border(), None, &[], &[]),
        );
    }

    /// Effective alpha of the first element with opacity props in `id`.
    fn alpha(svg: &str, id: &str) -> f32 {
        let (s, e) = element_range(svg, id).unwrap_or_else(|| panic!("{id} missing"));
        let tag_re = regex::Regex::new(r"<[^<>]*>").unwrap();
        let found = tag_re.find_iter(&svg[s..e]).find_map(|t| {
            let props = tag_opacity_props(t.as_str());
            (!props.is_empty()).then(|| props.iter().map(|p| p.value).product::<f32>())
        });
        found.unwrap_or_else(|| panic!("{id} has no opacity"))
    }

    /// Real-theme-shaped: centre = opacity 0.75 x fill-opacity 0.9985.
    fn haze_fixture() -> String {
        let f = edge_fixture();
        let (s, e) = element_range(&f, "center").unwrap();
        let center = r#"<rect id="center" width="20" height="20" x="34" y="65" style="opacity:0.75;fill:#100e11;fill-opacity:0.9985" />"#;
        format!("{}{}{}", &f[..s], center, &f[e..])
    }

    #[test]
    fn solid_edge_set_is_emitted_even_with_no_radius_and_no_border() {
        for base in [edge_fixture(), haze_fixture()] {
            let out = build_panel_svg(&base, 10, 100, 0, &no_border(), Some(0), &[], &EDGE);
            assert!(has_prefixed_frame(&out, "south"));
            for tile in Tile::ALL {
                // geometry equal: same markup apart from id + marker + opacities
                let norm = |t: &str| {
                    regex::Regex::new(r#"(opacity:[0-9.]+|id="[^"]*"| data-prism-opacity="\d+")"#)
                        .unwrap()
                        .replace_all(t, "")
                        .to_string()
                };
                let (a, b) = (element_range(&out, &tile_id(tile, PRE)).unwrap(), element_range(&out, tile.id()).unwrap());
                assert_eq!(norm(&out[a.0..a.1]), norm(&out[b.0..b.1]), "{} geometry", tile.id());
            }
            assert!((alpha(&out, "south-center") - 1.0).abs() < 1e-3, "dock solid at 0 %");
            let main = alpha(&rewrite_opacity(&base, 0.9, 1.0), "center");
            assert!((alpha(&out, "center") - main).abs() < 1e-3, "navbar keeps the main transparency");
            assert_eq!(edge_opacity_from(&out), Some(0));
            assert_eq!(shaped_edges(&out), vec![PanelEdge::South]);
        }
    }

    #[test]
    fn edge_alpha_is_absolute_and_monotonic() {
        for base in [edge_fixture(), haze_fixture()] {
            let at = |p: u8| alpha(&build_panel_svg(&base, 60, 100, 6, &sample_border(), Some(p), &[], &EDGE), "south-center");
            let v: Vec<f32> = [0u8, 20, 50, 80, 100].iter().map(|p| at(*p)).collect();
            assert!(v.windows(2).all(|w| w[0] > w[1]), "{v:?}");
            assert!((v[0] - 1.0).abs() < 1e-3 && v[4].abs() < 1e-3, "{v:?}");
            assert!((v[2] - 0.5).abs() < 2e-3, "{v:?}");
            assert!((v[1] - 0.8).abs() < 2e-3 && (v[3] - 0.2).abs() < 2e-3, "{v:?}");
        }
    }

    #[test]
    fn main_set_shadow_and_masks_do_not_depend_on_the_edge_opacity() {
        let base = haze_fixture();
        let none = build_panel_svg(&base, 60, 50, 6, &sample_border(), None, &[], &EDGE);
        for p in [0u8, 50, 100] {
            let out = build_panel_svg(&base, 60, 50, 6, &sample_border(), Some(p), &[], &EDGE);
            for id in ["center", "topleft", "right", "bottomright", "shadow-top", "mask-topleft"] {
                let (a, b) = (element_range(&out, id).unwrap(), element_range(&none, id).unwrap());
                assert_eq!(&out[a.0..a.1], &none[b.0..b.1], "{id} at {p}");
            }
            near(&opacities(&out, "south-shadow-top"), &[0.0445]);
            let (s, e) = element_range(&out, "south-mask-topleft").unwrap();
            let (ns, ne) = element_range(&none, "south-mask-topleft").unwrap();
            assert_eq!(out[s..e].replace(&format!(r#" data-prism-opacity="{p}""#), ""), none[ns..ne]);
        }
    }

    #[test]
    fn a_fully_opaque_baseline_just_gets_the_target() {
        let base = edge_fixture().replace("opacity:0.6750;fill:#100e11\" />\n    <rect id=\"hint", "opacity:1;fill:#100e11\" />\n    <rect id=\"hint");
        let base = base.replace(r#"id="center" width="20" height="20" x="34" y="65" style="opacity:0.6750"#, r#"id="center" width="20" height="20" x="34" y="65" style="opacity:1"#);
        assert!((reference_alpha(&base) - 1.0).abs() < 1e-6);
        let out = build_panel_svg(&base, 0, 100, 0, &no_border(), Some(30), &[], &EDGE);
        assert!((alpha(&out, "south-center") - 0.7).abs() < 1e-3);
    }

    #[test]
    fn one_property_or_two_both_reach_the_target() {
        let svg = r##"<svg>
<rect id="center" style="opacity:0.5;fill:#000000;fill-opacity:0.8" />
<rect id="only-fill" style="fill:#000000;fill-opacity:0.4" />
<rect id="only-op" opacity="0.2" />
<rect id="clear" style="opacity:0;fill-opacity:0.9" />
</svg>"##;
        let out = rewrite_opacity_absolute(svg, 1.0, 1.0); // s = 1 / 0.4 = 2.5
        assert!((alpha(&out, "center") - 1.0).abs() < 1e-3);
        assert!((alpha(&out, "only-fill") - 1.0).abs() < 1e-3);
        assert!((alpha(&out, "only-op") - 0.5).abs() < 1e-3);
        assert_eq!(alpha(&out, "clear"), 0.0);
        let half = rewrite_opacity_absolute(svg, 0.5, 1.0); // s = 1.25
        assert!((alpha(&half, "center") - 0.5).abs() < 1e-3);
        assert!((alpha(&half, "only-fill") - 0.5).abs() < 1e-3);
    }

    #[test]
    fn border_strokes_are_not_rescaled_by_the_edge_opacity() {
        let base = haze_fixture();
        let a = build_panel_svg(&base, 60, 100, 6, &sample_border(), Some(0), &[], &EDGE);
        let b = build_panel_svg(&base, 60, 100, 6, &sample_border(), Some(100), &[], &EDGE);
        for out in [&a, &b] {
            assert!(out.contains("fill:#ff2d95;fill-opacity:0.8000"));
        }
        let re = regex::Regex::new(r#"<[^<>]*id="prism-border-[^"]*"[^<>]*>"#).unwrap();
        assert_eq!(
            re.find_iter(&a).map(|m| m.as_str().to_string()).collect::<Vec<_>>(),
            re.find_iter(&b).map(|m| m.as_str().to_string()).collect::<Vec<_>>(),
        );
    }

    #[test]
    fn edge_opacity_marker_round_trips() {
        assert_eq!(edge_opacity_from(real_tiles()), None);
        for p in [0u8, 1, 37, 100] {
            let out = build_panel_svg(&edge_fixture(), 20, 100, 3, &no_border(), Some(p), &[], &EDGE);
            assert_eq!(edge_opacity_from(&out), Some(p));
        }
        assert_eq!(edge_opacity_from(&build_panel_svg(&edge_fixture(), 20, 100, 3, &no_border(), None, &[], &EDGE)), None);
    }

    #[test]
    fn two_targeted_edges_share_the_edge_opacity() {
        let both = [PanelEdge::North, PanelEdge::South];
        let out = build_panel_svg(&edge_fixture(), 10, 100, 4, &sample_border(), Some(0), &[], &both);
        near(&opacities(&out, "north-center"), &[1.0]);
        near(&opacities(&out, "south-center"), &[1.0]);
        near(&opacities(&out, "center"), &[0.6075]);
        assert_eq!(shaped_edges(&out), vec![PanelEdge::North, PanelEdge::South]);
    }

    #[test]
    fn edge_opacity_is_idempotent_and_leaves_other_edges_alone() {
        let base = edge_fixture();
        let a = build_panel_svg(&base, 10, 100, 4, &sample_border(), Some(25), &[], &EDGE);
        let b = build_panel_svg(&base, 10, 100, 4, &sample_border(), Some(25), &[], &EDGE);
        assert_eq!(a, b);
        // an untargeted edge has no frame, so its panels use the main set
        assert!(!has_prefixed_frame(&a, "north") && !has_prefixed_frame(&a, "east"));
        assert!(!a.contains("north-") && !a.contains("west-"));
    }
}

#[cfg(test)]
mod radius_cap_tests {
    use super::*;

    #[test]
    fn radius_limit_is_capped_at_30() {
        assert_eq!(MAX_CORNER_RADIUS_PX, 30);
        assert_eq!(cap_radius(200.0), 30);
        assert_eq!(cap_radius(35.9), 30);
        assert_eq!(cap_radius(29.5), 29);
        assert_eq!(cap_radius(12.7), 12);
        assert_eq!(cap_radius(0.0), 0);
        assert_eq!(cap_radius(f64::MAX), 30);
    }
}


