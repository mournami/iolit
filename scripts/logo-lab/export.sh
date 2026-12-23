#!/bin/sh
# Regenerate the desktop, installer and terminal icons from the approved vector.
set -eu
cd "$(dirname "$0")/../.."
node scripts/logo-lab/export.mjs
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
node_modules/.bin/tauri icon resources/icon.svg --output "$stage"
cp "$stage"/*.png "$stage/icon.ico" "$stage/icon.icns" src-tauri/icons/
cp src-tauri/icons/128x128.png src-tauri/icons/icon-dark.png
rsvg-convert -w 48 -h 48 resources/icon.svg -o "$stage/terminal.png"
ffmpeg -v error -y -i "$stage/terminal.png" -pix_fmt rgba -f rawvideo "$stage/crystal.rgba"
test "$(wc -c < "$stage/crystal.rgba")" -eq 9216
cp "$stage/crystal.rgba" crates/iolitctl/src/crystal.rgba
