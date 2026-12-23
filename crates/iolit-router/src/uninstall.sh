set -eu
[ -f /etc/openwrt_release ]
[ -x /opt/iolit/bin/iolitctl ]
[ "$(readlink /usr/bin/iolitctl)" = /opt/iolit/bin/iolitctl ]
sh /opt/iolit/install.sh --uninstall
[ ! -e /opt/iolit ] && [ ! -e /etc/init.d/iolit ] && [ ! -L /usr/bin/iolitctl ] || exit 1
tables=$(nft list tables)
if printf '%s\n' "$tables" | grep -qx 'table inet iolit'; then exit 1; fi
