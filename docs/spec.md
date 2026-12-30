# Prism — Comprehensive Project Specification

**Version 1.1** — revised to address live-reload behavior, icon cache invalidation, versioned capability detection, icon override precedence, and a concrete System Tray classification model.

---

## 1. Project Overview

Prism is a native-feeling Linux desktop customization and appearance-management application focused initially on KDE Plasma.

Its purpose is to provide a unified graphical interface for controlling desktop visual appearance that is currently scattered across KDE System Settings, Plasma widgets, KWin configuration, icon themes, `.desktop` files, and manual configuration files.

Prism should make advanced customization approachable without requiring users to manually edit configuration files.

### Core goals

Prism should allow users to:

- Adjust window transparency.
- Adjust active/inactive window opacity.
- Adjust Plasma panel/taskbar transparency.
- Adjust dock transparency.
- Configure blur where supported.
- Manage shadows and visual effects where supported.
- Browse system/application icons.
- Replace application icons with custom SVGs.
- Manage dock/taskbar icons.
- Manage system-tray icon overrides **for tray items that expose a name-based icon** (see §19).
- Create and save appearance profiles.
- Switch between profiles quickly.
- Preview changes live.
- Undo/revert changes.
- Keep all modifications user-local whenever possible.
- Never unnecessarily modify system files.
- Detect KDE/Plasma capabilities rather than assuming every feature exists.
- Clearly communicate when a particular customization is not supported.

---

## 2. Design Philosophy

Prism should follow five principles.

### 2.1 Discoverable

Users should not need to understand:

- KConfig
- KWin
- Plasma configuration files
- `.desktop` files
- icon theme inheritance
- SVG icon structure
- StatusNotifierItem / DBus

Prism should expose these concepts through a graphical interface.

### 2.2 Reversible

Every modification should be reversible.

Prism should maintain:

```
Original state
      ↓
Prism modification
      ↓
Undo / Reset
```

The user should never be afraid to experiment.

### 2.3 User-local

Prefer:

```
~/.config/
~/.local/share/
~/.local/share/icons/
~/.local/share/applications/
```

over modifying:

```
/usr/share/
```

or other system locations.

### 2.4 Capability-aware

Not every Linux desktop exposes the same controls — and not every *version* of the same desktop does either.

Prism should detect:

- Desktop Environment
- Window Manager
- Display Server
- Plasma version (**to the minor version**, see §27)
- KDE Frameworks version
- Available configuration interfaces
- Available DBus services

and dynamically enable/disable features.

### 2.5 Visual-first

Prism is an appearance application.

The UI should emphasize:

- live previews
- sliders
- visual comparisons
- icon previews
- profiles
- before/after states

rather than configuration files.

---

## 3. Initial Platform

**Primary target**

```
OS: Linux
Desktop: KDE Plasma
Distribution: Arch Linux
Display servers:
    Wayland
    X11
```

Initial development should target **KDE Plasma 6**, with Plasma 5 support considered later.

---

## 4. Technology Stack

### Application shell

**Tauri**

Reasons:

- Lightweight compared with Electron.
- Rust backend.
- Native Linux integration.
- Good filesystem access.
- Good fit for a desktop utility.
- Can distribute as AppImage, package, Flatpak, etc.

### Frontend

**Svelte** (with TypeScript)

```
Svelte
├── Appearance UI
├── Icon Browser
├── Profile Manager
├── Settings
└── Preview Components
```

### Backend

**Rust**

Responsibilities:

- Detect desktop environment.
- Detect Plasma version (major + minor).
- Detect Wayland/X11.
- Read KDE configuration.
- Write supported KDE configuration.
- Manage icon overrides.
- Manage `.desktop` overrides.
- Monitor StatusNotifierWatcher and classify tray items.
- Manage profiles.
- Watch configuration changes.
- Execute KDE utilities where necessary.
- Trigger config reloads (see §24.2).
- Rebuild icon caches (see §17.3).
- Maintain backups.
- Communicate capability information to frontend.

---

## 5. High-Level Architecture

```
                    ┌─────────────────────┐
                    │       Prism UI      │
                    │      Svelte/TS      │
                    └──────────┬──────────┘
                               │
                         Tauri IPC
                               │
                    ┌──────────▼──────────┐
                    │    Prism Core       │
                    │       Rust          │
                    └──────────┬──────────┘
                               │
             ┌─────────────────┼──────────────────┐
             │                 │                  │
             ▼                 ▼                  ▼
       Appearance          Icon Engine       Profile Engine
             │                 │                  │
             ▼                 ▼                  ▼
           KDE/KWin         Icons/.desktop     JSON/state
           Plasma           SVG overrides      backups
           DBus reload      SNI classification
```

