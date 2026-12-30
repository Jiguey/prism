#!/usr/bin/env bash
# Builds the Prism window decoration and installs it for KWin (needs sudo once).
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
build="$here/build"
cmake -S "$here" -B "$build" -G Ninja -DCMAKE_BUILD_TYPE=Release -DCMAKE_INSTALL_PREFIX=/usr
cmake --build "$build"
sudo rm -f /usr/lib/qt/plugins/org.kde.kdecoration3/org.kde.prismdecoration.so
sudo cmake --install "$build"
echo "Installed. Pick 'Prism' under Appearance → Decorations in Prism."
