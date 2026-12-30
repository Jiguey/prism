# System Tray Manager

Status: **discovery + classification implemented (2026-08-18), overrides and
live watching not started.** Design constraints from spec §19, updated with
what discovery on a live session actually found.

## Why classification exists

Every Plasma 6 tray item speaks StatusNotifierItem (SNI) over DBus, but
populates it differently:

- **Name-based** (`IconName` non-empty) — resolved through the normal icon
  theme chain. Fully overridable via the [icon override layer](icons.md).
  This is the only kind Prism can actually customize.
- **Pixmap-based** (`IconPixmap` only) — raw bitmap pushed over DBus, no name
  to intercept, no theme lookup. Not overridable without touching the
  application's process, which is out of scope per the safety model
  (spec §29). Must be shown as "Application-controlled", not hidden.
- **Legacy XEmbed** (X11 only) — bypasses SNI entirely, so it never appears
  in this discovery at all (see below) — not customizable, and currently
  not even detected as present.

Classify per item, don't promise universal replacement.

## What discovery on a live system actually found (2026-08-18)

Confirmed real, not hypothetical:

- **Some items report an icon name but no pixmap, others the reverse** —
  exactly as the spec models. Discord and Chrome here are pure
  `IconPixmap` (real 24×24 bitmap data, no `IconName` at all), matching
  spec §28's own Discord example precisely. corectrl, Steam, and a Plasma
  system tray applet (`plasmashell_microphone`) are pure `IconName`.
- **Every item observed declares the `IconPixmap` property even when
  unused** (present but an empty array) — so classification checks
  *whether the pixmap array has content*, not merely whether the property
  exists. The spec's own reference implementation checks
  `item.icon_pixmap().is_ok()` (property read succeeds at all), which
  would misclassify every item here as pixmap-based, since the read always
  succeeds. Implemented the content-based check instead.
- **`IconName` sometimes holds an absolute path, not a theme name** —
  against the SNI spec (which defines it as a theme name only), but
  observed live from two real apps (Proton VPN's GTK app, and another).
  This is the exact same theme-name-vs-absolute-path split spec §17.1
  documents for `.desktop` `Icon=` values, just unexpectedly showing up
  somewhere the SNI spec doesn't sanction it. Handled the same way: an
  `IconName` starting with `/` resolves by file existence, not
  `kiconfinder6` (which only understands theme names and would silently
  fail on a path).

## Classification logic (as actually implemented, `icons/tray.rs`)

```rust
pub enum TrayIconKind {
    NameBased { icon_name: String },
    PixmapBased,
    /// NOT the same as spec §19.2's "legacy XEmbed" — see below.
    Unknown,
}
```

Differs from the spec's sketch in two ways, both explained above: the
pixmap check is content-based, and there's no `LegacyXEmbed` variant —
`Unknown` covers "registered via SNI but reports neither name nor pixmap
data" (not observed in practice on this system), which is a different,
much rarer thing than genuine legacy XEmbed. **True XEmbed tray icons never
call `RegisterStatusNotifierItem` at all** (they use an entirely separate,
older X11 tray protocol), so they can't appear in this discovery loop no
matter what — that's an honest, currently-undetected gap, not something
worth a misleading enum value for. Detecting them would need a completely
separate query against the X11 `_NET_SYSTEM_TRAY_S0` selection mechanism,
not attempted.

**No DBus crate needed**, contrary to what this doc originally assumed:
`busctl` (systemd, present on effectively every modern Linux) with
`--json=short` output works reliably, including against real items whose
`Introspectable.Introspect()` returns empty (Discord and Chrome both do —
`qdbus6` requires working introspection to know how to call
`Properties.Get`/`GetAll`, so it fails against exactly these two real
items; `busctl call` with an explicit type signature doesn't need
introspection at all).

## Not implemented yet

- **Live/signal-driven watching** (spec §19, §35 — react to
  `StatusNotifierItemRegistered`/`Unregistered` rather than a one-shot
  poll). The current implementation is a snapshot read on page load, same
  pattern as apps/panels/dock. A persistent DBus connection is needed for
  this — either keep shelling out to `busctl monitor` and parse its
  streaming output, or finally add `zbus` for a native connection. Not
  decided yet.
- **Multi-state names** (spec §19.3) — observing every `IconName` a given
  item cycles through over its lifetime (e.g. a network applet's
  connected/disconnected/acquiring states), not just the current snapshot.
  Needs the live-watching mechanism above as a prerequisite — a one-shot
  poll only ever sees one state.
- **Overrides** — the actual `Replace`/`Reset` UI and the write side
  (placing an SVG in `~/.local/share/icons/Prism/tray/`, per
  [icons.md](icons.md)'s override-precedence design). Discovery/
  classification was the prerequisite; this is the next real step.

## Multi-state names (spec §19.3) — design, not yet built

Tray apps commonly cycle `IconName` with state (e.g. a network applet:
`network-wireless-connected` → `-disconnected` → `-acquiring` → ...). An
override on only the currently-visible name will look like it "randomly
stops working" once the app cycles to an unhandled state.

Requirements:

1. Observe and record **every distinct `IconName`** seen for a tray item,
   keyed by its stable `Id` — not just the current one.
2. Also capture `AttentionIconName` and `OverlayIconName` (separate
   properties, separate name sets).
3. Persist observed names to `~/.config/prism/cache/tray-states.json` so the
   list survives restarts and grows over time.
4. Offer an "Apply one SVG to all states" shortcut — most users replacing a
   tray icon want one static replacement, not N state variants.

**Caveat to surface in the UI:** state discovery only accumulates while
Prism is running (spec §36). Users who want full state coverage benefit from
enabling autostart — say so, don't assume it silently.
