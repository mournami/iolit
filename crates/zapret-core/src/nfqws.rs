//! Translate compiled Flowseal arguments into Linux capture ports and nfqws argv:
//! zapret's `nfqws` for Flowseal 1.x, zapret2's `nfqws2` (Lua) for Flowseal 2.x.
//! File references are rooted in installer-owned directories. No filesystem access.
use crate::{
    Strategy,
    strategy::{self, WindowsEngine},
};
use anyhow::{Context, Result, bail, ensure};
use std::ops::RangeInclusive;

#[derive(Default, Debug, PartialEq, Eq)]
pub struct Profile {
    pub tcp: Vec<RangeInclusive<u16>>,
    pub udp: Vec<RangeInclusive<u16>>,
    pub arguments: Vec<String>,
    /// For zapret2's `nfqws2` (Flowseal 2.x): other binary, mark option and
    /// packet limits.
    pub zapret2: bool,
    /// TCP ports whose every outgoing packet the engine must see, not only the
    /// first ones: `wssize_compensate` (the YouTube video modes) rewrites the
    /// window of each ACK for the life of the connection. Where it does not,
    /// the server takes the shrunk window literally and video crawls.
    pub tcp_every: Vec<RangeInclusive<u16>>,
}

impl Profile {
    /// Engine file inside the runtime's `bin/`.
    pub fn engine(&self) -> &'static str {
        if self.zapret2 { "nfqws2" } else { "nfqws" }
    }
    /// Mark the engine puts on its own packets; the nft rules skip them.
    pub fn fwmark_option(&self) -> &'static str {
        if self.zapret2 {
            "--fwmark=0x40000000"
        } else {
            "--dpi-desync-fwmark=0x40000000"
        }
    }
}

fn ports(value: &str) -> Result<Vec<RangeInclusive<u16>>> {
    let port = |s: &str| -> Result<u16> {
        ensure!(s.bytes().all(|b| b.is_ascii_digit()), "Invalid port: {s}");
        let n: u16 = s.parse()?;
        ensure!(n > 0, "Invalid port: 0");
        Ok(n)
    };
    value
        .split(',')
        .map(|item| {
            let (first, last) = item.split_once('-').unwrap_or((item, item));
            let range = port(first)?..=port(last)?;
            ensure!(!range.is_empty(), "Reversed port range: {item}");
            Ok(range)
        })
        .collect()
}

fn file(value: &str, folder: &str, suffix: &str, runtime: &str) -> Result<String> {
    let path = value.strip_prefix('@').context("Expected a bundle file")?;
    let (parent, name) = path.split_once('/').context("Missing bundle directory")?;
    ensure!(
        parent == folder && strategy::valid_id(name) && name.ends_with(suffix),
        "Invalid bundle file: {path}"
    );
    Ok(format!("{runtime}/{path}"))
}

