#!/bin/sh
# Disposable OpenWrt VM: same-version reinstall and rejection of tampered files.
set -eu
umask 077
cd "$(dirname "$0")/.."
archive=${1:-outputs/openwrt-ci/iolit-openwrt-aarch64-development.tar.gz}
test -f "$archive"
ssh_vm() { ssh -p 2222 -o ConnectTimeout=10 root@127.0.0.1 "$@"; }
ssh_vm 'test -f /etc/openwrt_release && test "$(cat /sys/class/net/eth1/address)" = 52:54:00:12:34:57 && test -x /opt/iolit/bin/zapretd'
stage=$(mktemp -d work/openwrt-vm/reinstall.XXXXXX)
trap 'rm -rf "$stage"' EXIT
save() {
    ssh_vm 'iolitctl status --json' > "$stage/$1-status.json"
    ssh_vm 'iolitctl domains list --json' > "$stage/$1-domains.json"
}
save before
python3 - "$stage/before-status.json" "$archive" <<'PY'
import json, sys, tarfile
s = json.load(open(sys.argv[1]))
with tarfile.open(sys.argv[2]) as tar:
    version = tar.extractfile('iolit/VERSION').read(64).decode('ascii').strip()
assert s.get('ok') and s['data']['version'] == version, 'Expected the same installed and packaged version'
assert not s['data']['operation']['busy'], 'Wait for selection/check to finish'
PY
ssh_vm 'mkdir -p /tmp/iolit-reinstall-check; cat > /tmp/iolit-reinstall-check/archive.tar.gz' < "$archive"
ssh_vm 'sh -s' <<'GUEST'
set -eu
cd /tmp/iolit-reinstall-check
tar -xzf archive.tar.gz
test "$(cat iolit/VERSION)" = "$(cat /opt/iolit/VERSION)"
test "$(cat iolit/ARCH)" = aarch64
echo '=== Reinstall verified package over the running installation ==='
sh iolit/install.sh
GUEST
save reinstalled
ssh_vm 'sh -s' <<'GUEST'
set -eu
cd /tmp/iolit-reinstall-check
bad=$(mktemp -d /tmp/iolit-bad.XXXXXX)
trap 'rm -rf "$bad"' EXIT
cp -R iolit/. "$bad/"
printf 'checksum-test' >> "$bad/bin/zapretd"
installed_hash=$(sha256sum /opt/iolit/bin/zapretd)
echo '=== Expected failure: tampered package, original checksums ==='
if sh "$bad/install.sh"; then
    echo 'FAIL: damaged payload was accepted' >&2
    exit 1
fi
test -x /opt/iolit/bin/zapretd
test "$installed_hash" = "$(sha256sum /opt/iolit/bin/zapretd)"
GUEST
save rejected
python3 - "$stage" <<'PY'
import json, sys
from pathlib import Path
root = Path(sys.argv[1])
def load(phase):
    status = json.loads((root / f'{phase}-status.json').read_text())
    domains = json.loads((root / f'{phase}-domains.json').read_text())
    assert status.get('ok') and domains.get('ok'), f'{phase}: IPC failed'
    s = status['data']
    return (s['version'], s['service']['running'], s['service']['strategy'],
            s.get('youtube_ws'), s.get('auto_switch'), sorted(domains['data']))
before = load('before')
for phase in ('reinstalled', 'rejected'):
    assert load(phase) == before, f'{phase}: saved state/domain list changed'
    print(f'{phase}: version, enabled state, strategy, video mode and sites preserved')
print('OpenWrt same-version reinstall and checksum rejection check passed.')
PY
ssh_vm 'iolitctl status'
