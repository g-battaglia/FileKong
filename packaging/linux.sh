#!/usr/bin/env bash
# Run on Linux. The optional AppImage build uses a preinstalled appimagetool.
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build --locked --release -p filekong
version=$(cargo metadata --format-version 1 --no-deps | python3 -c 'import json,sys;print(next(p["version"] for p in json.load(sys.stdin)["packages"] if p["name"]=="filekong"))')
arch=$(dpkg --print-architecture)
mkdir -p dist
stage=$(mktemp -d "$PWD/dist/.package.XXXXXX")
trap 'rm -rf "$stage"' EXIT
app="$stage/FileKong.AppDir"
install -Dm755 target/release/filekong "$app/usr/bin/filekong"
install -Dm644 packaging/filekong.desktop "$app/usr/share/applications/filekong.desktop"
install -Dm644 apps/filekong/assets/kong.svg "$app/usr/share/icons/hicolor/scalable/apps/filekong.svg"
mkdir -p "$app/DEBIAN"
printf '%s\n' 'Package: filekong' "Version: $version" "Architecture: $arch" \
  'Maintainer: FileKong developers' 'Section: net' 'Priority: optional' \
  'Depends: libc6, libgcc-s1, libdbus-1-3, libxkbcommon0, libwayland-client0, libx11-6, libx11-xcb1, libxcb1' \
  'Recommends: xdg-desktop-portal, gnome-keyring, libglib2.0-bin' \
  'Description: Native desktop file transfer client' > "$app/DEBIAN/control"
dpkg-deb --root-owner-group --build "$app" "dist/filekong_${version}_${arch}.deb"
dpkg-deb --info "dist/filekong_${version}_${arch}.deb"
if command -v appimagetool >/dev/null; then
    mv "$app/DEBIAN" "$stage/control"
    ln -s usr/bin/filekong "$app/AppRun"
    ln -s usr/share/applications/filekong.desktop "$app/filekong.desktop"
    ln -s usr/share/icons/hicolor/scalable/apps/filekong.svg "$app/filekong.svg"
    ARCH="$(uname -m)" appimagetool "$app" "dist/FileKong-$(uname -m).AppImage"
else
    echo 'appimagetool not installed: generated the Debian package only.' >&2
fi
