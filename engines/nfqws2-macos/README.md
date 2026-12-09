# nfqws2 for macOS

zapret2's `nfqws2` (bol-van/zapret2, MIT) with a packet interception layer for
macOS, which has no divert sockets. The pinned release and its SHA-256 are in
`resources/upstream.lock.json` (`zapret2`); `build.sh` downloads it, applies
`macos.patch` and builds an arm64 binary with LuaJIT linked statically.

## How packets flow

- pf blocks the outgoing packets of the strategy's ports on the uplink and logs
  them to a `pflogN` interface (`block out log (all, to pflogN) quick on en0`).
  The service loads these rules into the `com.apple/iolit` anchor; nfqws2 never
  touches pf.
- nfqws2 reads the logged packets through BPF, runs the strategy (Lua and all)
  and sends what it lets through, and its own packets, as Ethernet frames
  through BPF on the uplink. BPF writes go below pf, so nothing comes back.
- Incoming packets are observed through a read-only BPF tap on the uplink. They
  reach the application whatever the verdict; the copy is enough for conntrack
  and for zapret2's `circular` to see a site load.
- Oversized TCP packets (pf sees them before the network card cuts them) are cut
  into MTU-sized segments; other oversized IPv4 packets leave as fragments.

The design follows naladwepo/zapret-for-mac (MIT), kept in `engines/macos`.

## What the patch changes

- `nfq2/macos.c`, `nfq2/macos.h`: the interception layer above.
- `nfq2/nfqws.c`: a `mac_main` loop for `__APPLE__` next to the BSD divert one;
  no `--port` needed there. `--intercept=0` loads the Lua and exits, so
  `crates/zapretd/tests/nfqws2_engine.rs` can check strategies without root.
- Not in the patch: the service drops `--lua-desync=wssize_first_retry` on
  macOS, because its reset is addressed to this computer and everything the
  engine sends leaves through the uplink.
- `nfq2/darkmagic.c`: raw sends go through BPF on macOS.
- `nfq2/lua.c`: `gettid()` for macOS (zapret-lib.lua calls it at start).
- Build flags only: `st_mtim` is `st_mtimespec` and `getentropy` is declared
  in `sys/random.h` on macOS.

## Configuration

The service passes three environment variables:

- `IOLIT_PFLOG`: the pflog interface the rules log to, e.g. `pflog9`;
- `IOLIT_UPLINK`: the interface of the default route, e.g. `en0`;
- `IOLIT_GWMAC`: the Ethernet address of the default gateway.

## Status

Checked on an Apple Silicon Mac over Wi-Fi (2026-12-08): plain traffic, a
Flowseal 2.0 strategy and `circular` switching per host. Not done yet: Intel
Macs, a destination on the local network outside the excluded ranges,
interfaces without Ethernet framing.
