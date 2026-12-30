# Prism

Prism is a native-feeling Linux desktop customization and appearance-management
application, focused initially on KDE Plasma 6.

It provides a unified graphical interface for controlling desktop visual
appearance — window/panel/dock transparency, blur, shadows, application/dock/tray
icon overrides, and appearance profiles — instead of scattering that control
across KDE System Settings, Plasma widgets, KWin configuration, icon themes,
`.desktop` files, and manual config edits.

See [`docs/architecture.md`](docs/architecture.md) for the working design and
[`docs/spec.md`](docs/spec.md) (the original spec this project was scaffolded
from) for the complete rationale behind every decision below.

## Status

Early foundation (Phase 1 of the plan in `docs/architecture.md#development-phases`).
Prism launches, detects the desktop environment / Plasma version / session type,
and resolves a first-pass versioned capability map. No appearance or icon
mutation is wired up yet — that's Phase 2+.

## Stack

- **Shell:** [Tauri 2](https://tauri.app/) (Rust backend, native webview)
- **Frontend:** Svelte 5 + SvelteKit (static adapter, SPA mode) + TypeScript
- **Backend:** Rust, shelling out to official KDE CLIs (`kreadconfig6`,
  `kwriteconfig6`, `qdbus6`) rather than parsing config files directly

## Requirements

- Rust + Cargo
- Node.js + [pnpm](https://pnpm.io/)
- A KDE Plasma 6 session (Wayland or X11) to exercise anything beyond the
  Overview screen's "not detected" state
- Tauri's Linux system dependencies (webkit2gtk, etc.) — see the
  [Tauri Linux prerequisites](https://tauri.app/start/prerequisites/)

## Development

```bash
pnpm install
pnpm tauri dev
```

`pnpm run check` runs `svelte-check`; `cargo check` (from `src-tauri/`) type-checks
the Rust backend.

## Project layout

```
prism/
├── docs/            architecture, KDE integration, icons, tray, profiles, reload matrix
├── src/             Svelte frontend (routes mirror the sidebar: appearance, icons, profiles, settings)
├── src-tauri/        Rust backend (detection, kde/, icons/, profiles/, backups/, commands/)
└── assets/icons/     bundled app icons/assets
```

## License

MIT — see [LICENSE](LICENSE).

The bundled icon sets under `assets/icons/` are not covered by the MIT license.
They keep their own licenses; see the `COPYING` file in `WhiteSur-source/`,
`YAMIS-source/` and `nxe5-icons-source/`.
