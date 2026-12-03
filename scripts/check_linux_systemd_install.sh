#!/bin/sh
# Native systemd acceptance check for a clean disposable VM or CI runner.
set -eu
[ "$(id -u)" = 0 ] || { echo 'Run on a disposable systemd host with sudo' >&2; exit 1; }
package=$(realpath "${1:?Pass the extracted iolit directory}")
for path in /opt/iolit /var/lib/iolit /etc/systemd/system/iolit.service /usr/local/bin/iolitctl /etc/modules-load.d/iolit.conf /opt/.iolit-transaction; do
    if [ -e "$path" ] || [ -L "$path" ]; then echo "Clean host required: $path already exists" >&2; exit 1; fi
done
if getent group iolit >/dev/null; then echo 'Clean host required: group iolit exists' >&2; exit 1; fi
test -d /run/systemd/system
sh "$package/install.sh"
iolitctl status --json | jq -e '.ok and (.data.service.running == false)'
iolitctl on
sh "$package/install.sh"
iolitctl status --json | jq -e '.ok and .data.service.running'
iolitctl off
iolitctl domains add example.com
sh "$package/install.sh"
iolitctl domains list --json | jq -e '.ok and (.data | index("example.com") != null)'
iolitctl status --json | jq -e '.ok and (.data.service.running == false)'
# Exercise rollback after a valid archive contains a service that cannot start.
broken=$(mktemp -d)
cleanup() {
    result=$?
    trap - EXIT
    if [ "$result" -ne 0 ]; then
        systemctl status iolit --no-pager || true
        journalctl -u iolit --no-pager -n 80 || true
    fi
    rm -rf "$broken"
    exit "$result"
}
trap cleanup EXIT
cp -R "$package/." "$broken/"
printf '#!/bin/sh\nexit 42\n' > "$broken/bin/zapretd"
(cd "$broken" && find . -type f ! -name SHA256SUMS | LC_ALL=C sort | xargs sha256sum > SHA256SUMS)
if sh "$broken/install.sh"; then echo 'A broken service was accepted' >&2; exit 1; fi
iolitctl status --json | jq -e '.ok and (.data.service.running == false)'
systemctl is-active --quiet iolit
test ! -d /opt/.iolit-transaction
iolitctl domains list --json | jq -e '.data | index("example.com") != null'
sh /opt/iolit/install.sh --uninstall
test ! -d /opt/iolit
test ! -L /usr/local/bin/iolitctl
test -d /var/lib/iolit
sh "$package/install.sh"
sh /opt/iolit/install.sh --uninstall --purge
test ! -d /var/lib/iolit
echo 'Native systemd installation check passed'
