//! Whether the internet connection goes through a VPN tunnel. The bypass
//! cannot help traffic inside a tunnel and can break it, and checks made
//! through one say nothing about the strategy. Reads only. A VPN used as a
//! system proxy, without a tunnel adapter, is not seen.
use std::{
    sync::Mutex,
    time::{Duration, Instant},
};

/// The status is asked for often; the answer rarely changes.
const FRESH: Duration = Duration::from_secs(5);

/// The tunnel that carries traffic to the internet, by its adapter (Windows)
/// or interface (Linux) name.
pub fn active() -> Option<String> {
    static LAST: Mutex<Option<(Instant, Option<String>)>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((at, tunnel)) = last.as_ref()
        && at.elapsed() < FRESH
    {
        return tunnel.clone();
    }
    let tunnel = detect();
    *last = Some((Instant::now(), tunnel.clone()));
    tunnel
}

#[cfg(windows)]
fn detect() -> Option<String> {
    let (if_type, description) = crate::secure_dns::internet_adapter()?;
    windows_tunnel(if_type, &description).then_some(description)
}

#[cfg(target_os = "linux")]
fn detect() -> Option<String> {
    // Asks the kernel, so policy routing (wg-quick) is followed.
    let output = std::process::Command::new("ip")
        .args(["-o", "route", "get", "1.1.1.1"])
        .output()
        .ok()?;
    let device = route_device(std::str::from_utf8(&output.stdout).ok()?)?;
    let sys = std::path::Path::new("/sys/class/net").join(device);
    let read = |file: &str| std::fs::read_to_string(sys.join(file)).unwrap_or_default();
    // tun and tap devices, then kernel WireGuard.
    let tunnel = sys.join("tun_flags").exists() || read("uevent").contains("DEVTYPE=wireguard");
    tunnel.then(|| device.to_owned())
}

#[cfg(not(any(windows, target_os = "linux")))]
fn detect() -> Option<String> {
    None
}

/// PPPoE and L2TP, which some providers use for the connection itself, are
/// not tunnels here.
#[cfg_attr(not(windows), allow(dead_code))]
fn windows_tunnel(if_type: u32, description: &str) -> bool {
    // IANA interface types: Wintun adapters are "proprietary virtual".
    const PROPRIETARY_VIRTUAL: u32 = 53;
    const TUNNEL: u32 = 131;
    let description = description.to_lowercase();
    matches!(if_type, PROPRIETARY_VIRTUAL | TUNNEL)
        || ["tap-", "vpn", "tunnel", "wireguard", "wintun"]
            .iter()
            .any(|word| description.contains(word))
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn route_device(output: &str) -> Option<&str> {
    let mut words = output.split_whitespace();
    words.find(|w| *w == "dev")?;
    words
        .next()
        .filter(|d| !d.contains('/') && !d.starts_with('.'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vpn_adapters_are_tunnels() {
        for (if_type, description) in [
            (53, "WireGuard Tunnel"),
            (53, "sing-tun Tunnel"),
            (6, "TAP-Windows Adapter V9"),
            (6, "TAP-NordVPN Windows Adapter"),
            (23, "OpenVPN Data Channel Offload"),
        ] {
            assert!(windows_tunnel(if_type, description), "{description}");
        }
    }

    #[test]
    fn ordinary_connections_are_not() {
        for (if_type, description) in [
            (6, "Realtek PCIe GbE Family Controller"),
            (71, "Intel(R) Wi-Fi 6 AX201 160MHz"),
            (23, "WAN Miniport (PPPOE)"),
            (23, "WAN Miniport (L2TP)"),
            (6, "Hyper-V Virtual Ethernet Adapter"),
        ] {
            assert!(!windows_tunnel(if_type, description), "{description}");
        }
    }

    #[test]
    fn route_names_the_device() {
        let wg = "1.1.1.1 dev wg0 table 51820 src 10.0.0.2 uid 0 \\    cache";
        assert_eq!(route_device(wg), Some("wg0"));
        let lan = "1.1.1.1 via 192.168.1.1 dev enp3s0 src 192.168.1.5 uid 0";
        assert_eq!(route_device(lan), Some("enp3s0"));
        assert_eq!(route_device("RTNETLINK answers: unreachable"), None);
        assert_eq!(route_device("x dev ../etc"), None);
    }
}
