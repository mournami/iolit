#!/bin/sh
# Read installed engine state and compare fixed HTTPS targets without changing it.
set -eu
if [ "${1:-}" = --help ]; then
    echo 'Usage: sudo sh scripts/diagnose_linux_network.sh [media-host.googlevideo.com|media-host.sndcdn.com]'
    echo 'Prints service/queue state and HTTPS results. Does not change strategy, DNS or firewall.'
    exit 0
fi
[ "$#" -le 1 ] || { echo 'Pass at most one media hostname.' >&2; exit 1; }
media=${1:-}
if [ -n "$media" ]; then
    case "$media" in
        *[!a-zA-Z0-9.-]*|.*|-*) echo 'Invalid media hostname.' >&2; exit 1 ;;
    esac
    case "$media" in
        *.googlevideo.com|*.sndcdn.com) ;;
        *) echo 'Media hostname must end in .googlevideo.com or .sndcdn.com.' >&2; exit 1 ;;
    esac
fi
[ "$(id -u)" = 0 ] || { echo 'Run with sudo to read queue and engine state.' >&2; exit 1; }
for tool in curl jq nft pgrep; do
    command -v "$tool" >/dev/null || { echo "Missing tool: $tool" >&2; exit 1; }
done
ctl=/opt/iolit/bin/iolitctl
[ -x "$ctl" ] || { echo 'Installed iolitctl not found.' >&2; exit 1; }

echo '=== Installed service ==='
snapshot=$("$ctl" status --json)
printf '%s\n' "$snapshot" | jq '{ok, error, version: .data.version, service: .data.service, operation: .data.operation | {busy, stage, error}}'
if ! printf '%s\n' "$snapshot" | jq -e '.ok and .data.service.running' >/dev/null; then
    echo 'Обход выключен. Для диагностики движка выполните sudo /opt/iolit/bin/iolitctl on и повторите команду.' >&2
    exit 1
fi
echo '=== SoundCloud user domain ==='
"$ctl" domains list --json | jq '{ok, error, soundcloud_in_saved_list: (.data // [] | index("soundcloud.com") != null)}'
if [ -r /run/iolit-nfqws/user-domains.txt ]; then
    if grep -qx 'soundcloud.com' /run/iolit-nfqws/user-domains.txt; then
        echo 'soundcloud_in_engine_copy=true'
    else
        echo 'soundcloud_in_engine_copy=false'
    fi
    stat -c 'engine_list_mode=%a modified=%y' /run/iolit-nfqws/user-domains.txt
else
    echo 'engine_list_unreadable=true'
fi
echo '=== Running engine user-list arguments ==='
for pid in $(pgrep -x nfqws || true) $(pgrep -x nfqws2 || true); do
    case "$(readlink "/proc/$pid/exe" 2>/dev/null || true)" in
        /opt/iolit/runtime/linux/bin/nfqws|/opt/iolit/runtime/linux/bin/nfqws2)
            tr '\000' '\n' < "/proc/$pid/cmdline" | grep -F -- 'user-domains.txt' || true
            ;;
    esac
done
echo '=== nftables before requests ==='
nft list table inet iolit || true
echo '=== Connection accounting ==='
cat /proc/sys/net/netfilter/nf_conntrack_acct || true
queue() {
    if [ -r /proc/net/netfilter/nfnetlink_queue ]; then
        awk '$1 == 200 { found=1; printf "queue=%s pending=%s kernel_dropped=%s userspace_dropped=%s sequence=%s\n", $1, $3, $6, $7, $8 } END { if (!found) print "queue_200_missing=true" }' /proc/net/netfilter/nfnetlink_queue
    else
        echo 'Cannot read nfnetlink_queue.'
    fi
}
echo '=== Queue before requests ==='
queue
echo '=== curl capabilities ==='
curl --version
probe() {
    label=$1
    shift
    printf '\n--- %s ---\n' "$label"
    code=0
    curl -q --noproxy '*' --proto '=https' --proto-redir '=https' \
        --location --max-redirs 3 --connect-timeout 4 --max-time 10 \
        --silent --show-error --output /dev/null \
        --write-out 'http=%{http_code} ip=%{remote_ip} tls=%{time_appconnect}s total=%{time_total}s bytes=%{size_download} speed=%{speed_download}B/s\n' \
        "$@" || code=$?
    printf 'curl_exit=%s\n' "$code"
    queue
}
probe 'Internet / IPv4 / TCP' -4 --http1.1 'https://www.gstatic.com/generate_204'
probe 'YouTube page / IPv4 / TCP' -4 --http1.1 'https://www.youtube.com/'
probe 'SoundCloud / IPv4 / TCP / TLS 1.2' -4 --http1.1 --tlsv1.2 --tls-max 1.2 'https://soundcloud.com/'
probe 'SoundCloud / IPv4 / TCP / TLS 1.3' -4 --http1.1 --tlsv1.3 --tls-max 1.3 'https://soundcloud.com/'
probe 'YouTube page / IPv6 / TCP' -6 --http1.1 'https://www.youtube.com/'
probe 'SoundCloud / IPv6 / TCP' -6 --http1.1 'https://soundcloud.com/'
if curl --version | grep -qw HTTP3; then
    probe 'YouTube page / IPv4 / QUIC' -4 --http3-only 'https://www.youtube.com/'
    probe 'SoundCloud / IPv4 / QUIC' -4 --http3-only 'https://soundcloud.com/'
else
    echo 'QUIC not tested: this curl has no HTTP3 support.'
fi
if [ -n "$media" ]; then
    probe 'Media host / IPv4 / TCP (HTTP errors may be normal at /)' -4 --http1.1 "https://$media/"
    probe 'Media host / IPv6 / TCP (HTTP errors may be normal at /)' -6 --http1.1 "https://$media/"
fi
echo '=== Queue after requests ==='
queue
echo '=== nftables after requests ==='
nft list table inet iolit || true
echo '=== User-list reload / engine errors ==='
if [ -r /var/lib/iolit/engine.log ]; then
    tail -n 1000 /var/lib/iolit/engine.log | grep -Ei 'user-domains|cannot access hostlist|permission denied|message too long' | tail -n 12 || true
fi
echo 'HTTPS page and media-host handshakes do not confirm video/audio playback.'
echo 'No IPv6 connectivity by itself does not indicate a bypass failure.'
echo 'QUIC failure by itself can also mean that the target does not serve HTTP/3.'
