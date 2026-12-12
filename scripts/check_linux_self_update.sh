#!/bin/sh
# Self-update acceptance check for a clean disposable systemd host (CI):
# sudo sh scripts/check_linux_self_update.sh OUT, with OUT made by
# scripts/build_linux_test_updates.sh. The service downloads and verifies
# updates on its own; this puts the files where a download leaves them and
# tests the rest: the offer, «Обновить» (iolitctl update), the apply outside
# the service's sandbox, the rollback of a version that cannot start, and the
# .deb path.
set -eu
[ "$(id -u)" = 0 ] || { echo 'Run on a disposable systemd host with sudo' >&2; exit 1; }
test -d /run/systemd/system
out=$(realpath "${1:?Pass the folder from build_linux_test_updates.sh}")
v=$(sed -n 1p "$out/versions")
next=$(sed -n 2p "$out/versions")
after=$(sed -n 3p "$out/versions")
updates=/var/lib/iolit/updates
manifest=app-manifest-linux-x86_64.json

report() {
    result=$?
    trap - EXIT
    if [ "$result" -ne 0 ]; then
        iolitctl status --json 2>/dev/null | jq '.data | {version, app}' || true
        systemctl status iolit --no-pager || true
        journalctl -u iolit -u iolit-update --no-pager -n 120 || true
        ls -la "$updates" || true
    fi
}
trap report EXIT

state() { iolitctl status --json 2>/dev/null | jq -r ".data.$1 // empty"; }
wait_for() { # seconds jq-expression
    for _ in $(seq "$1"); do
        if iolitctl status --json 2>/dev/null | jq -e ".ok and ($2)" >/dev/null; then return 0; fi
        sleep 1
    done
    echo "Timed out waiting for: $2" >&2
    return 1
}
# Waits for the new version; stops early when the service reports that
# the update failed.
gone() { # path
    for _ in $(seq 30); do
        [ -e "$1" ] || return 0
        sleep 1
    done
    echo "Still there after 30 s: $1" >&2
    return 1
}
installed() {
    wait_for 180 ".data.version == \"$1\" or ((.data.app.error // \"\") | contains(\"не установилось\") or contains(\"установщик\"))"
    test "$(state version)" = "$1"
}
# Leaves an update where the service's download would, and restarts the
# service so it offers it.
offer() { # folder version file name-in-updates
    install -d -m700 "$updates"
    install -m600 "$1/$manifest" "$updates/$manifest"
    install -m600 "$1/$3" "$updates/$4"
    systemctl restart iolit
    wait_for 30 ".data.app.available == \"$2\""
}

echo "== archive: install $v"
sh "$out/a/iolit/install.sh"
wait_for 10 ".data.version == \"$v\""

echo "== archive: offer and install $next"
offer "$out/b" "$next" "Iolit-$next-linux-x86_64.tar.gz" update.tar.gz
iolitctl update
installed "$next"
test "$(cat /opt/iolit/VERSION)" = "$next"
test "$(cat /opt/iolit/.init-system)" = systemd
# The download is gone once the version it offered runs.
wait_for 10 '.data.app.available == null'
# The new service answers before the update process has cleaned up.
gone "$updates/update.tar.gz"
gone /opt/.iolit-transaction
journalctl -u iolit-update --no-pager | grep -q "Ставим Iolit $next"

echo "== archive: $after cannot start, $next comes back and says why"
offer "$out/c" "$after" "Iolit-$after-linux-x86_64.tar.gz" update.tar.gz
iolitctl update
wait_for 240 '(.data.app.error // "") | contains("Обновление не установилось")'
wait_for 30 ".data.version == \"$next\" and .data.service.installed"
test "$(cat /opt/iolit/VERSION)" = "$next"
test ! -e "$updates/applying"

echo "== archive: a changed download is refused"
sh "$out/a/iolit/install.sh"
wait_for 10 ".data.version == \"$v\""
offer "$out/b" "$next" "Iolit-$next-linux-x86_64.tar.gz" update.tar.gz
printf 'tampered' >> "$updates/update.tar.gz"
if iolitctl update; then :; fi
sleep 5
test "$(state version)" = "$v"
test "$(cat /opt/iolit/VERSION)" = "$v"

sh /opt/iolit/install.sh --uninstall

echo "== deb: install $v, update to $next"
apt-get install -y "$out/a.deb"
systemctl start iolit
wait_for 30 ".data.version == \"$v\""
test "$(cat /usr/lib/iolit/PACKAGE)" = deb
offer "$out/b" "$next" "Iolit-$next-linux-x86_64.deb" update.deb
iolitctl update
installed "$next"
dpkg-query -W -f='${Version}\n' iolit | grep -q "^$next"
# The new service answers while the update's dpkg is still finishing: wait for its lock.
apt-get -o DPkg::Lock::Timeout=120 remove -y iolit
echo "Self-update checks passed: $v -> $next (archive and .deb), rollback from $after"
