#!/bin/sh
# Start a disposable OpenWrt test router in QEMU for the router archives.
#   sh scripts/openwrt_vm.sh           start (downloads the image once)
#   sh scripts/openwrt_vm.sh --fresh   start from a clean image
# arm64 guest: hardware-accelerated on Apple Silicon (hvf) and arm64 Linux
# (kvm), emulated elsewhere. SSH: ssh -p 2222 root@127.0.0.1 (no password).
# The console stays in this terminal; Ctrl-A X stops the VM.
set -eu
cd "$(dirname "$0")/.."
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
if [ "${1:-}" = --fresh ] || [ ! -f "$dir/disk.img" ]; then cp "$dir/$image" "$dir/disk.img"; fi
share=$(dirname "$(dirname "$(command -v qemu-system-aarch64)")")/share/qemu
firmware=$share/edk2-aarch64-code.fd
[ -f "$firmware" ] || { echo "Не найдена прошивка UEFI: $firmware" >&2; exit 1; }
case "$(uname -s)-$(uname -m)" in
    Darwin-arm64) accel='-accel hvf -cpu host' ;;
    Linux-aarch64) accel='-accel kvm -cpu host' ;;
    *) accel='-cpu cortex-a72' ;;
esac
echo 'Когда загрузится, нажмите Enter и один раз включите DHCP:'
echo '  uci set network.lan.proto=dhcp; uci delete network.lan.ipaddr; uci commit network; /etc/init.d/network restart'
echo 'Потом из другого терминала: ssh -p 2222 root@127.0.0.1'
echo 'Веб-интерфейс после установки: http://127.0.0.1:8089/#<токен из iolitctl web>'
# shellcheck disable=SC2086
exec qemu-system-aarch64 -M virt $accel -smp 2 -m 512 -bios "$firmware" \
    -drive "file=$dir/disk.img,format=raw,if=virtio" \
    -nic user,model=virtio-net-pci,hostfwd=tcp:127.0.0.1:2222-:22,hostfwd=tcp:127.0.0.1:8089-:8089 \
    -nographic
