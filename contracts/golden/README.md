# Flowseal 2.0.0 snapshot (pinned)

`flowseal-2.0.0/` holds the 24 `general*.bat` inputs and `service.bat` of the
release pinned in `resources/upstream.lock.json`, byte for byte, never executed.
`service.bat` is read only for the YouTube WS settings of its default mode.
`strategies.json` is the compiler's output (`zbuild prepare-windows`), and
`youtube-ws.json` is the list of every YouTube WS mode written next to it.
`winws2-argv.json` and `nfqws2-argv.json` were derived separately (Python)
from `strategies.json`: final winws2 arguments on Windows, and nfqws2 arguments
with capture ports on Linux. `nftables.nft` uses zapret2's default packet
counts. CI starts the real winws2 (zapret2 v1.0.7) with every strategy and with
composites; Linux CI runs nfqws2 v1.0.7 from the zapret2 release.

`flowseal-1.10.4/` below stays as the last Flowseal 1.x bundle, which copies
before 0.5.0 keep running from the `bundle` channel.

# Flowseal 1.10.4 snapshot

The 22 `general*.bat` inputs are copied byte-for-byte from the release pinned in
`resources/upstream.lock.json` (archive SHA256 recorded in `source.json`). They are
never executed. `LICENSE-flowseal.txt` preserves the source notice.

`strategies.json` is the exact UTF-8 output of the Rust strategy compiler
(`zapret_core::compiler`), as written by:

```sh
cargo run -p zbuild --locked -- prepare-windows
```

It was first captured from the phase-0 Python importer; the Rust compiler reproduces
it byte for byte.

`winws-argv.json` records the final arguments, in catalog order, after the existing
writable user-domain-list substitution. `$BUNDLE` and `$DATA` stand for absolute
installation and service-data paths; separators are normalized to `/` for the
fixture only. Real Windows arguments keep conventional Win32 paths.

The Rust golden test checks input hashes, compiles every input and compares the
catalog with `strategies.json`, then checks catalog loading, payload-path
resolution (including spaces), user-list substitution and final argv. It creates
empty temporary payload files; it does not run winws. CI also runs `zbuild` against
the real pinned archive and compares the resulting `strategies.json` byte for byte.

The Linux fixture `nfqws-argv.json` records the same compiled profiles after
removing capture flags, resolving bundle files and overlaying user domains.
It includes TCP/UDP capture port ranges for nftables. The Linux golden test
starts with every pinned batch input and compares all 22 translated profiles.
