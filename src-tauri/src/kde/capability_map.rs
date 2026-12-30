//! Versioned capability resolution (spec §27.1).
//!
//! A property is exposed only if it passes all three checks:
//! 1. Version gate — is it known to exist in the detected Plasma version?
//! 2. Probe — does the config group/key actually read back via `kreadconfig6`?
//! 3. Service check — is the required DBus interface present? (not yet wired;
//!    tracked as a follow-up once the zbus integration lands)
//!
//! The probe step is deliberately a first pass: `kreadconfig6` exits 0 even
//! for an absent key (returning an empty string with a KDE default applied),
//! so this under-detects "renamed key" cases rather than over-promising.
//!
//! `capability_rules()` below has been hand-verified against a live Plasma
//! 6.7.4 / KWin 6.7.4 session (2026-08-18) — see `docs/kde.md` for the
//! investigation notes. `known_gaps()` holds properties Prism recognizes
//! conceptually but has *no working mechanism for at all* (verified by
//! direct inspection, not guessed), which is a stronger and more permanent
//! statement than "not yet in `capability_rules()`".

use crate::detection::PlasmaVersion;
use serde::Serialize;
use std::process::Command;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
pub enum AppearanceProperty {
    WindowBlur,
    WindowCornerRadius,
    PanelOpacity,
    PanelBlur,
    PanelCornerRadius,
    DockOpacity,
    DockBlur,
    DockCornerRadius,
    /// Desktop-switching cube (`kwinrc [Plugins] cubeEnabled`). Confirmed
    /// NOT working — see `known_gaps()` and `docs/kde.md`.
    Cube,
    /// Window open/close animation (`glideEnabled`). Confirmed NOT working.
    Glide,
    /// Window minimize animation (`magiclampEnabled`). Confirmed NOT
    /// working.
    MagicLamp,
    /// Window-drag deformation (`wobblywindowsEnabled`). Confirmed NOT
    /// working.
    WobblyWindows,
}

#[derive(Debug, Clone, Copy, Serialize)]
pub enum ReloadMechanism {
    KWinReconfigure,
    KWinReloadConfig,
    PlasmaThemeSignal,
    PlasmashellRestart,
    IconCacheInvalidation,
}

pub struct CapabilityRule {
    pub property: AppearanceProperty,
    pub min_version: PlasmaVersion,
    pub max_version: Option<PlasmaVersion>,
    pub config_file: &'static str,
    pub config_group: &'static str,
    pub config_key: &'static str,
    pub reload: ReloadMechanism,
}

/// The known, working rule set. Window/Panel/Dock blur all resolve to the
/// *same* KWin compositor effect toggle (`kwinrc [Plugins] blurEnabled`) —
/// there is no per-surface blur switch in vanilla KWin, enabling it blurs
/// behind every translucent surface at once, panels included. That's a real
/// constraint of the underlying system, not a Prism simplification, so the
/// UI should say so rather than imply three independent controls.
pub fn capability_rules() -> Vec<CapabilityRule> {
    vec![
        CapabilityRule {
            property: AppearanceProperty::WindowBlur,
            min_version: PlasmaVersion::new(6, 0, 0),
            max_version: None,
            config_file: "kwinrc",
            config_group: "Plugins",
            config_key: "blurEnabled",
            reload: ReloadMechanism::KWinReconfigure,
        },
        CapabilityRule {
            property: AppearanceProperty::PanelBlur,
            min_version: PlasmaVersion::new(6, 0, 0),
            max_version: None,
            config_file: "kwinrc",
            config_group: "Plugins",
            config_key: "blurEnabled",
            reload: ReloadMechanism::KWinReconfigure,
        },
        CapabilityRule {
            property: AppearanceProperty::DockBlur,
            min_version: PlasmaVersion::new(6, 0, 0),
            max_version: None,
            config_file: "kwinrc",
            config_group: "Plugins",
            config_key: "blurEnabled",
            reload: ReloadMechanism::KWinReconfigure,
        },
    ]
}

