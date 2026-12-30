# Icon Engine

Status: **discovery and application-icon overrides implemented** (Phase 5),
**now also wired to `/icons/dock`, confirmed working live** (2026-08-20) via
the same commands. **Icon theme browsing/switching implemented** (2026-08-21,
spec §16, see its own section below) — resolution and Prism's own UI
confirmed correct; already-running external apps' icon refresh is a
confirmed, real gap (not yet solved). Tray override UI and the SVG editor
are not started. This doc captures the design constraints from spec §13–§18.

## What's implemented (2026-08-18)

`icons/discovery.rs` scans `.desktop` files from both XDG application
directories (system + user, user wins on id collision), filters out
`NoDisplay=true`/`Hidden=true`/non-`Application` entries (verified against
a real system: 161 files on disk, 51 pass the filter — 114 are
`NoDisplay=true`, mostly internal KDE component registrations, not
user-facing apps), and resolves each icon's current theme name or absolute
path to an actual file via `kiconfinder6`, batched into one process call
for the whole list rather than one spawn per icon. Exposed at `/icons/apps`
(spec §14) and, cross-referenced against a panel's pinned launchers, at
`/icons/dock` (spec §18).

`icons/overrides.rs` implements the actual override mechanism below —
`override_application_icon`/`reset_application_icon`, wired to Replace/Reset
buttons on `/icons/apps` via a native file picker
(`@tauri-apps/plugin-dialog`). **Verified with a real round-trip test**
before shipping (write override → confirm `kiconfinder6` resolves it →
confirm an unrelated icon, Firefox, still resolves to the exact same path
as before switching the active theme → reset → confirm it no longer
resolves) — the theme-switch approach (§17.1's "Prism theme must be active
or inherit from the user's theme") is confirmed visually inert for every
non-overridden icon, not just assumed. Only the theme-name mechanism (Rule
1) has been round-trip tested this way; the absolute-path `.desktop`-rewrite
mechanism (Rule 2) is implemented per the same logic but not yet exercised
against a real absolute-path icon (e.g. Cursor, Docker Desktop — both
present on the test system, per `kde.md`'s note on `.desktop` structure).

**`/icons/dock` now calls the same two commands** (2026-08-20) — `DockApp`
carries the matched app's `icon_ref`/`overridden` alongside the existing
`app_id`, so the exact same Rule 1/Rule 2 override path applies; a pinned
launcher's icon is the same `.desktop` entry as on `/icons/apps`, so
replacing it there also updates the Apps page (and vice versa) — this is
expected, not a bug, per the "dock icons are just application icons" note
below. Replace/Reset are only offered when a launcher matched a real
`.desktop` id (`app_id`/`icon_ref` both set) — `preferred://`-style
launchers with no match stay display-only. This reuses the already
round-trip-tested backend path verbatim; the frontend wiring
(`DockAppsStore.replace`/`reset` in `panels.svelte.ts`, mirroring
`applicationIcons.svelte.ts`) is new here. **Confirmed working live by the
user** (2026-08-20, `pnpm tauri dev`): Replace on a real pinned dock
launcher updated the tile and its Apps-page counterpart, Reset reverted
both.

## Override precedence (spec §17.1) — read this before writing any override code

An icon reference arrives as one of two distinct shapes, and they need
completely different override mechanisms:

| Reference shape | Example | Override mechanism |
|---|---|---|
| Icon theme name | `Icon=firefox` | Place replacement SVG in `~/.local/share/icons/Prism/<category>/<name>.svg`; Prism theme must be active or inherit from the user's theme |
| Absolute path | `Icon=/opt/app/icon.png` | Copy the `.desktop` file to `~/.local/share/applications/`, rewrite `Icon=` to a Prism theme name |

Getting this distinction wrong is called out in the spec as "the single most
common source of 'my icon didn't change' bugs" — check which shape a given
`Icon=` value is *before* deciding which code path to use.

**Never overwrite the original theme icon or `.desktop` file.** Copy, don't
symlink (source SVGs can move/disappear) — see spec §17.1 Rule 3.

## Directory layout

```
~/.local/share/icons/Prism/
├── index.theme          # Inherits=<user theme>,hicolor — written once,
│                         # never regenerated (see overrides.rs doc comment
│                         # on why: regenerating after Prism becomes active
│                         # would self-referentially inherit from itself)
├── apps/scalable/       # .desktop Icon= keys, Icons-Only Task Manager
├── dock/scalable/       # reserved for a future distinct dock category
├── tray/scalable/       # SNI IconName
└── symbolic/scalable/   # Plasma internal
```

As implemented, Dock icons are just application icons (spec §11 — a dock
*is* a panel's Icons-Only Task Manager, not a separate icon namespace), so
overriding a pinned dock app's icon uses the exact same `apps/scalable/`
path as the Apps page. The reserved `dock/scalable/` directory exists in
the theme's `index.theme` for a possible future case where dock-specific
icon sizing/style diverges from the general app icon, not used yet.

## Cache invalidation (spec §17.3) — required after every override batch

```
Write override SVG(s)
        ↓
Write/update index.theme if needed
        ↓
kbuildsycoca6            (only if .desktop files changed)
        ↓
Touch icon theme dir     (invalidates icon cache via mtime)
        ↓
DBus: org.kde.KIconLoader iconChanged signal
```

Rules:

- Batch, then invalidate once — not per-icon. Debounce by ≥500ms.
- Skip `kbuildsycoca6` when only theme-name overrides changed (no `.desktop`
  touched) — it's the expensive step.
- If `kbuildsycoca6` is unavailable, degrade with a warning, don't fail.

**As implemented**: `kbuildsycoca6` (conditional on `.desktop` change, via
`reload::rebuild_desktop_cache()`) and the mtime touch are both done —
touching is a cheap trick (rewrite `index.theme` with its own unchanged
bytes) rather than adding a `filetime` dependency just for `touch`.

**The DBus reload signal is now sent too** (2026-08-20,
`reload::broadcast_icon_changed()`) — this doc previously called it
`org.kde.KIconThemes` and said whether other running apps need it was
unconfirmed; both were resolved by a real bug report. A user reset a
Blender icon override — Prism's own resolution was already correct
(verified directly: override files gone from
`~/.local/share/icons/Prism/apps/scalable/`, `kiconfinder6` resolving back
to the original `hicolor` icon) — but the **KDE taskbar/app launcher**, a
separate already-running process, kept showing the overridden icon.
Confirmed the exact interface live before writing any code: manually
broadcasting `dbus-send --session --type=signal /KIconLoader
org.kde.KIconLoader.iconChanged int32:0` (no prior Prism code change)
fixed the stale taskbar icon immediately, per the user watching it happen.
That's the real interface (`org.kde.KIconLoader`, not `KIconThemes`) and
it's a broadcast signal — no DBus crate needed, no service ownership
required to send it, same `Command::new(...)`-shells-out approach as
`kbuildsycoca6` (see `reload.rs`). Now called unconditionally from
`invalidate_caches()` for both override and reset, on both mechanisms —
this is about *other processes'* icon-theme resolution refreshing, not the
`.desktop`-cache rebuild, so it isn't gated on `desktop_files_changed` the
way `kbuildsycoca6` is.

## Icon theme browsing/switching (spec §16, 2026-08-21)

`icons/themes.rs` lists every installed, selectable icon theme
(`~/.local/share/icons` + `/usr/share/icons`, user wins on name collision,
same precedence as `.desktop` discovery) and lets the user switch Prism's
base theme, at `/themes`. Unlike a real KDE theme switch, this **keeps
Prism itself as the active `kdeglobals` theme the whole time** — switching
rewrites Prism's own `index.theme` `Inherits=` line instead, so per-icon
overrides made on `/icons/apps`/`/icons/dock` keep applying no matter which
base is active, rather than silently disappearing while a non-Prism theme
is active.

"Original" (`is_original`; frozen once in
`~/.config/prism/cache/original_icon_theme`, the first time *any* Prism
icon feature ever runs) is what the user actually had before Prism touched
anything — Reset always goes back to it. Named "Original" rather than
"Current" (the field's first name, changed 2026-08-21) after a live user
read "Current" as "currently active" — reasonable, since that's the
literal English meaning — rather than "the original baseline it's frozen
to," which is what it actually tracks; `is_active` is the one that follows
whatever's picked. This
reuses `ensure_prism_theme()`/`index_theme_contents()`/
`ensure_prism_theme_active()` from `overrides.rs` (now `pub(crate)`) rather
than duplicating theme-file logic — calling `index_theme_contents()` again
here is the one deliberate exception to that function's own "written once,
never regenerated" rule, since this *is* the explicit user action that rule
was written to distinguish from an accidental self-inheriting regeneration.

**Confirmed working (2026-08-21):** `kiconfinder6 firefox` resolves through
the new chain (`Prism → WhiteSur → hicolor`) correctly and immediately after
a switch — the config write and resolution logic are genuinely correct, not
guessed. The user confirmed live that Prism's own Icons → Apps/Dock pages
picked up the new icons too, once `iconThemes.svelte.ts`'s `activate()`/
`reset()` were fixed to also force-reload `applicationIcons`/`dockApps`/
`trayItems` (those are separate stores, each only loaded once per page
visit — switching the theme wouldn't otherwise touch them, so an
already-visited page would keep showing pre-switch paths).

**Confirmed NOT working (2026-08-21): already-running external apps.** The
real KDE taskbar/launcher did not visibly update after a base-theme switch,
even though resolution was already correct. This is the same class of gap
`broadcast_icon_changed()` fixed for single-icon overrides (the Blender bug
above) — but that fix doesn't fully cover this case. Tried, in order:
1. `invalidate_caches()` as already implemented (mtime touch + the same
   `iconChanged` broadcast that fixed the Blender bug) — no visible change.
2. A theme-name "bounce" (write `kdeglobals [Icons] Theme` to `hicolor`,
   broadcast, write it back to `Prism`, broadcast again) — the same kind of
   cache-key change a *real* theme switch (via System Settings) causes,
   since that path changes the active theme *name*, not just what one
   already-named theme inherits from. Also no visible change, confirmed by
   the user.

Working hypothesis, not confirmed against KIconLoader source: apps cache
the *expanded* inheritance chain for an already-loaded theme object keyed
by theme name, and `iconChanged` only prompts already-drawn icons to
re-resolve through that *same* cached chain rather than reload
`index.theme` and recompute it — a genuinely different, likely heavier
notification path (or a `plasmashell` restart, which is exactly the
disruptive, apply-only territory spec §24.2 already reserves — see the
"Never call `plasmashell --replace` during live preview" rule in
`reload-matrix.md`) may be what real theme switches use that this doesn't.
**Not investigated further** — the `/themes` page now says so explicitly
rather than implying full live-preview: log out and back in for a full
external refresh, same requirement a real KDE theme switch has.

## "custom-linux" — a vendored, Prism-owned WhiteSur-based theme

`assets/icons/` holds a vendored icon set built from
[vinceliuice/WhiteSur-icon-theme](https://github.com/vinceliuice/WhiteSur-icon-theme)
(GPLv3, `WhiteSur-source/COPYING`), assembled into an installable theme
named `custom-linux` — distinct from just inheriting live from the
separately-installed `WhiteSur` package, so it survives independently of
that package and is actually editable (§20's eventual SVG editor target).

```
assets/icons/
├── WhiteSur-source/     pristine upstream reference — apps + full regular
│                        status (src/status) + bold status (bold/status),
│                        not installed, not hand-edited
├── sources/             editable working copy — apps = copy of
│                        WhiteSur-source/apps; status = WhiteSur-source's
│                        regular status/<size> as the base layer with
│                        bold/status/<size> copied *over* it (matching
│                        WhiteSur's own install.sh order — bold is a
│                        partial overlay, not a full replacement; an
│                        earlier version of this only vendored the bold
│                        subset and lost hundreds of non-bold status icons
│                        to a hicolor/breeze fallback instead, caught by
│                        diffing file counts against a real WhiteSur
│                        install before shipping)
├── custom-linux/         build output (gitignored, rebuild with the
│                        script below) — installed to
│                        ~/.local/share/icons/custom-linux
└── scripts/
    └── build-custom-linux.sh
```

Editing workflow (once the SVG editor exists, or by hand today):

```bash
# Edit an icon
vim assets/icons/sources/apps/scalable/firefox.svg
# or a tray icon
vim assets/icons/sources/status/22/network-wireless-connected.svg

./assets/icons/scripts/build-custom-linux.sh   # rebuild + reinstall + invalidate caches
```

`custom-linux`'s own `index.theme` inherits `hicolor,breeze` (matching
WhiteSur's own reference chain, not just `hicolor` alone) for icons neither
the WhiteSur app set nor the status set cover. It shows up in `/themes`
like any other installed theme — no special-casing needed, since
`icons/themes.rs` just scans `~/.local/share/icons` generically.

**Status/tray icons (2026-08-26)**: `custom-linux`'s `status/` directory is
sourced from
[yet-another-monochrome-icon-set](https://bitbucket.org/dirn-typo/yet-another-monochrome-icon-set)
(GPLv3, by Dirn — vendored as `assets/icons/YAMIS-source/`, taken from the
`monochrome-icon-theme.tar.gz` bundled in the user's separately-installed
"YAMIS" theme), not WhiteSur's own bold status set — the goal is that
`custom-linux` and picking `yet-another-monochrome-icon-set` directly as
the base look identical for tray/status icons. `sources/tray/scalable` is
the editable copy `build-custom-linux.sh` reads from, and
`custom-linux/status/scalable` is confirmed byte-for-byte identical to the
upstream set via `diff -rq` (2362/2362 files, zero differences). This also
replaced the old `status/16,status/22,status/24,status/symbolic`
(`Type=Fixed`/mixed) `Directories=` entries with a single `status/scalable`
(`Type=Scalable`), matching how the monochrome set itself declares status.

Remember that `custom-linux`'s files changing doesn't retroactively refresh
already-running processes (the real KDE taskbar/panels) — see "Restarting
the Plasma shell" in `kde.md` for the explicit, user-warned fix.

**VLC/CoreCtrl/Steam tray icon disambiguation and per-icon resourcing
(2026-08-26)** — see `icons::tray`'s doc comment for the full root-cause
writeup (context-less `kiconfinder6` lookups colliding between
`apps/scalable` and `status/scalable` for names present in both). The fix
(preferring `"<name>-panel"` over the bare SNI name, tray resolution only)
also created a natural place to point specific tray icons at a different
source on request: `vlc`/`corectrl`'s tray icons and Steam's (actual SNI
name `steam_tray_mono`, not `steam`) now come from the user's own
`nxe5-icons` theme (`~/.local/share/icons/nxe5-icons`, itself a GPLv3
monochrome-icon-set checkout — vendored here as
`assets/icons/nxe5-icons-source/`) instead of
`yet-another-monochrome-icon-set`, written into
`sources/tray/scalable/vlc-panel.svg`, `corectrl-panel.svg`, and
`steam_tray_mono.svg` respectively (the first two need the `-panel` name
per the disambiguation above; `steam_tray_mono` doesn't collide with
anything so no suffix needed). Confirmed via `diff` against the
`nxe5-icons` source files directly, byte-for-byte identical.

## Icon API shape (spec §39)

```rust
trait IconProvider {
    fn discover(&self) -> Vec<Icon>;
    fn get(&self, id: &str) -> Result<Icon>;
    fn states(&self, id: &str) -> Result<Vec<IconState>>;
    fn support(&self, id: &str) -> IconSupport;
    fn override_icon(&self, id: &str, state: &str, path: &Path) -> Result<()>;
    fn override_all_states(&self, id: &str, path: &Path) -> Result<()>;
    fn reset_icon(&self, id: &str, state: &str) -> Result<()>;
    fn reset_all(&self, id: &str) -> Result<()>;
}
```

Implementations: `DesktopIconProvider`, `DockIconProvider`, `TrayIconProvider`
(tray specifics in [`tray.md`](tray.md)). Multi-state support is folded into
the trait itself (`states`/`override_all_states`) so tray items aren't a
special case at the trait level, even though application icons will
typically return exactly one state.
