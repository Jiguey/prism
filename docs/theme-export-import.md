# Theme Export / Import

Status: **planning only** — no code written yet. This is the requested
design for a `.prismtheme` bundle that captures *every* KDE Plasma
theming surface (not just what spec §21/§22/§30 originally scoped to
Prism's own managed settings), downloadable and re-applicable on another
machine via Prism, with Export/Import buttons on a (to-be-reintroduced)
Settings page.

Supersedes spec §30/§31's original sketch in scope (full KDE Plasma
theming, not just Prism's `appearance/panels/dock/effects/icons/tray_icons`
profile shape) while keeping its core shape: a portable package + a
manifest + capability re-validation on import (spec §27).

## 1. Why this is broader than `docs/profiles.md`

`profiles.md` (spec §21/§22) only covers settings Prism itself has a UI
for. The user's ask is explicitly "every part of theming that KDE Plasma
includes" — most of which Prism doesn't manage yet at all (color scheme,
application style, cursors, fonts, splash screen, global theme). This doc
plans the full taxonomy first, then says which parts are exportable *now*
with zero new backend work, and which need new discovery/override modules
before export can capture them meaningfully — Prism can't export a
setting it has no way to read or reapply.

## 2. Full taxonomy of KDE Plasma 6 theming surfaces

Every row below was checked live on this system (not guessed) — real
config file/group/key, or real asset directory. "Managed by Prism today"
means there's already a discovery/override module for it; unmanaged
surfaces are pure config-key snapshot/restore, no asset files involved.

| # | Surface | Config (file → group → key) | Asset files/dirs | Managed by Prism today |
|---|---|---|---|---|
| 1 | Global Theme (Look and Feel) | `kdeglobals` → `KDE` → `LookAndFeelPackage` (confirmed: `org.kde.breezedark.desktop`) | `~/.local/share/plasma/look-and-feel/<pkg>/` | No |
| 2 | Color scheme | `kdeglobals` → `General` → `ColorScheme` (confirmed: `KvAdaptaDark`) | `~/.local/share/color-schemes/*.colors` | No |
| 3 | Application/widget style | `kdeglobals` → `KDE` → `widgetStyle` (confirmed: `Breeze`) | Qt style plugin — usually system-installed, not user-portable (see §5) | No |
| 4 | Plasma desktop theme (panel/widget SVGs) | `plasmarc` → `Theme` → `name` | `~/.local/share/plasma/desktoptheme/<name>/` | **Yes** — `kde::panel_theme` edits `panel-background.svgz` in place |
| 5 | Panel transparency/blur (Prism-specific) | `plasma-org.kde.plasma.desktop-appletsrc` `PanelOpacityMode`; `kwinrc` `[Effect-blur] BlurStrength`, `[Plugins] blurEnabled` | Prism's pristine-baseline caches under `~/.config/prism/cache/panel_theme_pristine/` | **Yes** |
| 6 | Window decoration (Aurorae) | `kwinrc` → `org.kde.kdecoration2` → `library`, `theme`, `ButtonsOnLeft`/`ButtonsOnRight` (confirmed: `XIA`/`SF`), `BorderSize` | `~/.local/share/aurorae/themes/<name>/` | **Yes** (button icons only — `icons::decorations`) |
| 7 | Icon theme | `kdeglobals` → `Icons` → `Theme` | `~/.local/share/icons/<name>/` | **Yes** — `icons::themes` |
| 8 | Prism icon overrides (apps/dock/tray/settings) | N/A (files only) | `~/.local/share/icons/Prism/` | **Yes** — `icons::overrides` |
| 9 | Cursor theme + size | `kcminputrc` → `Mouse` → `cursorTheme` (confirmed: `breeze_cursors`), `cursorSize` | `~/.local/share/icons/<name>/cursors/` | No |
| 10 | Fonts (general/fixed/small/toolbar/menu/window title) + antialiasing/hinting | `kdeglobals` → `General` → `font`/`fixed`/`smallestReadableFont`/`toolBarFont`/`menuFont`; `kcmfonts` group for AA/hinting | None (font files are system packages, not bundled — see §5) | No |
| 11 | Splash screen | `ksplashrc` → `KSplash` → `Theme` (confirmed: `org.kde.breeze.desktop`) | `~/.local/share/plasma/look-and-feel/<pkg>/contents/splash/` or dedicated ksplash package dir | No |
| 12 | Desktop effects / compositor | `kwinrc` → `Plugins` → every `*Enabled` key; `kwinrc` → `Compositing` → `AnimationSpeed`; per-effect `Effect-*` groups | None (config only) | Partial — only `blurEnabled`/`BlurStrength` (`kde::compositor_blur`) |
| 13 | Panel layout (which panels, applets, position/size) | `plasma-org.kde.plasma.desktop-appletsrc` `[Containments]` tree | None (config only) | Read-only today — `kde::panels` discovers but doesn't let you recreate layout |
| 14 | Wallpaper (per-activity/screen) | `plasma-org.kde.plasma.desktop-appletsrc` `[Containments][N][Wallpaper]...` | Wallpaper image file itself, or a wallpaper package under `~/.local/share/wallpapers/` | No |
| 15 | Login screen (SDDM) | System-level, `/etc/sddm.conf.d/*.conf` + `/usr/share/sddm/themes/` | System-owned | **Explicitly excluded** — needs root, spec §29 forbids sudo |
| 16 | Per-application settings (Konsole profiles, GTK sync, etc.) | Varies per app | Varies | **Explicitly excluded** — out of scope, see §6 |

