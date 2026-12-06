#!/usr/bin/env bash
# Build a macOS .app and .dmg. Produces a universal binary when both Rust
# targets are installed; otherwise packages the host architecture.
# Signing is opt-in: set CODESIGN_IDENTITY to a Developer ID identity and
# NOTARY_PROFILE to a notarytool keychain profile.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"

version="${VERSION:-$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n1)}"
if [[ -z "$version" ]]; then
  echo "could not determine version from Cargo.toml" >&2
  exit 1
fi

export MACOSX_DEPLOYMENT_TARGET="${MACOSX_DEPLOYMENT_TARGET:-11.0}"

host_arch="$(uname -m)"
arm_target="aarch64-apple-darwin"
x86_target="x86_64-apple-darwin"
installed_targets="$(rustup target list --installed 2>/dev/null || true)"
artifact_arch="$host_arch"

if [[ "$installed_targets" == *"$arm_target"* && "$installed_targets" == *"$x86_target"* ]]; then
  cargo build --workspace --release --locked --target "$arm_target"
  cargo build --workspace --release --locked --target "$x86_target"
  binary="target/universal-apple-darwin/release/centola"
  mkdir -p "$(dirname "$binary")"
  lipo -create \
    "target/$arm_target/release/centola" \
    "target/$x86_target/release/centola" \
    -output "$binary"
  artifact_arch="universal"
else
  cargo build --workspace --release --locked
  binary="target/release/centola"
fi

icon="packaging/macos/centola.icns"
if [[ ! -f "$icon" ]]; then
  echo "missing macOS icon: $icon (run scripts/make-icons.sh)" >&2
  exit 1
fi

rm -rf dist/macos
mkdir -p dist/macos
app="dist/macos/centola.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
install -m 0755 "$binary" "$app/Contents/MacOS/centola"
install -m 0644 packaging/macos/Info.plist "$app/Contents/Info.plist"
install -m 0644 "$icon" "$app/Contents/Resources/centola.icns"
install -m 0644 LICENSE "$app/Contents/Resources/LICENSE"
/usr/libexec/PlistBuddy -c "Set :CFBundleShortVersionString $version" "$app/Contents/Info.plist"
/usr/libexec/PlistBuddy -c "Set :CFBundleVersion $version" "$app/Contents/Info.plist"

if [[ -n "${CODESIGN_IDENTITY:-}" ]]; then
  codesign --force --deep --options runtime --sign "$CODESIGN_IDENTITY" "$app"
else
  echo "CODESIGN_IDENTITY not set; creating an unsigned build (Gatekeeper will warn)." >&2
fi

dmg="dist/macos/centola-$version-$artifact_arch.dmg"
stage="dist/macos/dmg-stage"
rm -rf "$stage"
mkdir -p "$stage"
cp -R "$app" "$stage/"
ln -s /Applications "$stage/Applications"
hdiutil create -volname "Centola" -srcfolder "$stage" -ov -format UDZO "$dmg"
rm -rf "$stage"

if [[ -n "${CODESIGN_IDENTITY:-}" && -n "${NOTARY_PROFILE:-}" ]]; then
  xcrun notarytool submit "$dmg" --keychain-profile "$NOTARY_PROFILE" --wait
  xcrun stapler staple "$dmg"
fi

echo "macOS artifacts in dist/macos"
