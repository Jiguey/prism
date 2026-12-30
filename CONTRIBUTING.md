# Contributing to Prism

## Before you start

Prism follows the phased plan in `docs/architecture.md#development-phases`.
If you're picking up work, check which phase is active — features from later
phases (icon overrides, tray classification, profiles) intentionally aren't
wired up yet, and PRs should stay within the current phase's scope rather than
jumping ahead.

## Safety model

Read `docs/architecture.md#safety-model` before touching anything that writes
to disk or calls out to KDE. In short:

- No `sudo`, no system-wide modification, no writes under `/usr/share`.
- Every modification must be backed up first and be reversible.
- Prefer official KDE interfaces (`kreadconfig6`/`kwriteconfig6`/`qdbus6`) over
  direct config-file editing.
- Never call `plasmashell --replace` from a live-preview path — only from an
  explicit, user-warned Apply action.

## Development

```bash
pnpm install
pnpm tauri dev
```

Before opening a PR:

```bash
pnpm run check                       # svelte-check
(cd src-tauri && cargo check)        # Rust
(cd src-tauri && cargo fmt --check)  # Rust formatting
```

## Testing against real KDE behavior

Several parts of this project (the capability map, the reload matrix) encode
claims about how Plasma behaves that were derived from the spec, not verified
against a live session yet. If you're testing on real KDE Plasma, note the
exact Plasma minor version and correct `docs/reload-matrix.md` or
`capability_map.rs`'s rule set rather than assuming the seeded values are
right — they're a starting point, not ground truth.

## Commit style

Small, scoped commits. Explain *why* in the message when it isn't obvious from
the diff.
