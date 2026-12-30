# Profiles

Status: **not implemented** (Phase 6). Design constraints from spec §21–§22, §30.

## Shape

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

`tray_icons` is deliberately separate from `icons`: tray overrides are keyed
by SNI item `Id` + state name (see [`tray.md`](tray.md)), not by `.desktop`
entry, so they don't fit the same key shape as app/dock icon overrides.

## Storage

```
~/.config/prism/
├── config.json
├── profiles/*.json
├── backups/<timestamp>/
└── cache/{capability.json,tray-states.json}
```

## Import/export (spec §30)

A `.prism` package is a ZIP-like bundle: `profile.json`, `icons/`, `tray/`,
`screenshots/`, `metadata.json`.

**Imported profiles must be re-validated against the local capability map**
(`kde/capability_map.rs`) before being applied — a profile authored on a newer
Plasma minor version may reference properties this machine doesn't have.
Unsupported properties should be skipped with a clear report, not fail the
whole import.

## Suggested presets (spec §34)

| Preset | Windows | Panel | Dock | Blur |
|---|---|---|---|---|
| Glass | 85% | 75% | 60% | ON |
| Ultra Glass | 70% | 50% | 45% | ON |
| Minimal | 100% | 100% | 100% | OFF |
| OLED | dark backgrounds, minimal transparency, high contrast | | | |

Ship these as built-in, non-deletable profile templates once Phase 6 lands.
