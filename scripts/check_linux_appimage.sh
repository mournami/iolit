#!/bin/sh
# Inspect the actual AppImage payload without FUSE or system installation.
set -eu
image=$(realpath "${1:?Pass the AppImage path}")
version=${2:?Pass the expected release version}
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
python3 - "$image" <<'PY'
from pathlib import Path
import sys
with Path(sys.argv[1]).open('rb') as f:
    header = f.read(20)
if header[:5] != b'\x7fELF\x02' or header[8:11] != b'AI\x02' or header[18:20] != b'\x3e\x00':
    raise SystemExit('Expected an x86_64 type-2 AppImage')
PY
(cd "$stage" && "$image" --appimage-extract >/dev/null)
appdir="$stage/squashfs-root"
test "$(cat "$appdir/usr/share/iolit/VERSION")" = "$version"
test -x "$appdir/AppRun"
test -x "$appdir/usr/bin/zapret-desktop"
desktop-file-validate "$appdir/Iolit.desktop"
test -s "$appdir/usr/share/licenses/iolit/LICENSE"
test -s "$appdir/usr/share/licenses/iolit/third-party/zapret2-MIT.txt"
test -s "$appdir/usr/share/licenses/iolit/third-party/LuaJIT-MIT.txt"
ldd "$appdir/usr/bin/zapret-desktop" > "$stage/ldd.txt"
if grep -q 'not found' "$stage/ldd.txt"; then cat "$stage/ldd.txt" >&2; exit 1; fi
echo "Linux AppImage payload check passed: $version"