---

## 6. Application Structure

```
prism/
├── README.md
├── LICENSE
├── CONTRIBUTING.md
├── docs/
│   ├── architecture.md
│   ├── kde.md
│   ├── icons.md
│   ├── tray.md
│   ├── profiles.md
│   ├── reload-matrix.md
│   └── compatibility.md
│
├── src/
│   ├── lib/
│   │   ├── components/
│   │   ├── stores/
│   │   ├── types/
│   │   └── utilities/
│   │
│   ├── routes/
│   │   ├── appearance/
│   │   ├── icons/
│   │   ├── profiles/
│   │   └── settings/
│   │
│   └── app.html
│
├── src-tauri/
│   ├── src/
│   │   ├── main.rs
│   │   ├── commands/
│   │   ├── kde/
│   │   │   ├── config.rs
│   │   │   ├── reload.rs
│   │   │   └── capability_map.rs
│   │   ├── icons/
│   │   │   ├── discovery.rs
│   │   │   ├── overrides.rs
│   │   │   ├── cache.rs
│   │   │   └── tray.rs
│   │   ├── profiles/
│   │   ├── detection/
│   │   └── backups/
│   │
│   └── tauri.conf.json
│
└── assets/
    └── icons/
```

---

## 7. Main Application UI

Prism should have a persistent sidebar.

```
┌────────────────────────────────────────────────────────────┐
│ Prism                                             ─ □ ×    │
├──────────────┬─────────────────────────────────────────────┤
│              │                                             │
│ ◈ Overview   │                                             │
│              │                                             │
│ Appearance   │                                             │
│   Windows    │                                             │
│   Panel      │                                             │
│   Dock       │                                             │
│   Effects    │                                             │
│              │                                             │
│ Icons        │                                             │
│   Apps       │                                             │
│   Dock       │                                             │
│   Tray       │                                             │
│              │                                             │
│ Profiles     │                                             │
│              │                                             │
│ Settings     │                                             │
│              │                                             │
└──────────────┴─────────────────────────────────────────────┘
```

---

## 8. Overview Screen

The Overview screen should summarize the current desktop.

```
PRISM


KDE Plasma 6.2.4
Wayland
KWin


Current Profile
┌───────────────────────────────┐
│ Glass                         │
│                               │
│ Windows        85%            │
│ Panel          78%            │
│ Dock           65%            │
│ Blur           Enabled        │
└───────────────────────────────┘


[ Edit Appearance ]


Recent Changes
• Dock opacity → 65%
• Firefox icon changed
• Panel blur enabled
```

Note the Plasma version is shown to the **minor** version, since capability differs across point releases.

---

## 9. Appearance Engine

Appearance should be divided into independent categories.

### 9.1 Windows

Controls:

```
Active Window Opacity
Inactive Window Opacity

Window Blur
Window Shadows
Shadow Opacity
Shadow Size
Shadow Spread

Border
Border Width
Border Color
```

Example:

```
Active opacity
━━━━━━━━━━━━━━━━○━━ 85%


Inactive opacity
━━━━━━━━━━━━○━━━━━━ 70%
```

Prism should determine whether a particular property is supported by the current KWin configuration **and Plasma version** before exposing it.

---

## 10. Panel / Taskbar

Controls:

- Panel opacity
- Panel background
- Panel blur
- Panel transparency
- Panel shadow
- Panel border

Example:

```
Panel


Opacity
━━━━━━━━━━━━○━━━━━━ 75%


Blur
[ ON ]


Shadow
[ ON ]


Background
[ Color / Gradient / Theme ]
```

Support per-panel settings, since users can have multiple Plasma panels.

---

## 11. Dock

Prism should detect Plasma dock/panel configurations.

Support should initially focus on:

```
Plasma panel + Icons-Only Task Manager
```

Additional docks can be added later.

Controls:

- Dock opacity
- Blur
- Background
- Shadow
- Corner radius where supported
- Spacing
- Icon size

Example:

```
Dock opacity
━━━━━━━━━━○━━━━━━━━ 60%


Blur
██████████████████ ON


Icon size
━━━━━━━━━━○━━━━━━━ 48px
```

---

## 12. Effects

A dedicated effects page should expose compositor-supported effects.

Potential controls:

- Blur
- Translucency
- Fade
- Sliding popups
- Window animations
- Menu animations
- Dim inactive windows
- Background contrast

Prism should only expose settings it can safely manipulate.

Unsupported settings should display:

```
Unavailable


This feature is not exposed by your current
KWin/Plasma configuration.
```

---

## 13. Icon Engine

The icon system is a major Prism feature.

It should provide a searchable graphical inventory of icons.

