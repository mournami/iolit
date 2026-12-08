#!/bin/sh
# Offline installer. All modified system paths belong to this installation.
set -eu
source_dir=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
program=/opt/iolit
transaction=/opt/.iolit-transaction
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
[ "$(id -u)" = 0 ] || fail 'Запустите установщик через sudo или doas.'
[ "$purge" = 0 ] || [ "$uninstall" = 1 ] || fail '--purge используется вместе с --uninstall.'
for tool in flock tar install sha256sum getent; do
    command -v "$tool" >/dev/null || fail "Не найдена утилита $tool."
done
mkdir -p /run /opt
exec 9>/run/iolit-install.lock
flock -n 9 || fail 'Установщик Iolit уже работает.'

if [ -d /run/systemd/system ]; then
    manager=systemd
elif [ -d /run/openrc ] || command -v openrc-run >/dev/null; then
    manager=openrc
elif [ -d /run/runit ] || command -v runsvdir >/dev/null; then
    manager=runit
else
    fail 'Поддерживаются systemd, OpenRC и runit.'
fi
if [ -f "$program/.init-system" ]; then
    [ "$(cat "$program/.init-system")" = "$manager" ] || fail 'Система запуска отличается от установленной версии Iolit.'
fi
case "$manager" in
    systemd)
        unit=/etc/systemd/system/iolit.service
        enabled=/etc/systemd/system/multi-user.target.wants/iolit.service
        ;;
    openrc)
        unit=/etc/init.d/iolit
        enabled=/etc/runlevels/default/iolit
        ;;
    runit)
        unit=/etc/sv/iolit
        if [ -d /var/service ]; then
            enabled=/var/service/iolit
        elif [ -d /run/runit/service ]; then
            enabled=/run/runit/service/iolit
        else
            fail 'Не найден каталог служб runit.'
        fi
        ;;
esac
gui_desktop=/usr/local/share/applications/io.zapret.desktop.desktop
gui_icon=/usr/local/share/icons/hicolor/128x128/apps/iolit.png
gui_artifacts="$gui_desktop $gui_icon /usr/local/bin/iolit-gui"
artifacts="$unit $enabled /usr/local/bin/iolitctl /etc/modules-load.d/iolit.conf $gui_artifacts"
if [ "$manager" = runit ]; then artifacts="$unit/run $unit/log/run $enabled /usr/local/bin/iolitctl /etc/modules-load.d/iolit.conf $gui_artifacts"; fi
stop() {
    case "$manager" in
        systemd) systemctl stop iolit ;;
        openrc) if rc-service iolit status >/dev/null 2>&1; then rc-service iolit stop; fi ;;
        runit) [ ! -L "$enabled" ] || sv -w 20 down "$enabled" ;;
    esac
}
start() {
    case "$manager" in
        systemd) systemctl start iolit ;;
        openrc) rc-service iolit start ;;
        runit)
            for _ in $(seq 50); do
                if sv -w 1 up "$enabled" >/dev/null 2>&1; then return; fi
                sleep 0.2
            done
            fail 'runit не запустил службу Iolit.'
            ;;
    esac
}
reload() { [ "$manager" != systemd ] || systemctl daemon-reload; }
wait_ready() {
    for _ in $(seq 50); do
        if "$program/bin/iolitctl" status >/dev/null 2>&1; then return 0; fi
        sleep 0.2
    done
    return 1
}
remove_artifacts() {
    rm -f "$enabled" /etc/modules-load.d/iolit.conf "$gui_desktop" "$gui_icon"
    if [ "$(readlink /usr/local/bin/iolit-gui 2>/dev/null || true)" = "$program/bin/iolit-gui" ]; then rm -f /usr/local/bin/iolit-gui; fi
    if [ "$(readlink /usr/local/bin/iolitctl 2>/dev/null || true)" = "$program/bin/iolitctl" ]; then rm -f /usr/local/bin/iolitctl; fi
    if [ "$manager" = runit ]; then rm -f "$unit/run" "$unit/log/run"; else rm -f "$unit"; fi
}
rollback() {
    echo 'Восстанавливаем предыдущую установку Iolit.' >&2
    stop 2>/dev/null || true
    if [ -f /var/lib/iolit/nfqws-owner.json ]; then
        if [ -x "$transaction/previous/bin/zapretd" ]; then "$transaction/previous/bin/zapretd" --cleanup || return
        else "$source_dir/bin/zapretd" --cleanup || return
        fi
    fi
    # If the old program was never moved, it is already in place.
    if [ -d "$transaction/previous" ]; then
        rm -rf "$program" || return
        mv "$transaction/previous" "$program" || return
    elif [ ! -f "$transaction/had-program" ]; then
        rm -rf "$program" || return
    fi
    remove_artifacts || return
    tar -xpf "$transaction/system.tar" -C / || return
    reload || return
    if [ -f "$transaction/group-created" ]; then
        if command -v groupdel >/dev/null; then groupdel iolit || return; else delgroup iolit || return; fi
    fi
    if [ -f "$transaction/was-running" ]; then
        # A failed replacement may have exhausted systemd's restart limit.
        [ "$manager" != systemd ] || systemctl reset-failed iolit || return
        start || return
        # Starting the process does not yet mean its control socket is ready.
        wait_ready || return
    fi
    if [ "$manager" = runit ] && [ ! -f "$transaction/had-program" ]; then
        sv -w 20 exit "$unit" >/dev/null 2>&1 || true
        rm -rf "$unit" || return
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
    stop
    if [ ! -f /var/lib/iolit/nfqws-owner.json ]; then :; else "$source_dir/bin/zapretd" --cleanup; fi
    case "$manager" in
        systemd) systemctl disable iolit ;;
        openrc) rc-update del iolit default ;;
        runit) rm -f "$enabled" ;;
    esac
    remove_artifacts
    if [ "$manager" = runit ]; then
        sv -w 20 exit "$unit" >/dev/null 2>&1 || true
        rm -rf "$unit"
    fi
    reload
    rm -rf "$program" /var/cache/iolit
    if getent group iolit >/dev/null; then
        if command -v groupdel >/dev/null; then groupdel iolit; else delgroup iolit; fi
    fi
    if [ "$purge" = 1 ]; then rm -rf /var/lib/iolit; fi
    echo 'Iolit удалён.'
    exit 0
