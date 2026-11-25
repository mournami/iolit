//! Translate compiled Flowseal arguments into Linux capture ports and nfqws argv.
//! File references are rooted in installer-owned directories. No filesystem access.
use crate::{Strategy, strategy};
use anyhow::{Context, Result, bail, ensure};
use std::ops::RangeInclusive;

#[derive(Default, Debug, PartialEq, Eq)]
pub struct Profile {
    pub tcp: Vec<RangeInclusive<u16>>,
    pub udp: Vec<RangeInclusive<u16>>,
    pub arguments: Vec<String>,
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
    let mut profile = Profile::default();
    for arg in &strategy.arguments {
        if arg == "--new" {
            profile.arguments.push(arg.clone());
            continue;
        }
        let (flag, value) = arg.split_once('=').context("Missing nfqws option value")?;
        ensure!(!value.is_empty(), "Empty value for {flag}");
        let translated = match flag {
            "--wf-tcp" | "--wf-udp" => {
                let dest = if flag == "--wf-tcp" {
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
    Ok(profile)
}

/// An atomic nft transaction. Port numbers come exclusively from the translator.
pub fn nft_rules(profile: &Profile) -> String {
    let mut text = String::from(
        "create table inet iolit\nadd chain inet iolit postrouting { type filter hook postrouting priority mangle + 1; policy accept; }\nadd chain inet iolit prerouting { type filter hook prerouting priority mangle + 1; policy accept; }\n",
    );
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
                    format!("{}-{}", r.start(), r.end())
                }
            })
            .collect::<Vec<_>>()
            .join(", ");
        text.push_str(&format!(
            "add rule inet iolit postrouting meta mark & 0x40000000 == 0 {protocol} dport {{ {ports} }} ct direction original ct original packets 1-6 counter queue num 200 bypass\nadd rule inet iolit prerouting meta mark & 0x40000000 == 0 {protocol} sport {{ {ports} }} ct direction reply ct reply packets 1-6 counter queue num 200 bypass\n"
        ));
    }
    text
}
