#!/usr/bin/env bash
# Builds an AppImage from an existing release binary.
# The AppImage uses the system GTK 4.12+/libadwaita 1.4+.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
version="${1:-$(sed -n 's/^version *= *"\(.*\)"/\1/p' "$root/Cargo.toml" | head -n1)}"
binary="${2:-$root/target/release/network-scanner}"
out="$root/dist/network-scanner-${version}-x86_64.AppImage"

[[ -x "$binary" ]] || { echo "missing release binary: $binary" >&2; exit 1; }
command -v appimagetool >/dev/null || { echo "appimagetool is required" >&2; exit 1; }

appdir="$root/target/appimage/network-scanner.AppDir"
rm -rf "$appdir"
mkdir -p "$appdir/usr/bin" "$appdir/usr/share/applications" \
  "$appdir/usr/share/icons/hicolor/scalable/apps"

install -m755 "$binary" "$appdir/usr/bin/network-scanner"
install -m644 "$root/packaging/network-scanner.desktop" \
  "$appdir/org.wasp.NetworkScanner.desktop"
install -m644 "$root/packaging/network-scanner.desktop" \
  "$appdir/usr/share/applications/org.wasp.NetworkScanner.desktop"
install -m644 "$root/packaging/org.wasp.NetworkScanner.svg" \
  "$appdir/org.wasp.NetworkScanner.svg"
install -m644 "$root/packaging/org.wasp.NetworkScanner.svg" \
  "$appdir/usr/share/icons/hicolor/scalable/apps/org.wasp.NetworkScanner.svg"
ln -sf org.wasp.NetworkScanner.svg "$appdir/.DirIcon"

cat > "$appdir/AppRun" <<'APPRUN'
#!/bin/sh
HERE="$(dirname "$(readlink -f "$0")")"
export XDG_DATA_DIRS="$HERE/usr/share:${XDG_DATA_DIRS:-/usr/local/share:/usr/share}"
exec "$HERE/usr/bin/network-scanner" "$@"
APPRUN
chmod +x "$appdir/AppRun"

mkdir -p "$root/dist"
rm -f "$out"
ARCH=x86_64 VERSION="$version" appimagetool --no-appstream "$appdir" "$out"
echo "built $out"
