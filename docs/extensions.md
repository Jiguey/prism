# Third-party extensions

Anyone can add a Prism module without recompiling: a folder with a
`module.toml` and some scripts. Extensions are shown in **Features ->
Third-party**, on the Permissions page, in the Tray tab order and in the tray
popover (under Utilities), just like built-in features.

Extensions are **declarative and script-backed**: a script prints JSON, Prism
draws it. No Svelte or Rust is involved.

## Where they live

`~/.local/share/prism/extensions/<id>/module.toml` (the "Open extensions
folder" button on the Features page creates it). Prism scans at startup and
on **Rescan**. Finding a folder never installs or runs anything.

## module.toml

```toml
id = "my-module"                 # [a-z0-9-]+, max 40, must not match a built-in id
name = "My module"
description = "What it does"
version = "0.1.0"
category = "tools"               # system|tools|clipboard|maintenance|launcher|input|windows|sound
author = "You"                   # optional

permissions = [
  "notifications",
  "network:calls the weather API",
  "files_read:~/Documents",
  "files_write:~/.cache/my-module",
  "process_kill",
  "run:./state.sh, ./toggle.sh"  # REQUIRED: every command the module runs
]

[state]
command = ["./state.sh"]         # cwd = the folder; stdout must be JSON; timeout 3 s
interval_secs = 5                # 2..=3600, default 5

[[actions]]
id = "toggle"                    # [a-z0-9_-]+
command = ["./toggle.sh", "{value}"]   # timeout 10 s
```

Permissions are **declarations shown to the user**; they map onto the same
labels as built-in modules (`notifications`, `process_kill`, `files_read:`,
`files_write:`, `network:`). Anything else is shown verbatim as a custom
permission. The one that is enforced is `run:` (below).

## State JSON

```json
{ "summary": "3 items",
  "rows": [
    { "type": "text",     "label": "Temperature", "value": "21 C", "tone": "ok" },
    { "type": "toggle",   "label": "Enabled", "value": true, "action": "toggle" },
    { "type": "button",   "label": "Refresh", "action": "refresh" },
    { "type": "progress", "label": "Disk", "value": 0.57 },
    { "type": "chips",    "label": "Mode", "options": ["A","B"], "value": "A", "action": "set-mode" },
    { "type": "input",    "label": "Name", "value": "", "action": "set-name" }
  ] }
```

* `tone` is `ok`, `warn`, `danger` or `neutral` (text and progress rows).
* `progress.value` is 0..1. `chips` take 1..12 options.
* Every `action` must be an `[[actions]]` id of this module.
* Limits: at most 50 rows, every string at most 200 characters, output at
  most 256 KiB. Unknown fields are ignored; anything else invalid (unknown row
  type, bad tone, too long, unknown action) rejects the whole reading and the
  error is shown in the widget.
* Toggles send `"true"`/`"false"` as `{value}`; chips send the option; inputs
  send the typed text (on Enter). Buttons send nothing (`{value}` becomes an
  empty string).

## Security model

Extension scripts run **as your user**, with no sandbox. Prism limits how
they are started, and shows you everything before you install:

* **Opt-in.** An extension is never installed or enabled automatically, and
  "Install all" skips them. The Install button shows the author, every
  permission and the exact commands, and asks for confirmation.
* **Allow-list + containment.** A command runs only if its first element is
  listed under a `run:` permission *and* resolves (after `canonicalize`) to a
  file inside the extension folder. `..`, absolute paths elsewhere, symlinks
  pointing out of the folder and PATH lookups are rejected.
* **No shell.** Commands are executed directly (argv). `{value}` is
  substituted inside a single argument and is never split or interpreted, but
  your script still receives user-chosen text: quote it, never `eval` it, and
  beware values starting with `-`.
* **Minimal environment.** Only `PATH`, `HOME`, `LANG`, `XDG_RUNTIME_DIR`,
  `DBUS_SESSION_BUS_ADDRESS`, `WAYLAND_DISPLAY`, plus `PRISM_EXTENSION_DIR` (the
  folder) and `PRISM_DATA_DIR` (`~/.local/share/prism/modules/<id>`, created
  for you and removed by "Uninstall" without keeping settings).
* **Limits.** The process group is killed on timeout (3 s state, 10 s
  actions); output over 256 KiB is an error.

What it does *not* do: the `files_*`, `network`, `notifications` and
`process_kill` permissions are not enforced; they are a declaration you can
audit. A script can do anything your user can. Read it before installing.

Uninstalling stops polling; "Delete files" (on a non-installed extension)
moves the folder to the trash with `gio trash`.

## Try the example

The example is not installed automatically.

```sh
mkdir -p ~/.local/share/prism/extensions
cp -r docs/extensions/hello-clock ~/.local/share/prism/extensions/
```

Then open Prism -> Features -> Third-party -> Rescan -> Install "Hello clock".
It shows the time, a "Show seconds" toggle and a "Ping" button. Remember the
scripts must stay executable (`chmod +x`).
