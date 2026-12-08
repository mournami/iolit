#!/bin/sh
# Offline installer for macOS. All modified system paths belong to this
# installation: /Library/Iolit, the launchd job and /usr/local/bin/iolitctl.
set -eu
source_dir=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
program=/Library/Iolit
data="/Library/Application Support/Iolit"
label=app.iolit.service
plist=/Library/LaunchDaemons/$label.plist
link=/usr/local/bin/iolitctl
transaction=/Library/.iolit-transaction
lock=/var/run/iolit-install.lock
uninstall=0
purge=0
force=0
for arg in "$@"; do
    case "$arg" in
        --uninstall) uninstall=1 ;;
        --purge) purge=1 ;;
        --force) force=1 ;;
        *) echo "Неизвестный параметр: $arg" >&2; exit 1 ;;
    esac
done
fail() { echo "$*" >&2; exit 1; }
[ "$(id -u)" = 0 ] || fail 'Запусти установщик через sudo.'
[ "$purge" = 0 ] || [ "$uninstall" = 1 ] || fail '--purge используется вместе с --uninstall.'
mkdir "$lock" 2>/dev/null || fail "Установщик Iolit уже работает. Если это не так, удали $lock."
unlock() { rmdir "$lock" 2>/dev/null || true; }
trap unlock EXIT

loaded() { launchctl print "system/$label" >/dev/null 2>&1; }
stop() {
    if loaded; then launchctl bootout "system/$label" || return; fi
    # bootout returns before the process is gone.
    for _ in $(seq 100); do
        loaded || return 0
        sleep 0.2
    done
    return 1
}
start() { launchctl bootstrap system "$plist"; }
wait_ready() {
    for _ in $(seq 50); do
        if "$program/bin/iolitctl" status >/dev/null 2>&1; then return 0; fi
        sleep 0.2
    done
    return 1
}
# Undoes what a stopped or crashed service left in pf.
cleanup() { [ ! -x "$1/bin/zapretd" ] || "$1/bin/zapretd" --cleanup; }
remove_artifacts() {
    rm -f "$plist"
    if [ "$(readlink "$link" 2>/dev/null || true)" = "$program/bin/iolitctl" ]; then rm -f "$link"; fi
}
rollback() {
    echo 'Восстанавливаем предыдущую установку Iolit.' >&2
    stop 2>/dev/null || true
    cleanup "$program" 2>/dev/null || true
    if [ -d "$transaction/previous" ]; then
        rm -rf "$program" || return
        mv "$transaction/previous" "$program" || return
    elif [ ! -f "$transaction/had-program" ]; then
        rm -rf "$program" || return
    fi
    remove_artifacts || return
    if [ -f "$transaction/plist" ]; then cp -p "$transaction/plist" "$plist" || return; fi
    if [ -f "$transaction/had-link" ]; then ln -sf "$program/bin/iolitctl" "$link" || return; fi
    if [ -f "$transaction/was-running" ]; then
        start || return
        wait_ready || return
    fi
    rm -rf "$transaction"
}
# An interrupted transaction is rolled back before retrying.
if [ -d "$transaction" ]; then
    if [ -f "$transaction/committed" ]; then rm -rf "$transaction"
    elif [ -f "$transaction/prepared" ]; then rollback
    else rm -rf "$transaction"
    fi
fi

if [ "$uninstall" = 1 ]; then
    [ -x "$program/bin/zapretd" ] || fail 'Установка Iolit не найдена.'
    echo 'Останавливаем Iolit.'
    stop || fail 'launchd не остановил службу Iolit.'
    cleanup "$program"
    remove_artifacts
    rm -rf "$program"
    if [ "$purge" = 1 ]; then rm -rf "$data" /var/log/iolit.log; fi
    echo 'Iolit удалён.'
    exit 0
fi

echo 'Проверяем архив и систему.'
[ "$(uname -m)" = "$(cat "$source_dir/ARCH")" ] || fail 'Архитектура архива не совпадает с этим Mac.'
(cd "$source_dir" && shasum -a 256 -c SHA256SUMS >/dev/null) || fail 'Файлы архива повреждены.'
major=$(sw_vers -productVersion | cut -d. -f1)
[ "$major" -ge 13 ] || fail 'Нужна macOS 13 или новее.'
# The service loads its rules into com.apple/iolit; the stock pf.conf
# evaluates every com.apple/* anchor.
if ! pfctl -s rules 2>/dev/null | grep -q 'anchor "com.apple/\*"'; then
    echo 'Внимание: в правилах pf нет anchor "com.apple/*" из стандартного /etc/pf.conf. Без него обход работать не будет.' >&2
fi
if [ "$force" = 0 ]; then
    for name in nfqws nfqws2 tpws ciadpi byedpi; do
        for pid in $(pgrep -x "$name" || true); do
            exe=$(ps -o comm= -p "$pid" || true)
            [ "$exe" = "$program/runtime/macos/bin/nfqws2" ] || fail "Работает другой обход ($name, PID $pid). Останови его или запусти установщик с --force."
        done
    done
fi
if [ -e "$link" ] || [ -L "$link" ]; then
    [ "$(readlink "$link")" = "$program/bin/iolitctl" ] || fail "$link занят другим файлом."
fi
if [ -d "$program" ]; then
    [ -x "$program/bin/zapretd" ] || fail "$program занят другой папкой."
elif [ -e "$plist" ]; then
    fail 'Служба Iolit уже есть в launchd без этой установки.'
fi

mkdir "$transaction"
[ ! -d "$program" ] || touch "$transaction/had-program"
[ ! -f "$plist" ] || cp -p "$plist" "$transaction/plist"
[ ! -L "$link" ] || touch "$transaction/had-link"
if loaded; then touch "$transaction/was-running"; fi
cp -R "$source_dir" "$transaction/new"
chown -R root:wheel "$transaction/new"
chmod -R go-w "$transaction/new"
# A downloaded archive is quarantined; the copy is what launchd runs.
xattr -dr com.apple.quarantine "$transaction/new" 2>/dev/null || true
touch "$transaction/prepared"
finish() {
    result=$?
    trap - EXIT HUP INT TERM
    if [ "$result" -ne 0 ]; then
        echo 'Установка не завершена. Журнал службы: /var/log/iolit.log' >&2
        rollback || echo "Откат требует повторного запуска установщика: $transaction" >&2
    fi
    unlock
    exit "$result"
}
trap finish EXIT
trap 'exit 1' HUP INT TERM
echo 'Устанавливаем Iolit.'
if [ -d "$program" ]; then
    stop || fail 'launchd не остановил службу Iolit.'
    cleanup "$program"
    mv "$program" "$transaction/previous"
fi
mv "$transaction/new" "$program"
install -m 644 -o root -g wheel "$program/launchd/$label.plist" "$plist"
install -d /usr/local/bin
ln -sf "$program/bin/iolitctl" "$link"
start
wait_ready || fail 'Служба не отвечает.'
touch "$transaction/committed"
trap - EXIT HUP INT TERM
rm -rf "$transaction" || echo "Не удалось удалить резервную копию: $transaction" >&2
unlock
echo 'Iolit установлен. Управление: iolitctl status, iolitctl on, iolitctl select.'
echo "Пользователи-администраторы управляют службой без sudo. Удаление: sudo $program/install.sh --uninstall"
