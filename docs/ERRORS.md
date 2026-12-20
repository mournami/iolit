# Error codes

English · [Русский](ERRORS.ru.md)

When Iolit meets a known failure, it shows a short code next to the message,
for example `WD-BUSY`. The code is the same in every language and version, so
it is the quickest way to tell us what happened: send the code, not a
screenshot. Codes appear in the app's error messages, in Doctor («Подробности»
→ «Система» on the main page), in `iolitctl doctor` and in saved reports.

A code never changes its meaning once released. New codes are added at the
end of this list. The source of truth is `ErrorCode` in
`crates/zapret-core/src/api.rs`; this file and [ERRORS.ru.md](ERRORS.ru.md) must
list every value it has.

| Code | Where you see it | What it means | What to do |
| --- | --- | --- | --- |
| `SVC-DOWN` | «Служба не найдена», or an error that the service does not answer | The app cannot reach the Iolit service: it is not installed, not running, or (Linux) your user is not in the `iolit` group | Restart the computer. If that does not help, install the latest version over it. On Linux, run `install.sh` again and log out and in. |
| `ENGINE-DOWN` | Doctor, «Движок» | The bypass is on, but the packet engine (winws or nfqws) has stopped | Turn the bypass off and on. If it stops again, check for `WD-BUSY` or `BYPASS-CONFLICT` and send the report. |
| `ENGINE-FILES` | Doctor, «Файлы движка» | The engine program or the strategy files are missing; on Windows an antivirus often removes them | Add the Iolit folder to the antivirus exclusions and install the app again (on a router, the archive). |
| `WD-BUSY` | Doctor, «Драйвер WinDivert» | The WinDivert driver is loaded by another program, usually an old zapret or GoodbyeDPI | Close that program, run «Iolit — остановить WinDivert» from the Start menu (there is no desktop icon for it) and turn the bypass on. If that does not help, use "Restart" (not "Shut down": fast startup keeps the driver). |
| `WD-DISABLED` | Doctor, «Драйвер WinDivert»; selection | The WinDivert driver service is set to "Disabled" in Windows, usually by a cleaner or another zapret's removal script, so no strategy can start | Iolit re-enables a driver from its own folder by itself. For another program's driver, run «Iolit — остановить WinDivert» from the Start menu and turn the bypass on: WinDivert registers the driver again. If that does not help, restart the computer. |
| `BYPASS-CONFLICT` | Doctor, «Другие программы обхода» | Another bypass program is running; two of them break each other | Close or remove the other program. |
| `DNS-BLOCKED` | Doctor, «DNS» | The system DNS does not resolve YouTube; the provider usually blocks or fakes the address, and the bypass cannot fix that | Windows 11: turn on secure DNS in «Настройки». Other systems: secure DNS in the browser, or in the connection settings or systemd-resolved; on a router, in OpenWrt. |
| `DNS-SECURE` | Doctor, «DNS» | Secure DNS is on, but addresses still do not resolve | Turn secure DNS off in «Настройки» and on again; it picks the first provider that answers. |
| `NFT-MISSING` | Doctor on Linux, «nftables» | The service cannot read the nftables tables | Check that `nft` is installed and the service runs as root. |
| `NFT-TABLE` | Doctor on Linux, «Таблица inet iolit» | The bypass table is missing while the bypass is on, or left over while it is off | Turn the bypass off and on. A left-over table usually means another installation of the bypass. |
| `QUEUE-MISSING` | Doctor on Linux, «Очередь ядра» / «Очередь 200» | The kernel packet queue (nfnetlink_queue) is unavailable | Run `sudo modprobe nfnetlink_queue`; on OpenWrt install `kmod-nft-queue`. |
| `QUEUE-BUSY` | Doctor on Linux, «Очередь 200» | Queue 200 is taken by another nfqws, or nobody serves it while the engine runs | Stop the other nfqws, then turn the bypass off and on. |
| `STRATEGY-NONE` | After «Подобрать стратегию» | No strategy passed all checks; the previous setting is restored | Run Doctor: if it shows `DNS-BLOCKED`, fix DNS first. Otherwise send the report: the provider may need a new strategy. |
| `TG-PORT` | Telegram proxy, «Порт 1443 занят» | Port 1443 is taken, most likely by the original TG WS Proxy | Close the other proxy; the same proxy is built into Iolit. |
| `WEB-TOKEN` | Router page, «Нет доступа» | The browser has no valid key for the router page | On the router run `iolitctl web` and open the link it prints on this device. |
| `PF-RULES` | Doctor on macOS, «Правила pf» | The bypass rules are missing from pf while the engine runs, or left over while the bypass is off | Turn the bypass off and on. If that does not help, restart the Mac. |
| `NET-UPLINK` | Doctor on macOS, «Сеть» | No IPv4 router found: on a Mac the bypass works on a cable or Wi-Fi network with IPv4 | Connect to a network with a router and turn the bypass on again. |

## Problems without a code

Some problems are not errors the app can detect, so they have no code:

- The YouTube site opens but video does not play: in «Настройки» try another
  «Режим видео YouTube», then restart the browser.
- Discord voice does not work: the current strategy does not cover UDP. Press
  «Подобрать стратегию».
- A VPN is on and YouTube or Discord are slow: the bypass leaves traffic
  inside the VPN alone. Exclude these apps or sites from the VPN (split
  tunneling).
- Updates do not download: nothing to do, the app falls back to mirrors.

## For developers

- Attach a code with `zapret_core::codes::coded(ErrorCode::…, message)`, as an
  error or as `.with_context(|| coded(…))`. It displays as `message [CODE]`,
  so the code survives every layer that passes plain text.
- The service's reply carries the code in `ApiResponse.code` as well. Doctor
  sets `DoctorCheck.code` on a failed check.
- The UI separates the code from the text with `splitCode` in `ui/src/codes.ts`
  and shows it with `CodeTag`.
- Adding a code: add the variant to `ErrorCode` (with its `serde(rename)`),
  to `ErrorCode::as_str` and to the test list in `codes.rs`, regenerate the
  contracts, and add a row here and in ERRORS.ru.md.
