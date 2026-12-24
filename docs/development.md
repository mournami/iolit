# Development

Iolit was called Zapret Desktop until 2026-11-17. New installations go to
`Program Files\Iolit` with data in `ProgramData\Iolit`; installations made
before that stay and are updated in `Program Files\Zapret Desktop` with data in
`ProgramData\ZapretDesktop`. The data folder follows the install folder, never
what exists in ProgramData. The service key `ZapretDesktop` and the crate names
keep the old name for now.

How the repository is laid out and how to build and check it. For what the
application does and how to use it, see the [README](../README.md).

## Components

- `ui/`: Svelte 5 interface, Russian language, local assets only.
- `src-tauri/`: unprivileged Rust desktop shell: window, tray, file dialogs, report export and the router setup wizard.
- `crates/iolit-router/`: OpenSSH connection, compatibility checks, package verification, installation and removal on OpenWrt and Entware.
- `crates/iolitctl/`: terminal client for the service and a local crystal animation preview.
- `crates/zapret-core/`: daemon API types, strategy compiler, composite, probes, bundle signatures, report masking. No OS calls.
- `crates/zapretd/`: platform service for strategy selection, probes, updates, engine supervision and the optional router web interface.
- `crates/zbuild/`: CI tool that compiles Flowseal `.bat` profiles and builds and signs bundles and app update manifests.
- `crates/zsetup/`: the Windows installer and uninstaller.
  `src/telegram/` is an optional local MTProto proxy for Telegram Desktop, a Rust
  port of the core of `Flowseal/tg-ws-proxy`.
- `engines/macos/`: MIT-licensed fork of `naladwepo/zapret-for-mac`, pinned to commit
  `763790eb671b7bc5d89399b8af46ebed70a39f0d`. Native PF-log/BPF packet transport;
  **no silent fallback to the TCP-only proxy**. Original attribution and tests retained.
- `resources/upstream.lock.json`: immutable versions and archive hashes.
- `packaging/`, `scripts/`: native installers and reproducible build preparation.


## macOS (frozen until phase 5)

Prerequisites: Rust stable, Node 22+, Go 1.26+, Apple command-line tools.

```sh
npm ci
python3 scripts/prepare_engines.py --platform macos
sh scripts/package_macos.sh
CC=/usr/bin/clang CXX=/usr/bin/clang++ npm run desktop:dev
```

The app opens without privileges. Packet processing only becomes available after
installing the included service package. macOS Installer asks for administrator
authorization. A fresh install starts with packet processing **disabled**.

Build distributable app and disk image:

```sh
CC=/usr/bin/clang CXX=/usr/bin/clang++ npm run desktop:build -- --bundles app
sh scripts/distribute_macos.sh
```

For a signed build set `APPLE_SIGNING_IDENTITY` for Tauri and
`ZAPRET_INSTALLER_IDENTITY` for the helper package. Signing/notarization must use
the publisher's real Apple Developer account. No signing secrets are stored here.

## Linux service build (x86_64)

### Development checkpoint: 2026-11-25

Validated locally on EndeavourOS with KDE/NVIDIA: static x86_64 service and CLI,
22 translated nfqws profiles, packet-engine lifecycle and crash recovery,
systemd installation and upgrade, user-domain reload, Doctor, reports, and the
GTK desktop client. The tester confirmed Discord and SoundCloud working and
the frameless GUI with a single scrollbar. Explicit X11/Wayland acceptance is
tracked below; the desktop binary still depends on compatible system libraries.

YouTube video playback remains unresolved on this test network. With the tested
composite, TLS to the homepage and redirector succeeds while a GoogleVideo
media node times out during TLS. Homepage checks and automatic selection do
not establish media playback. Strategy effectiveness on other networks still
needs testing. Service packet/modification/error counters are placeholders;
use the queue and nftables diagnostics for actual traffic evidence.

This checkpoint keeps the previously exercised packet path. Post-NAT capture,
conntrack exemptions for generated packets, and selection against a media node
are deferred until their native packet-path tests are verified. Other pending
work includes native OpenRC/runit acceptance, the distribution matrix, aarch64,
and Linux strategy/application update channels.

### Build and validation

On x86_64 Linux, install the Rust standard library for `x86_64-unknown-linux-musl`,
a musl C compiler (`musl-gcc`), and GNU binutils. From the repository root run:

```sh
cargo test --locked -p zapret-core -p zapretd -p zbuild -p iolitctl
sh scripts/build_linux.sh
```

If the Rust musl target is installed and Clang is available, the release
archive can also be built using Rust's bundled linker. With that Rust toolchain
selected in `PATH`, run the following from the repository root:

