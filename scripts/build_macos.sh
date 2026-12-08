#!/bin/sh
# Build the arm64 macOS development service, CLI and runtime catalog, and with
# --gui the Iolit.app window carrying that service (unsigned, ad-hoc signed).
# Needs clang and LuaJIT 2.1 for nfqws2 (see engines/nfqws2-macos); --gui
# also needs `npm ci`.
set -eu
with_gui=0
if [ "$#" -gt 0 ]; then
    if [ "$#" -ne 1 ] || [ "$1" != "--gui" ]; then
        echo 'usage: build_macos.sh [--gui]' >&2
        exit 1
    fi
    with_gui=1
fi
cd "$(dirname "$0")/.."
export LC_ALL=C
target=aarch64-apple-darwin
target_dir=${CARGO_TARGET_DIR:-target}
version=$(python3 -c 'import tomllib; print(tomllib.load(open("Cargo.toml", "rb"))["workspace"]["package"]["version"])')
sh engines/nfqws2-macos/build.sh "$PWD/work/nfqws2-mac"
cargo build --release --locked -p zapretd -p iolitctl --target "$target" --target-dir "$target_dir"
release="$target_dir/$target/release"
for program in "$release/zapretd" "$release/iolitctl" work/nfqws2-mac; do
    # Only system libraries: the archive must run on a clean Mac.
    if otool -L "$program" | tail -n +2 | grep -v -e '^[[:space:]]*/usr/lib/' -e '^[[:space:]]*/System/'; then
        echo "$program links a library outside the system." >&2
        exit 1
    fi
done

mkdir -p outputs
stage=$(mktemp -d outputs/.macos-build.XXXXXX)
trap 'rm -rf "$stage"' EXIT
mkdir -p "$stage/iolit/bin"
install -m755 "$release/zapretd" "$release/iolitctl" "$stage/iolit/bin/"
mkdir "$stage/iolit/completions"
for shell in bash zsh fish; do
    "$release/iolitctl" completions "$shell" > "$stage/iolit/completions/iolitctl.$shell"
done
catalog=contracts/golden/flowseal-2.0.0
cargo run --locked -p zbuild --target-dir "$target_dir" -- prepare-macos --out "$stage/iolit/runtime/macos" --nfqws "$PWD/work/nfqws2-mac"
mkdir -p "$stage/iolit/runtime/macos/bin"
install -m755 work/nfqws2-mac "$stage/iolit/runtime/macos/bin/nfqws2"
install -m644 LICENSE "$stage/iolit/"
cp -R licenses "$stage/iolit/"
install -m644 "$catalog/LICENSE-flowseal.txt" "$stage/iolit/licenses/"
install -m755 packaging/macos/install.sh "$stage/iolit/"
mkdir "$stage/iolit/launchd"
install -m644 packaging/macos/app.iolit.service.plist "$stage/iolit/launchd/"
printf '%s\n' arm64 > "$stage/iolit/ARCH"
printf '%s\n' "$version" > "$stage/iolit/VERSION"
(cd "$stage/iolit" && find . -type f ! -name SHA256SUMS -print | sort | xargs shasum -a 256 > SHA256SUMS)
archive=iolit-macos-arm64-development.tar.gz
tar --uid 0 --gid 0 -C "$stage" -czf "$stage/$archive" iolit
mv "$stage/$archive" "outputs/$archive"
echo "Development service archive: outputs/$archive"
if [ "$with_gui" = 1 ]; then
    # tauri.macos.conf.json bundles this folder as Contents/Resources/service;
    # the window's "Установить службу" runs its install.sh.
    rm -rf work/macos-service
    mkdir -p work
    cp -R "$stage/iolit" work/macos-service
    CC=/usr/bin/clang CXX=/usr/bin/clang++ npx tauri build --bundles app --no-sign
    app="$target_dir/release/bundle/macos/Iolit.app"
    # No Developer ID: an ad-hoc signature, so Apple Silicon runs it.
    codesign --force --deep -s - "$app"
    zip="outputs/Iolit-$version-macos-arm64.zip"
    rm -f "$zip"
    ditto -c -k --keepParent "$app" "$zip"
    echo "App: $zip"
fi
