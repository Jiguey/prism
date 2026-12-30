#!/bin/sh
# Prints the module state as JSON. Runs with cwd = this folder and a minimal
# environment (PATH, HOME, LANG, ... plus PRISM_EXTENSION_DIR / PRISM_DATA_DIR).
data="${PRISM_DATA_DIR:-/tmp}"
if [ -f "$data/seconds" ]; then secs=true; else secs=false; fi
if [ "$secs" = true ]; then now=$(date +%H:%M:%S); else now=$(date +%H:%M); fi
pings=0
[ -f "$data/pings" ] && pings=$(wc -l < "$data/pings")
cat <<JSON
{
  "summary": "$now",
  "rows": [
    { "type": "text", "label": "Time", "value": "$now", "tone": "ok" },
    { "type": "toggle", "label": "Show seconds", "value": $secs, "action": "toggle" },
    { "type": "text", "label": "Pings", "value": "$pings" },
    { "type": "button", "label": "Ping", "action": "ping" }
  ]
}
JSON