Categories:

- Applications
- Dock
- Taskbar
- System Tray
- Plasma
- System
- Actions
- Devices
- Folders
- Mimetypes
- Status
- Symbolic

---

## 14. Application Icon Manager

Prism should scan:

```
/usr/share/applications/
~/.local/share/applications/
```

and parse `.desktop` files.

Example:

```
Firefox


Current Icon
┌────────────────┐
│                │
│    FIREFOX     │
│                │
└────────────────┘


Source:
firefox


[ Replace ]
[ Reset ]
```

Selecting **Replace** should allow:

- Choose SVG
- Choose PNG
- Browse icon theme
- Search system icons

---

## 15. SVG Support

SVG should be Prism's preferred custom icon format.

The icon manager should:

- Preview SVG.
- Render at arbitrary sizes.
- Detect invalid SVG.
- Copy SVG to Prism's user icon directory.
- Preserve original SVG.
- Allow replacement.
- Allow reset.

Recommended location:

```
~/.local/share/icons/Prism/
├── applications/
├── apps/
├── tray/
├── dock/
└── symbolic/
```

---

## 16. Icon Theme Management

Prism should understand standard Linux icon themes.

Scan:

```
/usr/share/icons/
~/.local/share/icons/
```

Show:

- Breeze
- Breeze Dark
- Papirus
- Tela
- Custom
- Prism

For each:

```
[ Preview ]
[ Use Theme ]
[ Customize ]
```

---

## 17. Icon Overrides

Prism should maintain an override layer.

```
System icon
     ↓
Breeze
     ↓
Prism override
     ↓
User sees custom icon
```

**Never overwrite the original Breeze icon.**

### 17.1 Override precedence — resolution algorithm

An icon reference in Linux can arrive in two distinct forms, and Prism must handle them separately. This is the single most common source of "my icon didn't change" bugs.

```
Icon reference from .desktop / SNI / Plasma
                    │
        ┌───────────┴───────────┐
        │                       │
   Absolute path           Icon theme name
   (/opt/app/i.png)        ("firefox")
        │                       │
        ▼                       ▼
  Path override           Theme override
  Requires .desktop       Requires placing
  override file in        SVG in Prism theme
  ~/.local/share/         directory + Prism
  applications/           theme first in
  with rewritten          inheritance chain
  Icon= key
```

**Rule 1 — Icon theme name references** are overridden by placing the replacement in `~/.local/share/icons/Prism/<category>/<name>.svg` and ensuring the `Prism` theme is active or inherits from the user's chosen theme:

```ini
# ~/.local/share/icons/Prism/index.theme
[Icon Theme]
Name=Prism
Inherits=breeze,hicolor
Directories=apps/scalable,tray/scalable,symbolic/scalable
```

Inheriting from the user's base theme means Prism only needs to contain *overridden* icons; everything else falls through. This satisfies §17's "never overwrite the original."

**Rule 2 — Absolute path references** cannot be overridden by the theme layer at all. These require a user-local `.desktop` override:

```
/usr/share/applications/foo.desktop     Icon=/opt/foo/icon.png
                    ↓  copy + rewrite
~/.local/share/applications/foo.desktop Icon=prism-foo
```

The copied file takes precedence per the XDG desktop entry spec. Prism records the original value in its backup store so Reset restores it exactly.

**Rule 3 — Prefer copy over symlink.** Symlinking into `~/.local/share/icons/Prism/` breaks if the source SVG is later moved or deleted by the user. Prism copies the SVG into its own directory and retains the original path only as metadata.

### 17.2 Category directory mapping

| Reference source | Prism directory |
|---|---|
| `.desktop` `Icon=` key | `apps/scalable/` |
| Icons-Only Task Manager | `apps/scalable/` |
| SNI `IconName` | `tray/scalable/` |
| Plasma internal | `symbolic/scalable/` |

### 17.3 Cache invalidation — required after every override

KDE will not display a changed icon until caches are rebuilt. Prism must run the appropriate invalidation after each override batch, not after each individual icon (batch, then invalidate once).

```
Write override SVG(s)
        ↓
Write/update index.theme if needed
        ↓
kbuildsycoca6            ← rebuilds .desktop / service cache
        ↓
Touch icon theme dir     ← updates mtime, invalidates icon cache
        ↓
DBus: org.kde.KIconThemes reload signal (if available)
        ↓
Plasma re-renders
```

Implementation notes:

- `kbuildsycoca6` is only needed when `.desktop` files changed, not for pure theme-name overrides. Prism should track which kind of change occurred and skip the expensive rebuild when it isn't needed.
- If `kbuildsycoca6` is unavailable (non-KDE session, sandboxed), Prism should degrade gracefully and warn rather than fail.
- Debounce cache rebuilds by at least 500 ms so a user replacing five icons in a row triggers one rebuild, not five.

