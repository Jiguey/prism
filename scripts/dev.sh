#!/usr/bin/env bash
# Run Prism in dev mode: edits to the Svelte frontend show up in the open
# window immediately (hot reload) and edits to Rust rebuild and relaunch it
# on their own. No release build, no install.
#
#   scripts/dev.sh        stop the installed Prism, then run dev mode
#
# Stop dev mode with Ctrl-C (or `pkill -f "tauri dev"`); start the installed
# Prism again afterwards with:  prism
# The first run compiles a debug build, which takes a few minutes; later runs
# and Rust edits are incremental.
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"

# Same session-environment import as install-local.sh: without KDE's variables
# the window comes up light-themed with the wrong decorations.
pid="$(pgrep -u "$(id -u)" -x plasmashell | head -n1 || true)"
if [[ -n "$pid" && -r "/proc/$pid/environ" ]]; then
  while IFS= read -r -d '' kv; do
    [[ "$kv" =~ ^[A-Za-z_][A-Za-z0-9_]*= ]] || continue
    name="${kv%%=*}"
    [[ -z "${!name+x}" ]] && export "$kv"
  done < "/proc/$pid/environ" || true
else
  echo "warning: no plasmashell found; the window may come up with the wrong theme" >&2
fi

# Two copies would fight over the tray icon and the sockets.
pkill -x prism || true
for _ in $(seq 1 20); do pgrep -x prism >/dev/null || break; sleep 0.25; done

exec pnpm tauri dev
