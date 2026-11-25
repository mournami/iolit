#!/bin/sh
# Download a pinned upstream release and extract its static x86_64 nfqws.
set -eu
cd "$(dirname "$0")/.."
mkdir -p work
archive=work/zapret-v72.13.tar.gz
if [ ! -f "$archive" ]; then
    curl -fL --retry 2 https://github.com/bol-van/zapret/releases/download/v72.13/zapret-v72.13.tar.gz -o "$archive.part"
    mv "$archive.part" "$archive"
fi
printf '%s\n' '25c74e6c5f48963fa244c2955e76694a07c39447245a0457e2efdc74b3317e68  work/zapret-v72.13.tar.gz' | sha256sum -c -
python3 - "$archive" <<'PY'
import os
from pathlib import Path, PurePosixPath
import sys
import tarfile

with tarfile.open(sys.argv[1], "r:gz") as archive:
    matches = [
        member for member in archive.getmembers()
        if member.isfile()
        and PurePosixPath(member.name).parts[-3:] == ("binaries", "linux-x86_64", "nfqws")
    ]
    if len(matches) != 1:
        raise SystemExit("Expected exactly one upstream Linux x86_64 nfqws")
    payload = archive.extractfile(matches[0]).read()
    if payload[:5] != b"\x7fELF\x02" or payload[18:20] != b"\x3e\x00":
        raise SystemExit("Expected an x86_64 ELF binary")
    pending = Path("work/nfqws.part")
    pending.write_bytes(payload)
    pending.chmod(0o755)
    os.replace(pending, "work/nfqws")
PY
file work/nfqws
echo 'Prepared upstream v72.13: work/nfqws'
