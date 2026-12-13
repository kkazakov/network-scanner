#!/usr/bin/env bash
# Builds a Debian/Ubuntu package from an existing release binary.
# Usage: packaging/deb/build.sh [version] [binary]
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
version="${1:-$(sed -n 's/^version *= *"\(.*\)"/\1/p' "$root/Cargo.toml" | head -n1)}"
binary="${2:-$root/target/release/network-scanner}"
out="$root/dist/network-scanner_${version}_amd64.deb"

[[ -x "$binary" ]] || { echo "missing release binary: $binary" >&2; exit 1; }
command -v ar >/dev/null || { echo "ar is required" >&2; exit 1; }

stage="$(mktemp -d)"
trap 'rm -rf "$stage"' EXIT
mkdir -p "$stage/DEBIAN" "$stage/usr/bin" "$stage/usr/share/applications" \
  "$stage/usr/share/icons/hicolor/scalable/apps" "$stage/usr/share/doc/network-scanner"

install -m755 "$binary" "$stage/usr/bin/network-scanner"
install -m644 "$root/packaging/network-scanner.desktop" \
  "$stage/usr/share/applications/org.wasp.NetworkScanner.desktop"
install -m644 "$root/packaging/org.wasp.NetworkScanner.svg" \
  "$stage/usr/share/icons/hicolor/scalable/apps/org.wasp.NetworkScanner.svg"
install -m644 "$root/LICENSE" "$stage/usr/share/doc/network-scanner/copyright"

installed_size="$(du -sk --exclude=DEBIAN "$stage" | cut -f1)"
cat > "$stage/DEBIAN/control" <<CONTROL
Package: network-scanner
Version: $version
Architecture: amd64
Maintainer: Krasimir Kazakov <kkazakov@gmail.com>
Installed-Size: $installed_size
Depends: libc6, libgtk-4-1 | libgtk-4-1t64, libadwaita-1-0, libglib2.0-0 | libglib2.0-0t64
Section: net
Priority: optional
Homepage: https://github.com/kkazakov/network-scanner
Description: GTK 4 LAN scanner for IPv4 ranges
 Scans a local IPv4 range for live hosts and lists open ports, reverse-DNS
 names, ICMP round trips, MAC addresses and MAC vendors. Inspired by Angry
 IP Scanner.
CONTROL

printf '2.0\n' > "$stage/debian-binary"
(cd "$stage/DEBIAN" && tar --owner=0 --group=0 --numeric-owner -czf "$stage/control.tar.gz" ./control)
(cd "$stage" && tar --owner=0 --group=0 --numeric-owner -czf "$stage/data.tar.gz" ./usr)

mkdir -p "$root/dist"
rm -f "$out"
ar rc "$out" "$stage/debian-binary" "$stage/control.tar.gz" "$stage/data.tar.gz"
echo "built $out"
