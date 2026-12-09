#!/bin/sh
# Live check of the macOS packet engine on a real Mac, as root:
#   sudo sh scripts/check_macos_engine_root.sh outputs/iolit-macos-arm64-development.tar.gz
# Installs the archive (replacing a running Iolit and keeping its settings), then
# runs real HTTPS traffic with the bypass off and in every strategy video mode,
# runs `iolitctl check` in each, and puts the bypass back as it was.
# Set IOLIT_TEST_WIFI to the Wi-Fi service name (networksetup -listallnetworkservices)
# to also cut the network twice: it drops the connection for about 40 seconds.
# Every result line starts with PASS, FAIL or INFO; the exit status is 1 on any FAIL.
set -u
[ "$(id -u)" = 0 ] || { echo 'Run with sudo' >&2; exit 1; }
archive=${1:?Pass outputs/iolit-macos-arm64-development.tar.gz}
archive=$(cd "$(dirname "$archive")" && pwd)/$(basename "$archive")
ctl=/usr/local/bin/iolitctl
work=$(mktemp -d /tmp/iolit-root-test.XXXXXX)
fails=0

pass() { echo "PASS $*"; }
fail() { echo "FAIL $*"; fails=$((fails + 1)); }
info() { echo "INFO $*"; }

jget() { # json-path in python syntax, e.g. d["data"]["service"]["running"]
    "$ctl" --json status 2>/dev/null | /usr/bin/python3 -I -c "
import json,sys
d=json.load(sys.stdin)
try: print($1)
except Exception: print('')"
}
running() { [ "$(jget 'd["data"]["service"]["running"]')" = True ]; }
wait_running() { # seconds
    n=0
    while [ "$n" -lt "$1" ]; do
        running && return 0
        sleep 1
        n=$((n + 1))
    done
    return 1
}

was_enabled=0
[ "$(cat "/Library/Application Support/Iolit/enabled" 2>/dev/null)" = 1 ] && was_enabled=1
was_strategy=""
was_mode=""
if [ -x "$ctl" ]; then
    was_strategy=$(jget 'd["data"]["service"]["strategy"]')
    was_mode=$("$ctl" youtube 2>/dev/null | awk '$1=="●"{print $2}')
fi

# Should the engine misbehave and cut the connection, pf is cleared anyway.
( sleep 1500; pfctl -a com.apple/iolit -F all ) >/dev/null 2>&1 &
watchdog=$!
restore() {
    kill "$watchdog" 2>/dev/null
    if [ -x "$ctl" ]; then
        if [ "$was_enabled" = 1 ]; then "$ctl" on >/dev/null 2>&1; else "$ctl" off >/dev/null 2>&1; fi
    fi
    rm -rf "$work"
    if [ -x "$ctl" ]; then
        [ -n "$was_strategy" ] && "$ctl" strategy "$was_strategy" >/dev/null 2>&1
        [ -n "$was_mode" ] && "$ctl" youtube "$was_mode" >/dev/null 2>&1
    fi
    echo "INFO restored: bypass $([ "$was_enabled" = 1 ] && echo on || echo off), was strategy '$was_strategy'"
    echo "INFO result: $fails failure(s)"
}
trap restore EXIT

fetch() { # label url [extra curl args]; prints one line
    label=$1; url=$2; shift 2
    out=$(curl -sS -o /dev/null --max-time 40 -w '%{http_code} %{time_connect} %{time_total} %{speed_download}' "$@" "$url" 2>&1)
    code=$(echo "$out" | awk '{print $1}')
    case "$code" in
    2??|3??) pass "$label: HTTP $code, connect $(echo "$out" | awk '{print $2}') s, total $(echo "$out" | awk '{print $3}') s, $(echo "$out" | awk '{printf "%.2f", $4/1048576}') MB/s" ;;
    *) fail "$label: $out" ;;
    esac
}
traffic() { # tag
    fetch "$1 youtube.com" https://www.youtube.com/
    fetch "$1 discord gateway" https://discord.com/api/v10/gateway
    # The first connection to a new video server is the one the client reset hits.
    fetch "$1 redirector #1" "https://redirector.googlevideo.com/report_mapping?di=no"
    fetch "$1 redirector #2" "https://redirector.googlevideo.com/report_mapping?di=no"
    fetch "$1 cloudflare 20 MB" "https://speed.cloudflare.com/__down?bytes=20000000"
}

echo "== system"
sw_vers | tr '\n' ' '; echo
uname -m
echo "== install"
mkdir "$work/a" && tar -xzf "$archive" -C "$work/a" || { fail "cannot unpack $archive"; exit 1; }
if sh "$work/a/iolit/install.sh"; then pass "install.sh"; else fail "install.sh"; exit 1; fi
sleep 2
info "version $(jget 'd["data"]["version"]')"

