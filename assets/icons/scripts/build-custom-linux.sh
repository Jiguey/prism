#!/usr/bin/env bash
# Assembles the "custom-linux" icon theme from assets/icons/sources/ (the
# editable working copy — edit files there, not in WhiteSur-source/, then
# rerun this script) and installs it to ~/.local/share/icons/custom-linux.
#
# Layout, mirroring the sources -> assembled -> installed pattern:
#   WhiteSur-source/  pristine upstream reference (vinceliuice/WhiteSur-icon-theme,
#                      GPLv3, see WhiteSur-source/COPYING) — not installed, not edited
#   sources/           editable working copy, starts as a copy of WhiteSur-source/
#   custom-linux/       assembled output of this script (gitignored, rebuilt)
#
# status/scalable is the vendored "yet-another-monochrome-icon-set"
# (assets/icons/sources/tray/scalable, GPLv3 — see YAMIS-source/COPYING),
# not WhiteSur's own status set — so custom-linux's tray/status icons look
# identical to picking yet-another-monochrome-icon-set directly as the base
# theme.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ICONS_DIR="$(dirname "$SCRIPT_DIR")"
SOURCES="$ICONS_DIR/sources"
BUILD_DIR="$ICONS_DIR/custom-linux"
INSTALL_DIR="$HOME/.local/share/icons/custom-linux"

if [ ! -d "$SOURCES/apps/scalable" ]; then
  echo "error: $SOURCES/apps/scalable not found — run this from a full Prism checkout" >&2
  exit 1
fi

rm -rf "$BUILD_DIR"
mkdir -p "$BUILD_DIR/apps/scalable"
cp -r "$SOURCES/apps/scalable/." "$BUILD_DIR/apps/scalable/"

mkdir -p "$BUILD_DIR/status/scalable"
cp -r "$SOURCES/tray/scalable/." "$BUILD_DIR/status/scalable/"

# The monochrome set names its tray-optimized icons "<name>-panel.svg"
# (136 of them) rather than reusing an app's bare name — not aliased to
# the bare name in general. kiconfinder6 has no context/group parameter
# (confirmed: `kiconfinder6 --help`), so for any of the ~32 names that
# exist in *both* apps/scalable and a bare-aliased status/scalable, every
# kiconfinder6 call resolves identically regardless of which page asked —
# including Prism's own /icons/apps preview, which shares the exact same
# context-less resolve_theme_icons() call tray.rs uses (see
# icons/discovery.rs). Bulk-aliasing here previously made Apps and Tray
# indistinguishable for all ~32 names; a MinSize/MaxSize split between the
# two directories was tried next and made it worse, not better (every one
# of them started resolving to the small tray icon even from the Apps
# page, confirmed live). icons/tray.rs's own "-panel"-preferring lookup
# only helps Prism's own preview pages, not the real KDE desktop's tray
# widget — that's native KDE code with zero awareness of Prism's
# "-panel" convention, and resolves the bare SNI name directly through
# the same ambiguous first-directory-wins lookup kiconfinder6 shows
# (confirmed live 2026-08-26: `steam_tray_mono`, a unique name with no
# collision, correctly showed the vendored icon on the real taskbar after
# a shell restart; `vlc`/`corectrl`, which collide with WhiteSur's own
# app icons of the same bare name, did not).
#
# vlc/corectrl specifically: the user wants nxe5-icons' art used for
# these regardless of context (not just tray) — so unlike the general
# case, deleting the competing WhiteSur app icon for just these two names
# is correct, not a compromise: it makes the bare name unambiguous, which
# fixes the real desktop tray *and* means Prism's own Apps-page preview
# for these two now shows the same nxe5-icons version too, matching what
# was asked for. Every other app/collision name is untouched.
rm -f "$BUILD_DIR/apps/scalable/vlc.svg" "$BUILD_DIR/apps/scalable/corectrl.svg"
cat >"$BUILD_DIR/index.theme" <<'EOF'
[Icon Theme]
Name=custom-linux
Comment=Prism-managed theme — WhiteSur app icons, yet-another-monochrome-icon-set status/tray icons, editable via assets/icons/sources/
Inherits=hicolor,breeze
Directories=apps/scalable,status/scalable

[apps/scalable]
Context=Applications
Size=64
MinSize=8
MaxSize=512
Type=Scalable

[status/scalable]
Context=Status
Size=64
MinSize=8
MaxSize=512
Type=Scalable
EOF

rm -rf "$INSTALL_DIR"
mkdir -p "$(dirname "$INSTALL_DIR")"
cp -r "$BUILD_DIR" "$INSTALL_DIR"

kbuildsycoca6 >/dev/null 2>&1 || true
dbus-send --session --type=signal /KIconLoader org.kde.KIconLoader.iconChanged int32:0 >/dev/null 2>&1 || true

echo "Built and installed custom-linux -> $INSTALL_DIR"
