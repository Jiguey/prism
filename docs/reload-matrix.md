# Reload Matrix

**Status: PARTIALLY VERIFIED.** Most of this table is still transcribed from
spec §24.2 and untested. Two rows are confirmed end-to-end against a live
Plasma 6.7.4 session, both shipped in the app. Treat every other row as a
hypothesis until it's been confirmed on real hardware and updated below.

## The table

| Change | Reload mechanism | User-visible cost | Verified on |
|---|---|---|---|
| KWin effect toggle | `org.kde.KWin.reconfigure` (DBus) | None | **Plasma 6.7.4, 2026-08-18** — blur toggle works end-to-end (config write → reconfigure → visible effect) |
| KWin blur/translucency params | `org.kde.KWin.reconfigure` | None | _not yet tested_ |
| Window opacity rules | `org.kde.KWin.reconfigure` | None | **Plasma 6.7.4, 2026-08-18** — confirmed working live via the app's own sliders, `/appearance/windows` |
| Panel opacity rules | `org.kde.KWin.reconfigure` | — | **Plasma 6.7.4, 2026-08-18** — tried, confirmed NOT working; window rules don't apply to panel shell surfaces. Feature removed, see docs/kde.md |
| Window decoration *library* change (not just theme-within-library) | `org.kde.KWin.reconfigure` (tried) | — | **Plasma 6.7.4, 2026-08-18** — tried, confirmed NOT working, even switching to a real installed theme. Likely needs a full KWin restart (`kwin_wayland --replace`) to actually reload the decoration plugin — not attempted, this is disruptive apply-only territory per rule 1 below if pursued. Feature removed, see docs/kde.md |
| Panel structural change | `plasmashell --replace` | **Visible flicker** | _not yet tested_ |
| Icon theme change | icon cache invalidation + theme signal | Brief redraw | _not yet tested_ |
| `.desktop` icon change | `kbuildsycoca6` + theme signal | Brief redraw | _not yet tested_ |
| Tray icon override | icon cache invalidation | Brief redraw | _not yet tested_ |

## Design rules that follow from this (non-negotiable, not pending verification)

1. **Never call `plasmashell --replace` during live preview.** Anything
   requiring it is Apply-only, with an explicit UI warning: *"This change
   requires restarting the desktop shell and will briefly flicker."*
2. Group live-previewable settings (reachable via `KWin.reconfigure`/
   `reloadConfig` and theme signals) separately from apply-only settings in
   the UI — the user should be able to tell which bucket a control is in
   before they touch it.
3. Prism must **verify** a reload actually took effect where possible
   (re-read the config key / observe the expected signal), rather than
   assuming success from the DBus call's exit status alone, and surface a
   warning if the config was written but the visual state didn't change.

## Current implementation

`kde/reload.rs` implements `ReloadTarget::{KWinReconfigure, KWinReloadConfig}`
via `qdbus6`, plus `rebuild_desktop_cache()` (`kbuildsycoca6`) — added for
the corner-radius attempt, kept since it's the same mechanism icon overrides
will need per spec §17.3, even though the feature that first needed it was
removed. Confirmed `kbuildsycoca6` alone does not make KWin pick up a new
decoration library — see the corner-radius row above. Not yet implemented:
the Plasma theme-change signal path, or the verification step in rule 3
above — those land with Phase 2/5.

## M0 — modular architecture probes (2026-11-06)

Experiments backing `modular-architecture.md`. Environment: Plasma Wayland,
Konsole 26.08.1, WezTerm 20260716, `tray-icon` crate 0.24.2 (Tauri 2).

| Probe | Result | Status |
|---|---|---|
| `org.kde.kglobalaccel` on session bus | Present (owned by kwin_wayland); `/kglobalaccel` exposes `action`, `allActionsForComponent`, `defaultShortcut`, etc. | **Confirmed available**; registering a shortcut from Prism not yet tried |
| `org.kde.StatusNotifierWatcher` | Present (kded6). A plain Gio process can claim an `org.kde.StatusNotifierItem-<pid>-1` name and `RegisterStatusNotifierItem` succeeds; item appears in `RegisteredStatusNotifierItems` | **Confirmed**: own-SNI registration works. Click delivery (`Activate(x,y)`) still **needs the user-run test** `tools/m0/sni_activate.py` |
| `org.kde.krunner` `/App` | Methods are only `display`, `displaySingleRunner`, `displayWithClipboardContents`, `query(s)`, `querySingleRunner(s,s)`, `toggleDisplay` — **UI control only, no way to get results back** | **Spec assumption disproved.** Native runners are in-process libs; only third-party D-Bus runners expose `org.kde.krunner1.Match`. See launcher options in `modular-architecture.md` §6.1 |
| `org.kde.klipper` | Present (plasmashell) | Confirmed available; methods not yet probed |
| Konsole copy-if-selection | Binary strings show only "Clear selection after copying" and "End Of Text/Interrupt" (the Ctrl+C action); **no smart-copy / copy-or-interrupt option found** | **Likely unavailable** natively in Konsole (not proven: would need a live key test) |
| WezTerm actions | Binary contains `CopyTo`, `CompleteSelection`, `ClearSelection`, `SendKey`, `action_callback`-style machinery | Smart copy still **Likely**; needs a live config test |
| Tauri tray click events on Linux | `tray-icon` source isn't in the local cargo registry, so not checked | **Still unverified**; design already routes around it with own SNI |

Not yet run: SNI `Activate(x,y)` click test (needs user), KWin placement of a
window at the click point, WezTerm/Konsole live copy tests, launcher latency.
