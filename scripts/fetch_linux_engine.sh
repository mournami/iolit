#!/bin/sh
# Download the pinned zapret2 release and extract its static x86_64 nfqws2.
# v1.0.7 is the build Flowseal 2.0.0 ships as winws2.exe on Windows.
set -eu
cd "$(dirname "$0")/.."
mkdir -p work
archive=work/zapret2-v1.0.7.tar.gz
if [ ! -f "$archive" ]; then
    curl -fL --retry 2 https://github.com/bol-van/zapret2/releases/download/v1.0.7/zapret2-v1.0.7.tar.gz -o "$archive.part"
    mv "$archive.part" "$archive"
fi
printf '%s\n' '547a5dce3f4820721a425680ea3f7f3971b7e9c772b8c795dd2d623148da0928  work/zapret2-v1.0.7.tar.gz' | sha256sum -c -
python3 - "$archive" <<'PY'
import hashlib
import os
from pathlib import Path, PurePosixPath
import sys
import tarfile

# From the release's sha256sum.txt.
EXPECTED = "4bb2634f0266bcc3cbe5988f4fc8c5e824649dd11edc418e71a415096c2505b0"
with tarfile.open(sys.argv[1], "r:gz") as archive:
    matches = [
        member for member in archive.getmembers()
        if member.isfile()
        and PurePosixPath(member.name).parts[-3:] == ("binaries", "linux-x86_64", "nfqws2")
    ]
    if len(matches) != 1:
        raise SystemExit("Expected exactly one upstream Linux x86_64 nfqws2")
    payload = archive.extractfile(matches[0]).read()
    if payload[:5] != b"\x7fELF\x02" or payload[18:20] != b"\x3e\x00":
        raise SystemExit("Expected an x86_64 ELF binary")
    if hashlib.sha256(payload).hexdigest() != EXPECTED:
        raise SystemExit("nfqws2 does not match the release checksum")
    pending = Path("work/nfqws2.part")
    pending.write_bytes(payload)
    pending.chmod(0o755)
    os.replace(pending, "work/nfqws2")
PY
file work/nfqws2
echo 'Prepared upstream zapret2 v1.0.7: work/nfqws2'
