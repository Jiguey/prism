# Compatibility

## Primary target

```
OS:               Linux (Arch Linux primary)
Desktop:          KDE Plasma 6
Display servers:  Wayland, X11
```

Plasma 5 support is explicitly deferred (spec §3) — nothing in the current
codebase special-cases it, and `detection::detect_plasma_version` doesn't
distinguish a Plasma 5 session from "no version detected."

## What's detected today

See [`kde.md`](kde.md) for the detection mechanics. Current `get_capabilities`
output shape:

```json
{
  "plasma": true,
  "plasma_version": "6.2.4",
  "kwin": true,
  "wayland": true,
  "desktop_environment": "KDE",
  "properties": {
    "WindowOpacity": true,
    "WindowBlur": true,
    "PanelOpacity": true,
    "PanelBlur": true,
    "DockOpacity": true
  }
}
```

Cached to `~/.config/prism/cache/capability.json`, keyed by Plasma version
per spec §27.1 (re-probe when the version changes — not yet implemented; every
call currently re-probes unconditionally, which is correct but wasteful).

## Non-KDE sessions

If `XDG_CURRENT_DESKTOP` doesn't contain "kde", every KDE-specific probe is
skipped and `get_capabilities` returns `plasma: false` with an empty
`properties` map. The Overview screen renders "Not detected" rather than
erroring — this is the expected/only-supported behavior until a
`GnomeAdapter`/`HyprlandAdapter` etc. exists behind the `AppearanceProvider`
trait (spec §38, §48 long-term vision). No such adapter exists yet.

## Sandboxed environments (Flatpak, etc.)

Not yet tested. `kbuildsycoca6`/`kreadconfig6`/`kwriteconfig6`/`qdbus6` are
all shelled out via `std::process::Command` with no sandbox-awareness — if
any binary is unavailable, the relevant `Option`/`bool` just comes back
`None`/`false` rather than panicking, but there's no explicit "you're
sandboxed, here's what that limits" messaging yet (spec §17.3 calls for this
specifically around `kbuildsycoca6`).
