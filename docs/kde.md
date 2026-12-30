# KDE Integration

## Interfaces used, in preference order (spec §26)

1. KConfig via `kreadconfig6` / `kwriteconfig6`
2. `qdbus6` against KDE/Plasma/KWin DBus services
3. Direct config file editing — fallback only, not yet implemented

Rationale: official CLIs handle KConfig's cascading/locale/type quirks
correctly; hand-parsing `.ini`-like KConfig files is a well-known source of
subtle corruption (comments, type hints, locale-suffixed keys).

## Detection (`src-tauri/src/detection/`)

- **Desktop environment:** `XDG_CURRENT_DESKTOP` (falls back to
  `DESKTOP_SESSION`), matched case-insensitively for `"kde"`.
- **Session type:** `XDG_SESSION_TYPE`, falling back to presence of
  `WAYLAND_DISPLAY` / `DISPLAY`.
- **Plasma version:** `plasmashell --version`, parsed to major/minor/patch.
  Kept to the minor version per spec §8 — capability differs across point
  releases, not just major ones.
- **KWin:** presence of `kwin_wayland` / `kwin_x11` on `PATH`. This only
  proves the binary exists, not that it's the active WM — acceptable for now
  since detection only runs when `is_plasma` is already true.

## Versioned capability map (spec §27.1)

`kde/capability_map.rs` resolves each `AppearanceProperty` through:

1. **Version gate** — `detected_version.at_least(rule.min_version)` and under
   `rule.max_version` if set.
2. **Probe** — `kreadconfig6 --file <f> --group <g> --key <k>` exits 0.

**Known gap:** `kreadconfig6` exits 0 even when the key doesn't exist —
it just returns an empty string (or a default) rather than failing. So the
current probe under-detects "this key was renamed/removed in this version"
rather than over-promising, but it isn't the "does the key actually read
back" check the spec describes. Options to tighten, to be resolved during the
Phase 0 reload spike:

- Compare probed output against an explicit expected-default table.
- Layer in the DBus service-check step (§27.1 step 3) once `zbus` is wired
  up, so a missing *service* at least catches structural absence.

The third check the spec calls for — DBus service presence — isn't wired up
yet. No DBus client (`zbus` or similar) is in the dependency tree; `qdbus6`
CLI is used for one-shot reload triggers only, not capability probing.

## Config keys currently in the rule table

See `kde/capability_map.rs::capability_rules()` for the live list — treat that
function as the source of truth, not this doc, since it's what actually runs.
As of 2026-08-18 it covers only `WindowBlur`/`PanelBlur`/`DockBlur`, all
resolving to the same real, hand-verified key:
`kwinrc [Plugins] blurEnabled` (verified against a live Plasma 6.7.4 / KWin
6.7.4 session — the original scaffold had the group name wrong, `Plugin`
singular, which is exactly the "renamed/wrong key" failure mode the Phase 0
spike exists to catch).

There is no per-surface blur switch in vanilla KWin — enabling the effect
blurs behind every translucent surface at once. Window/Panel/Dock blur are
presented as three UI entry points onto the same one toggle, not three
independent controls, because that's what the underlying system actually is.

## Investigation: corner radius — panel/dock still a gap, window is not (2026-08-18)

Checked directly against a live Plasma 6.7.4 / KWin 6.7.4 session before
writing any code for this (see `known_gaps()` in `capability_map.rs`):

- No `radius`/`corner` key anywhere in `kwinrc`.
- `~/.config/breezerc` doesn't exist.
- `strings` on `kcm_breezedecoration.so` (the Breeze window-decoration KCM)
  turned up no radius-related setting.
- No panel/containment config key resembling shape/radius/floating in
  `plasma-org.kde.plasma.desktop-appletsrc`.
- No rounded-corners KWin effect installed, built-in or third-party
  (`/usr/share/kwin/effects` and every `*effects*.so` in the KWin plugin
  dirs were checked).

Conclusion: there is no native single-key mechanism for this on vanilla
KDE Plasma 6.7 — confirmed, still true.

**Correction (2026-08-18, later the same day):** this doc previously
concluded a compiled KWin effect plugin was the only path and declared it
out of scope. That was incomplete — it only considered *effects* (paint-time
compositor hooks), not KWin's separate **decoration theme** engine, Aurorae,
which renders window chrome from plain SVG files with no compiling
involved. See the next section — this is the mechanism actually
implemented.

## Investigation: window opacity (mechanism confirmed working, 2026-08-18)