Rows 1–3, 9–14 need a small discovery/override module each (config
read/write is trivial via `kde::config`; the interesting work is the same
"is this a theme name or a bundled asset" question `icons::overrides`
already solved for icons) before export can round-trip them. None of that
is built yet — this doc plans the bundle format now so those modules can
each slot a `collect()`/`apply()` pair into it as they land, rather than
inventing the format later once more categories exist.

## 3. Package format: `.prismtheme`

A zip archive (not tar.gz — zip is the format users already expect for
"download and share a file," and avoids the gzip-of-tar double-compression
overhead for what's mostly already-compressed SVGZ/PNG content).

```
MyGlass.prismtheme  (zip)
├── manifest.json
├── config/
│   └── snapshot.json          # every KConfig key from §2's table, flat list
├── assets/
│   ├── desktoptheme/<name>/...        # row 4 — only if not a stock system theme
│   ├── aurorae/<name>/...             # row 6
│   ├── icons/<name>/...               # row 7 — only if not a stock system theme
│   ├── icons/Prism/...                # row 8 — Prism's own override theme, always included
│   ├── color-schemes/<name>.colors    # row 2
│   ├── cursors/<name>/...             # row 9
│   ├── look-and-feel/<pkg>/...        # row 1
│   └── wallpapers/<file>              # row 14, if a custom (non-stock) file
└── screenshots/
    └── preview.png            # optional, spec §30's original idea kept
```

`manifest.json`:

```json
{
  "format_version": 1,
  "name": "My Glass",
  "author": "user",
  "created": "2026-08-27T00:00:00Z",
  "prism_version": "0.1.0",
  "plasma_version": "6.7.4",
  "categories": ["desktoptheme", "decoration", "icons", "colors", "cursors", "fonts", "effects", "panel_layout", "wallpaper", "look_and_feel"]
}
```

`categories` lets export be **selective** (checkboxes in the UI, not an
all-or-nothing dump) and lets import skip categories the bundle doesn't
include without treating that as an error.

**Only bundle assets for non-stock (user-installed) themes.** If
`ColorScheme=Breeze` and `/usr/share/color-schemes/Breeze.colors` already
exists system-wide, there's nothing to bundle — the config snapshot alone
is enough, since the target machine already has it (this is exactly
`icons::overrides`' existing local-vs-system precedence logic, generalized
to every asset category in §2's table). Only when the active theme/scheme
lives under `~/.local/share/...` (a user-installed one, like this
system's `KvAdaptaDark` or `WhiteSur`) does its directory actually need
copying into `assets/`.

## 4. Export flow

1. User opens Settings → Export Theme, picks which categories to include
   (default: everything detected as customized from KDE's own defaults —
   reuse `kde::capability_map`'s existing "what's actually different from
   default" framing where applicable).
2. For each selected category: read the relevant config keys into
   `config/snapshot.json`; if the active value points at a non-stock
   asset (§3), copy that asset directory into `assets/`.
3. Zip it up, save via the native file save dialog (`tauri-plugin-dialog`,
   already a dependency) defaulting to `~/Downloads/<name>.prismtheme` —
   "saved to downloads" per the request, but a real save dialog rather
   than a hardcoded path, consistent with how `override_application_icon`
   already uses the dialog plugin for file selection.
4. Never touches anything — export is 100% read-only against the live
   system, no backup/apply risk at all.

## 5. Import flow

1. User opens Settings → Import Theme, picks a `.prismtheme` file (open
   dialog).
2. Unzip to a temp dir under Prism's own scratch space; **validate before
   touching anything**:
   - `manifest.json` parses and `format_version` is known.
   - Zip entries are all relative, no `../` path-traversal (a `.prismtheme`
     is a file a user might download from someone else — treat it as
     untrusted input, not just Prism's own export round-tripping itself).
   - Any bundled SVG passes the same `looks_like_svg` sanity check
     `icons::overrides`/`icons::decorations` already do; reject anything
     else outright rather than writing unknown file types into a theme
     directory KWin/Plasma will load.
3. **Re-validate against the local capability map** (spec §27) — a
   category referencing e.g. a KWin effect key this machine's Plasma
   version doesn't have gets skipped with a report line, not a hard
   failure of the whole import (spec §30's original requirement, kept).
4. Show the user a per-category checklist (same categories the export UI
   offered) so they can import a subset — e.g. take the color scheme and
   icon theme from a bundle but not its panel layout.
5. For each accepted category: back up the current value first (spec §23,
   same `backups::snapshot_config_key`/`snapshot_file` calls every other
   Prism writer already uses), copy any bundled asset directory to the
   matching local (`~/.local/share/...`) path — **never** `/usr/share`
   (spec §29) — then write the config keys via `kde::config::write`.
6. Run the same cache invalidation each affected subsystem already needs
   (`kbuildsycoca6`, icon-changed DBus broadcast, `KWin.reconfigure`,
   theme kcache clears — reuse each existing module's own invalidation
   function rather than inventing a new one) once per category, not once
   per key.
7. End with the same "Restart desktop shell" prompt every other
   shell-restart-requiring Prism change already surfaces (spec §24.2 rule
   1) — import is a batch of individually-small changes, several of which
   individually need it.

## 6. Explicit exclusions and why

- **Login screen (SDDM)** — system-owned config under `/etc`, requires
  root. Spec §29 forbids sudo entirely. If this is ever wanted, it's a
  separate, explicitly-consented PolicyKit helper (already discussed and
  deferred earlier this project), not something a `.prismtheme` import
  silently attempts.
- **Per-application settings** (Konsole color profiles, GTK application
  style sync, individual app configs) — Prism's whole scope (spec §1) is
  the KDE Plasma desktop shell itself, not third-party or per-app
  settings. Including these would make the bundle format unbounded (every
  app has its own config format) for marginal benefit over the user just
  also sharing their dotfiles separately.
- **Application/widget style binaries** (row 3) — `widgetStyle` names a
  compiled Qt plugin (e.g. Kvantum, which itself needs a separate package
  installed), not a portable asset directory Prism can copy. Export
  captures *which* style name was active so import can restore the
  setting if the target machine happens to already have that style
  installed, but can't install the style plugin itself — flagged clearly
  in the import report rather than silently no-op'd.
- **Fonts** (row 10) — same reasoning as widget style: font *files* are
  system packages (or user-installed under `~/.local/share/fonts/`, which
  *could* be bundled as a future enhancement, but isn't in scope for the
  first version). The config keys (which font family/size is selected)
  are captured and restored; if the target machine lacks that font
  family, Qt/KDE's own fallback behavior takes over — same "skip with a
  report" handling as an unavailable capability.

## 7. Settings page

`/settings` was removed earlier in this project ("remove profiles and
settings for now") along with `/profiles`. This plan needs a minimal
`/settings` route back — not the full settings surface removed before,
just:

- **Export Theme** button → category checklist → save dialog.
- **Import Theme** button → open dialog → validation report → category
  checklist → confirm → apply → "Restart desktop shell" prompt.
- Nothing else, initially. Reintroducing broader settings (if ever wanted)
  is a separate decision from this feature needing *a* place to live.

## 8. Versioning and safety summary

- `manifest.json.format_version` — bump on any breaking change to the
  package layout; import refuses unknown future versions with a clear
  message rather than guessing.
- Every write goes through the *existing* backup-before-apply path (spec
  §23) already established throughout this codebase — import introduces
  no new risk model, just batches many already-safe individual writes.
- Zip extraction is the one genuinely new attack surface (an untrusted
  file from outside Prism's own writes) — path-traversal and file-type
  validation in §5 step 2 are load-bearing, not optional polish.

## 9. Phased implementation roadmap

1. **Package format + Settings page shell** — manifest schema, zip
   read/write, the two buttons, no real category logic yet (round-trips
   an empty bundle).
2. **Categories Prism already manages** — desktoptheme, panel
   transparency/blur, decoration icons, icon theme + Prism's own
   overrides (rows 4–8). Zero new discovery work, just wiring existing
   modules' state into `collect()`/`apply()`.
3. **Config-only categories** — color scheme, global theme, cursor theme,
   fonts, desktop effects, titlebar buttons (rows 1–3, 9–10, 12). Small
   new discovery modules, but no asset-copying complexity beyond what
   §3's "only bundle non-stock assets" rule already generalizes.
4. **Layout categories** — panel layout, wallpaper (rows 13–14). Deferred
   last since panel layout *recreation* (not just reading, which
   `kde::panels` already does) is a meaningfully bigger feature on its
   own — applet placement, not just a config value.