---

## 18. Dock Icon Manager

The Dock page should show applications currently present/pinned.

```
DOCK


┌────┐ Firefox
│ 🦊 │
└────┘


Current icon:
firefox.svg


[ Replace ]
[ Reset ]


────────────────


┌────┐ Steam
│ 🎮 │
└────┘


[ Replace ]
[ Reset ]
```

The user should be able to drag an SVG onto an icon.

Dock icons resolve through the same precedence rules as §17.1, since the Icons-Only Task Manager reads from `.desktop` entries.

---

## 19. System Tray Manager

Prism supports customizing tray icons **wherever the underlying application exposes a name-based icon**, and classifies every tray item so users know what is possible before they try.

### 19.1 Why classification is necessary

Every tray item in Plasma 6 uses the StatusNotifierItem (SNI) DBus protocol, but applications populate it in different ways:

- Some pass an **icon name** (`IconName`), which Plasma resolves through the normal icon theme chain. These are fully overridable by Prism's theme layer.
- Some push **raw pixmap data** (`IconPixmap`) directly over DBus. Plasma is only a canvas here — there is no name to intercept and no theme lookup occurs. These are not overridable without modifying the application itself, which is outside Prism's safety model (§29).
- A small and shrinking number of X11 applications use **legacy XEmbed** tray embedding, which bypasses SNI entirely.

Prism therefore detects the mechanism per item rather than promising universal replacement.

### 19.2 Classification model

On startup, and on every StatusNotifierWatcher registration event, the Rust backend queries each SNI item's DBus properties:

```
SNI Item
   │
   ├─ exposes IconName (non-empty string) ──► Name-based
   │                                          → Overridable via §17 theme layer
   │
   ├─ exposes only IconPixmap (raw bitmap) ─► Pixmap-based
   │                                          → Application-controlled
   │
   └─ legacy XEmbed (X11 only) ─────────────► Legacy
                                              → Not customizable
```

Reference implementation (`src-tauri/src/icons/tray.rs`):

```rust
#[derive(Debug, Clone, PartialEq)]
pub enum TrayIconKind {
    NameBased { icon_name: String },
    PixmapBased,
    LegacyXEmbed,
}

pub fn classify_sni_item(item: &SniItemProxy) -> TrayIconKind {
    if let Ok(name) = item.icon_name() {
        if !name.trim().is_empty() {
            return TrayIconKind::NameBased { icon_name: name };
        }
    }
    if item.icon_pixmap().is_ok() {
        return TrayIconKind::PixmapBased;
    }
    TrayIconKind::LegacyXEmbed
}
```

Requires:

- Monitoring `org.kde.StatusNotifierWatcher` for `StatusNotifierItemRegistered` / `StatusNotifierItemUnregistered`.
- Querying each item's `org.kde.StatusNotifierItem` interface for `IconName`, `IconPixmap`, `AttentionIconName`, `OverlayIconName`, `Title`, and `Id`.

### 19.3 Multi-state icon names

Many tray applications change their reported `IconName` as state changes — a network applet may cycle through `network-wireless-connected`, `network-wireless-disconnected`, `network-wireless-acquiring`, and so on. An override applied only to the currently-visible name will appear to "randomly stop working."

Prism therefore:

1. **Observes and records every distinct `IconName`** a given tray item reports over its lifetime, keyed by the item's stable `Id`.
2. **Presents all observed state names** in the override UI, not just the current one.
3. Also captures `AttentionIconName` and `OverlayIconName`, which are separate properties with their own names.
4. Persists observed names in `~/.config/prism/cache/tray-states.json` so the list survives restarts and grows over time.

```
Network Manager


Observed icon states:

  network-wireless-connected      [ Replace ]  ✓ overridden
  network-wireless-disconnected   [ Replace ]
  network-wireless-acquiring      [ Replace ]
  network-wireless-limited        [ Replace ]

  [ Apply one SVG to all states ]
```

The **Apply one SVG to all states** shortcut is important — most users replacing a tray icon want a single static replacement, not four state variants.

### 19.4 Override mechanism for supported items

```
Tray item reports IconName: "network-wireless-connected"
                    ↓
Prism override present for that name?
                    ↓ yes
Resolve to ~/.local/share/icons/Prism/tray/network-wireless-connected.svg
                    ↓
Icon cache invalidated (§17.3)
                    ↓
Plasma tray re-renders on icon-theme-changed signal
```

Because tray icons resolve through the standard theme chain, no per-application hacks are required and the override is fully reversible by deleting the file from the Prism theme directory.

