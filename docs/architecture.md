# Architecture

Full rationale lives in [`spec.md`](spec.md); this doc tracks what's actually
implemented and how it maps to the spec, so it drifts with the code instead of
staying frozen at v1.1.

## High-level shape

```
                    ┌─────────────────────┐
                    │       Prism UI      │
                    │      Svelte/TS      │
                    └──────────┬──────────┘
                               │ Tauri IPC
                    ┌──────────▼──────────┐
                    │    Prism Core       │
                    │       Rust          │
                    └──────────┬──────────┘
             ┌─────────────────┼──────────────────┐
             ▼                 ▼                  ▼
       Appearance          Icon Engine       Profile Engine
       (kde/)              (icons/)          (profiles/)
```

Prism is a **configuration abstraction layer, not a KDE theme generator**
(spec §47). It understands KDE config, KWin config, Plasma panels, icon
themes, `.desktop` files, and the StatusNotifierItem tray protocol, and
exposes one interface over all of them — probing what's actually supported
rather than assuming, and labeling gaps instead of hiding them.

## Backend module map

| Module | Status | Responsibility |
|---|---|---|
| `detection/` | Implemented | Desktop environment, session type (Wayland/X11), Plasma version, KWin presence, native-decoration workaround |
| `kde/capability_map.rs` | Implemented, hand-verified | Versioned capability resolution (spec §27.1) — version gate + `kreadconfig6` probe |
| `kde/config.rs` | Implemented | Thin `kreadconfig6`/`kwriteconfig6`/delete wrappers |
| `kde/reload.rs` | Implemented | `qdbus6`-based KWin reconfigure/reloadConfig triggers |
| `kde/window_opacity.rs` | Implemented, **confirmed working** | Global window opacity via a `kwinrulesrc` window rule |
| `kde/panels.rs` | Implemented, verified against live config | Hand-rolled KConfig reader for panel/applet discovery (spec §10, §11) and dock launcher parsing (§18) |
| `icons/discovery.rs` | Implemented, verified against live config | Application Icon Manager (spec §14) — `.desktop` scan + batched `kiconfinder6` icon resolution |
| `icons/tray.rs` | Implemented, verified against live config | System Tray discovery + classification (spec §19) via `busctl` — see `tray.md` for two real-world corrections to the spec's own classification model |
| `icons/overrides.rs` | Implemented, **round-trip tested live** | Icon override layer (§17.1 both rules, §17.3 cache invalidation) — see `icons.md` for the verification test |
| `icons/themes.rs` | Implemented (2026-08-21) | Icon theme browsing/switching (spec §16) — lists installed themes, rewrites Prism's own `index.theme` `Inherits=` line rather than deactivating Prism, so per-icon overrides keep applying regardless of base theme. See `icons.md` for the confirmed-working-vs-confirmed-gap breakdown (resolution/Prism's own UI update immediately; already-running external apps' taskbar/launcher icons don't, without a logout) |
| `commands/` | Implemented | `get_capabilities`, blur/window-opacity get/set/reset, `list_application_icons`, `list_panels`, `list_dock_apps`, `list_tray_items`, `override_application_icon`, `reset_application_icon`, `list_icon_themes`, `set_icon_theme`, `reset_icon_theme` |
| `backups/` | Implemented | Timestamped snapshot-before-write/file + restore (spec §23); restore isn't wired to a UI action yet, `snapshot_file` is used by icon overrides |
| `icons/cache.rs` | Folded into `overrides.rs`/`kde/reload.rs` rather than a separate module (Phase 5) | Cache invalidation (§17.3) is small enough it didn't need its own file — see `reload::rebuild_desktop_cache()` and `reload::broadcast_icon_changed()` (the latter added 2026-08-20 — see `icons.md`, fixes already-running apps like the KDE taskbar showing a stale icon after Reset) |
| `profiles/` | Not started (Phase 6) | Create/apply/restore, storage under `~/.config/prism/profiles/` |

## Frontend module map

