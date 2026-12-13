#!/usr/bin/env bash
# Builds an Arch package from the committed tree (git archive HEAD).
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
version="$(sed -n 's/^version *= *"\(.*\)"/\1/p' "$root/Cargo.toml" | head -n1)"

if [[ -n "$(git -C "$root" status --porcelain)" ]]; then
  echo "warning: working tree is dirty; building from HEAD only" >&2
fi

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
cp "$root/packaging/arch/PKGBUILD" "$work/"
git -C "$root" archive --format=tar.gz --prefix="network-scanner-$version/" \
  -o "$work/network-scanner-$version.tar.gz" HEAD

(cd "$work" && makepkg --noconfirm --cleanbuild >/dev/null)
mkdir -p "$root/dist"
cp "$work"/*.pkg.tar.zst "$root/dist/"
echo "built $(ls "$root"/dist/*.pkg.tar.zst)"
