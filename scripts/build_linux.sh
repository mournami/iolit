#!/bin/sh
# Build the x86_64 Linux development service, CLI and runtime catalog.
set -eu
with_gui=0
if [ "$#" -gt 0 ]; then
    if [ "$#" -ne 1 ] || [ "$1" != "--gui" ]; then
        echo 'usage: build_linux.sh [--gui]' >&2
        exit 1
    fi
    with_gui=1
fi
cd "$(dirname "$0")/.."
export LC_ALL=C
target=x86_64-unknown-linux-musl
target_dir=${CARGO_TARGET_DIR:-target}
version=$(python3 -c 'import tomllib; print(tomllib.load(open("Cargo.toml", "rb"))["workspace"]["package"]["version"])')
sh scripts/fetch_linux_engine.sh
cargo build --release --locked -p zapretd -p iolitctl --target "$target" --target-dir "$target_dir"
bin="$target_dir/$target/release/zapretd"
for program in zapretd iolitctl; do
    headers=$(readelf -lW "$target_dir/$target/release/$program")
    dynamic=$(readelf -dW "$target_dir/$target/release/$program")
    if printf '%s\n' "$headers" | grep -qw INTERP || printf '%s\n' "$dynamic" | grep -q '(NEEDED)'; then
      echo "$program requires a dynamic loader or shared library." >&2
      exit 1
    fi
done

mkdir -p outputs
stage=$(mktemp -d outputs/.linux-build.XXXXXX)
trap 'rm -rf "$stage"' EXIT
install -Dm755 "$bin" "$stage/iolit/bin/zapretd"
install -m755 "$target_dir/$target/release/iolitctl" "$stage/iolit/bin/"
mkdir "$stage/iolit/completions"
for shell in bash zsh fish; do
    "$target_dir/$target/release/iolitctl" completions "$shell" > "$stage/iolit/completions/iolitctl.$shell"
done
mkdir "$stage/iolit/man"
"$target_dir/$target/release/iolitctl" __man | gzip -9n > "$stage/iolit/man/iolitctl.1.gz"
catalog=contracts/golden/flowseal-2.0.0
cargo run --locked -p zbuild --target-dir "$target_dir" -- prepare-linux --out "$stage/iolit/runtime/linux" --nfqws "$PWD/work/nfqws2"
install -m755 work/nfqws2 "$stage/iolit/runtime/linux/bin/nfqws2"
install -m644 LICENSE "$stage/iolit/"
cp -R licenses "$stage/iolit/"
install -m644 "$catalog/LICENSE-flowseal.txt" "$stage/iolit/licenses/"
if [ "$with_gui" = 1 ]; then
    sh scripts/build_linux_gui.sh
    install -m755 "$target_dir/x86_64-unknown-linux-gnu/release/zapret-desktop" "$stage/iolit/bin/iolit-gui"
    install -Dm644 packaging/linux/gui/io.zapret.desktop.desktop "$stage/iolit/gui/io.zapret.desktop.desktop"
    install -m644 src-tauri/icons/128x128.png "$stage/iolit/gui/iolit.png"
fi
install -m755 packaging/linux/install.sh "$stage/iolit/"
cp -R packaging/linux/init "$stage/iolit/"
printf '%s\n' x86_64 > "$stage/iolit/ARCH"
printf '%s\n' "$version" > "$stage/iolit/VERSION"
(cd "$stage/iolit" && find . -type f ! -name SHA256SUMS -print | LC_ALL=C sort | xargs sha256sum > SHA256SUMS)
archive=iolit-linux-x86_64-development.tar.gz
tar --owner=0 --group=0 -C "$stage" -czf "$stage/$archive" iolit
mv "$stage/$archive" "outputs/$archive"
echo "Development service archive: outputs/$archive"
