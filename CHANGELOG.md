# Changelog

Notable changes per release. The version lives in `VERSION` and is bumped by `pnpm release`.

Entries are written when a release is cut: add lines under **Unreleased** as you work, and `pnpm release`
moves them under the new version heading (see `scripts/release.mjs`).

## Unreleased

- Custom KWin decoration plugin, window and dock controls, and an Apply flow for them.
- Desktops tab: switch KWin virtual desktops.
- Icon studio and icon wizard; the app icon is now a vector (`assets/prism-icon.svg`).
- Taskbar controls on the Appearance page.
- UI pass: top bar on every page (title, bug button, Apply, Restart desktop), typed percent inputs, a
  two-row menu-bar toggle, and drag-to-reorder tray icons.
- CI (GitHub Actions) and a release checklist (`docs/release-checklist.md`).
- Fix: a never-looping search in Disks' `physical_disk`, and two doc comments that broke `cargo test` doctests.

## 0.0.9 – 0.0.5 (2026-11-07)

- 0.0.9: Feature on/off bar on the title line, right of the page heading.
- 0.0.8: Sidebar lists every installed feature again, grouped; Apple Music-style chrome; the installer can
  restart the running app; Appearance becomes one page with two tabs; settings merged into six pages with a
  status bar showing the version.
- 0.0.5: Dock transparency is absolute (0% is truly solid); separate transparency for the dock; panel and
  dock corner radius capped at 35 px.
- Popover fixes: correct `PopoverRect` placement, no crash on fast open/close, single instance.
- Notification Island as a notch in the top panel; per-user installer; third-party modules.

## 0.0.1 (2026-11-07)

- First numbered release: release script with automatic versioning, an Arch PKGBUILD, and cross-file
  consistency tests.
- Module framework with Network, Disks, Media, Processes, Power, Volume, Shelf, AI Usage, Window rules,
  Keep Awake, Pomodoro, Quick toggles, Controls, Window layout and Quit on close; a tray icon with a popover.

## Before numbered releases (2026-08 – 2026-09)

- Appearance: window and panel transparency, graduated blur strength, panel corner radius and border.
- Icons: theme browsing and switching, application and dock icon overrides, tray icon discovery and
  monochrome sets, folder and file-type icons.
- System Sounds tab and KDE Global Theme export.
- Features that were tried and removed after live testing (panel opacity rules, window corner radius,
  decoration library switching) are recorded in `docs/kde.md` and `docs/reload-matrix.md`.
