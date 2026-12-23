#!/bin/sh
# Configure only the disposable two-interface VM, never the host network.
set -eu
ssh -p 2222 root@127.0.0.1 'sh -s' <<'GUEST'
set -eu
test -f /etc/openwrt_release
test -d /sys/class/net/eth1
test "$(cat /sys/class/net/eth0/address)" = 52:54:00:12:34:56
test "$(cat /sys/class/net/eth1/address)" = 52:54:00:12:34:57
test "$(uci get 'network.@device[0].name')" = br-lan
backup=/root/iolit-lab-before
if [ ! -d "$backup" ]; then
    mkdir "$backup"
    cp /etc/config/network /etc/config/firewall "$backup/"
fi
uci set firewall.iolit_lab_management=rule
uci set firewall.iolit_lab_management.name='Iolit lab management from QEMU gateway'
uci set firewall.iolit_lab_management.src=wan
uci set firewall.iolit_lab_management.src_ip=10.0.2.2
uci set firewall.iolit_lab_management.proto=tcp
uci set firewall.iolit_lab_management.dest_port='22 8089'
uci set firewall.iolit_lab_management.family=ipv4
uci set firewall.iolit_lab_management.target=ACCEPT
uci commit firewall
/etc/init.d/firewall restart
uci set 'network.@device[0].ports=eth1'
uci set network.lan.proto=static
uci set network.lan.ipaddr=192.168.77.1
uci set network.lan.netmask=255.255.255.0
uci set network.wan=interface
uci set network.wan.device=eth0
uci set network.wan.proto=dhcp
uci commit network
# Restart separately so SSH can finish before eth0 changes its bridge.
sh -c 'trap "" HUP; sleep 2; /etc/init.d/network restart' >/tmp/iolit-lab-network.log 2>&1 </dev/null &
echo 'Router network configured. Reconnect in a few seconds. Backup: /root/iolit-lab-before'
GUEST