fi

echo 'Проверяем архив и окружение.'
[ "$(uname -m)" = "$(cat "$source_dir/ARCH")" ] || fail 'Архитектура архива не совпадает с системой.'
(cd "$source_dir" && sha256sum -c SHA256SUMS >/dev/null) || fail 'Файлы архива повреждены.'
command -v pgrep >/dev/null || fail 'Установите pgrep для проверки конфликтующих процессов.'
command -v nft >/dev/null || fail 'Установите nftables через пакетный менеджер дистрибутива.'
modprobe nfnetlink_queue || fail 'Ядро не загрузило nfnetlink_queue.'
getent passwd nobody >/dev/null || fail 'Не найден пользователь nobody.'
caller=${SUDO_USER:-${DOAS_USER:-}}
if [ -n "$caller" ]; then id "$caller" >/dev/null || fail 'Не найден пользователь установщика.'; fi
if [ "$force" = 0 ]; then
    for name in nfqws nfqws2 byedpi ciadpi; do
        for pid in $(pgrep -x "$name" || true); do
            exe=$(readlink "/proc/$pid/exe" || true)
            [ "$exe" = "$program/runtime/linux/bin/nfqws" ] || [ "$exe" = "$program/runtime/linux/bin/nfqws2" ] || fail "Работает другой обход ($name, PID $pid). Остановите его или используйте --force."
        done
    done
fi
if [ -e /usr/local/bin/iolitctl ] || [ -L /usr/local/bin/iolitctl ]; then
    [ "$(readlink /usr/local/bin/iolitctl)" = "$program/bin/iolitctl" ] || fail '/usr/local/bin/iolitctl занят другим файлом.'
fi
if [ -e /usr/local/bin/iolit-gui ] || [ -L /usr/local/bin/iolit-gui ]; then
    [ "$(readlink /usr/local/bin/iolit-gui)" = "$program/bin/iolit-gui" ] || fail '/usr/local/bin/iolit-gui занят другим файлом.'
fi
if [ -d "$program" ]; then
    [ -x "$program/bin/zapretd" ] || fail '/opt/iolit занят другим каталогом.'
elif [ -e "$unit" ] || [ -L "$unit" ]; then
    fail 'Служба iolit уже существует вне этой установки.'
fi

mkdir "$transaction"
# Snapshot only the paths this installer changes.
: > "$transaction/paths"
for path in $artifacts; do
    if [ -e "$path" ] || [ -L "$path" ]; then echo "${path#/}" >> "$transaction/paths"; fi
