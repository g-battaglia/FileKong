#!/usr/bin/env bash
# Build a local, unnotarized application. No Developer ID or publishing step.
set -euo pipefail
cd "$(dirname "$0")/.."
command -v resvg >/dev/null || { echo 'resvg is required for the application icon.' >&2; exit 1; }
# Use the native Metal-backed renderer in the distributed app. Retain the
# software renderer as a separate, reproducible Cargo build for diagnostics.
cargo build --locked --release -p filekong --no-default-features --features gpu --target-dir target/gpu
version=$(cargo metadata --format-version 1 --no-deps | python3 -c 'import json,sys;print(next(p["version"] for p in json.load(sys.stdin)["packages"] if p["name"]=="filekong"))')
mkdir -p dist
stage=$(mktemp -d "$PWD/dist/.package.XXXXXX")
trap 'rm -rf "$stage"' EXIT
app="$stage/image/FileKong.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" "$stage/FileKong.iconset"
install -m 755 target/gpu/release/filekong "$app/Contents/MacOS/FileKong"
# The mark is full-bleed inside the app; macOS expects a margin around the tile.
sed 's/viewBox="0 0 100 100"/viewBox="-12.14 -12.14 124.28 124.28"/' apps/filekong/assets/kong.svg > "$stage/icon.svg"
for points in 16 32 128 256 512; do
    for scale in 1 2; do
        suffix=''; if [ "$scale" = '2' ]; then suffix='@2x'; fi
        pixels=$((points * scale))
        resvg --width "$pixels" --height "$pixels" "$stage/icon.svg" "$stage/FileKong.iconset/icon_${points}x${points}${suffix}.png"
    done
done
iconutil -c icns "$stage/FileKong.iconset" -o "$app/Contents/Resources/FileKong.icns"
plist="$app/Contents/Info.plist"
plutil -create xml1 "$plist"
plutil -insert CFBundleExecutable -string FileKong "$plist"
plutil -insert CFBundleName -string FileKong "$plist"
plutil -insert CFBundleIdentifier -string org.filekong.desktop "$plist"
plutil -insert CFBundlePackageType -string APPL "$plist"
plutil -insert CFBundleShortVersionString -string "$version" "$plist"
plutil -insert CFBundleVersion -string "$version" "$plist"
plutil -insert CFBundleIconFile -string FileKong.icns "$plist"
plutil -insert NSHighResolutionCapable -bool YES "$plist"
plutil -lint "$plist"
# Replace only the generated bundle; stale resources must not leak into a new image.
if [ -e dist/FileKong.app ]; then mv dist/FileKong.app "$stage/previous.app"; fi
ditto "$app" dist/FileKong.app
ln -s /Applications "$stage/image/Applications"
hdiutil create -quiet -ov -srcfolder "$stage/image" -volname FileKong -format UDZO "dist/FileKong-$(uname -m).dmg"
hdiutil verify -quiet "dist/FileKong-$(uname -m).dmg"
