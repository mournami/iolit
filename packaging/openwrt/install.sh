#!/bin/sh
# Iolit installer for OpenWrt routers. Everything comes from this archive
# except the kernel queue module, which is installed from the router's own
# package feed when it is missing.
set -eu
source_dir=$(cd "$(dirname "$0")" && pwd)
program=/opt/iolit
previous=/opt/iolit.previous
init=/etc/init.d/iolit
cli=/usr/bin/iolitctl
keep=/lib/upgrade/keep.d/iolit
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
[ "$(id -u)" = 0 ] || fail 'Запустите установщик от root.'
[ "$purge" = 0 ] || [ "$uninstall" = 1 ] || fail '--purge используется вместе с --uninstall.'
[ -f /etc/openwrt_release ] || fail 'Этот установщик для OpenWrt. Для обычного Linux есть архив iolit-linux.'
mkdir -p /var/lock
exec 9>/var/lock/iolit-install.lock
flock -n 9 || fail 'Установщик Iolit уже работает.'

remove_files() {
    rm -f "$init" "$cli" "$keep" /etc/rc.d/S95iolit /etc/rc.d/K10iolit
    rm -rf "$program" "$previous"
    [ ! -L /var/lib/iolit ] || rm -f /var/lib/iolit
}

if [ "$uninstall" = 1 ]; then
    if [ -x "$init" ]; then
        "$init" stop || true
        "$init" disable || true
    fi
    # The service removes its own table when it stops; this is a safety net.
    nft delete table inet iolit 2>/dev/null || true
    remove_files
    if [ "$purge" = 1 ]; then rm -rf /etc/iolit; fi
    echo 'Iolit удалён.'
    exit 0
fi

echo 'Проверяем архив и роутер.'
[ "$(uname -m)" = "$(cat "$source_dir/ARCH")" ] || fail "Архив для $(cat "$source_dir/ARCH"), а роутер $(uname -m)."
(cd "$source_dir" && sha256sum -c SHA256SUMS >/dev/null) || fail 'Файлы архива повреждены.'
command -v nft >/dev/null || fail 'Нужен OpenWrt 22.03 или новее: в нём фаервол на nftables.'
grep -q '^nobody:' /etc/passwd || fail 'Не найден пользователь nobody.'
if [ "$force" = 0 ]; then
    # BusyBox pgrep -x does not match these names, so look at /proc directly.
    for exe_link in /proc/[0-9]*/exe; do
        exe=$(readlink "$exe_link" 2>/dev/null || true)
        case "${exe##*/}" in
            nfqws|nfqws2|byedpi|ciadpi)
                pid=${exe_link#/proc/}
                [ "$exe" = "$program/runtime/linux/bin/nfqws2" ] || fail "Работает другой обход (${exe##*/}, PID ${pid%/exe}). Остановите его или используйте --force."
                ;;
        esac
    done
fi
if [ -e "$program" ] && [ ! -x "$program/bin/zapretd" ]; then fail "$program занят другим каталогом."; fi
if [ -e "$cli" ] && [ "$(readlink "$cli" || true)" != "$program/bin/iolitctl" ]; then fail "$cli занят другим файлом."; fi

modules="/lib/modules/$(uname -r)"
if [ ! -f "$modules/nft_queue.ko" ] || [ ! -f "$modules/nfnetlink_queue.ko" ]; then
    echo 'Ставим модуль ядра kmod-nft-queue из репозитория OpenWrt.'
    if command -v apk >/dev/null; then
        apk update >/dev/null && apk add kmod-nft-queue
    elif command -v opkg >/dev/null; then
        opkg update >/dev/null && opkg install kmod-nft-queue
    else
        fail 'Не найден менеджер пакетов (apk или opkg) для kmod-nft-queue.'
    fi || fail 'Не удалось поставить kmod-nft-queue. Нужен интернет на роутере.'
fi
modprobe nfnetlink_queue 2>/dev/null || true
[ -d /sys/module/nfnetlink_queue ] || fail 'Ядро не загрузило nfnetlink_queue.'

echo 'Устанавливаем Iolit.'
rm -rf "$previous"
if [ -x "$init" ]; then "$init" stop || true; fi
[ ! -d "$program" ] || mv "$program" "$previous"
rollback() {
    trap - EXIT
    echo 'Служба не ответила, возвращаем прежнее состояние.' >&2
    "$init" stop 2>/dev/null || true
    rm -rf "$program"
    if [ -d "$previous" ]; then
        mv "$previous" "$program"
        "$init" start 2>/dev/null || true
    else
        "$init" disable 2>/dev/null || true
        rm -f "$init" "$cli" "$keep"
    fi
    echo 'Журнал службы: logread -e zapretd' >&2
    exit 1
}
trap rollback EXIT
mkdir -p "$program"
cp -R "$source_dir/." "$program/"
chown -R 0:0 "$program"
chmod -R go-w "$program"
cp "$program/init/iolit.init" "$init"
chmod 755 "$init"
ln -sf "$program/bin/iolitctl" "$cli"
# Settings survive a firmware upgrade; the program is installed again after it.
mkdir -p "$(dirname "$keep")"
printf '%s\n' /etc/iolit/ > "$keep"
"$init" enable
"$init" start
answered=0
for _ in 1 2 3 4 5 6 7 8 9 10; do
    if "$cli" status >/dev/null 2>&1; then answered=1; break; fi
    sleep 1
done
[ "$answered" = 1 ] || exit 1
trap - EXIT
rm -rf "$previous"
if "$cli" status 2>/dev/null | grep -q 'Обход включён'; then
    echo 'Iolit установлен, обход включён.'
else
    echo 'Iolit установлен. Обход выключен, включить: iolitctl on'
fi
echo 'Управление из браузера: выполните iolitctl web и откройте ссылку на устройстве в домашней сети.'
echo 'Подобрать стратегию: iolitctl select. Удалить: /opt/iolit/install.sh --uninstall'