| Path | Status |
|---|---|
| `/` | Redirects to `/general` (the Overview page was removed) |
| `/appearance/windows` | Implemented — working opacity sliders, blur redirect, corner-radius gap (tried via a generated Aurorae theme, confirmed not working even with a real known-good theme, removed — see `kde.md`) |
| `/appearance/taskbar` | Implemented — real "Detected panels" list (location/screen/applets, live from `list_panels`), blur redirect, opacity + corner-radius gaps. UI-labeled "Taskbar", not "Panel" — see naming note below |
| `/appearance/dock` | Implemented — blur redirect, opacity + corner-radius gaps |
| `/appearance/effects` | Implemented — blur toggle (fully confirmed). Cube/Glide/Magic Lamp/Wobbly Windows toggles were tried, live-tested by the user, confirmed NOT to work (legacy KWin effects that don't preempt Plasma 6's hardcoded internal open/close/minimize animations), and removed in favor of `Unavailable` gap entries — see `kde.md` |
| `/icons/apps` | Implemented — real application list, resolved icon previews, search, **working Replace/Reset** (native file picker via `@tauri-apps/plugin-dialog`) |
| `/icons/dock` | Implemented — real pinned-launcher list for the Icons-Only Task Manager, if any; **working Replace/Reset** via the same `override_application_icon`/`reset_application_icon` commands as `/icons/apps` (a dock icon is the same underlying app icon, spec §11), disabled for launchers with no matched `.desktop` entry |
| `/icons/tray` | Implemented — real tray item list, name-based/application-controlled classification, resolved icon previews; read-only |
| `/themes` | Implemented (2026-08-21) — lists installed icon themes, Activate/Reset-to-original, flags which is `is_original`/`is_active` (renamed from `is_current` after a live user reported it as confusing — "current" read as "currently active", not "the original baseline"); also force-reloads `applicationIcons`/`dockApps`/`trayItems` stores on switch so an already-visited Icons page doesn't keep showing pre-switch resolved paths |
| `/profiles`, `/settings` | Stub pages only |
| `src/lib/stores/capabilities.svelte.ts` | Implemented — wraps `get_capabilities` |
| `src/lib/stores/opacityRule.svelte.ts` | Implemented — debounced-slider store factory; currently only window opacity uses it (panel opacity was tried and removed, see `kde.md`) |
| `src/lib/stores/applicationIcons.svelte.ts` | Implemented — wraps discovery **and** `replace`/`reset` (opens the native file dialog, calls the override commands, reloads the list) |
| `src/lib/stores/panels.svelte.ts`, `trayItems.svelte.ts` | Implemented — wrap the read-only discovery commands |
| `src/lib/utilities/iconSrc.ts` | Implemented — `convertFileSrc` wrapper for displaying resolved icon paths in the webview |
| `src/lib/components/Sidebar.svelte` | Implemented — nav shell from spec §7, real sub-routes under Appearance and Icons |
| `src/lib/components/Unavailable.svelte` | Implemented — the "⛔ + reason" pattern from spec §12/§28 |
| `src/lib/components/AppIconTile.svelte` | Implemented — shared icon+name tile, used by all three Icons pages; optional `onReplace`/`onReset`/`overridden` props make the Replace/Reset affordance opt-in per usage (`/icons/apps` and `/icons/dock` pass them, conditionally on `/icons/dock` where there's no matched `.desktop` entry; `/icons/tray` doesn't yet) |

**Naming note:** the spec and KDE itself call this a "Panel"; the UI labels
it "Taskbar" (more broadly recognized term, e.g. from Windows) per user
request. Internal identifiers (`AppearanceProperty::PanelBlur`,
`kde::panel_opacity`, the `PanelCornerRadius` gap key, the route folder
name is `taskbar/`) still say "panel" — only user-facing text says
"Taskbar". Keep it that way: don't rename the internal KDE-facing
identifiers to match, since "panel" is the correct technical term there.

## Development phases

Tracking the spec's §45 phases:

- [~] **Phase 0 — Reload spike.** One row confirmed end-to-end on a live
      Plasma 6.7.4 session (KWin effect toggle / blur). Window opacity's
      reload path is confirmed working too. Everything else in
      `reload-matrix.md` is still a hypothesis.