There is no global "all windows" opacity key — confirmed by checking
`kwinrc [Compositing]` on a live session, which has no such setting. The
real mechanism KDE itself uses (System Settings → Window Rules) is a
**window rule** written to `kwinrulesrc`: a group keyed by a stable name,
containing `wmclassmatch`/`types` match criteria plus
`opacityactive`/`opacityactiverule`/`opacityinactive`/`opacityinactiverule`
value keys, referenced from `[General] rules=<comma-separated-group-names>`.

**Confirmed working end-to-end by the user, live, via the app's own UI**
(`/appearance/windows`): sliders write a rule matching `wmclassmatch=0`
(match every window class) + `types=1` (NET::Normal only, so panels aren't
affected — those are a separate rule, see below) with
`opacityactiverule=2`/`opacityinactiverule=2`, and it visually applies.
`2` is confirmed to mean "Force" (or behaves equivalently to it) for this
property. Implemented in `kde::window_opacity`.

Visual verification via automated screenshot was attempted first and
abandoned after repeatedly mistargeting live desktop windows and capturing
unrelated private content — window-activation scripting proved unreliable
for isolating a single test window in this environment. Falling back to
"give the user a copy-pasteable test script, then wire it into the real UI
for them to test directly" is what actually worked, and is the intended
route for further capability verification in this project generally: don't
fight to screenshot a live session headlessly, ask a human with eyes on the
screen.

## Investigation: panel/dock opacity — tried, confirmed NOT working (2026-08-18)

Attempted reusing the window-opacity rule format against panel surfaces:

1. First attempt: `wmclass=plasmashell` (substring match) + `types=4` (the
   NET::Dock bitmask bit, `1<<2`, following the same EWMH ordinal scheme
   that made `types=1` for NET::Normal correct for window opacity). Rule
   wrote and registered correctly (confirmed by reading `kwinrulesrc` back).
   User tested live: **no visible effect** on the actual panel.
2. Second attempt: dropped the `types` filter entirely, matching on
   `wmclass=plasmashell` alone (to isolate whether the bitmask guess was
   the problem). Rule wrote correctly again. User tested live: **still no
   visible effect**.

Two different match strategies, both registered correctly, neither had any
visible effect — that's stronger evidence than "wrong key" would produce.
Working conclusion: **KWin's window-rules opacity mechanism does not apply
to Plasma's own panel shell surfaces**, as opposed to regular application
windows, which it clearly does (window opacity works). Plausible explanation:
Plasma's panels may be compositor-privileged/exempt from ordinary
window-rule matching for shell stability reasons — not confirmed, just the
best available explanation.

The feature (`kde::panel_opacity`, the `/appearance/taskbar` opacity
sliders) was **removed** rather than left shipping non-functional — see git
history around this date for the full implementation if picking this back
up. `PanelOpacity`/`DockOpacity` are back in `known_gaps()`, now with this
finding as the reason instead of the earlier (wrong, since-corrected, and
now re-corrected) "comes from the theme SVG" guess.

**If revisiting this:** don't retry more `wmclass`/`types` variants on the
same window-rules mechanism — the evidence says it's the wrong mechanism
entirely, not a matching bug. Plausible next avenues, neither investigated:
Plasma theme panel-background SVG alpha channel (a different mechanism from
icon overrides, since it's editing/swapping theme assets rather than
overriding one), or a Plasma-shell-specific DBus/config path for panel
appearance that isn't a generic KWin window rule.

There is also no way yet to target one *specific* panel — Prism's Dock
(spec §11) is a Plasma panel running the Icons-Only Task Manager, not a
distinct surface — so whatever eventually works for panel opacity will
necessarily affect Dock too, same as Blur, until per-panel targeting exists
(spec §10 "Support per-panel settings", tracked as Phase 3/4 work).

Also unconfirmed and out of scope for the same reason: panel/dock opacity,
which per spec investigation comes from the active Plasma theme's panel
background SVG rather than any config key — see `known_gaps()`.

## Attempted: window corner radius via a generated Aurorae theme — tried, confirmed NOT working, removed (2026-08-18)

Found by re-checking corner radius more thoroughly after the user asked for
a real slider: Breeze's native decoration has no radius setting (see above,
still true), but KWin's **Aurorae** decoration engine renders window chrome
from plain SVG files — no compiling. The user already had several Aurorae
themes installed with rounded corners (`WhiteSur`, `CatppuccinMocha-Modern`,
at `~/.local/share/aurorae/themes/`), which is what led to re-investigating.

