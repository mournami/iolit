#!/bin/sh
# Package the standalone local OpenWrt test wizard. Does not install a desktop service.
set -eu
cd "$(dirname "$0")/.."
root=$PWD
stage="$root/work/router-wizard-test-build"
wizard="$root/outputs/Iolit-Router-Wizard-linux-x86_64"
test -x "$wizard" && test -f "$stage/tauri.conf.json" || {
    echo 'Build the test wizard first with scripts/build_router_wizard_test.py' >&2
    exit 1
}
(cd outputs && sha256sum -c Iolit-Router-Wizard-linux-x86_64.sha256)
export CARGO_TARGET_DIR="$stage/bundle-target"
target=x86_64-unknown-linux-gnu
dest="$CARGO_TARGET_DIR/$target/release"
install -Dm755 "$wizard" "$dest/iolit-router-wizard-test"
cd "$stage"
node --input-type=module - "$root" <<'JS'
import fs from 'node:fs';
const root = process.argv[2];
const config = {
  productName: 'Iolit Router Test',
  bundle: {
    active: true,
    targets: ['appimage'],
    icon: [root + '/src-tauri/icons/128x128.png'],
    category: 'Utility',
    shortDescription: 'Установка Iolit на роутер OpenWrt',
    linux: { appimage: {files: {
      '/usr/share/licenses/iolit/LICENSE': root + '/LICENSE',
      '/usr/share/licenses/iolit/third-party': root + '/licenses',
    }}},
  },
};
fs.writeFileSync('bundle-router.json', JSON.stringify(config));
JS
if [ -f "$root/work/appimage-runtime-x86_64" ]; then
    export LDAI_RUNTIME_FILE="$root/work/appimage-runtime-x86_64"
fi
APPIMAGE_EXTRACT_AND_RUN=1 "$root/node_modules/.bin/tauri" bundle --ci --verbose --target "$target" \
    --config "$stage/bundle-router.json" --bundles appimage --no-binary-patching
version=$(node -p 'require("./tauri.conf.json").version')
image="$dest/bundle/appimage/Iolit Router Test_${version}_amd64.AppImage"
test -f "$image"
verify=$(mktemp -d)
trap 'rm -rf "$verify"' EXIT
(cd "$verify" && "$image" --appimage-extract >/dev/null)
# linuxdeploy rewrites RPATH. Verify the executable code after packaging.
binary="$verify/squashfs-root/usr/bin/iolit-router-wizard-test"
test -x "$binary"
objcopy -O binary --only-section=.text "$wizard" "$verify/source.text"
objcopy -O binary --only-section=.text "$binary" "$verify/image.text"
test -s "$verify/source.text"
cmp "$verify/source.text" "$verify/image.text"
test -s "$verify/squashfs-root/usr/share/licenses/iolit/LICENSE"
desktop-file-validate "$verify/squashfs-root/Iolit Router Test.desktop"
cd "$root/outputs"
out=Iolit-Router-Test-linux-x86_64.AppImage
install -m755 "$image" "$out.new"
mv "$out.new" "$out"
sha256sum "$out" > "$out.sha256"
echo "$root/outputs/$out"
# The CI artifact ZIP loses execute bits. Preserve them in the inner tar.
archive=Iolit-Router-Test-linux-x86_64.tar.gz
tar --owner=0 --group=0 -czf "$archive.new" "$out" "$out.sha256" -C "$root/docs" router-start.ru.txt
mv "$archive.new" "$archive"
sha256sum "$archive" > "$archive.sha256"
echo "$root/outputs/$archive"
