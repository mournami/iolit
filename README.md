<div align="center">

<img src="resources/icon.svg" width="104" height="104" alt="">

# Iolit

**For one computer or your home network**

[**Download**](https://github.com/iolitapp/iolit/releases/latest) · [Routers and TV](#routers-and-tvs) · [Terminal](#iolitctl) · [Help](#troubleshooting)

English · [Русский](README.ru.md) · [Telegram](https://t.me/iolitdev)

</div>

Iolit helps you reach YouTube and Discord when your provider restricts access.
It tests connections and selects a packet processing strategy on your computer
or router. Traffic goes directly to the sites you visit. Telegram Desktop has
its own optional [local proxy](#telegram-proxy). The interface is in Russian.

| Where you need Iolit | Start here |
| --- | --- |
| Windows 10 or 11 | [Windows installer](#install-on-windows) |
| Linux x86_64 | [DEB, RPM, archive, AppImage or Nix](#install-on-linux-x86_64) |
| Apple Silicon Mac | [macOS 13 or later](#macos), experimental |
| Phones, TVs and other devices at home | [Router tab](#routers-and-tvs) for OpenWrt and experimental Entware installs |

<p align="center">
  <img src="docs/assets/main-window.png" width="920" alt="Iolit home screen with the bypass switch, service checks and quick settings">
</p>

## What's new in 0.7.1

Iolit now downloads application updates, strategies and router builds from [iolitapp/iolit](https://github.com/iolitapp/iolit). If an older version cannot find the update, download the [latest installer](https://github.com/iolitapp/iolit/releases/latest) for your platform.

## What's new in 0.7.0

- **Router setup** is part of the desktop app. Check compatibility, install Iolit or open the control panel of an existing installation.
- **Settings** are grouped by task. In «Оформление» (Appearance), choose the background, primary color and accent separately. The primary color changes the active bypass panel and the crystal gradient. The accent changes buttons, links and selections. You can also change the font or upload an icon.
- **Window scaling** keeps text, buttons and icons in proportion as you enlarge the window.
- **The new crystal** appears in the app and in the terminal. Run [`iolitctl preview`](#iolitctl) to see it animate.

Check the [releases page](https://github.com/iolitapp/iolit/releases) for available versions and platforms.

> [!IMPORTANT]
> **macOS ARM64.** GitHub Actions could not allocate a Mac for [build #132](https://github.com/iolitapp/iolit/actions/runs/51463640239). If the [0.7.0 release](https://github.com/iolitapp/iolit/releases/tag/v0.7.0) has no `macos-arm64.zip` yet, use [Iolit 0.6.4 for Mac](https://github.com/iolitapp/iolit/releases/tag/v0.6.4). The Mac update will follow once its checks pass.

## Install on Windows

1. Download **`Iolit-Setup.exe`** from the
   [latest release](https://github.com/iolitapp/iolit/releases/latest).
2. Run it and allow the administrator prompt. The installer does the rest and
   opens the app.
3. Press **«Включить обход»** (turn on). The first time, Iolit finds a working
   strategy; this takes up to three minutes.

The bypass stays off until you turn it on. The interface is in Russian.

> [!NOTE]
> The installer includes the WinDivert packet driver and currently has no Windows
> signature. SmartScreen may show a warning. Use this repository's release page
> for downloads. See the [code signing policy](#code-signing-policy).

## Install on Linux x86_64

Iolit on Linux has been tried on Arch/EndeavourOS and on Ubuntu 24.04 in CI;
other distributions are not verified. It needs nftables with NFQUEUE, and the
window also needs GTK3, WebKitGTK 4.1 and AppIndicator. All files are in the
[latest release](https://github.com/iolitapp/iolit/releases/latest). Choose an option below.

**DEB or RPM package** (since 0.5.3). If you used the archive before, remove it
first with `sudo /opt/iolit/install.sh --uninstall`; without `--purge` your
settings stay.

```sh
sudo apt install ./Iolit-*-linux-x86_64.deb    # or: sudo dnf install ./Iolit-*-linux-x86_64.rpm
sudo usermod -aG iolit "$USER"
sudo systemctl enable --now iolit
```

Log in again to join the `iolit` group, then run `iolit-gui`. The package
installs into `/usr/lib/iolit` and does not start the service by itself.
Removing it stops the service and keeps your settings in `/var/lib/iolit`. The
DEB is tested in CI on Ubuntu 24.04; the RPM has not been tried on Fedora yet.

**Archive** `Iolit-<version>-linux-x86_64.tar.gz`:

```sh
tar -xzf Iolit-*-linux-x86_64.tar.gz
sudo sh iolit/install.sh
```

Log in again, then run `iolit-gui` as your regular user. Since 0.5.6 every kind
of install updates when you press «Обновить»; on an older version, install the
new one by hand once.

**AppImage** `Iolit-<version>-linux-x86_64.AppImage` is the window alone, with
its own libraries; it does not install the service or nfqws2. Install the
service of the same version from the package or the archive first, then make
the AppImage executable (`chmod +x`) and run it as your regular user. If FUSE is
unavailable, add `--appimage-extract-and-run`. It is built on Ubuntu 24.04 and
may not start on systems with an older glibc.

**Nix.** On NixOS add the flake and enable the module (built from source):

```nix
inputs.iolit.url = "github:iolitapp/iolit";
# in the system's modules:
iolit.nixosModules.default
{
  services.iolit.enable = true;
  services.iolit.gui.enable = true; # the window
  users.users.alice.extraGroups = [ "iolit" ]; # your user name
}
```

For a terminal-only workflow, see [iolitctl](#iolitctl).

## macOS

The Mac version is in development and experimental: it has had little testing,
and none of it on a Russian provider yet. It needs an Apple Silicon Mac with
macOS 13 or newer.

1. Download `Iolit-<version>-macos-arm64.zip` from the
   [latest release with a Mac archive](https://github.com/iolitapp/iolit/releases), unzip it
   and move **Iolit** to Applications.
2. Open it. Apple has not notarized the app, so macOS refuses the first time:
   open System Settings → Privacy & Security and press "Open Anyway".
3. Press «Установить службу» (install the service) and enter the administrator
   password.

Later versions install when you press «Обновить». To remove the service, run
`sudo /Library/Iolit/install.sh --uninstall`, then delete the app.

**nix-darwin.** On an Apple Silicon Mac add the flake and enable the module with
the service and `iolitctl` (built from source):

```nix
inputs.iolit.url = "github:iolitapp/iolit";
# in darwinSystem's modules:
iolit.darwinModules.default
{ services.iolit.enable = true; }
```

Nix updates this service; «Обновить» in the window does not. The window is
the same Iolit.app from the releases: do not press «Установить службу» in it.
Remove a service installed by the app first:
`sudo /Library/Iolit/install.sh --uninstall`.

## Routers and TVs

Once installed, Iolit runs on the router for devices that reach the internet through it.
You can shut down the computer. Smart TVs, Android TV and Google TV need no extra TV app.

You need an OpenSSH client on your computer and **ARM64 or ARMv7** hardware with root SSH access.
The wizard leaves the firmware unchanged. Entware users need a working installation before starting.

| Option in «Роутер» | What you need | Test coverage |
| --- | --- | --- |
| OpenWrt | OpenWrt with firewall4, flow offloading disabled, administrator password or SSH key. Usually port `22` | Installation, client traffic and reboot tested in an [ARM64 lab](docs/development.md#openwrt-two-vm-lab-063-checkpoint) with Iolit 0.6.3 |
| Keenetic / Netcraze | Entware running via OPKG, Entware root password. Usually port `222`, or `22` with the built-in SSH server disabled | Experimental. Physical models still need testing |
| Другая с Entware (other) | Entware root access, `rc.unslung` startup and NFQUEUE support | Experimental. OPKG alone does not establish compatibility |

**Keenetic Sprinter owners** should check the model number on the label. KN-3710 uses MIPS and has no Iolit build.
KN-3711 uses ARM and still needs Entware and firmware checks.
See the [router revisions and TV test plan](docs/router-tv-compatibility.md) in Russian.

### First installation

1. Connect the computer to the router by Wi-Fi or Ethernet and open **«Роутер»** in the desktop app.
2. Select the system, verify the address and enter the password. Open **«Порт и способ входа»** to change the port or use SSH keys.
3. Press **«Подключиться и проверить»** (connect and check). Review the model and results. The check leaves router settings unchanged.
4. Choose **«Установить и настроить»** for automatic setup or **«Только установить»** to configure later. The package and any missing OpenWrt components may require an internet connection.
5. Press **«Открыть панель Iolit»**. If all checks pass without bypass during a fresh setup, it stays off. Reinstalling preserves settings and custom domains.

**Test from the TV.** Connect it to the router, start a video and seek forward.
A YouTube homepage check cannot verify playback. Test Discord voice separately too.

Reconnect to open the panel, update or reinstall Iolit. If automatic setup was interrupted,
press **«Повторить настройку»** to retry. Keep the panel URL and QR code private. Both contain an access key.

## iolitctl

The CLI and window control the same service. Try `iolitctl preview` without a running service.
It animates the crystal for six seconds in a color terminal. Press Ctrl+C to stop early.
Redirected output and `--no-color` show a single frame.

<p align="center">
  <img src="docs/assets/iolitctl.gif" width="820" alt="The Iolit crystal and strategy search progress in iolitctl">
</p>

| Command | Purpose |
| --- | --- |
| `iolitctl status` | Show state, strategy and engine. Use `iolitctl status --json` in scripts |
| `iolitctl on` / `iolitctl off` | Turn bypass on or off |
| `iolitctl check` / `iolitctl doctor` | Check service access or diagnose system issues |
| `iolitctl select` / `iolitctl repair` | Find a strategy for all services or retry only the failing ones |
| `iolitctl watch` / `iolitctl cancel` | Follow or cancel a running check or strategy search |
| `iolitctl web` | Print a private panel URL and QR code as root on the OpenWrt router |
| `iolitctl help` / `iolitctl help select` | List commands or read help for one command |

DEB and RPM packages include `man iolitctl` and Tab completion for bash, zsh and fish.

## Using Iolit

- **Главная → Проверить** (check) tests the YouTube homepage, Discord API, UDP via STUN and HTTPS on Cloudflare. Results depend on the network.
- **Подобрать стратегию** tries different ways to process packets. Iolit can combine strategies when different approaches work for different services. **Починить** retries only the failing services.
- **Настройки → Обход блокировок** lets you select a strategy and YouTube video mode. **Запуск и обновления** shows service startup and update settings.
- **Свои сайты** adds domains to the built-in lists. Enter a domain such as `example.com` to include its subdomains automatically.
- **Защищённый DNS** enables secure DNS on Windows 11. On Linux and the router, configure DNS through the operating system.
- **Журнал службы** shows recent activity. For support, use **Сохранить отчёт** in «Подробности» and review the report before sharing.

## How it works

The window and `iolitctl` send commands to the local `zapretd` service.
The service can continue processing packets, testing connections and selecting
strategies after you close the window. It runs `winws2` with WinDivert on Windows
and `nfqws2` with nftables on Linux. The router runs a separate service with its
own settings. The desktop home switch controls the computer. Use the router panel
for the home network.

The build converts Flowseal strategies into a signed bundle. There is no need to run
the original `.bat` files manually. Desktop strategies update automatically.
Routers use the strategies included in their installation package.

## What changes on Windows

- A folder in `C:\Program Files\Iolit`, shortcuts in the Start menu and on the
  desktop, and an entry in "Apps".
- The **Iolit** service, which starts with Windows. Its settings live in
  `C:\ProgramData\Iolit`.
- The **WinDivert** driver, loaded while the bypass is on. If you need to stop
  everything at once, use the «Iolit — остановить WinDivert» shortcut.
- The system DNS changes only if you turn on secure DNS yourself. Turn it off
  and your previous settings come back.
- `127.0.0.1:1443` opens only while the Telegram proxy is on.

## Troubleshooting

| What you see | Code | What to do |
| --- | --- | --- |
| Router tab missing | | Check the desktop version. The wizard is in the 0.7.0 desktop window. The router web panel has no installer tab. |
| Entware login fails | | Check that Entware is running and use the SSH port and root password for Entware. |
| Compatibility check stopped | | Expand the results. Include the model, OS version, architecture and error text in an issue. Omit passwords, panel URLs and keys. |
| «Служба не найдена» (service not found) | `SVC-DOWN` | On Linux, check `systemctl status iolit`. On Windows, restart the computer. If that does not help, install the latest version over it and send us the report. |
| Doctor says another program holds WinDivert | `WD-BUSY` | Usually an old zapret or GoodbyeDPI. Close it, press the «Iolit — остановить WinDivert» shortcut and turn the bypass on again. If that does not help, restart the computer. Use "Restart", not "Shut down": after a shutdown, fast startup keeps the driver in memory. |
| A check fails with a DNS error | `DNS-BLOCKED` | Your provider hides the real address, and the bypass cannot fix that. Turn on secure DNS from the hint or in «Настройки» (settings). |
| The YouTube site opens but video does not play | | In «Настройки» try another «Режим видео YouTube» (YouTube video mode), then restart the browser. |
| Discord voice does not work | | The current strategy does not cover UDP. Press «Подобрать стратегию». |
| A VPN is on, and YouTube or Discord are slow | | The bypass leaves traffic inside the VPN alone and works for what goes past it. Exclude the browser, Discord or these sites from the VPN (split tunneling in its settings), and they go direct, through the bypass. Selection and checks go past the VPN by themselves. |
| Updates do not download | | Check access to GitHub. App and strategy updates have mirrors. For router packages, repeat the check once connectivity returns. |
| «Порт 1443 занят» (port 1443 is busy) | `TG-PORT` | Most likely the original TG WS Proxy is running. Close it; the same proxy is built in. |

Every code the app can show, with what to do, is in [docs/ERRORS.md](docs/ERRORS.md).

If nothing here helped, save the report («Подробности» on the main page →
«Сохранить отчёт») and attach it to an
[issue](https://github.com/iolitapp/iolit/issues).

## Support

Something does not work, or you have a question or an idea? Write to us in the
Telegram channel [@iolitdev](https://t.me/iolitdev) or open an
[issue](https://github.com/iolitapp/iolit/issues). For a bug, attach the report
file: it hides your IP addresses and domains.

## Telegram proxy

Off by default. It has its own switch in «Настройки» and does not depend on
the bypass. It is our Rust port of the core of
[Flowseal/tg-ws-proxy](https://github.com/Flowseal/tg-ws-proxy). Telegram
Desktop connects to `127.0.0.1:1443`, and the service carries its traffic over
a WebSocket to Telegram's own gateways (`kws*.web.telegram.org`), or over plain
TCP when a server has no gateway. The traffic stays encrypted by Telegram; the
proxy only carries it inside a WebSocket.

We left out the original's Cloudflare fallback so that nobody else is in the
chain. The downside is that where direct TCP to Telegram is blocked, some media
may not load. The secret for the `tg://proxy` link is created on your computer
and never leaves it.

## Privacy policy

Iolit requires no account and collects no telemetry.

- **Router.** The wizard uses SSH and remembers the address and port after a successful check.
  Clear them under «Порт и способ входа». The SSH host key is stored separately.
  The password stays in memory until you end the session or exit the app.
  Press «Завершить и забыть пароль» when done. The desktop app can fetch a signed
  package from GitHub without including the router address or password in the request.
- **Checks.** When you press «Проверить» or «Подобрать стратегию», and every 10
  minutes while the bypass is on. These are ordinary requests to
  `www.gstatic.com`, `www.youtube.com`, `discord.com`, `www.cloudflare.com` and
  the STUN server `stun.l.google.com`. Picking
  a strategy also loads from `speed.cloudflare.com` and YouTube's video servers
  (`redirector.googlevideo.com` and the `googlevideo.com` server it names).
- **Updates.** Every 6 hours (strategies also a few minutes after start), from
  this repository's GitHub releases. If GitHub does not open, the same signed
  files come from `raw.githubusercontent.com`, and strategies also from
  `cdn.jsdelivr.net`.
- **Secure DNS**, if you turn it on. Your DNS queries then go to Cloudflare,
  Google or Quad9 instead of your provider.
- **Telegram proxy**, if you turn it on. Telegram Desktop's traffic then goes
  to Telegram's servers.

The report is saved only to the file you choose and is never sent anywhere on
its own. IP addresses, your domains and the proxy secret are replaced with
asterisks. Logs stay on the device.

## Uninstall

- **Router.** Reconnect through the wizard, select «Удалить Iolit с роутера» and confirm the address. This stops bypass for the whole network. Settings and domains remain in `/etc/iolit` on OpenWrt or `/opt/etc/iolit` on Entware.
- **Windows.** Settings → Apps → Iolit → Uninstall. Settings remain in `C:\ProgramData\Iolit`.
- **Linux.** Remove the package with your package manager. For archive installs, run `sudo /opt/iolit/install.sh --uninstall`. Deleting the AppImage alone leaves the service installed.
- **macOS.** Run `sudo /Library/Iolit/install.sh --uninstall`, then delete the app. On NixOS and nix-darwin, disable the module and rebuild the configuration.

## Code signing policy

> [!IMPORTANT]
> The installers in Releases are **not signed** yet, which is why Windows
> SmartScreen warns about them.

We asked [SignPath Foundation](https://signpath.org) for free code signing and
were turned down: the project is not well enough known yet. We will apply again
once more people use it.

Updates inside the app are signed with our own key and checked against a key
built into the app, even though the installer itself has no Windows signature.

What the app sends over the network is described in the
[privacy policy](#privacy-policy).

## Credits

We did not invent the bypass and did not build it. We put it into one app and
added selection, checks and updates. Thanks to:

- [bol-van/zapret2](https://github.com/bol-van/zapret2): the `winws2` and
  `nfqws2` engines.
- [Flowseal/zapret-discord-youtube](https://github.com/Flowseal/zapret-discord-youtube):
  the strategies and lists (MIT).
- [Flowseal/tg-ws-proxy](https://github.com/Flowseal/tg-ws-proxy): the Telegram
  proxy ours is ported from (MIT).
- [WinDivert](https://github.com/basil00/WinDivert) by basil00: the packet
  driver (LGPLv3 / GPLv2).

Full notices: [`licenses/THIRD-PARTY.md`](licenses/THIRD-PARTY.md). How to
build and check the code: [`docs/development.md`](docs/development.md).

## License

GNU GPL version 3 only (`GPL-3.0-only`), see [`LICENSE`](LICENSE). Forks and
builds that are passed on must publish their complete source under the same
license. The license was MIT until 2026-11-15; copies taken before that date
keep their MIT terms.

## Maintainers

Maintained by the [Iolit Team](https://github.com/iolitapp).

Also, special thanks to [Codex](https://openai.com/codex/) and
[Claude Code](https://claude.com/claude-code).