### 19.5 UI presentation

```
SYSTEM TRAY


Network
[ icon ]  ✓ Supported
Name-based · 4 states observed
[ Customize ]


Discord
[ icon ]  ⛔ Application-controlled
Icon supplied as image data by the application


Bluetooth
[ icon ]  ✓ Supported
Name-based · 2 states observed
[ Customize ]


Battery
[ icon ]  ✓ Supported
Name-based · 6 states observed
[ Customize ]
```

Application-controlled items are **listed for transparency but show no controls at all** — a disabled button invites "why doesn't this work" more than an absent one does.

### 19.6 Reclassification

Because an application may change its SNI implementation between versions, Prism re-classifies on each registration event rather than caching classification permanently. Classification is two DBus property reads, so this is not a performance concern.

Observed *state names* (§19.3) persist across reclassification; only the *kind* is recomputed.

---

## 20. Icon Editor

Future feature: a simple SVG editor.

Capabilities:

- Open SVG
- Preview
- Resize
- Change fill
- Change stroke
- Change opacity
- Convert monochrome
- Export SVG
- Export PNG

```
┌─────────────────────┐
│                     │
│        SVG          │
│       PREVIEW       │
│                     │
└─────────────────────┘


Fill       [ #FFFFFF ]
Opacity    ━━━━━○━━━━
Stroke     [ None ]


[Save]
```

This could eventually make Prism a lightweight icon-theme editor.

---

## 21. Profiles

Profiles are essential.

Examples: Glass, Minimal, Gaming, Work, OLED, Transparent, Default.

A profile should contain:

```json
{
  "name": "Glass",
  "appearance": {},
  "panels": {},
  "dock": {},
  "effects": {},
  "icons": {},
  "tray_icons": {}
}
```

Note `tray_icons` is stored separately from `icons` because tray overrides are keyed by SNI item `Id` plus state name, not by `.desktop` entry.

---

## 22. Profile Storage

```
~/.config/prism/
├── config.json
├── profiles/
│   ├── glass.json
│   ├── gaming.json
│   └── minimal.json
├── backups/
└── cache/
    ├── capability.json
    └── tray-states.json
```

---

## 23. Backups

Before modifying a KDE setting:

```
Current state
     ↓
Backup
     ↓
Apply Prism change
```

Backups should be timestamped.

```
backups/
├── 2026-08-18-131500/
├── 2026-08-18-132100/
└── 2026-08-18-140030/
```

Users should be able to Restore, Delete, and Compare.

---

## 24. Live Preview

The primary UI should update changes immediately when technically possible.

```
Panel opacity


40% ────────────────●──── 80%
                         ↓
                 Plasma panel changes
```

### 24.1 Debouncing

```
slider changes
     ↓
debounce 100–250 ms
     ↓
apply
```

### 24.2 Reload matrix — the hard part

Plasma does **not** hot-reload every configuration change uniformly. Different settings require different reload mechanisms, and choosing the wrong one produces either no visible change or a jarring full-shell restart. This must be prototyped before the rest of the appearance engine is built.

| Change | Reload mechanism | User-visible cost |
|---|---|---|
| KWin effect toggle | `org.kde.KWin.reconfigure` (DBus) | None |
| KWin blur/translucency params | `org.kde.KWin.reconfigure` | None |
| Window opacity rules | `org.kde.KWin.reloadConfig` | None |
| Panel opacity / theme | Plasma theme change signal | None to minimal |
| Panel structural change | `plasmashell --replace` | **Visible flicker** |
| Icon theme change | icon cache invalidation + theme signal | Brief redraw |
| `.desktop` icon change | `kbuildsycoca6` + theme signal | Brief redraw |
| Tray icon override | icon cache invalidation | Brief redraw |

**Design rules following from this:**

1. **Never call `plasmashell --replace` during live preview.** Any setting that requires it is applied only on explicit **Apply**, and the UI must warn: *"This change requires restarting the desktop shell and will briefly flicker."*
2. Group live-previewable settings (everything reachable via `KWin.reconfigure` and theme signals) separately from apply-only settings in the UI.
3. Prism must **verify** a reload actually took effect where possible, rather than assuming, and surface a warning if the config was written but the visual state did not change.

`docs/reload-matrix.md` should hold the authoritative, version-tested version of this table.

---

## 25. Apply / Undo Model

Prism should maintain:

```
Original
Current
Pending
```

Example:

```
Original: 100%
Current:   85%
Pending:   70%
```

Buttons:

```
[Apply]
[Revert]
[Reset]
```

---

## 26. Configuration Backend

Prism should prefer official KDE interfaces where possible:

- KConfig
- `kwriteconfig6`
- `kreadconfig6`
- `qdbus6`
- KDE/Plasma DBus APIs
- KWin APIs

Direct editing of configuration files should be the fallback, not the primary mechanism.

---

## 27. Capability Detection

At startup Prism determines:

```
Desktop:          KDE Plasma
Plasma:           6.2.4
Window Manager:   KWin
Session:          Wayland
Compositor:       Available
Available APIs:   ...
```

### 27.1 Versioned capability map

Plasma config keys have shifted across minor releases. A single "Plasma 6.x" bucket is not sufficient — capability must be resolved against the detected minor version.

```rust
pub struct PlasmaVersion {
    pub major: u8,
    pub minor: u8,
    pub patch: u8,
}

pub struct CapabilityRule {
    pub property: AppearanceProperty,
    pub min_version: PlasmaVersion,
    pub max_version: Option<PlasmaVersion>,
    pub config_key: &'static str,
    pub reload: ReloadMechanism,
}
```

Capability is resolved by:

1. **Version gate** — is this property known to exist in the detected Plasma version?
2. **Probe** — does the expected config group/key actually read back via `kreadconfig6`?
3. **Service check** — is the required DBus interface present on the bus?

A property is exposed only if all three pass. Probing rather than trusting the version table means an unexpected distro patch or a future release degrades to "unsupported" rather than to silent breakage.

Backend returns:

```json
{
  "plasma": true,
  "plasma_version": "6.2.4",
  "kwin": true,
  "wayland": true,
  "window_opacity": true,
  "panel_opacity": true,
  "dock_opacity": true,
  "icon_overrides": true,
  "tray_sni_watcher": true,
  "kbuildsycoca": true
}
```

Cache the resolved map in `~/.config/prism/cache/capability.json`, keyed by Plasma version, and re-probe when the version changes.

---

## 28. Unsupported Features

Never silently fail.

```
Panel Blur


✓ Supported
```

```
Discord Tray Icon


⛔ Application-controlled


Discord provides this icon directly as image data,
not as a themed icon name, so there is no name for
Plasma to override. This is a limitation of how
Discord integrates with the system tray, not a
Prism limitation.
```

```
Panel Structure Change


⚠ Requires shell restart


Applying this will briefly restart the desktop
shell. Your windows and applications are not
affected.
```

---

## 29. Safety Model

Prism must avoid:

- `sudo`
- system-wide modification
- overwriting `/usr/share` files
- destructive changes
- patching, wrapping, or injecting into running applications

unless explicitly requested by the user in a future advanced mode.

Normal operation should require no root privileges.

The last item is why pixmap-based tray icons are declared unsupported rather than force-overridden — achieving that would require interfering with another application's process, which is out of scope.

---

## 30. Theme Import / Export

> **2026-08-27**: [`docs/theme-export-import.md`](theme-export-import.md)
> supersedes this section's scope — a full KDE Plasma theming taxonomy
> (color scheme, cursors, fonts, decorations, effects, etc.), not just
> Prism's own profile shape below. Kept here for history; see that doc for
> the current plan.

Allow users to export a complete Prism profile:

```
MyGlass.prism
```

A ZIP-like package containing:

```
profile.json
icons/
tray/
screenshots/
metadata.json
```

```
Prism Theme
Name: My Glass
Author: User
Version: 1.0
Plasma: 6
```

Imported profiles must be re-validated against the local capability map (§27) — a profile authored on Plasma 6.3 may reference properties unavailable on 6.0, and those should be skipped with a clear report rather than failing the whole import.

---

## 31. Theme Sharing

Future feature: Import / Export / Share Theme, with a potential community repository.

Users could share appearance profiles, icon packs, and complete desktop themes.

---

## 32. Preview Mode

When enabled, Prism temporarily applies changes. If the user doesn't confirm within a timeout:

```
Revert automatically
```

This prevents users from accidentally creating a desktop configuration they can't easily undo.

Preview Mode is restricted to settings in the live-previewable tier of §24.2 — anything requiring a shell restart is excluded, since a timed auto-revert would cause a second flicker.

---

## 33. First-Run Experience

```
Welcome to Prism


Let's detect your desktop.


✓ KDE Plasma
✓ Plasma 6.2.4
✓ Wayland
✓ KWin


[Continue]
```

Then:

```
Create your first profile


○ Keep current desktop
○ Glass
○ Minimal
○ Dark Glass


[Continue]
```

---

## 34. Suggested Presets

**Glass** — Windows 85%, Panel 75%, Dock 60%, Blur ON, Shadows ON
**Ultra Glass** — Windows 70%, Panel 50%, Dock 45%, Blur ON
**Minimal** — Windows 100%, Panel 100%, Dock 100%, Blur OFF
**OLED** — Dark backgrounds, minimal transparency, high contrast

