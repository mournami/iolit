#!/bin/sh
# Builds zapret2's nfqws2 for macOS: the pinned release from
# resources/upstream.lock.json plus macos.patch (pf/pflog + BPF interception).
# Usage: sh engines/nfqws2-macos/build.sh OUT_FILE
# Needs clang and LuaJIT 2.1 (brew install luajit, or LUAJIT_PREFIX=...).
# LuaJIT is linked statically, so the binary needs only system libraries.
set -eu
out="$1"
here="$(cd "$(dirname "$0")" && pwd)"
root="$here/../.."
lock="$root/resources/upstream.lock.json"
url="$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["zapret2"]["linux_url"])' "$lock")"
sha="$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["zapret2"]["linux_sha256"])' "$lock")"
work="$root/work/nfqws2-macos"
archive="$root/work/$(basename "$url")"
mkdir -p "$root/work"
[ -f "$archive" ] || curl -fsSL -o "$archive" "$url"
echo "$sha  $archive" | shasum -a 256 -c - >/dev/null
rm -rf "$work" && mkdir -p "$work"
tar -xzf "$archive" -C "$work"
src="$(echo "$work"/zapret2-*/nfq2)"
(cd "$src/.." && patch -p1 --quiet < "$here/macos.patch")
prefix="${LUAJIT_PREFIX:-$(brew --prefix luajit 2>/dev/null || true)}"
[ -f "$prefix/lib/libluajit-5.1.a" ] || { echo "LuaJIT not found: set LUAJIT_PREFIX"; exit 1; }
cd "$src"
# macOS names: st_mtimespec; getentropy lives in sys/random.h.
# xcrun: the Apple toolchain with the macOS SDK, whatever clang is on PATH.
xcrun clang -std=gnu99 -O2 -mmacosx-version-min=13.0 -Wno-address-of-packed-member \
  -Dst_mtim=st_mtimespec -include sys/random.h \
  -I"$prefix/include/luajit-2.1" -o "$out" *.c crypto/*.c \
  "$prefix/lib/libluajit-5.1.a" -lz -lm
strip "$out"
echo "nfqws2 for macOS: $out"
