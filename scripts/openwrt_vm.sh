#!/bin/sh
# Start a disposable OpenWrt test router in QEMU for the router archives.
#   sh scripts/openwrt_vm.sh           start (downloads the image once)
#   sh scripts/openwrt_vm.sh --fresh   start from a clean image
#   sh scripts/openwrt_vm.sh --first-install   separate persistent router on 127.0.0.2
# arm64 guest: hardware-accelerated on Apple Silicon (hvf) and arm64 Linux
# (kvm), emulated elsewhere. SSH: ssh -p 2222 root@127.0.0.1 (no password).
# The console stays in this terminal; Ctrl-A X stops the VM.
set -eu
cd "$(dirname "$0")/.."
fresh=0
lan=0
client=0
first=0
endpoint=127.0.0.1
for arg in "$@"; do
    case "$arg" in
        --fresh) fresh=1 ;;
        --lan) lan=1 ;;
        --first-install) first=1; endpoint=127.0.0.2 ;;
        --client) client=1 ;;
        *) echo 'usage: openwrt_vm.sh [--fresh] [--lan | --client | --first-install]' >&2; exit 1 ;;
    esac
done
[ "$lan$client" != 11 ] || { echo '--lan and --client are mutually exclusive' >&2; exit 1; }
if [ "$first" = 1 ] && [ "$lan$client$fresh" != 000 ]; then
    echo 'Use --first-install alone' >&2
    exit 1
fi
version=25.12.6
image=openwrt-$version-armsr-armv8-generic-ext4-combined-efi.img
sha256=77a3802b583a6964ccb868c80f83a6ea0eb5847d3835350b5f0bcbf6f141d1d3
dir=work/openwrt-vm
mkdir -p "$dir"
command -v qemu-system-aarch64 >/dev/null || {
    echo 'Нужен QEMU: brew install qemu, apt install qemu-system-arm или nix shell nixpkgs#qemu' >&2
    exit 1
}
if [ ! -f "$dir/$image" ]; then
    curl -fL --retry 2 "https://downloads.openwrt.org/releases/$version/targets/armsr/armv8/$image.gz" -o "$dir/$image.gz.part"
    if command -v sha256sum >/dev/null; then sum=sha256sum; else sum='shasum -a 256'; fi
    printf '%s  %s\n' "$sha256" "$dir/$image.gz.part" | $sum -c - >/dev/null || { echo 'Образ OpenWrt не совпал с контрольной суммой' >&2; exit 1; }
    gunzip -c "$dir/$image.gz.part" > "$dir/$image"
    rm "$dir/$image.gz.part"
fi
disk=disk.img
[ "$client" = 0 ] || disk=client.img
[ "$first" = 0 ] || disk=first-install.img
exec 9>"$dir/$disk.lock"
flock -n 9 || { echo "VM already running: $disk" >&2; exit 1; }
if [ "$fresh" = 1 ] || [ ! -f "$dir/$disk" ]; then
    cp "$dir/$image" "$dir/$disk.part"
    mv "$dir/$disk.part" "$dir/$disk"
fi
share=$(dirname "$(dirname "$(command -v qemu-system-aarch64)")")/share/qemu
firmware=${IOLIT_OPENWRT_FIRMWARE:-}
if [ -z "$firmware" ]; then
    for candidate in "$share/edk2-aarch64-code.fd" \
        /usr/share/edk2/aarch64/QEMU_CODE.fd \
        /usr/share/edk2/aarch64/QEMU_EFI.fd \
        /usr/share/edk2/aarch64/edk2-aarch64-code.fd; do
        if [ -f "$candidate" ]; then firmware=$candidate; break; fi
    done
fi
[ -f "$firmware" ] || { echo "Не найдена прошивка UEFI: $firmware" >&2; exit 1; }
case "$(uname -s)-$(uname -m)" in
    Darwin-arm64) accel='-accel hvf -cpu host' ;;
    Linux-aarch64) accel='-accel kvm -cpu host' ;;
    *) accel='-cpu cortex-a72' ;;
esac
if [ "$client" = 0 ] && [ "$lan" = 0 ]; then
echo 'Когда загрузится, нажмите Enter и один раз включите DHCP:'
echo '  uci set network.lan.proto=dhcp; uci delete network.lan.ipaddr; uci commit network; /etc/init.d/network restart'
echo "Потом из другого терминала: ssh -p 2222 root@$endpoint"
echo "Веб-интерфейс после установки: http://$endpoint:8089/#<токен из iolitctl web>"
fi
if [ "$client" = 1 ]; then
    echo 'LAN client only: no direct user-mode internet. Configure 192.168.77.2/24, gateway/DNS 192.168.77.1 in its console.'
    set -- -nic socket,model=virtio-net-pci,mac=52:54:00:12:34:58,connect=127.0.0.1:10090
else
    set -- -nic user,model=virtio-net-pci,mac=52:54:00:12:34:56,hostfwd=tcp:$endpoint:2222-:22,hostfwd=tcp:$endpoint:8089-:8089
    if [ "$lan" = 1 ]; then
        echo 'Router: eth0 WAN, eth1 isolated LAN. Run scripts/setup_openwrt_lab.sh after boot.'
        set -- "$@" -nic socket,model=virtio-net-pci,mac=52:54:00:12:34:57,listen=127.0.0.1:10090
    fi
fi
# shellcheck disable=SC2086
exec qemu-system-aarch64 -M virt $accel -smp 2 -m 512 -bios "$firmware" \
    -drive "file=$dir/$disk,format=raw,if=virtio" \
    "$@" \
    -nographic
