#!/bin/sh
# Build the OpenWrt router archive for aarch64 or armv7: the static service
# and CLI, upstream nfqws2, the runtime catalog, procd init, installer and the
# same UI as the window, served to the home network by `zapretd --web`.
# Cross-compiles with `cargo zigbuild` when it is installed, otherwise with
# plain cargo and whatever C compiler and linker the environment sets.
set -eu
case "${1:-}" in
    aarch64) target=aarch64-unknown-linux-musl uname_arch=aarch64 ;;
    armv7) target=armv7-unknown-linux-musleabihf uname_arch=armv7l ;;
    *) echo 'usage: build_openwrt.sh aarch64|armv7' >&2; exit 1 ;;
esac
arch=$1
cd "$(dirname "$0")/.."
export LC_ALL=C
target_dir=${CARGO_TARGET_DIR:-target}
version=$(python3 -c 'import tomllib; print(tomllib.load(open("Cargo.toml", "rb"))["workspace"]["package"]["version"])')
sh scripts/fetch_linux_engine.sh "$arch"
[ -d node_modules ] || npm ci
npm run build
if command -v cargo-zigbuild >/dev/null; then
    cargo zigbuild --release --locked -p zapretd -p iolitctl --target "$target" --target-dir "$target_dir"
else
    cargo build --release --locked -p zapretd -p iolitctl --target "$target" --target-dir "$target_dir"
fi
release="$target_dir/$target/release"
for program in zapretd iolitctl; do
    if command -v readelf >/dev/null; then
        if readelf -lW "$release/$program" | grep -qw INTERP || readelf -dW "$release/$program" | grep -q '(NEEDED)'; then
            echo "$program requires a dynamic loader or shared library." >&2
            exit 1
        fi
    fi
done

mkdir -p outputs
stage=$(mktemp -d outputs/.openwrt-build.XXXXXX)
trap 'rm -rf "$stage"' EXIT
root="$stage/iolit"
mkdir -p "$root/bin" "$root/init"
cp "$release/zapretd" "$release/iolitctl" "$root/bin/"
chmod 755 "$root/bin/zapretd" "$root/bin/iolitctl"
cp -R ui/dist "$root/web"
cargo run --locked -p zbuild --target-dir "$target_dir" -- prepare-linux --out "$root/runtime/linux"
cp "work/nfqws2-$arch" "$root/runtime/linux/bin/nfqws2"
chmod 755 "$root/runtime/linux/bin/nfqws2"
cp LICENSE "$root/"
cp -R licenses "$root/"
cp contracts/golden/flowseal-2.0.0/LICENSE-flowseal.txt "$root/licenses/"
cp packaging/openwrt/install.sh "$root/"
cp packaging/openwrt/iolit.init "$root/init/"
# The same static Linux binaries support an alternate /opt-only layout.
printf '1\n' > "$root/init/opt-paths-v1"
chmod 755 "$root/install.sh" "$root/init/iolit.init"
printf '%s\n' "$uname_arch" > "$root/ARCH"
printf '%s\n' "$version" > "$root/VERSION"
if command -v sha256sum >/dev/null; then sum=sha256sum; else sum='shasum -a 256'; fi
(cd "$root" && find . -type f ! -name SHA256SUMS -print | sort | xargs $sum > SHA256SUMS)
archive="iolit-openwrt-$arch-development.tar.gz"
COPYFILE_DISABLE=1 tar -C "$stage" -czf "$stage/$archive" iolit
mv "$stage/$archive" "outputs/$archive"
echo "OpenWrt archive: outputs/$archive"
