#!/bin/sh
# Build the GNU/Linux desktop client against the host GTK/WebKitGTK libraries.
set -eu
cd "$(dirname "$0")/.."
pkg-config --exists gtk+-3.0 webkit2gtk-4.1
npm run check
npm run build
cargo build --release --locked -p zapret-desktop --features tauri/custom-protocol --target x86_64-unknown-linux-gnu
