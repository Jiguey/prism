# Release checklist

A release passes when CI is green for its exact commit **and** this list has been run on a real Plasma
session. A headless or `cargo test` run does not stand in for the live checks: Prism's risk is that KDE
internals change under it, and only a session shows that.

Record **pass**, **fail** or **blocked** for each item, with the Plasma version tested. An unchecked or
blocked item does not pass. When a result changes what `docs/reload-matrix.md` says, update the matrix too.

```
Candidate:   0.0.__  (commit ______)
Plasma:      ____  (kinfocenter --version / plasmashell --version)     Session: Wayland / X11
Tested by / date:
```

## Automated (must be green first)

- [ ] CI is green for the commit (`svelte-check`, build, `cargo clippy`, `cargo test`).
- [ ] `pnpm release` builds and writes `releases/prism-<version>`.
- [ ] `CHANGELOG.md` has the entries for this version under its own heading.

## Install

- [ ] `scripts/install-local.sh --restart` installs it and the app starts with the right theme and decorations
      (the script must import the Plasma session environment; never start Prism from a bare shell).
- [ ] `makepkg -si` in `packaging/arch` builds a package whose version equals `VERSION`.
- [ ] The General page shows the new version.
- [ ] Check `pgrep -x plasmashell` before restarting; if it stopped, `systemctl --user start plasma-plasmashell.service`.

## Appearance (live preview)

- [ ] Blur toggle and strength change live.
- [ ] Window transparency slider changes a real window live.
- [ ] Dock and taskbar transparency, corner radius and border apply; 0% is truly solid.
- [ ] Menu background colour and border apply.

## Apply-only changes (these may flicker)

- [ ] Decoration plugin: pick a style, Apply, windows redecorate; Reset restores the previous one.
- [ ] Icon theme change, an application icon Replace and Reset, a tray icon override.
- [ ] Anything needing `plasmashell --replace` shows its flicker warning first.

## Persistence

- [ ] Quit and reopen: every setting above is still what you chose.
- [ ] Log out and back in with "launch at login": the tray icon and popover come back.
- [ ] Applying a profile and then restoring from Backups returns the earlier state.

## Modules and tray

- [ ] The tray popover opens at the right place, shows the tabs in the Tray page's order, and closes cleanly
      when opened and closed quickly.
- [ ] Desktops tab lists and switches virtual desktops.
- [ ] A module with a permission shows its prompt; denying it disables the module without a crash.

## Plasma version notes

List anything that behaved differently from the last tested version, and the matching row of
`docs/reload-matrix.md` to update.

| Plasma | Date | Result | Notes |
|---|---|---|---|
| 6.7.4 | 2026-08-18 | baseline | blur, window opacity confirmed; see reload matrix |