done
tar -cpf "$transaction/system.tar" -C / -T "$transaction/paths"
[ ! -d "$program" ] || touch "$transaction/had-program"
if [ -x "$program/bin/iolitctl" ] && "$program/bin/iolitctl" status >/dev/null 2>&1; then
    touch "$transaction/was-running"
fi
cp -R "$source_dir" "$transaction/new"
chown -R 0:0 "$transaction/new"
chmod -R go-w "$transaction/new"
touch "$transaction/prepared"
finish() {
    result=$?
    trap - EXIT HUP INT TERM
    if [ "$result" -ne 0 ]; then
        echo 'Установка не завершена. Диагностика службы доступна в журнале системы запуска.' >&2
        rollback || echo "Откат требует повторного запуска установщика: $transaction" >&2
    fi
    exit "$result"
}
trap finish EXIT
trap 'exit 1' HUP INT TERM
echo 'Устанавливаем Iolit.'
if [ -d "$program" ]; then
    stop
    if [ ! -f /var/lib/iolit/nfqws-owner.json ]; then :; else "$source_dir/bin/zapretd" --cleanup; fi
    mv "$program" "$transaction/previous"
fi
mv "$transaction/new" "$program"
printf '%s\n' "$manager" > "$program/.init-system"
if ! getent group iolit >/dev/null; then
    if command -v groupadd >/dev/null; then groupadd --system iolit; else addgroup -S iolit; fi
    touch "$transaction/group-created"
fi
install -d -m700 /var/lib/iolit
install -d /etc/modules-load.d /usr/local/bin
printf '%s\n' nfnetlink_queue > /etc/modules-load.d/iolit.conf
ln -sf "$program/bin/iolitctl" /usr/local/bin/iolitctl
rm -f "$gui_desktop" "$gui_icon"
if [ "$(readlink /usr/local/bin/iolit-gui 2>/dev/null || true)" = "$program/bin/iolit-gui" ]; then rm -f /usr/local/bin/iolit-gui; fi
if [ -x "$program/bin/iolit-gui" ]; then
    indicator=0
    if command -v ldconfig >/dev/null && ldconfig -p 2>/dev/null | grep -Eq 'lib(ayatana-appindicator3|appindicator3)\.so\.1'; then indicator=1; fi
    if [ "$indicator" = 1 ] && command -v ldd >/dev/null && ldd "$program/bin/iolit-gui" > "$transaction/gui-libs" 2>&1 && ! grep -q 'not found' "$transaction/gui-libs"; then
        install -Dm644 "$program/gui/io.zapret.desktop.desktop" "$gui_desktop"
        install -Dm644 "$program/gui/iolit.png" "$gui_icon"
        ln -sf "$program/bin/iolit-gui" /usr/local/bin/iolit-gui
        echo 'Окно Iolit установлено. Запускайте iolit-gui от обычного пользователя.'
    else
        echo 'Окно недоступно: проверьте совместимость glibc, GTK3, WebKitGTK 4.1 и libayatana-appindicator3 или libappindicator3. Служба и CLI установлены.' >&2
        if [ -f "$transaction/gui-libs" ]; then grep 'not found' "$transaction/gui-libs" >&2 || true; fi
    fi
fi
case "$manager" in
    systemd)
        install -Dm644 "$program/init/iolit.service" "$unit"
        systemctl daemon-reload
        systemctl enable iolit
        ;;
    openrc)
        install -Dm755 "$program/init/iolit.openrc" "$unit"
        rc-update add iolit default
        ;;
    runit)
        mkdir -p "$unit"
        cp -R "$program/init/runit/." "$unit/"
        ln -sfn "$unit" "$enabled"
        ;;
esac
start
wait_ready || fail 'Служба не отвечает.'
if [ -n "$caller" ] && [ "$caller" != root ]; then
    if ! id -Gn "$caller" | tr ' ' '\n' | grep -qx iolit; then
        if command -v usermod >/dev/null; then usermod -aG iolit "$caller"; else addgroup "$caller" iolit; fi
    fi
fi
touch "$transaction/committed"
trap - EXIT HUP INT TERM
rm -rf "$transaction" || echo "Не удалось удалить резервную копию: $transaction" >&2
echo 'Iolit установлен. Управление: iolitctl status, iolitctl on, iolitctl select.'
if [ -n "$caller" ] && [ "$caller" != root ]; then echo 'Перелогиньтесь для доступа через группу iolit. До этого используйте sudo iolitctl.'; fi