pub fn translate(strategy: &Strategy, runtime: &str, data: &str) -> Result<Profile> {
    strategy::validate(strategy)?;
    let zapret2 = strategy::windows_engine(strategy) == WindowsEngine::Winws2;
    let mut profile = Profile {
        zapret2,
        ..Profile::default()
    };
    for arg in &strategy.arguments {
        if arg == "--new" {
            profile.arguments.push(arg.clone());
            continue;
        }
        let (flag, value) = arg.split_once('=').context("Missing nfqws option value")?;
        ensure!(!value.is_empty(), "Empty value for {flag}");
        if zapret2 {
            match zapret2_option(flag, value, runtime)? {
                Zapret2::Ports => {}
                Zapret2::Skip => continue,
                Zapret2::Argument(translated) => {
                    profile.arguments.push(format!("{flag}={translated}"));
                    continue;
                }
                Zapret2::Common => ensure!(
                    !flag.starts_with("--dpi-desync") && flag != "--ip-id",
                    "zapret option in a zapret2 strategy: {flag}"
                ),
            }
        }
        let translated = match flag {
            "--wf-tcp" | "--wf-udp" | "--wf-tcp-out" | "--wf-udp-out"
                if zapret2 == flag.ends_with("-out") =>
            {
                let dest = if flag.starts_with("--wf-tcp") {
                    &mut profile.tcp
                } else {
                    &mut profile.udp
                };
                ensure!(dest.is_empty(), "Repeated capture filter: {flag}");
                *dest = ports(value)?;
                continue;
            }
            "--hostlist" if value == "@lists/list-general-user.txt" => {
                format!("{data}/user-domains.txt")
            }
            "--hostlist" | "--hostlist-exclude" | "--ipset" | "--ipset-exclude" => {
                file(value, "lists", ".txt", runtime)?
            }
            "--dpi-desync-fake-tls" if value == "!" => value.to_owned(),
            "--dpi-desync-fake-discord"
            | "--dpi-desync-fake-http"
            | "--dpi-desync-fake-quic"
            | "--dpi-desync-fake-stun"
            | "--dpi-desync-fake-tls"
            | "--dpi-desync-fake-unknown-udp"
            | "--dpi-desync-fakedsplit-pattern"
            | "--dpi-desync-split-seqovl-pattern" => {
                if let Some(hex) = value.strip_prefix("0x") {
                    ensure!(
                        !hex.is_empty()
                            && hex.len() % 2 == 0
                            && hex.bytes().all(|c| c.is_ascii_hexdigit()),
                        "Invalid inline payload for {flag}"
                    );
                    value.to_owned()
                } else {
                    file(value, "bin", ".bin", runtime)?
                }
            }
            "--filter-l3"
            | "--filter-l7"
            | "--filter-tcp"
            | "--filter-udp"
            | "--hostlist-domains"
            | "--hostlist-exclude-domains"
            | "--ip-id"
            | "--dpi-desync"
            | "--dpi-desync-any-protocol"
            | "--dpi-desync-badseq-increment"
            | "--dpi-desync-cutoff"
            | "--dpi-desync-fake-tls-mod"
            | "--dpi-desync-fooling"
            | "--dpi-desync-hostfakesplit-mod"
            | "--dpi-desync-repeats"
            | "--dpi-desync-split-pos"
            | "--dpi-desync-split-seqovl" => value.to_owned(),
            _ => bail!("Unsupported Linux strategy option: {flag}"),
        };
        profile.arguments.push(format!("{flag}={translated}"));
    }
    ensure!(
        !profile.tcp.is_empty() || !profile.udp.is_empty(),
        "Missing capture ports"
    );
    ensure!(!profile.arguments.is_empty(), "Missing nfqws profile");
    profile.tcp_every = every_packet_ports(strategy, &profile.tcp);
    Ok(profile)
}

/// `wssize_first_retry` resets the application's side of a connection with a
/// packet addressed to this computer. The macOS engine sends every packet out
/// of the uplink (engines/nfqws2-macos), so that reset never arrives and the
/// connection hangs. Without the function the first connection to a video
/// server goes without the window trick, and later ones get it.
pub fn without_client_reset(profile: &mut Profile) {
    profile
        .arguments
        .retain(|a| a != "--lua-desync=wssize_first_retry");
}

/// Ports of the profiles that compensate the window (see `Profile::tcp_every`).
fn every_packet_ports(
    strategy: &Strategy,
    captured: &[RangeInclusive<u16>],
) -> Vec<RangeInclusive<u16>> {
    let mut found = Vec::new();
    for part in strategy.arguments.split(|a| a == "--new") {
        let compensates = part.iter().any(|a| {
            a.strip_prefix("--lua-desync=")
                .is_some_and(|v| v.split(':').next() == Some("wssize_compensate"))
        });
        if !compensates {
            continue;
        }
        let own = part
            .iter()
            .find_map(|a| a.strip_prefix("--filter-tcp="))
            .and_then(|v| ports(v).ok());
        for range in own.unwrap_or_else(|| captured.to_vec()) {
            if !found.contains(&range) {
                found.push(range);
            }
        }
    }
    found
}

enum Zapret2 {
    /// A capture filter, handled with the 1.x ones.
    Ports,
    /// Only meaningful on Windows (WinDivert).
    Skip,
    Argument(String),
    /// An option both engines take the same way.
    Common,
}

/// Options of zapret2 that zapret does not have. Values that are passed on
/// unchanged may not name files: files come only from `lua/` and `bin/`.
fn zapret2_option(flag: &str, value: &str, runtime: &str) -> Result<Zapret2> {
    Ok(match flag {
        "--wf-tcp-out" | "--wf-udp-out" => Zapret2::Ports,
        "--wf-tcp-empty" => Zapret2::Skip,
        "--lua-init" => match value.strip_prefix('@') {
            Some(path) => Zapret2::Argument(format!("@{}", file(path, "lua", ".lua", runtime)?)),
            // Inline Lua from the signed catalog, one line.
            None => Zapret2::Argument(value.to_owned()),
        },
        "--blob" => {
            let (name, data) = value.split_once(':').context("Invalid blob")?;
            ensure!(strategy::valid_id(name), "Invalid blob name: {name}");
            let data = if let Some(hex) = data.strip_prefix("0x") {
                ensure!(
                    !hex.is_empty()
                        && hex.len() % 2 == 0
                        && hex.bytes().all(|c| c.is_ascii_hexdigit()),
                    "Invalid inline blob {name}"
                );
                data.to_owned()
            } else {
                format!("@{}", file(data, "bin", ".bin", runtime)?)
            };
            Zapret2::Argument(format!("{name}:{data}"))
        }
        "--lua-desync" | "--payload" | "--in-range" | "--out-range" | "--name" | "--template"
        | "--import" | "--ipcache-hostname" | "--ipcache-lifetime" => {
            ensure!(!value.contains('@'), "File reference in {flag}");
            Zapret2::Argument(value.to_owned())
        }
        _ => Zapret2::Common,
    })
}