**Format researched properly, not guessed**, via
`https://develop.kde.org/docs/plasma/aurorae/` (WebFetch) — directory
layout, `metadata.desktop`, the `<name>rc` `[General]`/`[Layout]` keys, and
critically the `decoration.svg` element-ID scheme (9-slice pieces named
`decoration-{top,bottom,left,right,topleft,topright,bottomleft,bottomright,center}`,
optional `-inactive`/`-maximized` variants falling back to the base) and the
button SVG convention (one `id="{state}-center"` element per button, only
`active` required). Cross-checked against the two real installed themes'
actual files (`grep -oE 'id="[a-zA-Z_-]*"' decoration.svg`), which confirmed
the doc's ID scheme exactly.

**Activation mechanism**, confirmed empirically rather than assumed: this
system's `kwinrc [org.kde.kdecoration2]` group has real-looking values
(`library=org.kde.breeze`, `theme=Breeze`) but is **vestigial** — the actual
decoration KCM (`kcm_kwindecoration.so`) and `libkwin.so` on this Plasma
6.7.4 build only reference `org.kde.kdecoration3`. Writing to kdecoration2
would silently do nothing. The Aurorae activation string format
(`theme=__aurorae__svg__<ThemeFolderName>`, `library=org.kde.kwin.aurorae`)
was extracted from `strings` on `kwin-applywindowdecoration` (the binary
`plasma-apply-aurorae` delegates to), not guessed. **Verified live**: wrote
these keys with `theme=__aurorae__svg__CatppuccinMocha-Modern` (a real,
known-good installed theme, to isolate "is activation correct" from "is
Prism's own generated theme correct"), `qdbus6 org.kde.KWin /KWin
reconfigure`, read the values back — accepted without error. Reverted
immediately after (this is a global, not per-window, setting — see below).

**Prism generates its own theme from scratch** rather than editing an
existing theme's `decoration.svg`: inspected CatppuccinMocha-Modern's actual
corner path and found genuinely complex hand-drawn artwork (multiple
gradient-filled paths, not a simple parameterized shape) — editing it
safely for an arbitrary radius would mean recomputing bezier geometry in
someone else's art, higher risk than building simple shapes from known
math. Prism's version uses plain rects for edges/title bar and a hand-derived
SVG arc path for each of the four corners (`corner_path()` in
`kde/corner_radius.rs`), reusing only the `.ColorScheme-Background` CSS
class convention (confirmed used by all installed themes) so it tracks the
user's color scheme automatically. Button icons (close/minimize/maximize/
restore) are simple stroke-drawn glyphs, not art — cosmetic only, since
button hit-testing is governed by the rc file's `ButtonWidth`/`Height`
geometry, independent of how the SVG looks inside that region.

**A real bug was caught before this ever touched the live desktop**, by
rasterizing the generated SVGs to PNG directly (`convert decoration.svg
out.png` — a pure file conversion, no screen capture, no window-targeting,
so none of the privacy-risk issues that ended automated screenshot
verification elsewhere in this doc applied here): the bottom-left/right
corner arcs initially rendered **concave** (a notch cut into the border)
instead of convex (a properly rounded outer corner) — a wrong SVG arc
sweep-flag. Fixed and reverified the same way. A second bug surfaced at
the maximum radius specifically: when the corner tile's border thickness
exactly equals the radius, the arc's start point collapses onto the same
point as an adjacent straight-line vertex, producing a degenerate path
that also rendered as a concave notch. Fixed by keeping border strictly
greater than radius (`border_for_radius()`) rather than equal to it, and
added `corner_path_never_has_duplicate_adjacent_points()` as a regression
test so this class of bug can't silently return. All four corners and all
four button icons were visually confirmed correct this way before the
feature was ever wired into the UI.

**What was confirmed:** the SVG structure is well-formed XML (tested via
`xmllint`), has every required element ID (tested), and renders
geometrically correct corners and buttons when rasterized standalone to PNG
— confirmed by the agent this way, not via a live KWin render, since that's
a pure file conversion with no screen capture involved.

**What was NOT confirmed, and turned out to matter: whether KWin actually
applies the theme change at all.** The user tested live and reported no
visible change. Before concluding the SVG itself was at fault, a control
test isolated the variable: switching to a **real, unmodified, already-
installed theme** (`CatppuccinMocha-Modern`) the exact same way (write
`kwinrc [org.kde.kdecoration3] library`/`theme`, `KWin.reconfigure`) was
tried, and **also produced no visible change**, per the user. Two other
dead-end diagnostics along the way: `kpackagetool6 --type=KWin/Aurorae
--install` rejected both Prism's theme *and* the real CatppuccinMocha-Modern
theme as "not considered valid" (proving that check isn't a meaningful
signal for already-in-place theme directories — a red herring, not
evidence of a real structural problem); and `journalctl` showed no KWin
output at all in this session (debug logging appears disabled), so there
was no log-based way to see why the load didn't happen either.

**Working conclusion:** swapping the decoration *library* itself (not just
picking a different theme within an already-active engine) likely requires
more than `KWin.reconfigure` — plausibly a full KWin restart
(`kwin_wayland --replace`) to actually unload/reload the compositor's
decoration plugin. That's the same disruptive, visibly-flickering territory
spec §24.2 already flags for shell restarts, and wasn't attempted here.
This is a plausible explanation, not confirmed — genuinely might be
something else. Since it wasn't confirmed working with an admittedly novel
mechanism *or* a real known-good theme, the feature was removed
(`kde/corner_radius.rs` and the UI slider) rather than left shipping
non-functional, matching how panel opacity was handled above.

**If revisiting this:** the SVG-generation code (arc geometry, element IDs,
metadata.json shape) is solid and can likely be reused as-is — see git
history around this date. What needs solving first is the *activation*
step: whether a `kwin_wayland --replace` (or some other trigger not yet
tried) actually makes a library swap take effect, tested against a known
real theme before ever trying Prism's own generated one again.

**Safety properties that did work correctly and are worth keeping in mind**
for a future attempt: the `[org.kde.kdecoration3] library`/`theme` keys
were backed up (spec §23) the first time Prism's theme was applied, and
Reset correctly restored whatever the user had before Prism touched it —
not a hardcoded Breeze default. This required adding
`backups::latest_snapshot()` (kept in the codebase — generically useful,
not specific to this failed feature), since the existing backup module
could previously only write snapshots, not look one up for restore.

## Tried and removed: cube/glide/magiclamp/wobblywindows effect toggles (2026-08-20)

Motivated by comparing Prism's KDE feature set against a list of popular
GNOME Shell extensions (Desktop Cube, Burn My Windows, a Compiz-style
window-drag effect) — the KWin equivalents turned out to already be
installed on this system, just disabled: `qdbus6 org.kde.KWin /Effects
org.kde.kwin.Effects.listOfEffects` includes `cube`, `glide`, `magiclamp`,
`wobblywindows` alongside the always-loaded core effects.

**Key names confirmed by inspection, not guessed**, same discipline as
every other capability here: each effect's `metadata.json` under
`/usr/share/kwin-wayland/builtin-effects/` has no explicit `"Id"` field, so
KPluginMetaData falls back to the filename stem as the plugin id — checked
against `blur.json`, whose derived id (`blur`) matches the already
live-confirmed working key `blurEnabled` exactly, confirming the pattern
before relying on it for the other four. So `cubeEnabled`, `glideEnabled`,
`magiclampEnabled`, `wobblywindowsEnabled` under `kwinrc [Plugins]`,
applied the same way as blur (write → `KWin.reconfigure`).

**Verification is necessarily different from blur's, and this matters:**
blur is a continuously-rendered paint effect, so its "did it work" check
was directly observable (translucent surfaces visibly blurred). These four
are *trigger* effects — cube only renders when the desktop-switch
shortcut/edge fires, glide/magiclamp only during window open/close/
minimize, wobblywindows only while dragging. Tried the same kind of static
check used elsewhere in this doc: write `cubeEnabled=true` (and the other
three), `KWin.reconfigure`, then poll `qdbus6 org.kde.KWin /Effects
org.kde.kwin.Effects.loadedEffects`/`activeEffects`. **Result: none of the
four appeared, and — as a control — re-running the identical check against
`blurEnabled=true` (already known-good) *also* showed nothing.** That
control result is what rules this out as a real problem with the four new
keys specifically: it shows `loadedEffects`/`activeEffects` doesn't
reflect a config-level enable at all for this class of effect (likely
lazy-loaded on first trigger rather than eagerly instantiated at
reconfigure time), not that the write failed. All test writes were
reverted to their original unset state immediately after this check.

**Working conclusion at the time:** key names and the write/reload
mechanism looked correct with the same confidence as blur's. What wasn't
yet confirmed was the visual result of each trigger firing — flagged as
needing a human on a live session actually switching desktops /
opening-closing a window / dragging a window with each effect enabled,
the same "give the user a copy-pasteable test, ask them to look" approach
that worked for window opacity above.

**Confirmed NOT working (2026-08-20, same day, after asking the user to
test).** Two independent tests, one automated and one live:

1. **Own control test first**: enabled `glideEnabled`, spawned a throwaway
   `kwrite` window, killed it, polled `activeEffects` during the close —
   got `scale`/`dialogparent` (KWin's own hardcoded open/close animation),
   never `glide`. Investigated why: `glide.json` declares
   `"exclusiveGroup": "toplevel-open-close-animation"`, which is supposed
   to make KWin swap it in as the active member of that group — but
   `scale` (the effect that actually fired) has **no metadata.json / KPlugin
   Id at all** (searched `/usr/share/kwin-wayland/builtin-effects/` and
   `/usr/share/kwin/effects/` — nothing named `scale.json` or `squash.json`
   exists). It's compiled directly into `libkwin`, not a KPackage effect,
   so it was never a participant in the exclusiveGroup mechanism to begin
   with — enabling glide doesn't have anything to actually displace.
   (Caveat on this specific sub-test: it used `kill $PID` to close the
   window rather than a real close-button click, which may not exercise
   the same graceful-close code path a real user close does — noted as a
   possible confound before trusting it alone.)
2. **User's live test, independent of the above**: enabled each of the
   four toggles in the actual Prism UI, then genuinely performed the
   matching action on a real window/session — switched desktops (Cube),
   opened/closed/minimized a window (Glide/Magic Lamp), dragged a window
   (Wobbly Windows). **No visible effect from any of the four**, confirming
   the finding independent of the kill-based confound in test 1.

**Removed** — `AppearanceProperty::{Cube,Glide,MagicLamp,WobblyWindows}`
moved from `capability_rules()` to `known_gaps()` in `capability_map.rs`
(each with its own reason string), the four `set_*_enabled` commands and
`AppearanceState` fields removed from `commands/mod.rs`/`lib.rs`, the
frontend toggle UI removed from `/appearance/effects` and replaced with
`Unavailable` gap entries (same pattern already used for panel opacity and
corner radius) — matching how this project has handled every other
capability that looked right on paper but didn't hold up live, rather than
leave a control that silently does nothing. Full working hypothesis for
*why*, per property, is in `known_gaps()`'s reason strings, not repeated
here.

**If revisiting this:** the write/reload mechanism itself is fine —
what's missing is whatever actually makes Plasma 6 treat one of these
legacy effects as the active member of its animation slot instead of the
hardcoded internal one. Not investigated: whether the Desktop Effects KCM
(`kcmshell6 kwineffects` or similar) writes some additional key beyond
`<id>Enabled` when a user picks Glide from its UI, which might be the
missing piece.

## Restarting the Plasma shell (2026-08-26)

Icon theme switches (`/themes`) update Prism's own resolution and UI
immediately, but already-running processes — the real KDE taskbar/panels,
`plasmashell` specifically — cache their loaded icon theme in memory and
never re-read it just because `kdeglobals [Icons] Theme` or a theme's own
files changed underneath them. `broadcast_icon_changed()`
(`org.kde.KIconLoader.iconChanged`) fixes this for a single overridden
icon (see `icons.md`), but does **not** fix it for a base-theme switch —
confirmed live, this is the pre-existing gap `icons.md`'s "Icon theme
browsing/switching" section already documented as unsolved.

Fix (spec §24.2 rule 1's own prescribed path): `kde/reload.rs::
restart_plasma_shell()` runs `plasmashell --replace` (spawned detached, no
`sudo` — `plasmashell` always runs as the logged-in user), wired to a
"Restart desktop shell" button on `/themes` behind an explicit two-step
confirm using the spec's own mandated warning copy. **Confirmed working
live** (2026-08-26) — before restarting, `ps` showed the running
`plasmashell` process predating the switch entirely (started well before
any theme change); after clicking through the confirm, a fresh
`plasmashell` process took over and the real taskbar/panel icons updated.
Deliberately never called automatically from any live-preview code path —
only this one explicit, user-warned button triggers it, same discipline
`reload.rs`'s doc comment already establishes for why this function isn't
exposed anywhere near `trigger()`/`broadcast_icon_changed()`.

Open windows are unaffected — this only restarts `plasmashell` (the
shell/panels process), not `kwin` (the window manager/compositor).
