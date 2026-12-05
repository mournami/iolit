# Local Linux AppImage

This experimental x86_64 AppImage packages the Iolit desktop client with the
libraries collected by Tauri's AppImage bundler. It communicates with the
installed host service through `/run/iolit/iolit.sock`. It does not install or
start a root daemon, change firewall rules directly, or provide a portable nfqws
engine. Use a matching Iolit service version for this first local test.

## Build

Use the Linux GUI build prerequisites from `docs/development.md`, the locked npm
dependencies (`npm ci`), and a Rust toolchain satisfying `Cargo.toml`.

```sh
sh scripts/build_linux_appimage.sh
```

To package an already built GUI without rebuilding Rust or the frontend:

```sh
CARGO_TARGET_DIR=/path/to/target sh scripts/build_linux_appimage.sh --bundle-only
```

The binary must be at
`$CARGO_TARGET_DIR/x86_64-unknown-linux-gnu/release/zapret-desktop` and built with
`tauri/custom-protocol` (as done by `scripts/build_linux_gui.sh`). Bundle-only mode
uses the existing binary as-is: its version and embedded UI must match the source
tree. The first bundle requires internet access to download Tauri's packaging
tools. `npm exec --offline` only prevents npm from downloading a different CLI.

Output: `outputs/Iolit-<version>-linux-x86_64.AppImage` plus its SHA256 sidecar.
The normal Linux archive and installer remain separate.

## Test on the host

Keep the existing Iolit service installed. Quit the previously running GUI first
because Iolit uses single-instance activation.

```sh
./outputs/Iolit-0.4.3-linux-x86_64.AppImage
```

The user must belong to `iolit` and have logged in again after joining the group.
For a temporary session after joining the group:

```sh
sg iolit -c './outputs/Iolit-0.4.3-linux-x86_64.AppImage'
```

Test Wayland and X11 in their respective desktop login sessions. For an XWayland
check from a Wayland session, use `GDK_BACKEND=x11`; that alone is not a native
X11 session acceptance test. Do not set global graphics workarounds in the
AppImage launcher; Iolit already has a scoped NVIDIA/Wayland workaround.

If the AppImage runtime reports that FUSE is unavailable, try:

```sh
./outputs/Iolit-0.4.3-linux-x86_64.AppImage --appimage-extract-and-run
```

Check service status, on/off, strategy selection, domains, connectivity probes,
Telegram links, file dialogs, tray behavior and relaunch. A connectivity probe
does not prove YouTube video playback.

## Distribution boundary

This is a local build, not a promise of compatibility with other distributions.
Build public AppImages on an older supported baseline (for example Debian 12 or
Ubuntu 22.04), then test on current Arch, Ubuntu and Fedora, on both X11 and
Wayland. Bundling on a current Arch host can require a newer glibc than those
distributions provide. Host graphics drivers, desktop integration and the
privileged service still need independent validation.

For a future distribution format, keep the host service and runtime installed
as a native package, and use AppImage only for the GUI. A self-contained desktop
file cannot make packet interception unprivileged.