```sh
host=$(rustc -vV | sed -n 's/^host: //p')
CC_x86_64_unknown_linux_musl=clang \
CFLAGS_x86_64_unknown_linux_musl='-ffreestanding -nostdlibinc -DRING_CORE_NOSTDLIBINC=1' \
CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_LINKER="$(rustc --print sysroot)/lib/rustlib/$host/bin/rust-lld" \
sh scripts/build_linux.sh
```

The script produces `outputs/iolit-linux-x86_64-development.tar.gz` and checks
that the service and CLI have no ELF interpreter or shared library dependencies. CI
extracts this archive on Ubuntu and checks the service over its Unix socket.
The archive includes the pinned catalog, referenced domain lists and fake payloads.
The catalog keeps the shared compiler representation. The Linux adapter extracts
TCP/UDP capture ports and resolves the final nfqws arguments at launch. Unknown
options mark a strategy unavailable during runtime preparation. Packet processing uses queue 200 and fwmark 0x40000000. The service creates
its own `inet iolit` table and removes it on disable and normal shutdown.

To check the archive locally on Linux with user namespaces enabled, install
`socat` and `jq`, then run as your regular user:

```sh
tar -xzf outputs/iolit-linux-x86_64-development.tar.gz -C outputs
sh scripts/check_linux_service.sh outputs/iolit
```

The check starts the service with private network, mount and PID namespaces.
It queries the root-only socket, then sends SIGTERM and checks socket cleanup. CI also checks access through the iolit group.

Fetch the x86_64 engine, nfqws2 from the zapret2 v1.0.7 release (the build
Flowseal 2.0.0 ships as winws2.exe), with:

```sh
sh scripts/fetch_linux_engine.sh
```

The script verifies the release archive's SHA-256 and the binary's SHA-256 from
the release's `sha256sum.txt` before extracting `work/nfqws2`.
The upstream Git source snapshot contains source code. Prebuilt Linux engines
are distributed in release archives.

To prepare and optionally validate the Linux runtime with that binary:

```sh
cargo run --locked -p zbuild -- prepare-linux --out work/linux-runtime --nfqws work/nfqws2
```

Use a fresh output directory. The optional engine runs with `--dry-run` for every
translated profile. The static development archive includes upstream nfqws2 v1.0.7 and the
experimental nftables adapter. A Linux bundle can be prepared with `--out resources/runtime/linux`, then packaged
and signed through the existing key configuration:

```sh
cargo run --locked -p zbuild -- bundle-linux --version 2026.11.24.1 --flowseal 1.10.4
cargo run --locked -p zbuild -- sign --manifest work/bundle-linux/manifest.unsigned.json --out work/bundle-linux/manifest.json
```

The signing command reads `ZAPRET_BUNDLE_SIGNING_KEY`. Linux archives use
`bundle-linux-<version>.tar.gz`. Publishing and automatic Linux bundle updates
are pending their separate release channel.

The packet-engine lifecycle check requires root and runs in a private network,
mount and PID namespace:

```sh
sudo sh scripts/check_linux_engine.sh outputs/iolit
```

It enables the engine, checks the table and running state, updates a user domain,
disables and re-enables the engine, then stops the service. A separate nftables
table is checked throughout. A pre-existing `inet iolit` table causes enable to
fail. The adapter removes only the table it created during that process.
A root-owned generation record and an nftables table comment allow the next
service process to recover after SIGKILL. Recovery matches the engine executable
by device/inode and its generation-specific pidfile argument, then signals it
through a pidfd. This recovery path needs Linux 5.3 or newer. The lifecycle check
also kills the service and checks its next startup and preserved enabled state.

For a real installation where HTTPS probes pass but the browser or media fails:

```sh
sudo sh scripts/diagnose_linux_network.sh
```

This prints the installed strategy, whether `soundcloud.com` is present in the
saved and engine lists, queue progress/drops, nftables counters, and separate
IPv4/IPv6 and TLS 1.2/1.3 HTTPS results. HTTP/3 is checked when curl supports it.
It leaves the installed engine and network settings in place. An optional
`*.googlevideo.com` or `*.sndcdn.com` hostname from the browser network inspector
adds handshake checks for that media endpoint. An HTTP error at its root can be
normal. Neither these checks nor the built-in YouTube homepage probe establish
that media playback works; signed stream URLs and the browser transport remain
separate evidence. Test video playback and Discord voice before accepting a
strategy on a real network.

To investigate YouTube playback specifically, open the browser network inspector,
filter by `videoplayback`, start a video and copy a fresh GoogleVideo request URL.
Leave bypass enabled and run:

```sh
python3 scripts/diagnose_youtube_media.py
```

