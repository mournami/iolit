#!/bin/sh
# Read-only inventory for an owner's OpenWrt or Entware POSIX shell.
# No active probes, package manager calls, rule dumps or module loading.
set -u
export LC_ALL=C
flag() {
    label=$1
    shift
    if "$@" >/dev/null 2>&1; then value=yes; else value=no; fi
    printf '%s=%s\n' "$label" "$value"
}
space() {
    df -Pk "$1" 2>/dev/null | awk 'END {if (NR>1 && $4 ~ /^[0-9]+$/) print $4; else print "unknown"}'
}
kernel=$(uname -r)
printf 'report=iolit-capabilities-v1\narch=%s\nkernel=%s\n' "$(uname -m)" "$kernel"
flag root test "$(id -u)" = 0
flag openwrt test -r /etc/openwrt_release
flag opt_opkg test -x /opt/bin/opkg
flag opt_init test -d /opt/etc/init.d
flag ndm_hooks test -d /opt/etc/ndm
flag procd test -x /sbin/procd
for tool in nft fw4 iptables ip6tables apk opkg flock modprobe; do
    flag "has_$tool" command -v "$tool"
done
for module in nfnetlink_queue nft_queue xt_NFQUEUE nf_conntrack; do
    flag "active_$module" test -d "/sys/module/$module"
    # The layout varies. A missing file does not exclude built-in support.
    found=no
    for file in "/lib/modules/$kernel/$module".ko* "/opt/lib/modules/$kernel/$module".ko*; do
        if [ -f "$file" ]; then found=yes; fi
    done
    printf 'file_%s=%s\n' "$module" "$found"
done
flag queue_interface test -r /proc/net/netfilter/nfnetlink_queue
awk '/^MemAvailable:/ {print "available_ram_kib=" $2}' /proc/meminfo 2>/dev/null
printf 'free_root_kib=%s\nfree_opt_kib=%s\nfree_tmp_kib=%s\n' "$(space /)" "$(space /opt)" "$(space /tmp)"