---

## 35. Performance

```
Idle RAM:  <100 MB
CPU:       Near zero when idle
```

Avoid continuous polling. Use:

- event-driven updates
- debounced writes
- filesystem watchers
- DBus signals

The SNI watcher (§19) is signal-driven, not polled — tray classification happens on registration events only.

---

## 36. System Integration

Optional system tray icon:

```
Prism
├── Current Profile
├── Glass
├── Minimal
├── Gaming
├── Appearance
└── Quit
```

Optional autostart. But Prism shouldn't need to remain running for appearance changes to persist.

**Caveat:** tray *state name discovery* (§19.3) only accumulates while Prism is running. Users who want complete state coverage for their tray items benefit from autostart. This should be explained in the tray UI rather than silently assumed.

---

## 37. CLI

```
prism
prism profile list
prism profile apply glass
prism profile create gaming
prism icon list
prism icon set firefox ~/firefox.svg
prism tray list
prism tray set network-wireless-connected ~/wifi.svg
prism opacity panel 70
prism opacity dock 50
prism reset
```

`prism tray list` should print the classification of each item so scripting users get the same information as the GUI.

---

## 38. Configuration API

```rust
trait AppearanceProvider {
    fn capabilities(&self) -> Capabilities;
    fn get(&self, property: AppearanceProperty) -> Result<Value>;
    fn set(&self, property: AppearanceProperty, value: Value) -> Result<()>;
    fn reset(&self, property: AppearanceProperty) -> Result<()>;
    fn reload_mechanism(&self, property: AppearanceProperty) -> ReloadMechanism;
}
```

This allows future support for KDE, GNOME, Hyprland, Sway, and XFCE without rewriting the frontend.

---

## 39. Icon API

The icon provider abstraction covers application, dock, and tray icons uniformly, with multi-state support folded in so tray icons are not a special case at the trait level.

```rust
pub struct IconState {
    pub name: String,
    pub role: IconRole,        // Normal | Attention | Overlay
    pub overridden: bool,
}

pub enum IconSupport {
    Overridable,
    ApplicationControlled { reason: String },
    NotCustomizable { reason: String },
}

trait IconProvider {
    fn discover(&self) -> Vec<Icon>;
    fn get(&self, id: &str) -> Result<Icon>;

    /// All known icon states for this item.
    /// Application icons typically return one; tray items may return several.
    fn states(&self, id: &str) -> Result<Vec<IconState>>;

    /// Whether this item can be overridden, and why not if it cannot.
    fn support(&self, id: &str) -> IconSupport;

    fn override_icon(&self, id: &str, state: &str, path: &Path) -> Result<()>;
    fn override_all_states(&self, id: &str, path: &Path) -> Result<()>;
    fn reset_icon(&self, id: &str, state: &str) -> Result<()>;
    fn reset_all(&self, id: &str) -> Result<()>;
}
```

Implementations: `DesktopIconProvider`, `DockIconProvider`, `TrayIconProvider`.

---

## 40. Testing Strategy

Test on KDE Plasma 6 (multiple minor versions), Wayland, X11, Arch Linux.

Test:

- Panel opacity.
- Multiple panels.
- Multiple monitors.
- Dock configuration.
- Application icon overrides.
- Icon reset.
- Profile switching.
- Profile restoration.
- Crash during configuration write.
- Invalid SVG.
- Missing application.
- Unsupported KDE feature.
- **Tray item classification across all three kinds.**
- **Tray item that changes `IconName` at runtime.**
- **Tray item that disappears mid-override.**
- **Icon override where `.desktop` uses an absolute path.**
- **Icon cache invalidation actually taking effect.**
- **Capability probe against a Plasma version with a renamed config key.**

---

## 41. Atomic Configuration Writes

```
write temporary file
        ↓
validate
        ↓
atomic rename
```

Backups should be created first.

---

## 42. Multi-Monitor Support

Prism should detect multiple displays.

```
Displays


Display 1
2560 × 1440
Primary


Display 2
1920 × 1080
```

Eventually allow per-display settings:

```
Panel 1 → Display 1 → 75%
Panel 2 → Display 2 → 55%
Dock    → Display 1 → 60%
```

---

## 43. Design Language

Prism should visually communicate transparency:

- Dark/light adaptive interface.
- Translucent cards.
- Subtle blur.
- Thin borders.
- Large sliders.
- Minimal controls.
- Strong iconography.
- Live previews.
- Smooth transitions.

Avoid excessive glass effects that make the application difficult to read.

---

## 44. Name

**Prism**

