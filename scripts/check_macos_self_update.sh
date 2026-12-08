#!/bin/sh
# Self-update acceptance check for a disposable Mac (CI):
# sudo sh scripts/check_macos_self_update.sh OUT, with OUT made by
# scripts/build_macos_test_updates.sh. The service downloads and verifies
# updates on its own; this puts the files where a download leaves them and
# tests the rest: the offer, «Обновить» (iolitctl update), the apply outside
# the launchd job, the rollback of a version that cannot start and a changed
# download. The window's own app swap needs a desktop session and is not
# covered here.
set -eu
[ "$(id -u)" = 0 ] || { echo 'Run on a disposable Mac with sudo' >&2; exit 1; }
out=$(cd "${1:?Pass the folder from build_macos_test_updates.sh}" && pwd)
v=$(sed -n 1p "$out/versions")
next=$(sed -n 2p "$out/versions")
after=$(sed -n 3p "$out/versions")
updates=/Library/Caches/Iolit
manifest=app-manifest-macos-arm64.json
ctl=/usr/local/bin/iolitctl

report() {
    result=$?
    trap - EXIT
    if [ "$result" -ne 0 ]; then
        "$ctl" --json status 2>/dev/null | jq '.data | {version, app}' || true
        launchctl print system/app.iolit.service | head -30 || true
        tail -n 120 /var/log/iolit.log || true
        cat "$updates/apply.log" 2>/dev/null || true
        ls -la "$updates" || true
    fi
}
trap report EXIT

state() { "$ctl" --json status 2>/dev/null | jq -r ".data.$1 // empty"; }
wait_for() { # seconds jq-expression
    for _ in $(seq "$1"); do
        if "$ctl" --json status 2>/dev/null | jq -e ".ok and ($2)" >/dev/null; then return 0; fi
        sleep 1
    done
    echo "Timed out waiting for: $2" >&2
    return 1
}
installed() {
    wait_for 180 ".data.version == \"$1\" or ((.data.app.error // \"\") | contains(\"не установилось\") or contains(\"установщик\"))"
    test "$(state version)" = "$1"
}
# Leaves an update where the service's download would, and restarts the
# service so it offers it.
offer() { # folder version
    install -d -m755 "$updates"
    install -m644 "$1/$manifest" "$updates/$manifest"
    install -m644 "$1/Iolit-$2-macos-arm64.zip" "$updates/update.zip"
    launchctl kickstart -k system/app.iolit.service
    wait_for 30 ".data.app.available == \"$2\""
}

echo "== install $v"
sh "$out/a/iolit/install.sh"
wait_for 10 ".data.version == \"$v\""

echo "== offer and install $next"
offer "$out/b" "$next"
"$ctl" update
installed "$next"
test "$(cat /Library/Iolit/VERSION)" = "$next"
wait_for 10 '.data.app.available == null'
test ! -e "$updates/update.zip"
test ! -e /Library/.iolit-transaction
test ! -e "$updates/stage"
grep -q "Ставим Iolit $next" "$updates/apply.log"

echo "== $after cannot start, $next comes back and says why"
offer "$out/c" "$after"
"$ctl" update
wait_for 240 '(.data.app.error // "") | contains("Обновление не установилось")'
wait_for 30 ".data.version == \"$next\""
test "$(cat /Library/Iolit/VERSION)" = "$next"
test ! -e "$updates/applying"

echo "== a changed download is refused"
sh "$out/a/iolit/install.sh"
wait_for 10 ".data.version == \"$v\""
offer "$out/b" "$next"
printf 'tampered' >> "$updates/update.zip"
if "$ctl" update; then :; fi
sleep 5
test "$(state version)" = "$v"
test "$(cat /Library/Iolit/VERSION)" = "$v"

sh /Library/Iolit/install.sh --uninstall --purge
rm -rf "$updates"
echo "Self-update checks passed: $v -> $next, rollback from $after"
