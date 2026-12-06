#!/usr/bin/env bash
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
main_repo="$root/test-repo"
conflict_repo="$root/test-repo-conflict"
bare_repo="$root/test-repo-bare"

export GIT_AUTHOR_NAME="Centola Fixture"
export GIT_AUTHOR_EMAIL="fixture@example.com"
export GIT_COMMITTER_NAME="Centola Fixture"
export GIT_COMMITTER_EMAIL="fixture@example.com"
export GIT_AUTHOR_DATE="2026-01-01T00:00:00+0000"
export GIT_COMMITTER_DATE="2026-01-01T00:00:00+0000"
export TZ=UTC

rm -rf "$main_repo" "$conflict_repo" "$bare_repo"

git init --quiet --initial-branch=main "$main_repo"
git -C "$main_repo" config core.autocrlf false
printf 'hello\n' > "$main_repo/README.md"
git -C "$main_repo" add README.md
git -C "$main_repo" commit --quiet -m "Initial commit"
printf 'second\n' >> "$main_repo/README.md"
git -C "$main_repo" commit --quiet -am "Second commit"
git -C "$main_repo" branch feature
git -C "$main_repo" tag v1.0.0
printf 'stashed\n' >> "$main_repo/README.md"
git -C "$main_repo" stash push --quiet -m "WIP fixture"

git init --quiet --bare "$bare_repo"
git -C "$main_repo" remote add origin "$bare_repo"
git -C "$main_repo" push --quiet --set-upstream origin main

git init --quiet --initial-branch=main "$conflict_repo"
git -C "$conflict_repo" config core.autocrlf false
printf 'base\n' > "$conflict_repo/README.md"
git -C "$conflict_repo" add README.md
git -C "$conflict_repo" commit --quiet -m "Base"
git -C "$conflict_repo" checkout --quiet -b feature
printf 'feature\n' > "$conflict_repo/README.md"
git -C "$conflict_repo" commit --quiet -am "Feature change"
git -C "$conflict_repo" checkout --quiet main
printf 'main\n' > "$conflict_repo/README.md"
git -C "$conflict_repo" commit --quiet -am "Main change"
git -C "$conflict_repo" checkout --quiet feature
if git -C "$conflict_repo" rebase main; then
    echo "fixture did not produce a conflict" >&2
    exit 1
fi

echo "fixtures created: $main_repo, $conflict_repo, $bare_repo"
