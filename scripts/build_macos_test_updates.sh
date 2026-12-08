#!/bin/sh
# Builds test updates for scripts/check_macos_self_update.sh, signed with a
# throwaway key: the service in them trusts only that key, so they are never
# published. Needs outputs/iolit-macos-arm64-development.tar.gz and
# outputs/Iolit-<version>-macos-arm64.zip from build_macos.sh --gui. Changes
# Cargo.toml, Cargo.lock and the public key in this checkout and puts them
# back at the end; run it after everything else in CI.
#
# OUT gets:
#   a/          service archive of the current version V (install it first)
#   b/          V+1 app zip and its signed manifest
#   c/          V+2 app zip whose service cannot start, and its manifest
set -eu
out=${1:?usage: build_macos_test_updates.sh OUT}
mkdir -p "$out"
out=$(cd "$out" && pwd)
cd "$(dirname "$0")/.."
export LC_ALL=C
base=outputs/iolit-macos-arm64-development.tar.gz
v0=$(python3 -c 'import tomllib; print(tomllib.load(open("Cargo.toml", "rb"))["workspace"]["package"]["version"])')
app_zip="outputs/Iolit-$v0-macos-arm64.zip"
test -f "$base"
test -f "$app_zip"
rm -rf "${out:?}"/*
restore() { git checkout -- Cargo.toml Cargo.lock resources/bundle-public-key.txt; }
trap restore EXIT

ZAPRET_BUNDLE_SIGNING_KEY=$(head -c 32 /dev/urandom | base64)
export ZAPRET_BUNDLE_SIGNING_KEY
# Its own target folder keeps test-key binaries out of the build cache.
export CARGO_TARGET_DIR="$PWD/work/test-updates-target"
cargo run -q -p zbuild --locked -- public-key > resources/bundle-public-key.txt

set_version() {
    python3 - "$1" <<'PY'
import re, sys
text = open("Cargo.toml").read()
start = text.index("[workspace.package]")
head, tail = text[:start], text[start:]
tail = re.sub(r'(?m)^version = "[^"]*"', f'version = "{sys.argv[1]}"', tail, count=1)
open("Cargo.toml", "w").write(head + tail)
PY
    cargo update -q --workspace --offline
}
service() {
    cargo build -q --release -p zapretd
    cp "$CARGO_TARGET_DIR/release/zapretd" "$1"
}
# Puts a service and version into an unpacked service folder.
patch_service() { # folder version zapretd
    install -m755 "$3" "$1/bin/zapretd"
    printf '%s\n' "$2" > "$1/VERSION"
    (cd "$1" && find . -type f ! -name SHA256SUMS -print | sort | xargs shasum -a 256 > SHA256SUMS)
}
# The checked app with another service and version, zipped as released.
app() { # version zapretd out-dir
    stage=$(mktemp -d)
    ditto -x -k "$app_zip" "$stage"
    patch_service "$stage/Iolit.app/Contents/Resources/service" "$1" "$2"
    codesign --force --deep -s - "$stage/Iolit.app"
    mkdir -p "$3"
    ditto -c -k --keepParent "$stage/Iolit.app" "$3/Iolit-$1-macos-arm64.zip"
    rm -rf "$stage"
}

v=$v0
next=$(echo "$v" | awk -F. '{ $NF += 1; print }' OFS=.)
after=$(echo "$next" | awk -F. '{ $NF += 1; print }' OFS=.)
service "$out/zapretd-$v"
set_version "$next"
service "$out/zapretd-$next"
printf '#!/bin/sh\necho "test: this service never starts" >&2\nexit 1\n' > "$out/zapretd-broken"
chmod 755 "$out/zapretd-broken"

mkdir -p "$out/a"
tar -xzf "$base" -C "$out/a"
patch_service "$out/a/iolit" "$v" "$out/zapretd-$v"
app "$next" "$out/zapretd-$next" "$out/b"
cargo run -q -p zbuild -- app-release-macos --dir "$out/b" --arch arm64 --version "$next"
app "$after" "$out/zapretd-broken" "$out/c"
cargo run -q -p zbuild -- app-release-macos --dir "$out/c" --arch arm64 --version "$after"
printf '%s\n%s\n%s\n' "$v" "$next" "$after" > "$out/versions"
echo "Test updates in $out: $v -> $next, broken $after"