- [x] **Phase 1 — Foundation.** Tauri + Svelte + Rust scaffold, KDE/session
      detection, versioned capability map (hand-verified, not just probed),
      basic UI shell, native-decoration fix.
- [~] **Phase 2 — Window appearance.** Active/inactive opacity: done,
      confirmed working. Blur: done, confirmed working. Window-animation
      effect toggles (cube, glide, magiclamp, wobblywindows) tried
      (2026-08-20) via the same `kwinrc [Plugins] <id>Enabled` +
      `KWin.reconfigure` mechanism as blur, live-tested by the user,
      **confirmed NOT to work** (legacy KWin effects that no longer
      preempt Plasma 6's hardcoded internal animations) and removed —
      now `known_gaps()` entries instead, see `kde.md`. Backup/restore:
      backup infrastructure done (`backups::latest_snapshot`), not wired
      to a UI action yet.
      Shadows/borders: not started. Corner radius: no
      native KWin mechanism exists; tried generating a parameterized
      Aurorae decoration theme instead, but activation didn't visibly work
      even for a real known-good theme — removed rather than shipped
      non-functional (see `kde.md` for the full investigation and what a
      future attempt should try instead).
- [~] **Phase 3 — Plasma panels.** Discovery done (`kde/panels.rs` finds
      every panel containment, its location/screen/applets, shown at
      `/appearance/taskbar`) and confirmed correct against a real
      two-panel setup. Blur done, shared with Windows/Dock. Opacity tried
      via the window-opacity mechanism and confirmed NOT to work for panel
      surfaces (see `kde.md`) — back to a documented gap, needs a
      different mechanism. Per-panel *targeting* for settings (as opposed
      to discovery, which is done), background/shadow: not started.
- [~] **Phase 4 — Dock.** Shares Phase 3's panel mechanisms for
      appearance (see naming note above). Icons-Only Task Manager
      discovery is done (`kde/panels.rs` finds it and reads its pinned
      launchers) and shown at `/icons/dock`, including working Replace/Reset
      (see Phase 5). Icon size, spacing controls: not started.
- [~] **Phase 5 — Icon engine.** `.desktop` discovery done (spec §14,
      `icons/discovery.rs`), shown at `/icons/apps` — real app list,
      resolved icon previews, search. Override precedence (§17.1, both
      rules) and cache invalidation (§17.3) done and round-trip tested
      live (`icons/overrides.rs`), wired to Replace/Reset on `/icons/apps`
      via a native file picker, and now also on `/icons/dock` (same
      commands, keyed by the dock launcher's matched `.desktop` id —
      `DockApp` carries `icon_ref`/`overridden` for this). Icon theme
      *browsing* (spec §16) done (2026-08-21, `icons/themes.rs`, `/themes`)
      — see its own doc block below and `icons.md`. Not done: the SVG
      editor (§20), extending Replace/Reset to `/icons/tray` (same backend
      mechanism, just not wired to that page's UI yet).
- [ ] Phase 6 — Profiles
- [~] **Phase 7 — System tray.** StatusNotifierWatcher discovery and
      per-item classification (name-based/application-controlled) done,
      shown at `/icons/tray` — see `tray.md` for two real corrections to
      the spec's own classification model found via live testing (the
      pixmap check needed to be content-based, and `IconName` sometimes
      holds an absolute path in practice). Not done: signal-driven live
      watching (§19, §35 — this is a one-shot snapshot like everything
      else so far), multi-state name observation (§19.3), overrides.
- [ ] Phase 8 — Advanced icon management
- [ ] Phase 9 — CLI
- [ ] Phase 10 — Distribution

## Safety model

From spec §29 — Prism must avoid, without explicit opt-in to a future
advanced mode:

- `sudo` / any root privilege
- system-wide modification (writing under `/usr/share`)
- destructive changes without a backup
- patching, wrapping, or injecting into other running applications (this is
  why pixmap-based tray icons are declared unsupported rather than forced —
  see `tray.md`)

Every write path must go through backup → apply → (verified) reload, and every
unsupported capability must say *why*, not just "no".