/// Packets of each connection sent to the queue: outgoing, incoming.
fn packet_limits(profile: &Profile, protocol: &str) -> (u32, u32) {
    match (profile.zapret2, protocol) {
        // zapret2's defaults (config.default, v1.0.7).
        (true, "tcp") => (20, 10),
        (true, _) => (5, 3),
        (false, _) => (6, 6),
    }
}

/// Interface names nft can take in quotes; others are left out.
fn nft_interface(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 15
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b))
}

fn nft_ports(ports: &[RangeInclusive<u16>]) -> String {
    ports
        .iter()
        .map(|r| {
            if r.start() == r.end() {
                r.start().to_string()
            } else {
                format!("{}-{}", r.start(), r.end())
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// An atomic nft transaction. Port numbers come exclusively from the
/// translator. Packets of the `tunnels` interfaces (VPNs) are never queued:
/// their traffic is hidden from DPI already, and desync inside breaks it.
pub fn nft_rules(profile: &Profile, tunnels: &[String]) -> String {
    let tunnels: Vec<String> = tunnels
        .iter()
        .filter(|name| nft_interface(name))
        .map(|name| format!("\"{name}\""))
        .collect();
    let (out_skip, in_skip) = if tunnels.is_empty() {
        (String::new(), String::new())
    } else {
        let set = tunnels.join(", ");
        (
            format!("oifname != {{ {set} }} "),
            format!("iifname != {{ {set} }} "),
        )
    };
    let mut text = String::from(
        "create table inet iolit\nadd chain inet iolit postrouting { type filter hook postrouting priority mangle + 1; policy accept; }\nadd chain inet iolit prerouting { type filter hook prerouting priority mangle + 1; policy accept; }\n",
    );
    for (protocol, ports) in [("tcp", &profile.tcp), ("udp", &profile.udp)] {
        if ports.is_empty() {
            continue;
        }
        let ports = nft_ports(ports);
        let (out, reply) = packet_limits(profile, protocol);
        // `queue` ends the chain, so this goes before the limited rule.
        if protocol == "tcp" && !profile.tcp_every.is_empty() {
            let every = nft_ports(&profile.tcp_every);
            text.push_str(&format!(
                "add rule inet iolit postrouting {out_skip}meta mark & 0x40000000 == 0 tcp dport {{ {every} }} ct direction original counter queue num 200 bypass\n"
            ));
        }
        text.push_str(&format!(
            "add rule inet iolit postrouting {out_skip}meta mark & 0x40000000 == 0 {protocol} dport {{ {ports} }} ct direction original ct original packets 1-{out} counter queue num 200 bypass\nadd rule inet iolit prerouting {in_skip}meta mark & 0x40000000 == 0 {protocol} sport {{ {ports} }} ct direction reply ct reply packets 1-{reply} counter queue num 200 bypass\n"
        ));
    }
    text
}

/// The pf anchor the macOS capture rules live in. The stock pf.conf already
/// evaluates `com.apple/*`, so no system file is touched.
pub const PF_ANCHOR: &str = "com.apple/iolit";

/// Destinations never captured on macOS: the local network, link-local and
/// carrier NAT addresses, loopback.
const PF_LOCAL: &str = "10.0.0.0/8, 172.16.0.0/12, 192.168.0.0/16, 169.254.0.0/16, \
                        100.64.0.0/10, 127.0.0.0/8, fc00::/7, fe80::/10, ::1";

/// macOS capture (engines/nfqws2-macos): pf blocks the outgoing packets of the
/// strategy's ports on `uplink` and logs them to `pflog`, where nfqws2 reads
/// them. Only the uplink: traffic routed into a VPN tunnel is left alone.
/// `None` for interface names pf could misread.
pub fn pf_rules(profile: &Profile, pflog: &str, uplink: &str) -> Option<String> {
    if !nft_interface(pflog) || !nft_interface(uplink) {
        return None;
    }
    let mut text = format!("table <iolit-local> const {{ {PF_LOCAL} }}\n");
    for (protocol, ports) in [("tcp", &profile.tcp), ("udp", &profile.udp)] {
        if ports.is_empty() {
            continue;
        }
        let ports = ports
            .iter()
            .map(|r| {
                if r.start() == r.end() {
                    r.start().to_string()
                } else {
                    format!("{}:{}", r.start(), r.end())
                }
            })
            .collect::<Vec<_>>()
            .join(" ");
        text.push_str(&format!(
            "block out log (all, to {pflog}) quick on {uplink} proto {protocol} \
             from any to ! <iolit-local> port {{ {ports} }} no state\n"
        ));
    }
    Some(text)
}

/// Own chains in the mangle table for systems without nftables (Keenetic).
pub const IPTABLES_CHAINS: [(&str, &str); 2] =
    [("POSTROUTING", "IOLIT_POST"), ("PREROUTING", "IOLIT_PRE")];

/// The most ports one `multiport` match takes; a range counts as two.
const MULTIPORT_SLOTS: usize = 15;

fn multiport_lists(ports: &[RangeInclusive<u16>]) -> Vec<String> {
    let mut lists = Vec::new();
    let mut current: Vec<String> = Vec::new();
    let mut used = 0;
    for range in ports {
        let (text, slots) = if range.start() == range.end() {
            (range.start().to_string(), 1)
        } else {
            (format!("{}:{}", range.start(), range.end()), 2)
        };
        if used + slots > MULTIPORT_SLOTS {
            lists.push(current.join(","));
            current.clear();
            used = 0;
        }
        current.push(text);
        used += slots;
    }
    if !current.is_empty() {
        lists.push(current.join(","));
    }
    lists
}

/// The same capture as `nft_rules`, as iptables arguments: run each with
/// `iptables` and again with `ip6tables`. The rules live in `IPTABLES_CHAINS`;
/// the last two insert the jumps from the built-in chains, so nothing is
/// queued before the chains are complete.
pub fn iptables_rules(profile: &Profile, tunnels: &[String]) -> Vec<Vec<String>> {
    let words = |text: &str| text.split_whitespace().map(str::to_owned).collect();
    let mut rules: Vec<Vec<String>> = IPTABLES_CHAINS
        .iter()
        .map(|(_, chain)| words(&format!("-t mangle -N {chain}")))
        .collect();
    // VPN traffic is left alone, as in the nft rules.
    for name in tunnels.iter().filter(|name| nft_interface(name)) {
        rules.push(words(&format!(
            "-t mangle -A IOLIT_POST -o {name} -j RETURN"
        )));
        rules.push(words(&format!(
            "-t mangle -A IOLIT_PRE -i {name} -j RETURN"
        )));
    }
    // As in `nft_rules`: every packet of these ports, before the limited rules.
    for list in multiport_lists(&profile.tcp_every) {
        rules.push(words(&format!(
            "-t mangle -A IOLIT_POST -m mark ! --mark 0x40000000/0x40000000 -p tcp \
             -m multiport --dports {list} -j NFQUEUE --queue-num 200 --queue-bypass"
        )));
    }
    for (protocol, ports) in [("tcp", &profile.tcp), ("udp", &profile.udp)] {
        let (out, reply) = packet_limits(profile, protocol);
        for list in multiport_lists(ports) {
            for (chain, side, direction, limit) in [
                ("IOLIT_POST", "dports", "original", out),
                ("IOLIT_PRE", "sports", "reply", reply),
            ] {
                rules.push(words(&format!(
                    "-t mangle -A {chain} -m mark ! --mark 0x40000000/0x40000000 -p {protocol} \
                     -m multiport --{side} {list} -m connbytes --connbytes-dir {direction} \
                     --connbytes-mode packets --connbytes 1:{limit} \
                     -j NFQUEUE --queue-num 200 --queue-bypass"
                )));
            }
        }
    }
    for (builtin, chain) in IPTABLES_CHAINS {
        rules.push(words(&format!("-t mangle -I {builtin} -j {chain}")));
    }
    rules
}

/// Commands that remove the rules again. Each may fail when its part is
/// already gone, so a caller runs all of them and ignores those errors.
pub fn iptables_teardown() -> Vec<Vec<String>> {
    let mut rules = Vec::new();
    for (builtin, chain) in IPTABLES_CHAINS {
        rules.push(vec![
            "-t".into(),
            "mangle".into(),
            "-D".into(),
            builtin.into(),
            "-j".into(),
            chain.into(),
        ]);
    }
    for (_, chain) in IPTABLES_CHAINS {
        for action in ["-F", "-X"] {
            rules.push(vec![
                "-t".into(),
                "mangle".into(),
                action.into(),
                chain.into(),
            ]);
        }
    }
    rules
}
