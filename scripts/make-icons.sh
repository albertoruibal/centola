#!/usr/bin/env bash
# Regenerate the native Windows and macOS icons from the Linux SVG mark.
# Requires rsvg-convert (librsvg2-bin), icotool (icoutils), and png2icns
# (icnsutils). The generated files are committed so CI does not need these
# tools on the Windows or macOS runners.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"

for tool in rsvg-convert icotool png2icns; do
  if ! command -v "$tool" >/dev/null 2>&1; then
    echo "missing $tool; install librsvg2-bin, icoutils, and icnsutils" >&2
    exit 1
  fi
done

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

for size in 16 24 32 48 64 128 256 512 1024; do
  rsvg-convert -w "$size" -h "$size" packaging/linux/centola.svg \
    -o "$tmp/icon_${size}.png"
done

icotool -c \
  -o packaging/windows/centola.ico \
  "$tmp/icon_16.png" "$tmp/icon_24.png" "$tmp/icon_32.png" \
  "$tmp/icon_48.png" "$tmp/icon_64.png" "$tmp/icon_128.png" \
  "$tmp/icon_256.png"

png2icns packaging/macos/centola.icns \
  "$tmp/icon_16.png" "$tmp/icon_32.png" "$tmp/icon_48.png" \
  "$tmp/icon_128.png" "$tmp/icon_256.png" "$tmp/icon_512.png" \
  "$tmp/icon_1024.png"

echo "wrote packaging/windows/centola.ico"
echo "wrote packaging/macos/centola.icns"
