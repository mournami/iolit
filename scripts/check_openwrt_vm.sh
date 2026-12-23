#!/bin/sh
# Disposable OpenWrt VM only. Uses its forwarded SSH port, never the host service.
set -eu
cd "$(dirname "$0")/.."
archive=${1:-outputs/iolit-openwrt-aarch64-development.tar.gz}
[ -f "$archive" ] || { echo "Missing archive: $archive" >&2; exit 1; }
ssh_vm() { ssh -p 2222 -o ConnectTimeout=10 root@127.0.0.1 "$@"; }
ssh_vm 'test -f /etc/openwrt_release && test "$(uname -m)" = aarch64 && cat /etc/openwrt_release'
# Refuse to replace an existing installation or its settings: this is a clean-VM test.
ssh_vm 'test ! -e /opt/iolit && test ! -e /etc/iolit && test ! -e /tmp/iolit-vm-check'
ssh_vm 'mkdir /tmp/iolit-vm-check'
# Avoid scp's SFTP requirement: OpenWrt normally only has Dropbear.
ssh_vm 'cat > /tmp/iolit-vm-check/archive.tar.gz' < "$archive"
ssh_vm 'sh -s' <<'GUEST'
set -eu
cd /tmp/iolit-vm-check
tar -xzf archive.tar.gz
test "$(cat iolit/ARCH)" = aarch64
(cd iolit && sha256sum -c SHA256SUMS >/dev/null)
sh iolit/install.sh
iolitctl status --json > /tmp/iolit-vm-check/initial-status.json
iolitctl status
iolitctl strategy general
iolitctl on
nft list table inet iolit
test -r /proc/net/netfilter/nfnetlink_queue
grep -Eq '^[[:space:]]*200[[:space:]]' /proc/net/netfilter/nfnetlink_queue
iolitctl domains add example.com
iolitctl domains list --json
iolitctl off
if nft list table inet iolit >/dev/null 2>&1; then
    echo 'Iolit table remained after off' >&2; exit 1
fi
/etc/init.d/iolit restart
ready=0
for attempt in 1 2 3 4 5 6 7 8 9 10; do
    if iolitctl status --json >/dev/null 2>&1; then ready=1; break; fi
    sleep 1
done
test "$ready" = 1
iolitctl domains list --json | grep -q example.com
/opt/iolit/install.sh --uninstall
test ! -e /opt/iolit
test -d /etc/iolit
if nft list table inet iolit >/dev/null 2>&1; then
    echo 'Iolit table remained after uninstall' >&2; exit 1
fi
echo 'OpenWrt VM service lifecycle check passed; settings retained in /etc/iolit.'
GUEST
