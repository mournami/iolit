#!/bin/sh
# Smoke-test an extracted development service as root inside a private user namespace.
set -eu
root=$(realpath "${1:?Pass the extracted iolit directory}")
test -x "$root/bin/zapretd"
test -r "$root/runtime/linux/strategies.json"
test -r "$root/runtime/linux/targets.json"

unshare --user --map-root-user --mount --propagation private --pid --fork --kill-child \
    --mount-proc --net sh -eu -s -- "$root" <<'CHECK'
mount -t tmpfs tmpfs /run
mount -t tmpfs tmpfs /var/lib
# The private namespace maps a single uid and gid. Exercise the root-only path.
printf 'root:x:0:\n' > /run/group
mount --bind /run/group /etc/group
"$1/bin/zapretd" &
pid=$!
trap 'kill -TERM "$pid" 2>/dev/null || true' EXIT
socket=/run/iolit/iolit.sock
for _ in $(seq 100); do
    [ ! -S "$socket" ] || break
    kill -0 "$pid"
    sleep 0.1
done
test -S "$socket"
test "$(stat -c '%u:%g:%a' "$socket")" = 0:0:600
test "$(stat -c '%u:%g:%a' /var/lib/iolit)" = 0:0:700
reply=$(printf '%s\n' '{"cmd":"snapshot"}' | socat -t 5 - "UNIX-CONNECT:$socket")
printf '%s\n' "$reply" | jq -e '
    select(.ok and .data.service.platform == "linux" and .data.service.running == false)
    | select(.data.strategies | length > 0)
    | {version: .data.version, engine: .data.service.engine, strategies: (.data.strategies | length)}'
kill -TERM "$pid"
wait "$pid"
trap - EXIT
test ! -e "$socket"
echo 'Linux service smoke test passed'
CHECK