Paste the URL at the hidden terminal prompt. The script compares partial media
requests over IPv4 HTTP/1.1, HTTP/2 and HTTP/3 when curl supports them. Each request
has a 12-second timeout and a 2 MiB response limit. Signed URLs stay out of command
arguments and printed results. HTTP 403 can mean an expired or rejected signed
request; it alone does not identify DPI. A successful partial request does not
establish full video/audio playback. Keep raw signed URLs local when sharing the
diagnostic output.

The media diagnostic prints system IPv4 DNS results, DNS/connect/TLS timings,
wall-clock duration and a failure stage. A generic curl connection deadline
includes TCP, TLS and QUIC and is reported as `connection_phase`; empty timing
fields alone do not establish a raw TCP failure. If native requests yield no media data,
it compares IPv4 answers from Cloudflare and Google DNS-over-HTTPS JSON endpoints
and retries up to two public addresses with curl `--resolve`. This preserves the
original TLS hostname and HTTP Host. Only the media hostname is sent to those
resolvers. System DNS settings are unchanged. curl's per-user configuration is
disabled for deterministic requests. A successful fixed-address request points
to DNS/address selection; it does not establish why the browser chose a failing
address.

When media requests time out before TCP connects, compare the same destination
addresses with bypass on and off, without a signed URL:

```sh
sudo python3 scripts/diagnose_linux_media_route.py MEDIA_HOST.googlevideo.com --compare-bypass
```

The script resolves addresses once, checks raw IPv4 TCP port 443 alongside
YouTube/GoogleVideo redirector controls, briefly disables bypass, repeats the
checks and restores the initially enabled state. `--also OTHER_HOST.googlevideo.com`
adds another media node. It restores bypass on errors and Ctrl+C and reports a
manual recovery command if service restoration fails. Without `--compare-bypass`
it only reads service state and tests current connectivity. A timeout in both
modes does not prove an IP block or a broken cache; it shows that the observed
TCP failure persists without Iolit's queue/rules. TLS and media remain separate
checks. Restoration tests run with:

```sh
python3 -m unittest discover -s scripts/tests -p 'test_linux_media_route.py'
```

Add `--tls` to measure TCP connection and TLS handshake separately. TLS checks
use the original hostname as SNI, normal certificate verification and ALPN. No
HTTP request or signed media URL is needed. The script prints its effective UID
and active strategy description so runs under different credentials or selected
strategies can be distinguished. Service commands also work through membership
in the `iolit` group: run without `sudo` to test with the desktop user's UID, for
example:

```sh
python3 scripts/diagnose_linux_media_route.py MEDIA_HOST.googlevideo.com --tls --compare-bypass
```

The service keeps its data folder root-only. It mirrors user domains to
`/run/iolit-nfqws/user-domains.txt`, readable by the group of `nobody`, so nfqws
can reload that list after dropping privileges.

## Linux desktop client

On an x86_64 GNU/Linux host with GTK3, WebKitGTK 4.1, an AppIndicator library, Node and the npm dependencies
installed, build the archive with its desktop client:

```sh
npm ci
sh scripts/build_linux.sh --gui
```

The package includes `bin/iolit-gui`, a desktop entry and its icon. The installer
checks the GUI's shared libraries before registering it. GTK, WebKitGTK and libayatana-appindicator3 (or libappindicator3) come
from the system. This GUI binary also requires a compatible glibc. It is built
against the build host's libraries. Static service/CLI compatibility is verified
separately from the desktop client.

Run `iolit-gui` as the ordinary user after installation. Service control uses the
same root-verified Unix socket and iolit group as the CLI. The window does not
elevate privileges. On Linux, exported GUI reports use the daemon's report
allowlist and public OS/kernel metadata.

On Wayland with the NVIDIA kernel module loaded, the GUI sets
`__NV_DISABLE_EXPLICIT_SYNC=1` before GTK starts. This is a workaround for the WebKitGTK
protocol-error failure observed on the local KDE/NVIDIA system. An explicit X11
backend or existing NVIDIA/WebKit renderer variables take precedence. The workaround is local
to the GUI process environment.

The Linux CI job builds the desktop client on Ubuntu 24.04 on every checked
commit. Native window interaction is tracked for both GTK backends:

| Desktop/session | GTK backend | State |
| --- | --- | --- |
| KDE Wayland | Default GTK selection | User confirmed the frameless GUI and single native scrollbar visually. Explicit backend acceptance is still pending. |
| KDE Wayland | X11 through XWayland | Pending |
| Native X11 session | X11 | Pending |
| GNOME Wayland | Wayland | Pending |

For local backend checks, fully exit the previous GUI through its tray menu,
then launch each backend separately:

```sh
GDK_BACKEND=wayland ./outputs/iolit/bin/iolit-gui
GDK_BACKEND=x11 ./outputs/iolit/bin/iolit-gui
```

Check the main page and settings, a single scrollbar per scroll area, dragging,
resizing, minimise/maximise/restore, tray exit, the taskbar icon and daemon
control. The XWayland check exercises the X11 backend in a Wayland session.
Native X11 session acceptance remains separate.

The launcher leaves GTK backend selection to the session by default. Both
backends use the same frameless window and application controls. Edge resizing
is handled by Tao/GTK; the application title row provides the drag region.
Linux uses a styled native WebKit scrollbar for each scroll area. OverlayScrollbars
is not instantiated there: WebKitGTK can paint its native scrollbar despite CSS
hiding it, producing two visible bars. Forced-colors mode uses system styling.

The experimental local AppImage packages the GUI separately from the installed
host service. See [AppImage build and test instructions](../packaging/linux/appimage/README.md).
Run `sh scripts/build_linux_appimage.sh`, or add `--bundle-only` to package an
existing GUI build. This is separate from the release archive and does not change
the system installation.

## Linux installation

The archive contains an offline POSIX shell installer and init definitions for
systemd, OpenRC and runit. Installation verifies `ARCH` and `SHA256SUMS`, checks
nftables and the queue module, creates the iolit group and registers the service.

```sh
tar -xzf outputs/iolit-linux-x86_64-development.tar.gz -C outputs
sudo sh outputs/iolit/install.sh
```

A fresh data folder starts disabled. Re-running an install from a newer archive
preserves `/var/lib/iolit`. The user identified by `SUDO_USER` or `DOAS_USER` is
added to the iolit group. A new login is needed for that membership to take effect.

```sh
sudo /opt/iolit/install.sh --uninstall
sudo /opt/iolit/install.sh --uninstall --purge
```

Uninstall retains service data. The explicit `--purge` flag removes it.
The installer uses flock to serialize changes. A transaction under
`/opt/.iolit-transaction` retains the previous program and changed init files
until the new service responds. Failed or interrupted installs roll back on
failure or retry. `--force` overrides the check for another running bypass.
Rollback waits for the restored service's control socket before removing the
transaction. For systemd it resets the failed unit's restart counter first.
The installer fixtures model delayed IPC startup; focused tests also verify
that a failed readiness check retains the transaction for a later retry.

The systemd unit bounds capabilities to networking, privilege dropping, ownership
changes, process inspection and process termination. The latter capabilities
support socket ownership, the nobody-readable domain list and crash recovery.

```sh
sh scripts/check_linux_installer.sh
```

This check uses fake init commands inside isolated mount/PID/network namespaces.
Without root it also creates a user namespace; when invoked with `sudo`, it
does not write a uid map. CI uses `sudo sh scripts/check_linux_installer.sh` to
avoid the runner's unprivileged user-namespace restrictions. System paths are
overlaid with private tmpfs mounts in both modes. It covers all three init branches, upgrades, failed
starts, interrupted installs, rollback, data retention and purge. The separate
`scripts/check_linux_systemd_install.sh` needs root on a clean disposable systemd
host. CI is configured to run that native check on Ubuntu. Its new job has not yet been run.
A fresh native installation on EndeavourOS was verified on 2026-11-24 by
pushmoveax: the service answered, started with bypass disabled, the systemd unit
was enabled and pushmoveax was added to the iolit group. Native OpenRC/runit and
the six-distribution acceptance matrix remain pending.

## Linux diagnostics

Doctor checks the nfqws executable and catalog, read access to nftables, the
nfnetlink queue interface, queue 200, the presence of inet iolit, competing bypass
processes and the system DNS result. It reads system state through the daemon.
Windows engine and driver checks remain in the Windows path.

The existing diagnostic report allowlist applies on Linux. It exports service
state and probe outcomes. User domains, addresses, engine output and raw logs
stay out of the exported report.

## Command-line client

The Linux archive includes `bin/iolitctl`. It connects through the existing
Unix socket, checks that the server runs as root and uses the same commands as
the desktop window. Members of the `iolit` group can control the service.

```sh
iolitctl status
iolitctl on
iolitctl off
iolitctl select
iolitctl check
iolitctl doctor
iolitctl strategy general
iolitctl domains add example.com
iolitctl domains list
iolitctl domains remove example.com
iolitctl report ./iolit-report.json
```

Run `iolitctl preview` in a color terminal for six seconds of the same animated
crystal used during checks. It works without the service. Redirecting output or
using `--no-color` prints a static frame. Ctrl+C ends the preview.

