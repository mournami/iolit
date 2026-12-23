set -eu
export PATH=/opt/sbin:/opt/bin:/usr/sbin:/usr/bin:/sbin:/bin
export IOLIT_ENTWARE=1
[ "$(id -u)" = 0 ] && [ ! -f /etc/openwrt_release ] && [ -x /opt/bin/opkg ] && [ -x /opt/etc/init.d/rc.unslung ] || exit 1
base=/opt/iolit
init=/opt/etc/init.d/S97iolit
data=/opt/etc/iolit
[ ! -L "$data" ] && [ ! -L "$base" ] || exit 1
umask 077
[ ! -L "$data/install.lock" ] || exit 1
mkdir -p "$data"
chmod 700 "$data"
exec 9>"$data/install.lock"
flock -n 9
owned() {
    [ -f "$base/.entware-v1" ] && [ "$(readlink "$init")" = "$base/init/S97iolit" ] && [ -x "$init" ]
}
if [ "$1" = remove ]; then
    owned || exit 1
    "$init" stop
    if "$base/bin/iolitctl" status >/dev/null 2>&1; then exit 1; fi
    rm "$init"
    if [ "$(readlink /var/lib/iolit || true)" = "$data" ]; then rm /var/lib/iolit; fi
    rm -rf "$base"
    exit 0
fi
upgrade=no
if [ -e "$base" ] || [ -e "$init" ] || [ -L "$init" ]; then
    owned || exit 1
    upgrade=yes
fi
stage=$(mktemp -d /tmp/iolit-wizard.XXXXXX)
trap 'rm -rf "$stage"' EXIT
cat > "$stage/package.tar.gz"
printf '%s  %s\n' "$1" "$stage/package.tar.gz" | sha256sum -c - >/dev/null
cd "$stage"
tar -xzf package.tar.gz
(cd iolit && sha256sum -c SHA256SUMS >/dev/null)
[ "$(uname -m)" = "$(cat iolit/ARCH)" ]
# Never invoke the OpenWrt installer or procd on an Entware target.
rm iolit/install.sh iolit/init/iolit.init
cat > iolit/init/S97iolit <<'IOLIT_INIT'
@INIT@
IOLIT_INIT
chmod 755 iolit/init/S97iolit
touch iolit/.entware-v1
work=$(mktemp -d /opt/.iolit-install.XXXXXX)
trap 'rm -rf "$stage" "$work"' EXIT
cp -R iolit "$work/new"
chown -R 0:0 "$work/new"
chmod -R go-w,a+rX "$work/new"
chmod 755 "$work/new/bin/iolitctl" "$work/new/bin/zapretd" "$work/new/runtime/linux/bin/nfqws2"
# All replacement renames take place on the same filesystem.
if [ "$upgrade" = yes ]; then
    "$init" status
    "$init" stop
    if "$base/bin/iolitctl" status >/dev/null 2>&1; then exit 1; fi
    mv "$base" "$work/old" || { "$init" start; exit 1; }
fi
rollback() {
    trap - EXIT
    if [ -d "$base" ]; then
        "$base/init/S97iolit" stop || exit 1
        mv "$base" "$work/failed"
    fi
    if [ "$upgrade" = yes ]; then
        mv "$work/old" "$base"
        "$init" start
    else
        if [ "$(readlink "$init" || true)" = "$base/init/S97iolit" ]; then rm "$init"; fi
        if [ "$(readlink /var/lib/iolit || true)" = "$data" ]; then rm /var/lib/iolit; fi
    fi
    rm -rf "$stage" "$work"
    exit 1
}
trap rollback EXIT
mv "$work/new" "$base"
if [ "$upgrade" = no ]; then ln -s "$base/init/S97iolit" "$init"; fi
"$init" start
for n in 1 2 3 4 5 6 7 8 9 10; do
    if "$init" status && "$base/bin/iolitctl" status --json; then
        trap - EXIT
        rm -rf "$stage" "$work"
        exit 0
    fi
    sleep 1
done
exit 1
