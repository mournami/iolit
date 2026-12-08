#!/bin/sh
# Builds test updates for scripts/check_linux_self_update.sh, signed with a
# throwaway key: the service in them trusts only that key, so they are never
# published. Needs the checked archive outputs/iolit-linux-x86_64-development.tar.gz
# (from build_linux.sh --gui) and fpm. Changes Cargo.toml, Cargo.lock and the
# public key in this checkout and puts them back at the end; run it after
# everything else in CI.
#
# OUT gets:
#   a/          archive of the current version V (install it first)
#   b/          V+1 archive, .deb and their signed manifest
#   c/          V+2 archive whose service cannot start, and its manifest
#   a.deb       the current version as a .deb
set -eu
out=$(realpath -m "${1:?usage: build_linux_test_updates.sh OUT}")
cd "$(dirname "$0")/.."
base=outputs/iolit-linux-x86_64-development.tar.gz
test -f "$base"
rm -rf "$out"
mkdir -p "$out"
restore() { git checkout -- Cargo.toml Cargo.lock resources/bundle-public-key.txt; }
trap restore EXIT

ZAPRET_BUNDLE_SIGNING_KEY=$(head -c 32 /dev/urandom | base64 -w0)
export ZAPRET_BUNDLE_SIGNING_KEY
# Its own target folder keeps test-key binaries out of the build cache.
export CARGO_TARGET_DIR="$PWD/work/test-updates-target"
cargo run -q -p zbuild --locked -- public-key > resources/bundle-public-key.txt

version() { python3 -c 'import tomllib; print(tomllib.load(open("Cargo.toml", "rb"))["workspace"]["package"]["version"])'; }
set_version() {
    python3 - "$1" <<'EOF'
import re, sys
text = open("Cargo.toml").read()
start = text.index("[workspace.package]")
head, tail = text[:start], text[start:]
tail = re.sub(r'(?m)^version = "[^"]*"', f'version = "{sys.argv[1]}"', tail, count=1)
open("Cargo.toml", "w").write(head + tail)
EOF
    cargo update -q --workspace --offline
}
service() {
    cargo build -q --release -p zapretd --target x86_64-unknown-linux-musl
    cp "$CARGO_TARGET_DIR/x86_64-unknown-linux-musl/release/zapretd" "$1"
}
# The checked archive with another service and version.
archive() { # version zapretd out-dir
    stage=$(mktemp -d)
    tar -xzf "$base" -C "$stage"
    install -m755 "$2" "$stage/iolit/bin/zapretd"
    printf '%s\n' "$1" > "$stage/iolit/VERSION"
    (cd "$stage/iolit" && find . -type f ! -name SHA256SUMS -print | LC_ALL=C sort | xargs sha256sum > SHA256SUMS)
    mkdir -p "$3"
    tar --owner=0 --group=0 -C "$stage" -czf "$3/Iolit-$1-linux-x86_64.tar.gz" iolit
    rm -rf "$stage"
}
deb() { # archive out-dir
    work=$(mktemp -d)
    mkdir "$work/outputs"
    cp "$1" "$work/outputs/iolit-linux-x86_64-development.tar.gz"
    mkdir "$work/scripts"
    cp scripts/package_linux_native.sh "$work/scripts/"
    (cd "$work" && sh scripts/package_linux_native.sh)
    cp "$work"/outputs/*.deb "$2/"
    rm -rf "$work"
}

v=$(version)
next=$(echo "$v" | awk -F. '{ $NF += 1; print }' OFS=.)
after=$(echo "$next" | awk -F. '{ $NF += 1; print }' OFS=.)
service "$out/zapretd-$v"
set_version "$next"
service "$out/zapretd-$next"
printf '#!/bin/sh\necho "test: this service never starts" >&2\nexit 1\n' > "$out/zapretd-broken"
chmod 755 "$out/zapretd-broken"

archive "$v" "$out/zapretd-$v" "$out/a"
tar -xzf "$out/a/Iolit-$v-linux-x86_64.tar.gz" -C "$out/a"
deb "$out/a/Iolit-$v-linux-x86_64.tar.gz" "$out"
mv "$out/Iolit-$v-linux-x86_64.deb" "$out/a.deb"
archive "$next" "$out/zapretd-$next" "$out/b"
deb "$out/b/Iolit-$next-linux-x86_64.tar.gz" "$out/b"
cargo run -q -p zbuild -- app-release-linux --dir "$out/b" --arch x86_64 --version "$next"
archive "$after" "$out/zapretd-broken" "$out/c"
cargo run -q -p zbuild -- app-release-linux --dir "$out/c" --arch x86_64 --version "$after"
printf '%s\n%s\n%s\n' "$v" "$next" "$after" > "$out/versions"
echo "Test updates in $out: $v -> $next, broken $after"