/// Properties Prism recognizes as desired customizations (spec §9–§11) but
/// that have **no native single-key mechanism** on vanilla KDE Plasma —
/// verified by direct inspection of a live Plasma 6.7.4 session, not
/// inferred from the absence of a probe hit. Each reason names the real
/// mechanism that *would* be needed, so this doubles as a backlog.
pub fn known_gaps() -> Vec<(AppearanceProperty, &'static str)> {
    vec![
        // WindowOpacity is deliberately absent here: `kde::window_opacity`
        // implements it via a kwinrulesrc window rule, confirmed working
        // live (2026-08-18). It's real, just not capability-probeable the
        // way a single key is.
        (
            AppearanceProperty::PanelOpacity,
            "Tried the same kwinrulesrc window-rule mechanism that works for \
             window opacity, matched against plasmashell panel surfaces — with \
             a NET::Dock types filter, and again with wmclass matching alone. \
             Both wrote and registered correctly but visibly did nothing on a \
             live test (2026-08-18). Working hypothesis: KWin's window rules \
             don't apply opacity to Plasma's own panel shell surfaces at all, \
             not just a wrong match key. A different mechanism would be needed \
             (Plasma theme panel-background SVG alpha, or a Plasma-specific \
             config path — neither investigated yet).",
        ),
        (
            AppearanceProperty::DockOpacity,
            "Same as panel opacity — Prism's Dock is a Plasma panel running \
             the Icons-Only Task Manager (spec §11), not a separate surface.",
        ),
        (
            AppearanceProperty::WindowCornerRadius,
            "No single kwinrc key controls this (checked directly: no radius \
             key, no ~/.config/breezerc, no radius option in \
             kcm_breezedecoration, no rounded-corners KWin effect installed). \
             Tried generating a parameterized Aurorae decoration theme instead \
             (kde/corner_radius.rs, since removed) — the SVG generation itself \
             was verified correct (well-formed, right element IDs, correct \
             geometry confirmed by rasterizing to PNG and inspecting). But \
             activating it via kwinrc [org.kde.kdecoration3] + KWin.reconfigure \
             visibly did nothing (2026-08-18), and critically, switching to a \
             real already-installed theme (CatppuccinMocha-Modern, completely \
             unmodified) the same way ALSO did nothing — ruling out a Prism-SVG \
             bug specifically. Working hypothesis: swapping the decoration \
             *library* (not just the theme within it) needs more than \
             reconfigure, likely a KWin restart (kwin_wayland --replace), which \
             is the same disruptive-apply-only territory spec §24.2 already \
             flags for shell restarts — not attempted, out of scope for now.",
        ),
        // PanelCornerRadius/DockCornerRadius are deliberately absent here
        // (2026-09-07): panel shape does come from the theme SVG's
        // baked-in corners, not an adjustable key — same reasoning that
        // ruled out Aurorae for window corners — but that SVG is exactly
        // the `panel-background.svgz` file `kde::panel_theme` already
        // edits in place for Transparency/Blur, so it carves the visible
        // `topleft`/`topright`/... corner tiles directly (see `Corner`'s
        // doc comment there, including why the `mask-*` groups — the
        // first thing tried — turned out not to be what's painted).
        // Per-theme (`corner_radius_info`), not per-Plasma-version, so
        // unlike every other gap here it can't be resolved by this static
        // table in the first place.
        (
            AppearanceProperty::Cube,
            "Briefly implemented as a live toggle (2026-08-20), then removed \
             — confirmed NOT working. Key correctness isn't in question: \
             `cubeEnabled` was derived the same way as blur's already-working \
             `blurEnabled` (both come from a metadata.json with no explicit \
             \"Id\", so KPluginMetaData falls back to the filename stem — \
             verified against blur.json first as a control before trusting \
             the pattern for cube). The user tested live — enabled the \
             toggle, then actually invoked the desktop-switch shortcut — and \
             saw no cube. Working hypothesis: this is a legacy Compiz-era \
             KWin effect whose `[Plugins] cubeEnabled` key is still probeable \
             but no longer wired into Plasma 6's actual desktop-switching \
             path — not investigated further than that hypothesis.",
        ),
        (
            AppearanceProperty::Glide,
            "Briefly implemented (2026-08-20), then removed — confirmed NOT \
             working, same key-derivation confidence as Cube above. Own \
             control test: enabled `glideEnabled`, closed a real window, \
             polled `qdbus6 org.kde.KWin /Effects .../activeEffects` during \
             the close — got `scale`/`dialogparent` (KWin's hardcoded \
             internal open/close animation), never `glide`. The user then \
             independently confirmed live (enabled it, actually opened/\
             closed/minimized/dragged a window) — no glide either. Glide's \
             own metadata.json declares `exclusiveGroup: \
             toplevel-open-close-animation`, which should make it replace \
             the default when enabled — but the current default (`scale`) \
             has no metadata.json/Id at all (hardcoded into libkwin, not a \
             KPackage effect), so it isn't a member of that exclusiveGroup \
             the way the mechanism expects. Working hypothesis: Plasma 6's \
             internal open/close animation superseded the old \
             exclusiveGroup-based effect-swap mechanism these legacy \
             effects rely on, so enabling glide no longer does anything — \
             not confirmed against KWin source, just the observed behavior.",
        ),
        (
            AppearanceProperty::MagicLamp,
            "Same finding as Glide, for the `minimize` exclusiveGroup: \
             enabled `magiclampEnabled`, user minimized a real window live, \
             no magic lamp — KWin's internal minimize animation (`squash`, \
             also hardcoded/no metadata.json) ran instead.",
        ),
        (
            AppearanceProperty::WobblyWindows,
            "Same finding, for window dragging: enabled \
             `wobblywindowsEnabled`, user dragged a real window live, no \
             wobble. `wobblywindows.json` declares no exclusiveGroup at all \
             (unlike glide/magiclamp), so this one isn't even competing for \
             a slot — it simply doesn't render, which points more toward \
             \"this effect class no longer participates in Plasma 6's \
             Wayland-native window-move path\" than an exclusiveGroup \
             conflict specifically.",
        ),
    ]
}

fn version_gate(rule: &CapabilityRule, detected: &PlasmaVersion) -> bool {
    let above_min = detected.at_least(&rule.min_version);
    let below_max = match &rule.max_version {
        Some(max) => !detected.at_least(max) || detected == max,
        None => true,
    };
    above_min && below_max
}

fn probe_config_key(rule: &CapabilityRule) -> bool {
    Command::new("kreadconfig6")
        .args([
            "--file",
            rule.config_file,
            "--group",
            rule.config_group,
            "--key",
            rule.config_key,
        ])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

pub fn resolve_capability(rule: &CapabilityRule, detected_version: &PlasmaVersion) -> bool {
    version_gate(rule, detected_version) && probe_config_key(rule)
}
