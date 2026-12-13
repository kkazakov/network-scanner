#!/usr/bin/env bash
# Builds every release artifact into dist/:
#   network-scanner_<version>_amd64.deb              Debian 13+ / Ubuntu 24.04+
#   network-scanner-<version>-1-x86_64.pkg.tar.zst   Arch Linux
#   network-scanner-<version>-x86_64.AppImage        system GTK 4.12+/libadwaita 1.4+
#   sha256sums.txt
# Run from a clean, committed tree.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"
version="$(sed -n 's/^version *= *"\(.*\)"/\1/p' Cargo.toml | head -n1)"

if [[ -n "$(git status --porcelain)" ]]; then
  echo "error: working tree is dirty; commit first so the Arch package matches" >&2
  exit 1
fi

mkdir -p dist
rm -f dist/network-scanner_* dist/network-scanner-* dist/sha256sums.txt

cargo fmt --check
cargo test --lib --locked
cargo check --all-targets --locked
cargo build --release --locked

packaging/deb/build.sh "$version" target/release/network-scanner
packaging/appimage/build.sh "$version" target/release/network-scanner
packaging/arch/build.sh

(cd dist && sha256sum network-scanner_* network-scanner-* > sha256sums.txt)
ls -lh dist
