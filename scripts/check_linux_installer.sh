#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
# Root can create the isolated test environment without a user namespace.
# This avoids uid_map restrictions on CI hosts while retaining rootless local tests.
if [ "$(id -u)" = 0 ]; then
    set --
else
    set -- --user --map-root-user
fi
fixture=$(mktemp -d /tmp/iolit-install-test.XXXXXX)
trap 'rm -rf "$fixture"' EXIT
mkdir -p "$fixture/mock"
cat > "$fixture/mock/manager" <<'MOCK'
#!/bin/sh
case "$1" in
    is-active|status) test -f /run/iolit-running ;;
    start|up)
        if [ "$(cat /opt/iolit/fixture)" = interrupted ]; then kill -KILL "$PPID"; exit 1; fi
        if [ "$(cat /opt/iolit/fixture)" = broken ]; then exit 1; fi
        # Model a process that starts before its IPC endpoint becomes ready.
        (sleep 0.3; touch /run/iolit-running) >/dev/null 2>&1 &
        ;;
    stop|down) rm -f /run/iolit-running ;;
    enable|add)
        case "$IOLIT_MANAGER" in
            systemd) mkdir -p /etc/systemd/system/multi-user.target.wants; ln -sfn ../iolit.service /etc/systemd/system/multi-user.target.wants/iolit.service ;;
            openrc) mkdir -p /etc/runlevels/default; ln -sfn /etc/init.d/iolit /etc/runlevels/default/iolit ;;
        esac ;;
    disable|del)
        rm -f /etc/systemd/system/multi-user.target.wants/iolit.service /etc/runlevels/default/iolit ;;
esac
MOCK
cat > "$fixture/mock/systemctl" <<'MOCK'
#!/bin/sh
exec manager "$@"
MOCK
cat > "$fixture/mock/rc-service" <<'MOCK'
#!/bin/sh
exec manager "$2"
MOCK
cat > "$fixture/mock/rc-update" <<'MOCK'
#!/bin/sh
exec manager "$@"
MOCK
cat > "$fixture/mock/sv" <<'MOCK'
#!/bin/sh
shift 2
exec manager "$1"
MOCK
cat > "$fixture/mock/getent" <<'MOCK'
#!/bin/sh
case "$1:$2" in
    passwd:nobody) echo nobody:x:65534:65534 ;;
    group:iolit) test -f /run/iolit-group ;;
esac
MOCK
for command in groupadd groupdel; do
    case "$command" in
        groupadd) action='touch /run/iolit-group' ;;
        groupdel) action='rm -f /run/iolit-group' ;;
    esac
    printf '#!/bin/sh\n%s\n' "$action" > "$fixture/mock/$command"
done
printf '#!/bin/sh\nexit 0\n' > "$fixture/mock/modprobe"
printf '#!/bin/sh\necho "fixture shared libraries resolved"\n' > "$fixture/mock/ldd"
printf '#!/bin/sh\necho "libayatana-appindicator3.so.1 => fixture"\n' > "$fixture/mock/ldconfig"
printf '#!/bin/sh\nexit 1\n' > "$fixture/mock/pgrep"
chmod +x "$fixture/mock/"*
for version in first second broken interrupted; do
    mkdir -p "$fixture/$version/bin"
    cp packaging/linux/install.sh "$fixture/$version/"
    cp -R packaging/linux/init "$fixture/$version/"
    printf '%s\n' "$version" > "$fixture/$version/fixture"
    uname -m > "$fixture/$version/ARCH"
    printf '#!/bin/sh\nexit 0\n' > "$fixture/$version/bin/zapretd"
    printf '#!/bin/sh\ntest -f /run/iolit-running\n' > "$fixture/$version/bin/iolitctl"
    chmod +x "$fixture/$version/bin/"*
    if [ "$version" != second ]; then
        mkdir -p "$fixture/$version/gui"
        printf '#!/bin/sh\nexit 0\n' > "$fixture/$version/bin/iolit-gui"
        chmod +x "$fixture/$version/bin/iolit-gui"
        cp packaging/linux/gui/io.zapret.desktop.desktop "$fixture/$version/gui/"
        cp src-tauri/icons/128x128.png "$fixture/$version/gui/iolit.png"
    fi
    (cd "$fixture/$version" && find . -type f ! -name SHA256SUMS | sort | xargs sha256sum > SHA256SUMS)
done
for manager in systemd openrc runit; do
    IOLIT_MANAGER="$manager" PATH="$fixture/mock:$PATH" unshare "$@" --mount --propagation private --pid --fork --kill-child --mount-proc --net sh -eu -s -- "$fixture" <<'TEST'
for path in /etc /opt /run /var/lib /usr/local; do mount -t tmpfs tmpfs "$path"; done
case "$IOLIT_MANAGER" in
    systemd) mkdir -p /run/systemd/system ;;
    openrc) mkdir -p /run/openrc ;;
    runit) mkdir -p /run/runit/service ;;
esac
unset SUDO_USER DOAS_USER
sh "$1/first/install.sh"
test "$(cat /opt/iolit/fixture)" = first
test -L /usr/local/bin/iolit-gui
test -f /usr/local/share/applications/io.zapret.desktop.desktop
echo settings > /var/lib/iolit/preference
sh "$1/second/install.sh"
test "$(cat /opt/iolit/fixture)" = second
test ! -L /usr/local/bin/iolit-gui
test ! -f /usr/local/share/applications/io.zapret.desktop.desktop
test "$(cat /var/lib/iolit/preference)" = settings
if sh "$1/broken/install.sh"; then echo 'Broken service was accepted'; exit 1; fi
test "$(cat /opt/iolit/fixture)" = second
test ! -L /usr/local/bin/iolit-gui
test ! -f /usr/local/share/applications/io.zapret.desktop.desktop
test -f /run/iolit-running
test ! -d /opt/.iolit-transaction
if sh "$1/interrupted/install.sh"; then echo 'Interrupted install was accepted'; exit 1; fi
test -d /opt/.iolit-transaction
sh "$1/second/install.sh"
test "$(cat /opt/iolit/fixture)" = second
test ! -L /usr/local/bin/iolit-gui
test ! -f /usr/local/share/applications/io.zapret.desktop.desktop
test -f /run/iolit-running
test ! -d /opt/.iolit-transaction
sh /opt/iolit/install.sh --uninstall
test ! -d /opt/iolit
test -f /var/lib/iolit/preference
test ! -L /usr/local/bin/iolitctl
test ! -L /usr/local/bin/iolit-gui
test ! -f /usr/local/share/applications/io.zapret.desktop.desktop
test ! -f /run/iolit-group
sh "$1/first/install.sh"
sh /opt/iolit/install.sh --uninstall --purge
test ! -d /var/lib/iolit
echo "Installer fixture passed for $IOLIT_MANAGER"
TEST
done
