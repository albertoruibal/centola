#!/usr/bin/env bash
# Build an AppImage from a release binary. Requires appimagetool on PATH.
# Usage: make-appimage.sh <binary> <output-AppImage>
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

binary="${1:?usage: make-appimage.sh <binary> <output-AppImage>}"
output="${2:?usage: make-appimage.sh <binary> <output-AppImage>}"
arch="${ARCH:-$(uname -m)}"

if ! command -v appimagetool >/dev/null 2>&1; then
  echo "appimagetool not found; skipping AppImage" >&2
  exit 0
fi

appdir="$(mktemp -d)"
trap 'rm -rf "$appdir"' EXIT
chmod 0755 "$appdir"

mkdir -p "$appdir/usr/bin" "$appdir/usr/share/icons/hicolor/scalable/apps"
install -m 0755 "$binary" "$appdir/usr/bin/centola"
install -m 0644 "$root/packaging/linux/centola.svg" \
  "$appdir/usr/share/icons/hicolor/scalable/apps/centola.svg"

# The AppImage spec expects the root .desktop file to be named after the app
# id, and to launch through AppRun rather than a binary that is not on PATH.
# This is what lets GNOME match the Wayland app_id to the icon.
sed '/^TryExec=/d; s|^Exec=.*|Exec=AppRun %U|' \
  "$root/packaging/linux/dev.centola.Centola.desktop" \
  >"$appdir/dev.centola.Centola.desktop"
ln -sf usr/share/icons/hicolor/scalable/apps/centola.svg "$appdir/centola.svg"
ln -sf centola.svg "$appdir/.DirIcon"

cat >"$appdir/AppRun" <<'EOF'
#!/bin/sh
HERE="$(dirname "$(readlink -f "$0")")"
exec "$HERE/usr/bin/centola" "$@"
EOF
chmod +x "$appdir/AppRun"

mkdir -p "$(dirname "$output")"
ARCH="$arch" appimagetool "$appdir" "$output"
