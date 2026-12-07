#!/bin/sh
# Exercise packet-engine lifecycle in a private network/mount/PID namespace.
set -eu
[ "$(id -u)" = 0 ] || { echo 'Run this check with sudo' >&2; exit 1; }
root=$(realpath "${1:?Pass the extracted iolit directory}")
test -x "$root/runtime/linux/bin/nfqws2"
unshare --mount --propagation private --pid --fork --kill-child --mount-proc --net sh -eu -s -- "$root" <<'CHECK'
cd "$1"
mount -t tmpfs tmpfs /run
mount -t tmpfs tmpfs /var/lib
# /sys of this network namespace: the service finds VPN tunnels there.
mount -t sysfs sysfs /sys
# The engine drops to nobody. Test the installed layout outside private home directories.
mount -t tmpfs tmpfs /opt
cp -R . /opt/iolit
chmod 755 /opt/iolit
nft add table inet iolit_test_other
"/opt/iolit/bin/zapretd" &
pid=$!
cleanup() {
    result=$?
    trap - EXIT
    if [ "$result" -ne 0 ]; then
        echo "Engine check failed with exit code $result" >&2
        if [ -f /var/lib/iolit/engine.log ]; then
            tail -n 60 /var/lib/iolit/engine.log >&2
        fi
    fi
    kill -TERM "$pid" 2>/dev/null || true
    wait "$pid" 2>/dev/null || true
    exit "$result"
}
trap cleanup EXIT
socket=/run/iolit/iolit.sock
for _ in $(seq 100); do
    [ ! -S "$socket" ] || break
    kill -0 "$pid"
    sleep 0.1
done
request() {
    reply=$(printf '%s\n' "$1" | socat -t 20 - "UNIX-CONNECT:$socket")
    printf '%s\n' "$reply" | jq 'if .data.service? then {ok, service: .data.service} else . end'
    printf '%s\n' "$reply" | jq -e "${2:-.ok}" > /dev/null
}
# Choose explicitly so this lifecycle test does not launch first-enable selection.
/opt/iolit/bin/iolitctl strategy general
/opt/iolit/bin/iolitctl on
/opt/iolit/bin/iolitctl status --json | jq -e '.ok and .data.service.running'
/opt/iolit/bin/iolitctl check --json | jq -e '.ok and (.data.busy == false) and (.data.results | length > 0)'
/opt/iolit/bin/iolitctl doctor --json | jq -e '.ok and (.data.checks | type == "array")'
/opt/iolit/bin/iolitctl strategy general
/opt/iolit/bin/iolitctl domains add cli.example.com
/opt/iolit/bin/iolitctl domains list --json | jq -e '.data | index("cli.example.com") != null'
/opt/iolit/bin/iolitctl report /run/cli-report.json
test "$(stat -c '%a' /run/cli-report.json)" = 600
jq -e '.platform == "linux" and (has("logs") | not) and (has("domains") | not)' /run/cli-report.json
nft list table inet iolit
# A VPN tunnel appears: the service restarts the engine, which leaves the
# tunnel out of the queue; once it is gone, the rules are as before.
rules() { nft list table inet iolit 2>/dev/null || true; }
ip tuntap add dev iolittest0 mode tun
for _ in $(seq 200); do
    rules | grep -qE 'oifname != (\{ )?"iolittest0"' && break
    sleep 0.1
done
rules | grep -qE 'oifname != (\{ )?"iolittest0"' || { rules; exit 1; }
rules | grep -qE 'iifname != (\{ )?"iolittest0"'
ip link delete iolittest0
for _ in $(seq 200); do
    current=$(rules)
    case $current in *iolittest0*|'') ;; *) break ;; esac
    sleep 0.1
done
# nft lists the queue rules as "queue flags bypass to 200".
rules | grep -q 'bypass to 200'
if rules | grep -q iolittest0; then rules; exit 1; fi
request '{"cmd":"snapshot"}' '.ok and .data.service.running'
request '{"cmd":"add_domain","args":{"domain":"example.com"}}'
grep -qx example.com /run/iolit-nfqws/user-domains.txt
/opt/iolit/bin/iolitctl off
if nft list table inet iolit 2>/dev/null; then exit 1; fi
# A table with the same name and a different owner must survive a failed enable.
nft add table inet iolit
request '{"cmd":"enable"}' '.ok == false'
nft list table inet iolit
nft delete table inet iolit
request '{"cmd":"enable"}'
# Kill the host service while nfqws has already dropped privileges.
old_engine=$(cat /var/lib/iolit/nfqws-*.pid)
kill -KILL "$pid"
wait "$pid" 2>/dev/null || true
"/opt/iolit/bin/zapretd" &
pid=$!
# The old socket remains until recovery and re-enable have finished.
for _ in $(seq 100); do
    reply=$(printf '%s\n' '{"cmd":"snapshot"}' | socat -t 2 - "UNIX-CONNECT:$socket" 2>/dev/null || true)
    if printf '%s\n' "$reply" | jq -e '.ok and .data.service.running' >/dev/null 2>&1; then break; fi
    kill -0 "$pid"
    sleep 0.1
done
request '{"cmd":"snapshot"}' '.ok and .data.service.running'
new_engine=$(cat /var/lib/iolit/nfqws-*.pid)
test "$old_engine" != "$new_engine"
nft list table inet iolit
nft list table inet iolit_test_other
kill -TERM "$pid"
wait "$pid"
trap - EXIT
test ! -e "$socket"
if nft list table inet iolit 2>/dev/null; then exit 1; fi
nft list table inet iolit_test_other
echo 'Linux packet engine lifecycle check passed'
CHECK
