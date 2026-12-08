//! Read-only Linux diagnostics.
use std::{
    fs,
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::Path,
    process::Command,
};
use zapret_core::{
    DoctorCheck,
    doctor::Facts,
    doctor_linux::{self, FactsLinux},
};

fn queue_busy(text: &str) -> bool {
    text.lines().any(|line| {
        line.split_whitespace()
            .next()
            .is_some_and(|s| s.parse::<u16>() == Ok(200))
    })
}

pub(super) fn checks(root: &Path, mut facts: Facts) -> Vec<DoctorCheck> {
    // nfqws2 (zapret2) for Flowseal 2.x runtimes, nfqws for 1.x.
    // The engine comes from the installation even when a downloaded bundle
    // supplies the strategies.
    let engine = ["nfqws2", "nfqws"]
        .iter()
        .filter_map(|e| crate::platform::unix::engine_binary(e).ok())
        .find(|e| e.is_file())
        .unwrap_or_else(|| root.join("bin/nfqws2"));
    facts.engine_files = fs::metadata(&engine)
        .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        && root.join("strategies.json").is_file();
    facts.dns = crate::secure_dns::system_resolves("www.youtube.com", super::DNS_WAIT);
    facts.vpn = crate::vpn::active().map(|v| v.tunnel);
    let queues = fs::read_to_string("/proc/net/netfilter/nfnetlink_queue");
    let tables = Command::new("nft").args(["-j", "list", "tables"]).output();
    let tables = tables
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| serde_json::from_slice::<serde_json::Value>(&o.stdout).ok())
        .and_then(|v| v["nftables"].as_array().cloned());
    let mut nft_available = tables.is_some();
    let mut table_present = tables.is_some_and(|items| {
        items
            .iter()
            .any(|v| v["table"]["name"] == "iolit" && v["table"]["family"] == "inet")
    });
    // Keenetic has iptables only; the engine uses its own chains there.
    let iptables = !nft_available
        && crate::engine::nfqws::firewall() == Some(crate::engine::nfqws::Firewall::Iptables);
    if iptables {
        nft_available = true;
        table_present = crate::engine::nfqws::iptables_present();
    }
    let mut conflicts = Vec::new();
    let ours = fs::metadata(&engine).ok();
    if let Ok(entries) = fs::read_dir("/proc") {
        for entry in entries.flatten() {
            let process = entry.path();
            let Ok(name) = fs::read_to_string(process.join("comm")) else {
                continue;
            };
            let name = name.trim();
            if !matches!(name, "nfqws" | "nfqws2" | "ciadpi" | "byedpi" | "spoofdpi") {
                continue;
            }
            let own_engine = matches!(name, "nfqws" | "nfqws2")
                && fs::metadata(process.join("exe")).is_ok_and(|m| {
                    ours.as_ref()
                        .is_some_and(|own| own.dev() == m.dev() && own.ino() == m.ino())
                });
            if !own_engine {
                conflicts.push(format!(
                    "{name} (PID {})",
                    entry.file_name().to_string_lossy()
                ));
            }
        }
    }
    doctor_linux::checks(&FactsLinux {
        queue_busy: queues.as_ref().is_ok_and(|s| queue_busy(s)),
        queue_available: queues.is_ok(),
        service: facts,
        nft_available,
        iptables,
        table_present,
        conflicts,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn queue_parser_uses_the_queue_number_column() {
        assert!(queue_busy("  200  123456 0 2 65535 0 0 0 1\n"));
        assert!(!queue_busy("  201  200 0 2 65535 0 0 0 1\n"));
        assert!(!queue_busy(""));
    }
}
