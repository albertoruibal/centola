#!/usr/bin/env bash
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"

mkdir -p dist
docker buildx build --output type=local,dest=dist .

echo "Artifacts in $root/dist:"
for artifact in "$root"/dist/centola "$root"/dist/centola-cli "$root"/dist/*.AppImage; do
  [[ -e "$artifact" ]] && echo "  $artifact"
done
