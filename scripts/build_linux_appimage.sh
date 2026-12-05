#!/bin/sh
# Package the unprivileged desktop client; the host owns zapretd and nfqws.
set -eu
cd "$(dirname "$0")/.."
bundle_only=0
case "${1:-}" in
    '') ;;
    --bundle-only) bundle_only=1; shift ;;
    *) echo 'usage: build_linux_appimage.sh [--bundle-only]' >&2; exit 1 ;;
esac
[ "$#" = 0 ] || { echo 'Unexpected arguments.' >&2; exit 1; }
[ "$(uname -m)" = x86_64 ] || { echo 'Only native x86_64 builds are supported.' >&2; exit 1; }
[ "$(id -u)" != 0 ] || { echo 'Build as a normal user.' >&2; exit 1; }
target=x86_64-unknown-linux-gnu
target_dir=${CARGO_TARGET_DIR:-target}
case "$target_dir" in /*) ;; *) target_dir="$PWD/$target_dir" ;; esac
export CARGO_TARGET_DIR="$target_dir"
version=$(node -p 'require("./package.json").version')
binary="$target_dir/$target/release/zapret-desktop"
if [ "$bundle_only" = 0 ]; then
    sh scripts/build_linux_gui.sh
fi
[ -x "$binary" ] || { echo "Missing desktop binary: $binary" >&2; exit 1; }

# Tauri downloads its Linux packaging tools into its own cache on first use.
# Leave the existing binary intact, including hard links to other build outputs.
APPIMAGE_EXTRACT_AND_RUN=1 npm exec --offline tauri bundle -- --ci --target "$target" \
    --config "$PWD/packaging/linux/appimage/tauri.conf.json" \
    --bundles appimage --no-binary-patching

image="$target_dir/$target/release/bundle/appimage/Iolit_${version}_amd64.AppImage"
[ -f "$image" ] || { echo "Missing AppImage: $image" >&2; exit 1; }
mkdir -p outputs
output="Iolit-${version}-linux-x86_64.AppImage"
stage=$(mktemp -d outputs/.appimage.XXXXXX)
trap 'rm -rf "$stage"' EXIT
cp "$image" "$stage/$output"
chmod 755 "$stage/$output"
(cd "$stage" && sha256sum "$output" > "$output.sha256")
# The previously built image may still be running; replace its directory entry.
mv "$stage/$output" "outputs/$output"
mv "$stage/$output.sha256" "outputs/$output.sha256"
echo "Local AppImage: outputs/$output"
echo 'Requires the Iolit host service. Run as a normal user.'
