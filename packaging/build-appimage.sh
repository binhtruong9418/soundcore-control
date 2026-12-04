#!/usr/bin/env bash
set -euo pipefail

# Requires appimagetool on PATH: https://github.com/AppImage/appimagetool/releases
cd "$(dirname "$0")/.."

cargo build --release --locked

version="$(git describe --tags --always 2>/dev/null || grep -m1 '^version' Cargo.toml | cut -d '"' -f2)"
build_dir="$(cargo metadata --format-version 1 --no-deps | sed -n 's/.*"target_directory":"\([^"]*\)".*/\1/p')"
appdir="$build_dir/appimage/AppDir"
rm -rf "$appdir"
install -Dm755 "$build_dir/release/soundcore-control" "$appdir/usr/bin/soundcore-control"
install -Dm644 packaging/soundcore-control.svg "$appdir/usr/share/icons/hicolor/scalable/apps/soundcore-control.svg"
mkdir -p "$appdir/usr/share/applications"
sed "s|@EXEC@|soundcore-control|g" packaging/soundcore-control.desktop \
	>"$appdir/usr/share/applications/soundcore-control.desktop"
cp packaging/soundcore-control.svg "$appdir/soundcore-control.svg"
cp "$appdir/usr/share/applications/soundcore-control.desktop" "$appdir/"
ln -s usr/bin/soundcore-control "$appdir/AppRun"

# A fixed name, so updating replaces the same file and autostart keeps pointing at it.
output="Soundcore-Control-x86_64.AppImage"
APPIMAGE_EXTRACT_AND_RUN=1 ARCH=x86_64 VERSION="$version" appimagetool --no-appstream "$appdir" "$output"
printf 'Built %s\n' "$output"
