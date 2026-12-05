#!/bin/sh
# Package the unprivileged desktop client; the host owns zapretd and nfqws.
set -eu
cd "$(dirname "$0")/.."
bundle_only=0
package=''
case "${1:-}" in
    '') ;;
    --bundle-only) bundle_only=1; shift ;;
    --from-package)
        [ "$#" -ge 2 ] || { echo '--from-package requires an extracted iolit directory.' >&2; exit 1; }
        package=$(CDPATH= cd -- "$2" && pwd)
        bundle_only=1
        shift 2
        ;;
    *) echo 'usage: build_linux_appimage.sh [--bundle-only | --from-package DIR]' >&2; exit 1 ;;
esac
[ "$#" = 0 ] || { echo 'Unexpected arguments.' >&2; exit 1; }
[ "$(uname -m)" = x86_64 ] || { echo 'Only native x86_64 builds are supported.' >&2; exit 1; }
[ "$(id -u)" != 0 ] || { echo 'Build as a normal user.' >&2; exit 1; }
target=x86_64-unknown-linux-gnu
target_dir=${CARGO_TARGET_DIR:-target}
case "$target_dir" in /*) ;; *) target_dir="$PWD/$target_dir" ;; esac
version=$(node -p 'require("./package.json").version')
mkdir -p outputs
stage=$(mktemp -d "$PWD/outputs/.appimage.XXXXXX")
trap 'rm -rf "$stage"' EXIT
config="$PWD/packaging/linux/appimage/tauri.conf.json"
if [ -n "$package" ]; then
    (cd "$package" && sha256sum -c SHA256SUMS)
    [ "$(cat "$package/ARCH")" = x86_64 ] || { echo 'Package architecture is not x86_64.' >&2; exit 1; }
    version=$(cat "$package/VERSION")
    # Keep imported release binaries separate from the source build outputs.
    target_dir="$target_dir/appimage-import-$version"
    node --input-type=module - "$package" "$config" "$stage/import.json" <<'JS'
import fs from 'node:fs';
const [pkg, config, output] = process.argv.slice(2);
const version = fs.readFileSync(`${pkg}/VERSION`, 'utf8').trim();
if (!/^\d+\.\d+\.\d+$/.test(version)) throw new Error('Unsupported package version');
const settings = JSON.parse(fs.readFileSync(config, 'utf8'));
settings.version = version;
settings.bundle.linux.appimage.files['/usr/share/licenses/iolit/LICENSE'] = `${pkg}/LICENSE`;
settings.bundle.linux.appimage.files['/usr/share/licenses/iolit/third-party'] = `${pkg}/licenses`;
fs.writeFileSync(output, JSON.stringify(settings));
JS
    config="$stage/import.json"
    install -Dm755 "$package/bin/iolit-gui" "$target_dir/$target/release/zapret-desktop"
fi
export CARGO_TARGET_DIR="$target_dir"
binary="$target_dir/$target/release/zapret-desktop"
if [ "$bundle_only" = 0 ]; then
    sh scripts/build_linux_gui.sh
fi
[ -x "$binary" ] || { echo "Missing desktop binary: $binary" >&2; exit 1; }
printf '%s\n' "$version" > "$stage/VERSION"
node --input-type=module - "$config" "$stage/VERSION" "$stage/bundle.json" <<'JS'
import fs from 'node:fs';
const [config, versionFile, output] = process.argv.slice(2);
const settings = JSON.parse(fs.readFileSync(config, 'utf8'));
settings.bundle.linux.appimage.files['/usr/share/iolit/VERSION'] = versionFile;
fs.writeFileSync(output, JSON.stringify(settings));
JS
config="$stage/bundle.json"

# Tauri downloads its Linux packaging tools into its own cache on first use.
# Leave the existing binary intact, including hard links to other build outputs.
APPIMAGE_EXTRACT_AND_RUN=1 npm exec --offline tauri bundle -- --ci --target "$target" \
    --config "$config" \
    --bundles appimage --no-binary-patching

image="$target_dir/$target/release/bundle/appimage/Iolit_${version}_amd64.AppImage"
[ -f "$image" ] || { echo "Missing AppImage: $image" >&2; exit 1; }
output="Iolit-${version}-linux-x86_64.AppImage"
cp "$image" "$stage/$output"
chmod 755 "$stage/$output"
(cd "$stage" && sha256sum "$output" > "$output.sha256")
# The previously built image may still be running; replace its directory entry.
mv "$stage/$output" "outputs/$output"
mv "$stage/$output.sha256" "outputs/$output.sha256"
echo "Local AppImage: outputs/$output"
echo 'Requires the Iolit host service. Run as a normal user.'