For service commands, add `--json` before or after the command for an `{"ok":true,"data":...}` response.
Command errors return exit status 1 and `{"ok":false,"error":"..."}` on stdout in
JSON mode. Human-readable errors go to stderr. The `ok` field confirms command
completion. Probe results and Doctor checks carry their own availability flags.

`select` and `check` wait for the daemon's operation, with a 300-second client
timeout. Closing the client leaves the daemon operation running. `status`
includes its progress in JSON mode. Reports are written by the client with mode
0600 and an atomic file replacement.

## Windows build

Run in Windows 10/11 x64 with Rust MSVC, Node and Visual Studio Build Tools:

```powershell
./scripts/build_windows.ps1
```

On macOS or Linux, `sh scripts/build_windows_cross.sh` cross-builds the same
installer with `cargo-xwin` (on this repository's macOS setup also set
`CC=/usr/bin/clang CXX=/usr/bin/clang++`). Both write
`outputs/Iolit-Setup.exe`.

The installer is our own Rust program (`crates/zsetup`), the only installer we
ship (no NSIS, MSI or Inno). One UAC prompt, then a small window in the app's
style (WebView2 page embedded in the exe, `crates/zsetup/ui/index.html`)
installs at once with a progress bar and opens the app; there are no pages or
choices. It installs to a fixed folder in Program Files with a per-machine
Windows service and Start menu and desktop shortcuts; the GUI itself is not
elevated. On failure the window shows the step and error with Retry and Copy.
Without WebView2 it offers the Microsoft download page. `--quiet` installs
without a window and without opening the app, printing each step and its
duration to the calling console. Source profiles are imported without running upstream batch scripts:
`zbuild` compiles the pinned Flowseal `.bat` files with the Rust strategy
compiler. Windows on ARM is not supported by this WinDivert build.

## Checks

```sh
npm run check
npm run build
cargo test -p zapret-core
cargo check -p zapretd --target x86_64-pc-windows-msvc
cd engines/macos && go test ./... && go test -race ./internal/...
```

Privileged packet-path tests are separate from unit tests and must be run on real
machines. A successful TLS/STUN probe does not prove video playback or a Discord
voice call. Release criteria are checked on real machines before each release.

## Recovery and uninstall

On macOS, stop the engine in the GUI. If the GUI is unavailable, the guard flushes
only this application's PF anchor after the daemon dies. Manual recovery:

```sh
sudo "/Library/PrivilegedHelperTools/io.zapret.desktop.engine" guard \
  --data "/Library/Application Support/Zapret Desktop" --anchor zapret-desktop
```

`scripts/uninstall_macos.sh` unregisters the service and guard without deleting
user data. On Windows, use the ordinary installed-apps uninstaller (it runs
`uninstall.exe --uninstall` in the same window, with one confirmation; add
`--quiet` for no window). Data is retained
under `%ProgramData%/ZapretDesktop`.


## Application release

Run **App release** on `main` after **Desktop build and checks** finishes for
the same push. The release requires successful Windows, Linux and OpenWrt jobs
and the existing signing key. Leave notes empty to use `docs/releases/<version>.md`.

- `require` is the default. The Mac job must also pass.
- `allow-delay` includes the Mac app if it passed. Use it after confirming
  runner capacity errors in Actions. Only a cancelled Mac job with no steps
  qualifies. The release page explains the delay. The previous Mac manifest
  and archive stay available in the update channel and its mirror.
- `finish` adds the missing Mac app. Re-run the cancelled job in the original
  push run first. Once the checks pass, dispatch on the original release tag
  or the same main commit while its release is still latest. The job checks the tag and pending marker,
  signs the Mac update, adds the zip and a separate checksum, and removes the
  pending notice. It leaves the original installer and Linux assets unchanged.

### Telegram release announcements

Add `@iolitsupportbot` as an administrator of `@iolitdev` with permission to post
messages. Save its BotFather token as the repository Actions secret
`TELEGRAM_BOT_TOKEN`. The runner calls the Telegram Bot API directly. The
support bot process can stay offline. Keep the token out of release notes,
workflow inputs and version control.

**App release** calls **Telegram release** after creating the public `vX.Y.Z`
release. The post includes the changelog up to the installation section,
any pending Mac notice and a download button. The rolling update channels and
the `finish` job do not send posts. If the secret is missing, the workflow
shows a warning and skips delivery.

For an existing release or a missed announcement, run **Actions → Telegram
release → Run workflow** on `main` with the tag (e.g. `v0.7.0`). Leave preview
checked to read the post in **Summary**. Run again with preview unchecked
to publish. There is no need to rebuild the app.

Runs for the same tag are serialized. A successful send adds a hidden
`<!-- iolitdev:telegram-message=123 -->` comment to the GitHub release body.
Keep it when editing the notes. If Telegram times out or saving the comment
fails, check the channel before retrying. For an existing post add the
comment manually using the numeric ID from its link.