```
One desktop
        ↓
many visual layers
        ↓
Prism
```

Branding: *Prism — Desktop Appearance Studio*, or simply *Prism*.

---

## 45. Development Phases

### Phase 0 — Reload Spike (new)

Before building the appearance engine, prototype the §24.2 reload matrix against a real Plasma 6 session.

Deliverable: a verified table of which settings hot-reload cleanly, which need DBus reconfigure calls, and which require a shell restart. This de-risks the entire live-preview premise.

### Phase 1 — Foundation

Tauri, Svelte, Rust backend, KDE detection, Wayland/X11 detection, **versioned capability map (§27.1)**, basic UI, configuration system.

Deliverable: Prism launches and correctly identifies the desktop and its capabilities.

### Phase 2 — Window Appearance

Active opacity, inactive opacity, window effects, KWin integration, backup/restore.

Deliverable: Prism can safely modify window appearance.

### Phase 3 — Plasma Panels

Panel discovery, panel opacity, panel background, blur, multiple panel support.

### Phase 4 — Dock

Dock/panel discovery, Icons-Only Task Manager detection, dock opacity, blur, icon size, spacing.

### Phase 5 — Icon Engine

`.desktop` discovery, icon theme discovery, **override precedence resolution (§17.1)**, **cache invalidation (§17.3)**, SVG preview, custom SVG replacement, reset, user-local overrides.

### Phase 6 — Profiles

Create, delete, duplicate, export, import, apply, restore.

### Phase 7 — System Tray

- StatusNotifierWatcher monitoring (register/unregister).
- SNI item classification (name-based / pixmap-based / legacy XEmbed).
- Tray icon override for name-based items.
- Multi-state icon name observation and persistence.
- "Apply one SVG to all states" shortcut.
- Supported / Application-controlled / Legacy labeling in UI.

### Phase 8 — Advanced Icon Management

Plasma icons, symbolic icons, icon editor, drag-and-drop SVG, icon theme customization.

### Phase 9 — CLI

`prism profile`, `prism icon`, `prism tray`, `prism appearance`, `prism reset`.

### Phase 10 — Distribution

Arch PKGBUILD, AUR, Flatpak, AppImage. Arch/AUR first.

---

## 46. MVP

### MVP-0 — prove the risky part

The riskiest technical assumption is that live preview feels instant and flicker-free. Ship a thin release that tests exactly that before building breadth.

```
✓ KDE Plasma detection
✓ Plasma minor-version capability map
✓ Wayland/X11 detection
✓ Window opacity
✓ Panel opacity
✓ Profiles (create / apply / delete)
✓ Backup / restore
✓ Live preview with verified reload paths
```

If live preview feels laggy or flickery here, the visual-first premise (§2.5) needs rethinking before more surface area is added.

### MVP-1 — icons

```
✓ Dock/panel opacity
✓ Basic blur
✓ Application icon browser
✓ Custom SVG application icons
✓ Override precedence handling (theme name vs absolute path)
✓ Icon cache invalidation
```

### MVP-2 — tray

```
✓ Tray item discovery and classification
✓ Tray icon override for name-based items
✓ Multi-state name handling
✓ Clear labeling of application-controlled items
```

### Not in early releases

```
✗ Overriding pixmap-based tray icons (not technically possible without
  modifying the application — see §29)
✗ Full SVG editor
✗ GNOME support
✗ Online theme marketplace
✗ Full icon-theme authoring
```

---

## 47. Critical Technical Principle

**Prism should be a configuration abstraction layer, not another KDE theme.**

Instead of generating one giant theme, Prism should understand:

```
KDE configuration
+
KWin configuration
+
Plasma panels
+
Icon themes
+
.desktop files
+
StatusNotifierItem tray protocol
+
user overrides
```

and provide one interface over them.

A corollary that Prism must hold to: **an abstraction layer that lies about its coverage is worse than one that admits gaps.** Every capability Prism exposes is probed, and every gap is labeled with a reason.

---

## 48. Long-Term Vision

```
                         PRISM
                           │
        ┌──────────────────┼──────────────────┐
        │                  │                  │
   Appearance            Icons             Themes
        │                  │                  │
   Windows             Apps               Profiles
   Panels              Dock               Presets
   Dock                Tray               Sharing
   Effects             SVG
   Blur                Themes
        │                  │
        └──────────────────┼──────────────────┘
                           │
                    Desktop Adapters
                           │
             ┌─────────────┼─────────────┐
             │             │             │
            KDE          GNOME        Hyprland
```

The ultimate goal isn't simply *"Make KDE transparent."*

It's:

> Give Linux users a single, visual, reversible interface for controlling the appearance of their entire desktop.

That is the core idea behind Prism.
