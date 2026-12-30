# Modular Architecture — Prism Modules, Daemon, Launcher, Keybinding Layer

Status: **draft proposal** (2026-11-06). Extends `spec.md`; where the two
conflict, `spec.md` §2 (design philosophy) and §29 (safety model) win.
Nothing here is implemented yet.

Inspiration: [vorssaint-utils](https://github.com/vorssaint/vorssaint-utils)
(macOS) — a menu-bar toolkit where each utility is an installable feature, only
the permissions you choose are requested, and uninstalled features stop loading.
This document adapts that shape to KDE Plasma 6 and Linux, and adds two modules
specific to our needs: a **Spotlight-style launcher** and a **Keybinding
Layer** (terminal-aware copy/paste).

> **Verification discipline.** Prism has been burned by features that looked
> right on paper and did nothing live (panel opacity rules, Aurorae decoration
> swap, legacy KWin effects — see `kde.md`). Every mechanism below carries a
> status: **Known** (used before, behaves as described), **Likely** (documented
> upstream, not yet tried here), or **Unverified** (needs a Phase 0-style
> experiment recorded in `reload-matrix.md` before any UI is built on it).
> No module ships a UI before its mechanism leaves *Unverified*.

---

## 1. Goals and non-goals

**Goals**
1. Turn Prism from a single appearance tuner into a host for small, independent
   utility modules, without disturbing the existing appearance code.
2. Each module is installable/uninstallable; a disabled module loads nothing,
   runs nothing, and requests no permissions.
3. Always-on behaviour (clipboard watching, alerts, launcher hotkey, key
   remapping) lives in a small background daemon, not the GUI process.
4. Every system change is reversible and goes through the existing backup /
   atomic-write / capability machinery (spec §23, §29, §41).
5. Honest about Wayland: unsupported things are labelled, not faked
   (spec §28).

**Non-goals**
- Re-implementing things Plasma already does well (Klipper history, KRunner
  engine, Spectacle capture, System Monitor, per-app volume, DDC brightness).
  Where a module overlaps, it **wraps or fronts** the native tool.
- macOS-only concepts (Dynamic Island, Spaces ordering, XDR brightness, DMG).
- Non-KDE desktops. The module API stays DE-neutral where cheap, but Plasma 6
  is the only supported target (spec §3).

---

## 2. Process model

```
┌────────────────────┐   D-Bus (org.prism.Daemon1)   ┌──────────────────────┐
│  Prism UI (Tauri)  │ ◄───────────────────────────► │  prismd (user svc)   │
│  Svelte, on demand │                               │  Rust, always on     │
└────────────────────┘                               └──────┬───────────────┘
        │ in-process (as today)                             │ loads enabled
        ▼                                                   ▼ modules only
  appearance/icons/sounds                      ┌───────────────────────────┐
  (existing Tauri commands)                    │ module host               │
                                               │  clipboard · alerts ·     │
┌────────────────────┐  D-Bus / KGlobalAccel   │  launcher · keybind · ... │
│ Launcher window    │ ◄────────────────────── └───────────────────────────┘
│ (separate, instant)│
└────────────────────┘
```

| Process | Lifetime | Owns |
|---|---|---|
| **Prism UI** | Opened by the user | Settings, previews, module hub, permissions page. Existing appearance/icons/sounds commands stay in-process — **not migrated** in v1 |
| **prismd** | systemd `--user` service, started only if ≥1 module needs it | Module host, global shortcuts, watchers, alert engine, tray icon |
| **Launcher window** | Spawned/kept hidden by prismd | Spotlight-style UI (§6) |

`prismd` is a second binary in the same Cargo workspace (shared crate
`prism-core` for config, backups, capability map, KConfig wrappers). It exposes
`org.prism.Daemon1` on the session bus for the UI and the CLI (spec §37).
**Status: Likely** (zbus + systemd user units are standard).

If the daemon is not running, the UI still works for everything that exists
today; module pages show "daemon not running" with a start button.

---

## 3. Module system

### 3.1 Module manifest

Every module has a manifest (compiled in for v1; external plugins are a
non-goal until the API settles):

```rust
pub struct ModuleManifest {
    pub id: &'static str,              // "clipboard-tools"
    pub name: &'static str,
    pub category: Category,            // Sound | System | Windows | Input | Clipboard | Capture | Maintenance | Launcher
    pub needs_daemon: bool,
    pub requires: &'static [Requirement], // capabilities, binaries, services
    pub permissions: &'static [Permission],
    pub touches: &'static [Touch],     // every file / D-Bus name / script it modifies
}
```

- `requires` feeds the capability map (spec §27.1). A module whose
  requirements fail is shown as **Unavailable — <reason>**, never hidden and
  never half-working. Examples: `Binary("tesseract")`, `DBus("org.kde.klipper")`,
  `Plasma(>=6.0)`, `Session(Wayland)`.
- `touches` is the honest list of side effects. It drives both the permissions
  page (§3.3) and clean uninstall (§3.4).

### 3.2 Lifecycle

```
Available ──install──► Installed ──enable──► Running
    ▲                      │  ▲                  │
    └────── uninstall ─────┘  └──── disable ─────┘
```

- **Install** = record in `~/.config/prism/modules.toml`, create the module's
  state dir, apply any one-time system setup (each step snapshotted by
  `backups/`).
- **Enable** = daemon loads it; shortcuts registered, watchers started.
- **Disable** = daemon unloads it; everything it registered is removed;
  settings kept.
- **Uninstall** = disable + reverse every recorded `touches` entry + (optional)
  delete settings. Reinstall restores settings, matching the Vorssaint
  behaviour.

All system mutations go through a per-module **change journal**
(`~/.local/state/prism/modules/<id>/journal.jsonl`): *what was changed, previous
value, backup path*. Uninstall replays it in reverse. A module may not write
outside what its manifest declares; the journal API is the only write path.

### 3.3 Permissions page

Linux has no TCC-style prompts, so Prism supplies the explanation itself.
Permission kinds:

| Permission | Meaning | Typical modules |
|---|---|---|
| `SessionDBus(name)` | Talks to a named service (Klipper, KRunner, PowerDevil, logind) | clipboard, launcher, keep-awake |
| `GlobalShortcut` | Registers via KGlobalAccel | launcher, quick panel |
| `KWinScript` | Installs/loads a KWin script | window rules, quit protection |
| `InputDevice` | Reads/grabs `/dev/input/*` (needs `input` group or helper) | keybind layer (tier 2) |
| `Privileged(helper)` | Needs polkit helper | fan control, Bluetooth-on-sleep hook |
| `FilesRead(path)` / `FilesWrite(path)` | Outside Prism's own dirs | cleaner, uninstaller, AI tracker (`~/.claude`) |
| `Network(purpose)` | Any outbound traffic | speed test, update check |

The page lists, per permission: what it does, which **installed** modules use
it, and flags **granted-but-unused** permissions with a one-click revoke
(mirrors Vorssaint). Default posture: local-first, no telemetry, network only
for purposes the user can see.

### 3.4 Settings and storage

```
~/.config/prism/
  modules.toml                 # installed/enabled + per-module settings
  modules/<id>.toml
  profiles/                    # existing (spec §22) — profiles may now include module settings
~/.local/state/prism/modules/<id>/journal.jsonl
~/.local/share/prism/modules/<id>/   # module data (snippets db, scratchpad notes, history)
```

Module settings participate in Profiles and export/import (spec §21, §30)
**opt-in per module**; secrets and history (clipboard, scratchpad) are never
exported by default.

### 3.5 Frontend

- New top-level nav item **Modules** (hub: install/uninstall, status badges,
  presets such as *Minimal*, *Power user*, *Developer*).
- Each installed module contributes one route group under `/modules/<id>/…`
  and optionally a card on Overview. Uninstalled modules contribute nothing —
  routes are registered from the daemon's installed list at startup.
- Existing `/appearance`, `/icons`, `/sounds`, `/themes`, `/settings` (windows,
  taskbar, dock, effects, application/dock/tray/file/folder icons, decorations,
  system sounds, theme presets, export/import) are **kept exactly as they are**
  and treated as always-installed "core". Modules are additive: nothing is
  moved or removed. The tray popover's ⚙ button opens this same window, and
  the Modules hub sits alongside the core sections in the nav.

---

## 4. Daemon internals

- **Event loop:** tokio; one task per enabled module; modules communicate with
  the daemon via a small trait (`start`, `stop`, `handle_dbus`, `on_shortcut`).
- **Global shortcuts:** KGlobalAccel over D-Bus (**Likely** — standard on
  Plasma; registered actions show up in System Settings → Shortcuts, which is
  also the right place for users to rebind, so Prism does not build a second
  rebinding UI for these). Raw key grabbing is **not** used for this.
- **Tray:** one StatusNotifierItem owned by prismd, driving the tray popover
  (§4.1): live module widgets, quick toggles, and the Settings button.
- **Crash isolation:** a module panic is caught, logged, and the module is
  disabled with a visible error; the daemon stays up. (Heavy/risky modules —
  keybind tier 2 — run as separate child processes.)
- **Resource budget:** idle daemon target <30 MB RSS, ~0% CPU; modules with
  polling (alerts, AI tracker) must use inotify / D-Bus signals where
  possible and otherwise ≥5 s intervals.

### 4.1 Tray popover — the primary quick-access surface

Clicking Prism's tray icon opens a compact popover with live controls for every
enabled module, plus a **Settings** button that opens the full Prism window.
This is the Vorssaint "menu bar panel" equivalent.

```
┌─ Prism ───────────────────────  ⚙ ─┐   ⚙ = Settings → opens Prism UI
│ [Sound] [System] [Windows] [Tools]  │   tabs generated from installed modules
├─────────────────────────────────────┤
│  (active tab: module widgets)       │
│   Sound:   per-app sliders, output  │
│   System:  CPU/RAM/temp sparklines  │
│   Tools:   clipboard · scratchpad · │
│            snippets · quick toggles │
├─────────────────────────────────────┤
│ Keep awake ▢   Dark mode ▢   Lock ▢ │   pinned quick toggles row
└─────────────────────────────────────┘
```

**Behaviour**
- **Left-click** → toggle popover. **Right-click** → small native menu:
  Open Prism Settings · Pause modules · Restart daemon · Quit.
  **Middle-click** → configurable (e.g. launcher).
- **Settings button** → asks the UI process to open/focus the main Prism window
  (D-Bus `OpenSettings(module_id?)`; a module's card can deep-link straight to
  its settings page). If the UI isn't running, the daemon launches it.
- **Content is data-driven:** each module's manifest may declare a
  `PopoverWidget` (a Svelte component + a read-only state feed from the
  daemon). Uninstalled/disabled modules contribute no tab. The user can
  reorder tabs, hide sections, and pin favorite toggles (as Vorssaint allows).
- **Light by design:** the popover is a separate small window like the
  launcher (§6), kept hidden and shown on click; widgets pause updating while
  hidden. Target <100 ms to show.
- Escape / focus-loss dismisses it.

**Mechanism and the Wayland problem**
1. *The icon itself.* Prism's daemon registers its **own StatusNotifierItem**
   (e.g. via `ksni`/`zbus`) rather than using Tauri's tray API. Reason: Tauri's
   Linux tray, as far as I know, exposes the menu only and doesn't deliver
   click events — which would give us a right-click menu but never a popover.
   **Unverified** — confirm against the Tauri version in use before deciding;
   the SNI route is correct either way. SNI defines `Activate(x, y)` for
   primary click with screen coordinates, plus `ContextMenu`/`SecondaryActivate`
   — **Likely**, and Prism already speaks SNI for the tray manager (`tray.md`).
2. *Placing the popover next to the icon.* Wayland clients cannot position
   their own windows, so `Activate(x,y)` alone isn't enough. Options, in
   preference order:
   - **KWin script / window rule** positions a window of class `prism-popover`
     at the coordinates from `Activate`, clamped to the screen and snapped
     above/below the panel according to its edge (Prism's panel discovery,
     `kde/panels.rs`, already reports panel location) — **Likely**, same
     family of mechanism as §6.2.
   - **`gtk-layer-shell`** anchored to the panel edge — cleanest, but needs
     GTK-window access in Tauri/wry — **Unverified**.
   - **Fallback:** center-near-cursor, labelled as such in the UI.
3. *Hidden tray.* Plasma may place the icon in the overflow ("Show hidden
   icons") by default. First-run should tell the user and offer to set the
   entry to "Always shown" via the tray config (the tray manager already
   edits tray visibility — **Known**).

**Alternative considered: a native Plasma widget (plasmoid, QML).** It would
give pixel-perfect anchoring and native look for free, and Plasma handles the
popup positioning. Rejected as the *primary* approach because it would add a
second UI stack (QML) beside Svelte and duplicate every widget. Worth keeping as
a later optional "Prism Panel Widget" if the popover positioning proves
unreliable — it could be a thin QML shell that embeds the same daemon state.

**Phase 0 experiments for this feature** (add to M0): (a) does Tauri's Linux tray
deliver click events here? (b) register an SNI from `prismd` and log
`Activate(x,y)` on left-click; (c) show a window and place it via a KWin
script at those coordinates; (d) measure show latency.

---

## 5. Module catalog

Priority: **P1** = cheap + high value, build first. **P2** = needs KWin/KWin
script. **P3** = overlay UI / Wayland-risky. **Native** = Plasma already does it
— listed so we do not rebuild it.

Status = confidence in the underlying mechanism (see top of document).

| Module | Pri | Mechanism | Status |
|---|---|---|---|
| **Launcher (Spotlight)** — §6 | P1 | KRunner D-Bus + own UI | Likely |
| **Keybinding Layer** — §7 | P1 | per-terminal config writers; optional keyd tier | Unverified |
| Clipboard Tools: Clean URL, auto-clear, paste-as-plain, snippets-in-clipboard | P1 | `org.kde.klipper` D-Bus + `wl-paste --watch` | Likely |
| Text Snippets | P1 | own expander **or** drive espanso config | Unverified (Wayland injection) |
| **Notes** (incl. default *Commands* note) — §8 | P1 | plain Markdown files + own UI | Known |
| AI Usage Tracker (Claude / Codex / OpenCode) | P1 | read local logs/session files | Unverified (log formats drift) |
| Port Manager | P1 | `ss -ltnp` + kill | Known |
| Cleaner | P1 | pacman cache (`paccache`), journald vacuum, `~/.cache`, orphaned dirs | Likely |
| Uninstaller | P1 | `pacman -Rns` + leftover scan in `~/.config`/`~/.local` | Likely |
| Updates | P1 | pacman/AUR helper/Flatpak combined list | Likely |
| Alerts (CPU/temp/mem/disk/battery) | P1 | `/proc`, hwmon, UPower; `org.freedesktop.Notifications` | Known |
| Fan Control | P2 | hwmon pwm via polkit helper, or front CoolerControl | Unverified (hardware-dependent) |
| Audio Mixer extras (per-app routing, favorites, output hotkey) | P2 | PipeWire/`pactl` | Likely (Plasma already does basic per-app) |
| Window Layouts / zones | P2 | KWin script | Unverified |
| Quit/Close Protection, Quit-on-last-close | P2 | KWin script (`windowClosed`/close interception) | Unverified |
| Per-app window rules UI | P2 | `kwinrulesrc` (already used for opacity) | Known |
| Bluetooth-off-on-sleep | P2 | logind sleep inhibitor + `bluetoothctl` | Likely |
| Capture extras (scrolling shot, auto-zoom recordings, expiring links) | P3 | wrap Spectacle/wf-recorder + ffmpeg | Unverified |
| Camera mirror, Media Tools | P3 | v4l2 + ffmpeg | Known |
| Radial menu / Quick panel | P3 | `gtk-layer-shell` overlay | Unverified (Tauri/wry window ≠ layer-shell by default) |
| Cleaning Mode (input lock) | P3 | Wayland has no clean global input grab | Unverified — likely **Unavailable** |
| Extra click filter, advanced mouse remap | P3 | libinput quirks / input-remapper | Unverified |
| Keep awake (app/display triggers) | Native+ | PowerDevil inhibit already native; only the *triggers* are new | Likely |
| System monitor, clipboard history, screenshots, color picker, KRunner calc, DDC brightness, bounce keys, focus-follows-mouse | Native | — | — |

Module-specific specs are added as `docs/modules/<id>.md` when each is started;
only the Launcher and Keybinding Layer are specified here because they were
requested explicitly.

---

## 6. Launcher module (Spotlight-style)

### 6.1 Position: front KRunner, don't replace it

KRunner already indexes apps, files (Baloo), windows, calculator, unit
conversion, emoji, bookmarks, and has a plugin ecosystem. Re-implementing that
is wasted effort and would lose the user's installed runners. Prism's launcher
is a **better front-end and a source of extra results**:

```
 hotkey (KGlobalAccel)
        │
        ▼
 Launcher window ──query──► KRunner D-Bus (org.kde.krunner / Match)  ──► native results
        │                   Prism sources (in-process, via prismd):
        └──────────────────►  clipboard history · snippets · scratchpad ·
                              Prism modules/settings · AI tracker status ·
                              quick toggles · saved scripts
```

- **KRunner results — assumption disproved (M0, `reload-matrix.md`).** KRunner's
  D-Bus app interface (`org.kde.krunner.App`) only controls its *UI*
  (`display`, `query`, `toggleDisplay`); it returns no results. Native runners
  live in-process in libKF6Runner. Revised options:
  1. **Inject into KRunner (preferred, cheapest):** Prism publishes its own
     D-Bus runner (`org.kde.krunner1` `Match`/`Run`, registered by a
     `.desktop` file). Prism sources (clipboard, notes/commands, snippets,
     toggles) then appear **inside the user's real KRunner**, with zero
     window-placement work and full native results alongside. The hotkey is
     KRunner's own. **Likely**; needs a prototype runner.
  2. **Own Spotlight-style UI with a thin native helper:** a small C++/Qt
     helper process links libKF6Runner and exposes native results to the
     Tauri UI over a socket. Better looks, but adds a C++ build dependency.
     **Unverified.**
  3. **Own UI, Prism sources only,** forwarding the empty-handed case to
     `krunner.query(q)`. Cheap hybrid fallback.
  Recommendation: ship (1) first; consider (2) only if the user wants the
  custom visual design.
- **Prism sources:** implement a small trait `ResultSource { fn query(&self, q:&str) -> Vec<Item> }`;
  modules register sources only when installed/enabled (so an uninstalled
  Clipboard module contributes no clipboard results).
- **Ranking:** per-source weight + frecency (own SQLite file, local only). Prefix
  triggers (`cb `, `sn `, `>` for commands, `=` for calc) for explicit scoping,
  as in KRunner.
- **Actions:** each item has a default action and optional secondary actions
  (reveal in Dolphin, copy path, open with…, kill process).

### 6.2 Window behaviour (the Wayland-sensitive part)

- Shown on hotkey **instantly**: the window is created once at daemon start,
  hidden, and shown/hidden — not spawned per invocation.
- Centered, no decorations, above others, dismiss on focus loss / Esc.
  **Unverified on Wayland:** a plain Tauri window can't self-position or
  always-guarantee focus. Options to test, in order of preference:
  1. KWin window rule / KWin script that centers + raises a window matched by
     class (`prism-launcher`) — reuses what Prism already does with
     `kwinrulesrc` (**Likely**).
  2. `gtk-layer-shell` (overlay layer, keyboard-exclusive on demand) —
     cleanest, but needs access to the underlying GTK window in wry
     (**Unverified**).
- Keep launcher UI minimal Svelte, separate small bundle for fast cold show;
  target <100 ms from hotkey to visible, measured.

### 6.3 Not-goals
No own file indexer in v1 (use Baloo through KRunner). No web search / AI chat
integration in v1. No account or network use.

---

## 7. Keybinding Layer (terminal-aware copy/paste)

### 7.1 The problem

On Linux, `Ctrl+C` means **interrupt (SIGINT)** in a terminal and **copy**
everywhere else. So users either press `Ctrl+Shift+C` in terminals (inconsistent
with every other app) or accidentally cancel a running job when they meant to
copy. The goal: make copy/paste behave consistently, and make it impossible
to lose a running process just by trying to copy.

### 7.2 Modes (user chooses one, per terminal app or globally)

| Mode | Behaviour |
|---|---|
| **Smart Ctrl+C** | `Ctrl+C` copies **if there is a selection**, otherwise sends SIGINT as usual. `Ctrl+V` pastes. *Same muscle memory as everywhere else; interrupt still works when nothing is selected.* |
| **Meta (Cmd-style)** | `Meta+C` / `Meta+V` copy/paste in terminals (and optionally everywhere), `Ctrl+C` stays pure SIGINT. Mac-like, zero ambiguity. |
| **Standard** | Terminal defaults (`Ctrl+Shift+C/V`) — i.e. Prism manages nothing. |

Shared extras: bracketed-paste safety toggle, "paste multi-line confirmation",
and PRIMARY-selection (middle-click) vs CLIPBOARD behaviour (Linux has two
buffers; users are often surprised by which one a given app uses).

### 7.3 Tiers — mechanism, in order of preference

**Tier 1 — per-terminal configuration writers (preferred).**
The terminal itself knows whether a selection exists, so "Smart Ctrl+C" is only
reliably implemented *inside* the terminal. Prism writes the terminal's own
config (backed up, atomic, journaled), one adapter per terminal:

| Terminal | Smart Ctrl+C | Meta mode | Notes |
|---|---|---|---|
| **Konsole** (installed) | **Unverified** — needs checking whether Konsole offers copy-if-selection; otherwise only a profile/shortcut remap is possible | custom shortcut in `konsolerc` / profile | Default terminal on Plasma; highest priority, and *the most likely to have a gap* — if there is no smart mode we label it "Unavailable in Konsole" rather than faking it |
| **WezTerm** (installed) | Likely — Lua key config supports conditional actions on selection | Likely | Config is Lua; Prism must write a managed include block, never rewrite the user's file |
| kitty | Likely — `copy_or_interrupt` exists | Likely | |
| Alacritty | Unverified (no selection-conditional action as far as I know) | Likely | |
| foot / Ghostty / others | Unverified | Likely | Add adapters on demand |

Each adapter implements:
```rust
trait TerminalAdapter {
    fn detect(&self) -> Option<Installed>;
    fn supported_modes(&self) -> Vec<Mode>;   // honest per-terminal capability
    fn apply(&self, mode: Mode) -> Result<Journal>;   // managed block only
    fn revert(&self) -> Result<()>;
}
```
**Managed-block rule:** Prism only ever edits a clearly delimited block
(`# >>> prism keybindings >>>` … `# <<<`) or a dedicated include file, and
never rewrites unrelated user config. Revert removes exactly that block.

**Tier 2 — app-aware remapping daemon (optional, covers "everywhere").**
For Meta mode globally, or terminals with no config hook, use a system-level
remapper that can be app-aware under Plasma Wayland — **keyd** (with its
KDE/KWin application mapper) is the candidate; kmonad/input-remapper are
alternatives. **Unverified** on this setup and carries real costs: needs
`/dev/input` access or a root service, and can't detect text selection, so
this tier can implement *Meta mode* but **not** true Smart Ctrl+C. Shipped as
a separate, explicitly-installed sub-module with its own permission
(`InputDevice`/`Privileged`), running out-of-process. Never enabled by default.

**Rejected approaches**
- Global `Ctrl+C` interception that inspects selection: Wayland gives no
  cross-app selection introspection, and eating `Ctrl+C` globally risks
  breaking SIGINT — exactly the failure we're trying to prevent.
- Injecting synthetic keystrokes via `ydotool` from the daemon: racy, needs
  uinput access, can't undo a mis-fired interrupt.

### 7.4 Safety

- Default mode is **Standard** (no change). Applying a mode shows exactly which
  files will change and offers a one-click revert (spec §25).
- A built-in **test pad**: a tiny embedded terminal-like check panel is not
  possible, so instead provide a "Verify" checklist (run `sleep 100`, select
  text, press Ctrl+C → still running?) so the user can confirm behaviour
  per terminal and record it. Results feed the reload/capability matrix.
- If a terminal updates its config format, adapters fail closed: the module
  shows "adapter outdated" and stops writing.

### 7.5 Phase 0 experiments (must precede UI)
1. Konsole: can a profile/shortcut express copy-if-selection-else-interrupt? Try
   `konsolerc` shortcut + profile key bindings; test live (user-run snippet, per
   the methodology in memory — no screen-capture).
2. WezTerm: managed-block Lua `act.CopyTo` conditional on `window:get_selection_text_for_pane()`.
3. keyd on Plasma Wayland: does the app-aware mapper identify the focused
   window class reliably? Test with a disposable config.
4. Decide Konsole's honest capability label based on 1.

---

## 8. Notes module

A built-in notes area, reachable from the tray popover (a **Notes** tab), the
Prism window (`/modules/notes`), the launcher (§6), and optionally a floating
window. It replaces the earlier "Scratchpad" idea.

### 8.1 Storage — plain files, no database
```
~/.local/share/prism/modules/notes/
  commands.md          # the default note (see 8.2)
  <slug>.md            # one Markdown file per note
  .order.toml          # tab order, pinned notes, colors
```
- Notes are ordinary Markdown files: greppable, editable in Kate/VS Code,
  syncable with Syncthing/git. Prism watches the directory (inotify) so
  external edits appear live; conflicting edits keep both versions rather than
  overwriting (write-temp-then-rename, spec §41).
- Autosave on a short debounce; no save button.
- The exact storage path is user-changeable, so notes can live in a synced
  folder.

### 8.2 The default "Commands" note
Seeded on install, named **Commands**, for commonly needed CLI commands. It is
protected from accidental deletion (delete requires confirmation; clearing its
contents is allowed) and is always the first tab.

**Format:** each command is a heading + description + fenced code block, so
the note stays valid, readable Markdown while Prism can parse it into
structured entries:

```markdown
## Show listening ports
Which process owns a port.
```sh
ss -ltnp
```
`#network`
```

**Command-aware behaviour** (only in notes with the "commands" flag, which the
default has and any other note can opt into):
- **One-click copy** on each code block; the clipboard module's history
  records it like any other copy.
- **Search** across title, description, tags and command text; `#tag` filters.
- **Placeholders:** `{{host}}`, `{{file}}` in a command prompt for values before
  copying; values are remembered per placeholder name.
- **Add from anywhere:** "Save as command" action on the clipboard history and
  on selected text via the launcher (`cmd+ <text>` prefix); also a quick-add box
  at the top of the Commands tab.
- **Launcher source:** typing `cmd <query>` in the launcher lists matching
  entries; Enter copies (does **not** run) the command.
- **Never auto-executes.** Prism copies; the user pastes into their terminal.
  An optional "run in terminal" action may come later, behind an explicit
  confirmation per command — deliberately out of v1 (a saved `rm`/`dd` that
  fires from a mis-click is exactly the failure mode we want to avoid).

**Seed content:** a small, editable starter set (pacman update/orphans/cache,
`journalctl -p 3 -xb`, `ss -ltnp`, `systemctl --user status`, `df -h`, a
`kreadconfig6` example). The user can delete any of it; it is only a starting
point and is not restored after deletion.

### 8.3 General notes features
- Multiple notes as tabs; create, rename, reorder, pin, color.
- Markdown editor with live preview, export (single note or all) as `.md`.
- Search across all notes; pinned notes shown first in the popover.
- Optional per-note "float" (own small always-on-top window; placement via
  the same mechanism as the popover, §4.1).

### 8.4 Privacy and profiles
- Notes never leave the machine; no network permission.
- **Excluded from Profile/theme export by default** (spec §21, §30). The
  Commands note has an opt-in "include in export" so a command set can be
  shared deliberately.
- Permissions: `FilesWrite(~/.local/share/prism/modules/notes)` only (plus the
  optional user-chosen folder). Module-wide "wipe data" removes the directory.

### 8.5 Verification status
Storage, editor, search, copy: **Known** technology. Floating note window
placement and the launcher `cmd` trigger depend on §4.1 / §6 experiments
(**Unverified**).

---

## 9. Safety, privacy, and testing

- Modules inherit spec §29. In addition: **no module may read or transmit
  content from other apps** except as its manifest states (e.g. clipboard
  history stays local; AI tracker reads only token/limit metadata, not prompt
  text).
- Clipboard and scratchpad data are stored locally, excluded from exports and
  logs, with a one-click "wipe module data".
- Network is off by default per module; each `Network(purpose)` use is listed
  on the Permissions page.
- Testing: reuse spec §40; add (a) manifest/journal round-trip tests — install
  then uninstall must restore a byte-identical config tree; (b) adapter tests
  against fixture configs; (c) mock D-Bus services for Klipper/KRunner.
- Live-desktop checks follow the existing rule: user-run snippets, not
  automated screen capture.

---

## 10. Phased plan

| Phase | Deliverable | Gate |
|---|---|---|
| **M0** | Experiments: KRunner `Match` from Rust; KGlobalAccel registration; Konsole/WezTerm copy behaviour; layer-shell/window-rule centering | Results recorded in `reload-matrix.md`; mechanism statuses updated here |
| **M1** | Workspace split (`prism-core`, `prism-ui`, `prismd`); manifest + journal + `modules.toml`; Modules hub + Permissions page with *zero* real modules (a dummy module proves install/uninstall round-trip) | Round-trip test passes |
| **M2** | Keybinding Layer tier 1 (Konsole + WezTerm adapters, honest capability labels) | Verify checklist passed live |
| **M2.5** | Tray popover shell (§4.1): own SNI, popover window placement, Settings button + deep-link, tabs from manifests, quick toggles row — populated first by the dummy module, then Keybinding Layer status | Left-click opens next to the icon on this Plasma setup; Settings opens/focuses the UI |
| **M3** | Launcher MVP (KRunner front-end, hotkey, centered window) + Clipboard source | <100 ms show, measured |
| **M4** | P1 utilities: Clean URL / clipboard tools, Notes, Port Manager, Cleaner, Uninstaller, Updates, Alerts, AI Usage Tracker | Each reversible via journal |
| **M5** | P2 KWin-script modules, Audio extras, Fan control | Per-feature live verification |
| **M6** | P3 overlay / capture modules, Keybinding tier 2 | Only if M0 shows feasibility |

The existing roadmap (icon browser, traffic-light buttons) is independent of
this plan and is still gated on the decoration-reload problem in `kde.md`; M0–M3
can proceed in parallel without waiting on it.

## 11. Open questions
1. Single package with two binaries (`prism`, `prismd`) vs separate packages —
   affects AUR/Flatpak distribution. Flatpak sandboxing would block most of the
   system modules; likely native-package-first.
2. Does the daemon replace Prism's own tray icon logic, or stay separate from
   the tray *manager* feature (spec §19)? Proposal: separate; no shared code
   except `prism-core`.
3. Should Launcher results from modules be opt-in per module in the hub? (Default
   proposal: yes, follows install state.)
4. Konsole may not support smart copy at all; if so, is "recommend WezTerm/kitty
   for this mode" an acceptable UX, or do we pursue the keyd tier for Konsole?
