#!/bin/sh
set -eu
umask 022
export PATH=/opt/sbin:/opt/bin:/usr/sbin:/usr/bin:/sbin:/bin
export IOLIT_ENTWARE=1
base=/opt/iolit
data=/opt/etc/iolit
pidfile=$data/service.pid
daemon=$base/bin/zapretd
running() {
    pid=$(cat "$pidfile" 2>/dev/null || true)
    case "$pid" in ''|*[!0-9]*|0|1) return 1;; esac
    [ "$(readlink "/proc/$pid/exe" 2>/dev/null || true)" = "$(readlink -f "$daemon")" ]
}
stop() {
    if running; then
        kill -TERM "$pid"
        for n in 1 2 3 4 5 6 7 8 9 10; do
            running || break
            sleep 1
        done
        if running; then return 1; fi
    fi
    rm -f "$pidfile"
}
start() {
    if running; then return 0; fi
    if [ ! -f "$base/init/opt-paths-v1" ]; then
        # Older local ARM test archives need their original Linux locations.
        mkdir -p /var/lib
        [ "$(readlink /var/lib/iolit || true)" = "$data" ] || {
            [ ! -e /var/lib/iolit ] && [ ! -L /var/lib/iolit ] || return 1
            ln -s "$data" /var/lib/iolit
        }
    fi
    cd "$base"
    nohup "$daemon" --web </dev/null >/dev/null 2>&1 9>&- &
    echo "$!" > "$pidfile"
}
case "${1:-}" in
    start) start ;;
    stop|kill) stop ;;
    restart) stop; start ;;
    check) running || start ;;
    status) running ;;
    reconfigure) : ;; # The daemon reconciles missing firewall rules itself.
    *) exit 2 ;;
esac