### Linux packaging history

The public `v0.5.1` release includes `Iolit-Setup.exe`,
`Iolit-0.5.1-linux-x86_64.tar.gz`, `Iolit-0.5.1-linux-x86_64.AppImage` and
`SHA256SUMS`. Both Linux assets are downloaded from the same successful checked
run. The archive includes GUI/service/CLI/nfqws2 and Lua scripts, and is verified
against its VERSION, architecture and internal SHA256SUMS before publication.
The AppImage is built on Ubuntu 24.04 after the GUI build. CI extracts it without
FUSE and checks its architecture, embedded version, entry point, desktop file,
licenses and library resolution. The release step verifies the checked run's
AppImage SHA256 sidecar before publishing it. It is an alternative GUI for the
matching installed host service; it does not install that service. It is not a
promise of compatibility with older glibc versions or an X11/Wayland acceptance
test. Native rendering still requires testing on the target desktop.
The Windows signed rolling update channel remains separate; Linux users update
by installing a new archive. A successful Linux build is not a guarantee of
strategy effectiveness on every network or compatibility with every distro.

## OpenWrt two-VM lab (0.6.3 checkpoint)

The host runs two ARM64 OpenWrt VMs. The router has QEMU user-mode WAN
(eth0, 10.0.2.15) and a socket LAN (eth1, br-lan, 192.168.77.1/24). The client
has only that socket LAN, 192.168.77.2/24, gateway/DNS 192.168.77.1. There is
no separate client WAN. No host bridge, TAP device or host firewall change is
required. SSH 2222, HTTP 8089 and the QEMU LAN socket 10090 bind to loopback.

Install QEMU and ARM UEFI firmware. The launcher accepts
`IOLIT_OPENWRT_FIRMWARE` if the firmware is not in its known locations.
Initially bootstrap the router with `sh scripts/openwrt_vm.sh` and its printed
DHCP command. Then shut it down and launch these in separate host terminals:

```sh
sh scripts/openwrt_vm.sh --lan
sh scripts/openwrt_vm.sh --client
```

Keep both terminals running. `--fresh` resets the chosen VM's disk; omit it
when resuming a lab. The router uses `work/openwrt-vm/disk.img`, the client
`client.img`. `flock` prevents a second launcher from rewriting a running
VM's disk. Treat these guests as disposable; never bridge their passwordless
root SSH to an external network.

Run `sh scripts/setup_openwrt_lab.sh` from the host to move router eth0 into WAN
and eth1 into br-lan. It checks the guest and MACs, saves the original network
and firewall configuration in `/root/iolit-lab-before`, and permits forwarded
management ports only from the QEMU gateway. Allow network restart to finish.

In the **client console**, check its MAC before configuring it (both consoles
otherwise say `root@OpenWrt`). BusyBox may lack `hostname`, `ip -br` and `od`.

```sh
if [ "$(cat /sys/class/net/eth0/address)" = '52:54:00:12:34:58' ]; then
    uci set network.lan.proto=static
    uci set network.lan.ipaddr=192.168.77.2
    uci set network.lan.netmask=255.255.255.0
    uci set network.lan.gateway=192.168.77.1
    uci set network.lan.dns=192.168.77.1
    uci commit network
    /etc/init.d/network restart
fi
```

Download the `Iolit-OpenWrt-DEVELOPMENT` artifact from the desired commit's CI
run and extract it under `outputs/openwrt-ci`. First, on a clean router, run
`sh scripts/check_openwrt_vm.sh outputs/openwrt-ci/iolit-openwrt-aarch64-development.tar.gz`.
It tests installation, queue creation, on/off, domain retention across a service
restart and uninstall. It retains settings; a second clean-install test requires
a fresh disposable guest. It does not prove forwarding.

Check client DNS/HTTP/HTTPS without Iolit first. Then, on the host:

```sh
sh scripts/check_openwrt_forward.sh prepare
# Run HTTP/HTTPS on the client, not the host or router console.
sh scripts/check_openwrt_forward.sh stats
sh scripts/check_openwrt_forward.sh reload-firewall
sh scripts/check_openwrt_forward.sh baseline
# Run new HTTP/HTTPS requests on the client.
sh scripts/check_openwrt_forward.sh stats
python3 scripts/check_openwrt_web.py
```

`baseline` takes a new comparison point. `stats` rejects no growth, drops or
comparison across different table/engine generations. After reboot, take a new
baseline rather than comparing reset counters with a previous engine. Background
service probes can also increment counters; totals are not attributed solely to
one client request. The web check reads the key over SSH without printing it and
sends only snapshots and malformed JSON; it does not change daemon settings.