echo "== bypass off, baseline"
"$ctl" off >/dev/null 2>&1
sleep 2
traffic "off"

echo "== bypass on"
"$ctl" on || fail "iolitctl on"
sleep 4
if running; then pass "engine running"; else fail "engine not running"; fi
if pfctl -a com.apple/iolit -s rules 2>/dev/null | grep -q 'log (all, to pflog'; then pass "pf rules loaded"; else fail "pf rules missing"; fi
pgrep -x nfqws2 >/dev/null && pass "nfqws2 process" || fail "no nfqws2 process"
info "$("$ctl" strategy 2>&1 | head -3 | tr '\n' ' ')"

for mode in ws-disorder ws-fake ws-disorder2 disabled; do
    echo "== video mode $mode"
    if "$ctl" youtube "$mode" >/dev/null 2>&1; then :; else fail "iolitctl youtube $mode"; fi
    sleep 4
    running && pass "engine running in $mode" || fail "engine not running in $mode"
    traffic "$mode"
    echo "-- iolitctl check ($mode)"
    "$ctl" check 2>&1 | sed 's/^/    /'
done
"$ctl" youtube ws-disorder >/dev/null 2>&1

echo "== every strategy starts and passes traffic"
for s in $("$ctl" strategies 2>/dev/null | awk '$1=="●"||$1=="·"{print $2}' | head -40); do
    if "$ctl" strategy "$s" >/dev/null 2>&1; then
        sleep 3
        code=$(curl -sS -o /dev/null --max-time 20 -w '%{http_code}' https://discord.com/api/v10/gateway 2>&1)
        if running && [ "$code" = 200 ]; then pass "strategy $s"; else fail "strategy $s (running=$(running && echo yes || echo no), discord $code)"; fi
    else
        info "strategy $s: not accepted"
    fi
done
[ -n "$was_strategy" ] && "$ctl" strategy "$was_strategy" >/dev/null 2>&1

echo "== installer over a running install"
if sh /Library/Iolit/install.sh >/dev/null 2>&1; then pass "reinstall"; else fail "reinstall"; fi
wait_running 20 && pass "running after reinstall" || fail "not running after reinstall"

echo "== off cleans up"
"$ctl" off >/dev/null 2>&1
sleep 2
[ -z "$(pfctl -a com.apple/iolit -s rules 2>/dev/null)" ] && pass "pf rules removed" || fail "pf rules left"
pgrep -x nfqws2 >/dev/null && fail "nfqws2 still running" || pass "nfqws2 stopped"
traffic "off again"

if [ -n "${IOLIT_TEST_WIFI:-}" ]; then
    echo "== network loss ($IOLIT_TEST_WIFI)"
    "$ctl" on >/dev/null 2>&1
    sleep 4
    networksetup -setairportpower "$IOLIT_TEST_WIFI" off 2>/dev/null || networksetup -setnetworkserviceenabled "$IOLIT_TEST_WIFI" off
    sleep 8
    running && pass "engine kept while the network is gone" || fail "engine stopped when the network went"
    networksetup -setairportpower "$IOLIT_TEST_WIFI" on 2>/dev/null || networksetup -setnetworkserviceenabled "$IOLIT_TEST_WIFI" on
    n=0; while [ "$n" -lt 60 ] && ! curl -s -o /dev/null --max-time 3 https://example.com; do n=$((n+1)); sleep 1; done
    sleep 8
    running && pass "engine running after the network returned" || fail "engine not running after the network returned"
    fetch "after network loss: discord" https://discord.com/api/v10/gateway

    echo "== start with no network (boot case)"
    networksetup -setairportpower "$IOLIT_TEST_WIFI" off 2>/dev/null || networksetup -setnetworkserviceenabled "$IOLIT_TEST_WIFI" off
    sleep 6
    launchctl kickstart -k system/app.iolit.service
    sleep 10
    info "running with no network: $(running && echo yes || echo no)"
    networksetup -setairportpower "$IOLIT_TEST_WIFI" on 2>/dev/null || networksetup -setnetworkserviceenabled "$IOLIT_TEST_WIFI" on
    n=0; while [ "$n" -lt 60 ] && ! curl -s -o /dev/null --max-time 3 https://example.com; do n=$((n+1)); sleep 1; done
    if wait_running 40; then pass "engine started by itself once the network appeared"; else fail "engine still off 40 s after the network appeared"; fi
    fetch "after boot case: discord" https://discord.com/api/v10/gateway
fi

echo "== service log tail"
tail -n 40 /var/log/iolit.log 2>/dev/null | sed 's/^/    /'
[ "$fails" = 0 ]
