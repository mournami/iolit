#!/bin/sh
# Download the pinned zapret2 release and extract one of its static nfqws2
# builds: x86_64 (default, work/nfqws2), aarch64 or armv7 (work/nfqws2-<arch>).
# v1.0.7 is the build Flowseal 2.0.0 ships as winws2.exe on Windows.
set -eu
cd "$(dirname "$0")/.."
arch=${1:-x86_64}
case "$arch" in
    x86_64) folder=linux-x86_64 out=work/nfqws2 ;;
    aarch64) folder=linux-arm64 out=work/nfqws2-aarch64 ;;
    armv7) folder=linux-arm out=work/nfqws2-armv7 ;;
    *) echo "usage: fetch_linux_engine.sh [x86_64|aarch64|armv7]" >&2; exit 1 ;;
esac
mkdir -p work
archive=work/zapret2-v1.0.7.tar.gz
if [ ! -f "$archive" ]; then
    curl -fL --retry 2 https://github.com/bol-van/zapret2/releases/download/v1.0.7/zapret2-v1.0.7.tar.gz -o "$archive.part"
    mv "$archive.part" "$archive"
fi
printf '%s\n' '547a5dce3f4820721a425680ea3f7f3971b7e9c772b8c795dd2d623148da0928  work/zapret2-v1.0.7.tar.gz' | sha256sum -c -
python3 - "$archive" "$folder" "$out" <<'PY'
import hashlib
import os
from pathlib import Path, PurePosixPath
import sys
import tarfile

# From the release's sha256sum.txt. ELF class and machine: 2/0x3e x86_64,
# 2/0xb7 aarch64, 1/0x28 32-bit ARM.
EXPECTED = {
    "linux-x86_64": ("4bb2634f0266bcc3cbe5988f4fc8c5e824649dd11edc418e71a415096c2505b0", 2, 0x3E),
    "linux-arm64": ("ca522241267acc290259bce7ef8c99a2f37c5665d63c9f37226f9d14b9805243", 2, 0xB7),
    "linux-arm": ("788f5a3343d66b66651c2943ca1dd19ddc79e9d1bdbd3474eff5478094a4fb4f", 1, 0x28),
}
folder, out = sys.argv[2], sys.argv[3]
digest, elf_class, machine = EXPECTED[folder]
with tarfile.open(sys.argv[1], "r:gz") as archive:
    matches = [
        member for member in archive.getmembers()
        if member.isfile()
        and PurePosixPath(member.name).parts[-3:] == ("binaries", folder, "nfqws2")
    ]
    if len(matches) != 1:
        raise SystemExit(f"Expected exactly one upstream {folder} nfqws2")
    payload = archive.extractfile(matches[0]).read()
    if payload[:4] != b"\x7fELF" or payload[4] != elf_class or int.from_bytes(payload[18:20], "little") != machine:
        raise SystemExit(f"Expected a {folder} ELF binary")
    if hashlib.sha256(payload).hexdigest() != digest:
        raise SystemExit("nfqws2 does not match the release checksum")
    pending = Path(out + ".part")
    pending.write_bytes(payload)
    pending.chmod(0o755)
    os.replace(pending, out)
PY
if command -v file >/dev/null; then file "$out"; fi
echo "Prepared upstream zapret2 v1.0.7: $out"