Observed in the user-run lab (OpenWrt 25.12.6, Iolit 0.6.3, aarch64):

- Installer fetched matching queue kernel modules. Install/uninstall, on/off and
  saved domains across procd restart passed.
- Client gateway ping, DNS, HTTP and HTTPS worked with Iolit absent and enabled.
  Queue sequence grew, and both queue drop counters remained zero.
- A client UDP STUN request received a valid Binding Success response with the
  matching magic cookie and transaction ID. UDP counters grew in both directions.
- firewall4 reload retained the Iolit table and queue. A fresh client HTTPS
  request afterwards added 23 queued packets without drops.
- Router reboot restored enabled state, strategy and video mode. Client HTTPS
  worked afterwards with a new table/queue generation and no queue drops.
- Web page/CSP and authenticated API passed; missing/wrong keys returned 401,
  foreign Origin returned 403, malformed JSON was rejected and the next valid
  request succeeded.

Not established: effective bypass of a particular ISP, actual video/voice
playback, browser interaction, throughput or RAM limits of physical routers,
software/hardware flow-offload compatibility, OpenWrt upgrade/rollback acceptance,
or other CPU targets. The VM uses emulation on x86_64, so it is not a router
performance benchmark.

### Desktop router tab

The desktop places **Роутер** between **Главная** and **Настройки**. It uses `crates/iolit-router` and the Tauri
commands in `src-tauri/src/router.rs`, independently of the local daemon.
The HTTP interface omits this tab and cannot invoke these commands.
The desktop window retains the address, port, authentication mode and pending
operation across tab switches. Leaving the form discards an unsubmitted password.
The native session survives navigation until the user resets the connection or
exits. Local daemon notices stay on the local pages. In development, `?demo`
uses a simulated router and never connects over SSH.

The wizard suggests
private IPv4 default gateways and also accepts an explicit private/loopback
address and SSH port. It does not scan the LAN or change Wi-Fi, interface
addresses, DNS or the router firmware.

The wizard connects as root and checks compatibility without writing to the
router. The first installation offers **Установить и настроить** and **Только
установить**. The first action installs the checked CPU-specific archive and
runs setup under the same session lock. Reinstall, upgrade and restore from
`/etc/iolit` preserve settings and skip automatic selection. Failed checks can
be repeated before installation. If selection fails after installation, retry
only setup. Missing queue modules may still require internet on the router.
The web management page opens on explicit request. A successful selection with no
new winner and a daemon notice (for example, all baseline checks pass without
bypass) is a normal completion: show the notice and retain the original enabled
state. Only an actually selected new strategy is explicitly enabled. An active selection/check
blocks reinstall. The wizard checks free flash for two unpacked copies plus
2 MiB, and available RAM/tmp space for the archive, unpacked staging tree and
32 MiB headroom. These are installation checks, **not measured minimum hardware
requirements or throughput guarantees**. Other bypass processes and enabled
flow offloading block installation rather than being stopped silently.

OpenSSH must be available on the desktop. Its normal system configuration is
used. First-use keys are pinned with `StrictHostKeyChecking=accept-new` in the
application's private `router/known_hosts`; a changed key is rejected. Passwords
are not saved to settings or command arguments. They live in the session and
SSH/askpass child environments until **Завершить и забыть пароль** or application
exit. The executable's askpass entry point runs before GUI initialization.
The password-authentication path and Windows/macOS behavior still require
native acceptance testing; the existing VM uses key/passwordless login.

After a successful check the webview remembers the private IPv4 address and
SSH port in local storage. **Порт и способ входа → Забыть адрес и порт**
clears the suggestion. It never reconnects automatically. The OpenSSH host key
stays pinned separately. A release check happens on the desktop after the
OpenWrt probe. Only the CPU name goes into the manifest URL.

By default builds use the `router` release channel on GitHub. They check the
Ed25519 signature with the existing Iolit release public key, the dedicated
`iolit-openwrt-v1` format, target CPU, stable version and archive SHA-256,
then inspect the archive and all internal checksums before upload. The
manifest is limited to 64 KiB and the archive to 32 MiB. The desktop version
is the minimum accepted online version. An unknown installed version or
a downgrade blocks installation. The same verified bytes stay in memory
until confirmation, followed by another preflight and a service version check.
A higher version offers an update, the same version offers reinstallation.

To embed signed packages, point `IOLIT_ROUTER_RELEASE_DIR` at the output of
the signing step below when building the desktop app. Include both manifests
and both archives matching the desktop version. This option excludes
`IOLIT_ROUTER_DEV_PAYLOADS=1`. A first install checks the embedded signed
package locally. For an existing installation the desktop checks the release
channel first and can use the included package if the manifest is unavailable.
A failed signature check or a downgrade blocks installation.

