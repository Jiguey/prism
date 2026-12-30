#!/usr/bin/env bash
# Per-user install of the latest release build — no root needed.
#
#   scripts/install-local.sh            install releases/prism-latest
#   scripts/install-local.sh --restart  install, then stop the running Prism
#                                       and start the new one (use this to update)
#   scripts/install-local.sh --remove   remove everything it installed
#
# Installs:  ~/.local/bin/prism
#            ~/.local/share/applications/prism.desktop  (launcher entry)
#            ~/.local/share/icons/hicolor/128x128/apps/prism.png and scalable/apps/prism.svg
# For a system-wide, pacman-tracked install use packaging/arch (makepkg -si).
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
bin_dir="$HOME/.local/bin"
app_dir="${XDG_DATA_HOME:-$HOME/.local/share}/applications"
icon_root="${XDG_DATA_HOME:-$HOME/.local/share}/icons/hicolor"
icon_dir="$icon_root/128x128/apps"
svg_dir="$icon_root/scalable/apps"

if [[ "${1:-}" == "--remove" ]]; then
  rm -f "$bin_dir/prism" "$app_dir/prism.desktop" "$icon_dir/prism.png" "$svg_dir/prism.svg"
  update-desktop-database "$app_dir" 2>/dev/null || true
  echo "removed Prism from ~/.local (settings in ~/.config/prism are kept)"
  exit 0
fi

src="$root/releases/prism-latest"
[[ -e "$src" ]] || { echo "no release build found — run: pnpm release" >&2; exit 1; }
version="$(basename "$(readlink -f "$src")" | sed 's/^prism-//')"

restart=0
[[ "${1:-}" == "--restart" ]] && restart=1
if (( ! restart )) && pgrep -x prism >/dev/null; then
  echo "note: a Prism is still running the OLD version (its window only hides to the tray)." >&2
  echo "      Run again with --restart, or quit it from the tray popover, then start Prism." >&2
fi

mkdir -p "$bin_dir" "$app_dir" "$icon_dir" "$svg_dir"
# Write to a temp name then rename, so a running copy is not overwritten in place.
install -m755 "$(readlink -f "$src")" "$bin_dir/prism.new"
mv -f "$bin_dir/prism.new" "$bin_dir/prism"
install -m644 "$root/packaging/arch/prism.png" "$icon_dir/prism.png"
install -m644 "$root/packaging/arch/prism.svg" "$svg_dir/prism.svg"
sed "s|^Exec=.*|Exec=$bin_dir/prism|" "$root/packaging/arch/prism.desktop" > "$app_dir/prism.desktop"
update-desktop-database "$app_dir" 2>/dev/null || true

echo "installed Prism $version"
echo "  $bin_dir/prism"
echo "  $app_dir/prism.desktop"
# Prism's window is themed from the Plasma session's environment
# (XDG_CURRENT_DESKTOP, KDE_SESSION_VERSION, KDE_FULL_SESSION, the KDE entry
# in XDG_CONFIG_DIRS, ...). Started from a plain shell (ssh, a script, a tool)
# those are missing, GTK then doesn't know it is on KDE and falls back to a
# light theme with its own window decorations. Import whatever is missing from
# the user's running plasmashell; variables already set here are never touched.
import_session_env() {
  local pid kv name
  pid="$(pgrep -u "$(id -u)" -x plasmashell | head -n1 || true)"
  if [[ -z "$pid" || ! -r "/proc/$pid/environ" ]]; then
    echo "warning: no plasmashell found, so this shell's environment is used as is" >&2
    echo "         (the window may come up with the wrong theme or decorations)" >&2
    return 0
  fi
  while IFS= read -r -d '' kv; do
    [[ "$kv" =~ ^[A-Za-z_][A-Za-z0-9_]*= ]] || continue
    name="${kv%%=*}"
    [[ -z "${!name+x}" ]] && export "$kv"
  done < "/proc/$pid/environ"
  return 0
}

if (( restart )); then
  # Starting a second copy would only bring the old window forward (single
  # instance), so the old one has to be stopped first.
  pkill -x prism || true
  for _ in $(seq 1 20); do pgrep -x prism >/dev/null || break; sleep 0.25; done
  import_session_env
  setsid nohup "$bin_dir/prism" >/dev/null 2>&1 < /dev/null &
  disown || true
  # Don't claim success unless it is still alive after its first moments.
  sleep 3
  if pgrep -x prism >/dev/null; then
    echo "restarted: now running $version"
  else
    echo "error: Prism exited right after starting. Run $bin_dir/prism from a terminal to see why." >&2
    exit 1
  fi
else
  echo "start it from the application launcher, or run: prism"
fi
