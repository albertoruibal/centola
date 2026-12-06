#!/usr/bin/env bash
# Build Linux release artifacts: a .deb and, when AppImage tooling is present,
# an AppImage. Set VERSION to override the Cargo version.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"

version="${VERSION:-$(python3 - <<'PY'
import tomllib
with open("Cargo.toml", "rb") as handle:
    print(tomllib.load(handle)["workspace"]["package"]["version"])
PY
)}"
arch="${ARCH:-$(dpkg --print-architecture 2>/dev/null || uname -m)}"
case "$arch" in
  x86_64) deb_arch=amd64 ;;
  aarch64|arm64) deb_arch=arm64 ;;
  *) deb_arch="$arch" ;;
esac

cargo_bin="${CENTOLA_BIN:-target/release/centola}"
if [[ "${SKIP_BUILD:-0}" != "1" ]]; then
  cargo build --workspace --release --locked
fi
rm -rf dist/linux
mkdir -p dist/linux

stage="dist/linux/centola_${version}_${deb_arch}"
mkdir -p \
  "$stage/DEBIAN" \
  "$stage/usr/bin" \
  "$stage/usr/share/applications" \
  "$stage/usr/share/icons/hicolor/scalable/apps" \
  "$stage/usr/share/metainfo"

install -m 0755 "$cargo_bin" "$stage/usr/bin/centola"
install -m 0644 packaging/linux/dev.centola.Centola.desktop \
  "$stage/usr/share/applications/dev.centola.Centola.desktop"
install -m 0644 packaging/linux/dev.centola.Centola.metainfo.xml \
  "$stage/usr/share/metainfo/dev.centola.Centola.metainfo.xml"
install -m 0644 packaging/linux/centola.svg \
  "$stage/usr/share/icons/hicolor/scalable/apps/centola.svg"

installed_size="$(du -sk "$stage/usr" | cut -f1)"
cat >"$stage/DEBIAN/control" <<EOF
Package: centola
Version: ${version}
Section: devel
Priority: optional
Architecture: ${deb_arch}
Installed-Size: ${installed_size}
Maintainer: Centola contributors
Description: Native Git client with graph, diff, terminal, and AI review
 Centola is a fully native Git desktop client built with egui/eframe. It
 visualizes the commit graph, edits history, resolves conflicts, embeds a
 terminal, and performs forge-agnostic AI code review without a webview.
EOF

# Refresh the icon and desktop caches so the overview/dock picks the entry up
# immediately instead of showing a generic icon until the next cache rebuild.
for script in postinst postrm; do
  cat >"$stage/DEBIAN/$script" <<'EOF'
#!/bin/sh
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
  gtk-update-icon-cache -f -t /usr/share/icons/hicolor >/dev/null 2>&1 || true
fi
if command -v update-desktop-database >/dev/null 2>&1; then
  update-desktop-database -q /usr/share/applications >/dev/null 2>&1 || true
fi
exit 0
EOF
  chmod 0755 "$stage/DEBIAN/$script"
done

if command -v dpkg-deb >/dev/null 2>&1; then
  dpkg-deb --build --root-owner-group "$stage" "dist/linux/centola_${version}_${deb_arch}.deb"
else
  echo "dpkg-deb not found; leaving the staged tree at $stage" >&2
fi

# AppImage is optional because linuxdeploy/appimagetool are not part of most
# distributions. CI installs them; local builds can skip this step.
ARCH="$arch" "$root/scripts/make-appimage.sh" "$cargo_bin" \
  "dist/linux/centola-${version}-${arch}.AppImage"

echo "Linux artifacts in dist/linux"