When no usable package is available, an existing
responsive installation still offers panel access and removal. Removal
requires confirmation of the displayed address, a matching service version
and an idle service. The command uses `--uninstall`, keeps `/etc/iolit` and
drops the SSH session on success. Never run removal against a production
router as part of testing.

#### Entware test path

The connection form distinguishes OpenWrt from an explicit Entware SSH
session. Keenetic/Netcraze defaults to port 222 and generic Entware to port 22.
The same verified static ARM package supplies the binaries and UI. In Entware
mode the desktop supplies a distinct init script and installer, discards the
OpenWrt installer and procd file, and never invokes the system package manager.
The `init/opt-paths-v1` file marks builds that support `IOLIT_ENTWARE=1`.
Service and CLI use `/opt/var/run/iolit/iolit.sock` and `/opt/etc/iolit`.
Older test archives require writable Linux runtime directories. Never assume
a model is compatible solely because it supports OPKG.

The init link `/opt/etc/init.d/S97iolit` points into the installed tree.
The installer checks ownership markers, stages on the same filesystem and
restores the previous tree if the new daemon fails its status check.
Removal preserves the data directory. On Linux run
`python3 scripts/tests/test_entware.py` to test with a dummy process in
a temporary directory. This exercises the installer without testing actual
ARM execution, SSH authentication, firewall behavior or device boot.

#### Preparing a signed router release

Use only reviewed, trusted archives built for the same project version.
Run in an isolated trusted release job with the project signing seed injected
as `ZAPRET_BUNDLE_SIGNING_KEY` from the existing signing secret. The helper
checks the signature with the committed public key before writing output.

```sh
for arch in aarch64 armv7; do
  cargo run --locked -p iolit-router --example sign_router -- \
    "outputs/iolit-openwrt-$arch-development.tar.gz" work/router-release || exit 1
done
```

The manual app-release workflow signs both archives from the checked push run and publishes them to the
`router` tag of `mournami/iolit`, separate from desktop and strategy assets.
Upload the versioned `iolit-openwrt-<uname-arch>-<version>.tar.gz` files
first. Then replace `router-aarch64.json` and `router-armv7l.json` last. Do
not replace an existing version with different bytes. Test both a fresh
installation and an upgrade from the previous release on disposable devices.
See [router and TV test priorities](router-tv-compatibility.md).

#### Local development

To explicitly embed
trusted local development archives in the full app, build with
`IOLIT_ROUTER_DEV_PAYLOADS=1`. The inputs are:

- `outputs/iolit-openwrt-aarch64-web-recovery-test.tar.gz`
- `outputs/openwrt-ci/iolit-openwrt-armv7-development.tar.gz`

The standalone wizard builds independently of the desktop daemon. On Linux
x86_64 with npm dependencies, Rust and the Tauri build prerequisites installed,
run the following commands from the repository root.

```sh
python3 scripts/build_router_wizard_test.py --offline
sh scripts/package_router_wizard_test.sh
./outputs/Iolit-Router-Test-linux-x86_64.AppImage
```

Omit `--offline` if Cargo needs to download dependencies. The packaging step
uses the Tauri bundler and may need network access for packaging tools. It
checks the executable code in the packaged AppImage and writes a SHA-256 file.
The raw executable in `outputs/Iolit-Router-Wizard-linux-x86_64` requires
system GTK/WebKit libraries. Both use the real Svelte wizard and SSH commands.
The generated Tauri project lives under ignored `work/router-wizard-test-build`.

For test builds on Linux x86_64, Windows x64 and macOS, manually run the build
workflow with `router_wizard` enabled. The native jobs use `--ci-archives` to
require both development archives from the same OpenWrt job. The resulting
Linux archive (AppImage and instructions), EXE and zipped macOS app are test artifacts only. The macOS app has
an ad hoc signature and no notarization. This workflow publishes no release.

For acceptance with the existing lab, keep the router VM (`--lan`) running,
enter **127.0.0.1**, expand the extra connection settings, enter port **2222**,
and select key/passwordless login. The web management port is already forwarded
to host **8089**. Verify the proposed checks, install, run automatic setup, then
open management. Keep the client VM for the subsequent forwarding test. Do not
replace the host's default route with the lab route.

Automated checks: `cargo test -p iolit-router`,
`cargo clippy -p iolit-router --all-targets -- -D warnings`, and `npm run check`.
`cargo run -p iolit-router --example inspect -- ARCHIVE` validates a local payload
without SSH. Transport tests use a fake SSH executable and prove exact archive
streaming/EOF and subsequent status checks; they do not prove router installation.
