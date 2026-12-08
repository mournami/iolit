//! Read-only macOS diagnostics.
use std::{fs, os::unix::fs::PermissionsExt, path::Path, process::Command};
use zapret_core::{
    DoctorCheck,
    doctor::Facts,
    doctor_macos::{self, FactsMac},
    nfqws::PF_ANCHOR,
};

/// Bypass programs other than ours, from `ps -axo pid=,comm=`.
fn conflicts(ps: &str, own: &Path) -> Vec<String> {
    ps.lines()
        .filter_map(|line| {
            let (pid, command) = line.trim().split_once(char::is_whitespace)?;
            let command = command.trim();
            let name = command.rsplit('/').next()?;
            let bypass = matches!(
                name,
                "nfqws" | "nfqws2" | "tpws" | "ciadpi" | "byedpi" | "spoofdpi"
            );
            (bypass && Path::new(command) != own).then(|| format!("{name} (PID {pid})"))
        })
        .collect()
}

pub(super) fn checks(root: &Path, mut facts: Facts) -> Vec<DoctorCheck> {
    // The engine comes from the installation even when a downloaded bundle
    // supplies the strategies.
    let engine = crate::platform::unix::engine_binary("nfqws2").unwrap_or_default();
    facts.engine_files = fs::metadata(&engine)
        .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        && root.join("strategies.json").is_file();
    facts.dns = crate::secure_dns::system_resolves("www.youtube.com", super::DNS_WAIT);
    facts.vpn = crate::vpn::active().map(|v| v.tunnel);
    let uplink = crate::engine::pf::uplink()
        .map(|u| format!("{}, роутер {}", u.interface, u.gateway))
        .map_err(|e| format!("{e:#}"));
    let rules_present = Command::new("/sbin/pfctl")
        .args(["-a", PF_ANCHOR, "-s", "rules"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| !String::from_utf8_lossy(&o.stdout).trim().is_empty());
    let ps = Command::new("/bin/ps")
        .args(["-axo", "pid=,comm="])
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default();
    doctor_macos::checks(&FactsMac {
        service: facts,
        uplink,
        rules_present,
        conflicts: conflicts(&ps, &engine),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn own_engine_is_not_a_conflict() {
        let ps = "  1 /sbin/launchd\n 501 /Library/Iolit/runtime/macos/bin/nfqws2\n 777 /opt/zapret/nfqws2\n 900 ciadpi\n";
        assert_eq!(
            conflicts(ps, Path::new("/Library/Iolit/runtime/macos/bin/nfqws2")),
            ["nfqws2 (PID 777)", "ciadpi (PID 900)"]
        );
    }
}
