#!/bin/sh
# Run on the host. The only modified network is the disposable OpenWrt guest.
set -eu
cd "$(dirname "$0")/.."
mode=${1:-}
case "$mode" in prepare|baseline|stats|reload-firewall) ;; *) echo 'usage: check_openwrt_forward.sh prepare|baseline|stats|reload-firewall' >&2; exit 1 ;; esac
ssh_vm() { ssh -p 2222 -o ConnectTimeout=10 root@127.0.0.1 "$@"; }
ssh_vm 'test -f /etc/openwrt_release && test "$(cat /sys/class/net/eth0/address)" = 52:54:00:12:34:56 && test "$(cat /sys/class/net/eth1/address)" = 52:54:00:12:34:57'
mkdir -p work/openwrt-vm
if [ "$mode" = reload-firewall ]; then
    ssh_vm 'sh -s' <<'GUEST'
set -eu
nft list table inet iolit >/dev/null
echo 'Reloading firewall4 in the disposable router VM'
/etc/init.d/firewall reload
if ! nft list table inet iolit; then
    echo 'FAIL: firewall reload removed the Iolit table. The service must restore it.' >&2
    iolitctl status || true
    cat /proc/net/netfilter/nfnetlink_queue || true
    exit 1
fi
grep -Eq '^[[:space:]]*200[[:space:]]' /proc/net/netfilter/nfnetlink_queue
iolitctl status
echo 'Table and queue survived firewall reload. Repeat requests from the client next.'
GUEST
    exit 0
fi
if [ "$mode" = prepare ]; then
    archive=outputs/openwrt-ci/iolit-openwrt-aarch64-development.tar.gz
    test -f "$archive"
    ssh_vm 'mkdir -p /tmp/iolit-forward-check; cat > /tmp/iolit-forward-check/archive.tar.gz' < "$archive"
    ssh_vm 'sh -s' <<'GUEST'
set -eu
cd /tmp/iolit-forward-check
tar -xzf archive.tar.gz
test "$(cat iolit/ARCH)" = aarch64
(cd iolit && sha256sum -c SHA256SUMS >/dev/null)
sh iolit/install.sh
iolitctl off
iolitctl strategy general
iolitctl domains add example.com
test "$(cat /proc/sys/net/ipv4/ip_forward)" = 1
echo 'OpenWrt flow offloading configuration:'
uci -q get 'firewall.@defaults[0].flow_offloading' || true
uci -q get 'firewall.@defaults[0].flow_offloading_hw' || true
iolitctl on
iolitctl status
GUEST
fi
snapshot="work/openwrt-vm/forward-$mode.txt"
ssh_vm 'set -e; nft list table inet iolit; echo "=== NFQUEUE ==="; cat /proc/net/netfilter/nfnetlink_queue' > "$snapshot"
cat "$snapshot"
echo "Snapshot saved: $snapshot"
if [ "$mode" = prepare ] || [ "$mode" = baseline ]; then
    if [ "$mode" = prepare ]; then
        cp "$snapshot" work/openwrt-vm/forward-baseline.txt
    fi
    echo 'Now run HTTP/HTTPS requests INSIDE the client VM (MAC ...:58), then run this script with stats.'
else
    baseline=work/openwrt-vm/forward-baseline.txt
    [ -f "$baseline" ] || baseline=work/openwrt-vm/forward-prepare.txt
    python3 - "$baseline" "$snapshot" <<'PY'
from pathlib import Path
import re
import sys

def read(name):
    text = Path(name).read_text()
    generation = re.search(r'comment "(iolit:[^"]+)"', text)
    queue = next((line.split() for line in text.splitlines()
                  if line.split() and line.split()[0] == '200'), None)
    if not generation or not queue or len(queue) < 9:
        raise SystemExit(f'Missing table generation or queue 200: {name}')
    totals = {}
    for protocol in ('tcp', 'udp'):
        totals[protocol] = sum(int(m.group(1)) for line in text.splitlines()
                               if f'{protocol} ' in line
                               if (m := re.search(r'counter packets (\d+)', line)))
    return generation[1], queue, totals

a, b = read(sys.argv[1]), read(sys.argv[2])
if a[0] != b[0] or a[1][1] != b[1][1]:
    raise SystemExit('Table or engine restarted; take a new baseline before comparing.')
print('Packet counter deltas:', {p: b[2][p] - a[2][p] for p in a[2]})
for column, label in ((5, 'kernel_dropped'), (6, 'userspace_dropped'), (7, 'sequence')):
    delta = int(b[1][column]) - int(a[1][column])
    print(f'NFQUEUE {label}: {a[1][column]} -> {b[1][column]} (delta {delta})')
    if delta < 0 or (column in (5, 6) and delta > 0):
        raise SystemExit('Counter reset or queue drops detected; inspect snapshots.')
if int(b[1][7]) <= int(a[1][7]):
    raise SystemExit('No packets reached the queue since the baseline.')
print('Forwarding queue activity confirmed; this does not prove DPI bypass effectiveness.')
PY
fi
