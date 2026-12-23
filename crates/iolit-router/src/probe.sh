set -eu
if [ ! -f /etc/openwrt_release ]; then printf 'OPENWRT=no\n'; exit 0; fi
. /etc/openwrt_release
printf 'OPENWRT=yes\nRELEASE=%s\nARCH=%s\n' "$DISTRIB_RELEASE" "$(uname -m)"
printf 'MODEL=%s\n' "$(cat /tmp/sysinfo/model 2>/dev/null || echo OpenWrt)"
printf 'ROOT=%s\n' "$(id -u)"
printf 'TOOLS='
for tool in nft fw4 flock sha256sum tar df modprobe uci; do command -v "$tool" >/dev/null 2>&1 || printf '%s ' "$tool"; done
printf '\n'
printf 'PACKAGE_MANAGER='
if command -v apk >/dev/null; then echo apk; elif command -v opkg >/dev/null; then echo opkg; else echo missing; fi
flash=/
[ ! -d /opt ] || flash=/opt
printf 'FLASH_KIB=%s\n' "$(df -Pk "$flash" | tail -n 1 | awk '{print $4}')"
printf 'TMP_KIB=%s\n' "$(df -Pk /tmp | tail -n 1 | awk '{print $4}')"
printf 'MEM_KIB=%s\n' "$(awk '/^MemAvailable:/ {print $2}' /proc/meminfo)"
printf 'OFFLOAD=%s%s\n' "$(uci -q get firewall.@defaults[0].flow_offloading || true)" "$(uci -q get firewall.@defaults[0].flow_offloading_hw || true)"
printf 'CONFLICT='
for link in /proc/[0-9]*/exe; do
  exe=$(readlink "$link" 2>/dev/null || true)
  case "${exe##*/}" in
    nfqws|nfqws2|byedpi|ciadpi)
      [ "$exe" = /opt/iolit/runtime/linux/bin/nfqws2 ] || printf '%s ' "${exe##*/}" ;;
  esac
done
printf '\n'
if [ -x /opt/iolit/bin/iolitctl ]; then
  printf 'INSTALLED=%s\n' "$(cat /opt/iolit/VERSION 2>/dev/null || echo unknown)"
fi
# A previous uninstall can leave settings behind. Preserve them on restore.
if [ -d /etc/iolit ]; then echo SAVED=yes; fi
modules="/lib/modules/$(uname -r)"
if [ -f "$modules/nft_queue.ko" ] && [ -f "$modules/nfnetlink_queue.ko" ]; then
  echo QUEUE_MODULES=yes
fi
