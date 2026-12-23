set -eu
export PATH=/opt/sbin:/opt/bin:/usr/sbin:/usr/bin:/sbin:/bin
# Only a POSIX root shell with an installed Entware init system qualifies.
if [ -f /etc/openwrt_release ] || [ ! -x /opt/bin/opkg ] || [ ! -x /opt/etc/init.d/rc.unslung ]; then
    echo ENTWARE=no
    exit 0
fi
printf 'ENTWARE=yes\nARCH=%s\nROOT=%s\n' "$(uname -m)" "$(id -u)"
model=Entware
if [ -r /proc/device-tree/model ]; then model=$(tr -d '\000\r\n' </proc/device-tree/model | cut -c1-96); fi
printf 'MODEL=%s\nRELEASE=%s\n' "$model" "$(uname -r)"
printf 'TOOLS='
for tool in flock sha256sum tar df nohup mktemp chown chmod readlink grep awk; do
    command -v "$tool" >/dev/null 2>&1 || printf '%s ' "$tool"
done
printf '\n'
if grep -q '^nobody:' /etc/passwd; then echo NOBODY=yes; fi
if nft list tables >/dev/null 2>&1; then
    if [ -d /sys/module/nft_queue ]; then echo FIREWALL=nft; fi
elif iptables -w -t mangle -L -n >/dev/null 2>&1 &&
    grep -qx NFQUEUE /proc/net/ip_tables_targets 2>/dev/null &&
    grep -qx connbytes /proc/net/ip_tables_matches 2>/dev/null; then
    echo FIREWALL=iptables
fi
if [ -r /proc/net/netfilter/nfnetlink_queue ]; then echo QUEUE_MODULES=yes; fi
printf 'FLASH_KIB=%s\n' "$(df -Pk /opt | tail -n 1 | awk '{print $4}')"
printf 'TMP_KIB=%s\n' "$(df -Pk /tmp | tail -n 1 | awk '{print $4}')"
printf 'MEM_KIB=%s\n' "$(awk '/^MemAvailable:/ {print $2}' /proc/meminfo)"
printf 'CONFLICT='
for link in /proc/[0-9]*/exe; do
    exe=$(readlink "$link" 2>/dev/null || true)
    case "${exe##*/}" in
        nfqws|nfqws2|byedpi|ciadpi)
            [ "$exe" = "$(readlink -f /opt/iolit/runtime/linux/bin/nfqws2 2>/dev/null || true)" ] || printf '%s ' "${exe##*/}" ;;
    esac
done
printf '\n'
if [ -d /opt/etc/iolit ]; then echo SAVED=yes; fi
if [ -x /opt/iolit/bin/iolitctl ] && [ -f /opt/iolit/.entware-v1 ] && [ "$(readlink /opt/etc/init.d/S97iolit || true)" = /opt/iolit/init/S97iolit ]; then
    printf 'INSTALLED=%s\n' "$(cat /opt/iolit/VERSION 2>/dev/null || echo unknown)"
elif [ -e /opt/iolit ] || [ -L /opt/iolit ] || [ -e /opt/etc/init.d/S97iolit ] || [ -L /opt/etc/init.d/S97iolit ]; then
    echo OCCUPIED=yes
fi
if [ ! -f /opt/iolit/.entware-v1 ]; then
    for cmd in iptables ip6tables; do
        if "$cmd" -w -t mangle -S 2>/dev/null | grep -Eq '^-N IOLIT_(POST|PRE)$'; then echo OCCUPIED=yes; fi
    done
    if nft list table inet iolit >/dev/null 2>&1; then echo OCCUPIED=yes; fi
    if awk '$1 == 200 {found=1} END {exit !found}' /proc/net/netfilter/nfnetlink_queue 2>/dev/null; then echo OCCUPIED=yes; fi
fi
if [ -w /opt ] && [ -w /opt/etc/init.d ] && [ ! -L /opt/etc/iolit ]; then echo WRITABLE=yes; fi
if [ -w /run ] && { [ -w /var/lib ] || [ -w /var ]; } &&
   { { [ ! -e /var/lib/iolit ] && [ ! -L /var/lib/iolit ]; } || [ "$(readlink /var/lib/iolit || true)" = /opt/etc/iolit ]; }; then
    echo LEGACY_PATHS=yes
fi
