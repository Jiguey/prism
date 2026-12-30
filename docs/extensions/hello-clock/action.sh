#!/bin/sh
# $1 = what to do, $2 = optional value ("true"/"false" for toggles).
# Each argument arrives exactly as one argv element; never eval them.
data="${PRISM_DATA_DIR:?}"
mkdir -p "$data"
case "$1" in
  toggle)
    if [ "$2" = "true" ]; then : > "$data/seconds"; else rm -f "$data/seconds"; fi ;;
  ping)
    date +%s >> "$data/pings" ;;
  *) echo "unknown action: $1" >&2; exit 2 ;;
esac
