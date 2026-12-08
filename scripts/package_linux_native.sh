#!/bin/sh
# Build native systemd packages from the checked full Linux archive using fpm.
set -eu
cd "$(dirname "$0")/.."
command -v fpm >/dev/null
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
 tar -xzf outputs/iolit-linux-x86_64-development.tar.gz -C "$stage"
pkg="$stage/iolit"
(cd "$pkg" && sha256sum -c SHA256SUMS >/dev/null)
version=$(cat "$pkg/VERSION")
test "$(cat "$pkg/ARCH")" = x86_64
root="$stage/root"
mkdir -p "$root/usr/lib/iolit" "$root/usr/bin" "$root/usr/lib/systemd/system" "$root/usr/lib/sysusers.d" "$root/usr/lib/modules-load.d" "$root/usr/share/applications" "$root/usr/share/icons/hicolor/128x128/apps" "$root/usr/share/licenses/iolit"
cp -R "$pkg/bin" "$pkg/runtime" "$root/usr/lib/iolit/"
cp "$pkg/VERSION" "$root/usr/lib/iolit/"
cp "$pkg/LICENSE" "$root/usr/share/licenses/iolit/"
cp -R "$pkg/licenses" "$root/usr/share/licenses/iolit/third-party"
ln -s /usr/lib/iolit/bin/iolitctl "$root/usr/bin/iolitctl"
ln -s /usr/lib/iolit/bin/iolit-gui "$root/usr/bin/iolit-gui"
sed 's|/opt/iolit|/usr/lib/iolit|g' "$pkg/init/iolit.service" > "$root/usr/lib/systemd/system/iolit.service"
sed 's|/opt/iolit/bin/iolit-gui|iolit-gui|g' "$pkg/gui/io.zapret.desktop.desktop" > "$root/usr/share/applications/io.zapret.desktop.desktop"
cp "$pkg/gui/iolit.png" "$root/usr/share/icons/hicolor/128x128/apps/iolit.png"
install -Dm644 "$pkg/completions/iolitctl.bash" "$root/usr/share/bash-completion/completions/iolitctl"
install -Dm644 "$pkg/completions/iolitctl.fish" "$root/usr/share/fish/vendor_completions.d/iolitctl.fish"
install -Dm644 "$pkg/man/iolitctl.1.gz" "$root/usr/share/man/man1/iolitctl.1.gz"
printf 'g iolit -\n' > "$root/usr/lib/sysusers.d/iolit.conf"
printf 'nfnetlink_queue\n' > "$root/usr/lib/modules-load.d/iolit.conf"
cat > "$stage/pre" <<'HOOK'
#!/bin/sh
if [ -e /etc/systemd/system/iolit.service ]; then
 echo 'Remove the manual Iolit installation first (without --purge); settings in /var/lib/iolit are preserved.' >&2
 exit 1
fi
HOOK
cat > "$stage/post" <<'HOOK'
#!/bin/sh
systemd-sysusers /usr/lib/sysusers.d/iolit.conf || exit 1
if [ -d /run/systemd/system ]; then
 systemctl daemon-reload
 systemctl try-restart iolit.service || true
fi
echo 'Add your user to group iolit, log in again, then: sudo systemctl enable --now iolit; iolit-gui'
HOOK
cat > "$stage/remove" <<'HOOK'
#!/bin/sh
# fpm supplies remove/upgrade for deb, remaining package count for rpm.
case "${1:-}" in remove|0) if [ -d /run/systemd/system ]; then systemctl disable --now iolit.service || true; fi; rm -rf /var/cache/iolit ;; esac
HOOK
cat > "$stage/removed" <<'HOOK'
#!/bin/sh
if [ -d /run/systemd/system ]; then systemctl daemon-reload || true; fi
HOOK
for type in deb rpm; do
 if [ "$type" = deb ]; then
  set -- --depends libc6 --depends libgtk-3-0 --depends libwebkit2gtk-4.1-0 --depends libayatana-appindicator3-1 --depends nftables --depends systemd --depends xdg-utils
  arch=amd64
 else
  set -- --depends glibc --depends gtk3 --depends webkit2gtk4.1 --depends libayatana-appindicator-gtk3 --depends nftables --depends systemd --depends xdg-utils
  arch=x86_64
 fi
 # Debian's zsh does not read site-functions; Fedora's has no vendor-completions.
 rm -rf "$root/usr/share/zsh"
 if [ "$type" = deb ]; then zsh_dir=vendor-completions; else zsh_dir=site-functions; fi
 install -Dm644 "$pkg/completions/iolitctl.zsh" "$root/usr/share/zsh/$zsh_dir/_iolitctl"
 # Tells the service which package to update itself from.
 printf '%s\n' "$type" > "$root/usr/lib/iolit/PACKAGE"
 output="outputs/Iolit-$version-linux-x86_64.$type"
 fpm -s dir -t "$type" -n iolit -v "$version" --architecture "$arch" --license GPL-3.0-only --url https://github.com/mournami/iolit --maintainer 'Iolit contributors' --description 'Iolit GUI, privileged service and nfqws2 runtime' --before-install "$stage/pre" --after-install "$stage/post" --before-remove "$stage/remove" --after-remove "$stage/removed" "$@" --force --package "$output" -C "$root" .
 (cd outputs && sha256sum "$(basename "$output")" > "$(basename "$output").sha256")
done
