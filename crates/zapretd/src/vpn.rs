//! VPN tunnels on this computer. The bypass leaves their traffic alone: what
//! goes through a tunnel is hidden from DPI already, and desync packets inside
//! one break it. When a tunnel carries the internet connection, the checks go
//! past it, straight out of the network adapter, so they measure the bypass
//! rather than the VPN. Reads only. A VPN used as a system proxy, without a
//! tunnel adapter, is not seen.
use std::{
    sync::Mutex,
    time::{Duration, Instant},
};
use zapret_core::probe::Route;

/// The status is asked for often; the answer rarely changes.
const FRESH: Duration = Duration::from_secs(5);

/// A tunnel that carries the internet connection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Vpn {
    /// Adapter (Windows) or interface (Linux) name.
    pub tunnel: String,
    /// How checks get past it; `None`: no other way to the internet found.
    pub around: Option<Route>,
}

pub fn active() -> Option<Vpn> {
    static LAST: Mutex<Option<(Instant, Option<Vpn>)>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((at, vpn)) = last.as_ref()
        && at.elapsed() < FRESH
    {
        return vpn.clone();
    }
    let vpn = detect();
    *last = Some((Instant::now(), vpn.clone()));
    vpn
}

/// Where checks leave the computer: past an active VPN when there is a way.
pub fn route() -> Route {
    active().and_then(|v| v.around).unwrap_or_default()
}

#[cfg(windows)]
fn detect() -> Option<Vpn> {
    let adapters = crate::secure_dns::all_adapters()?;
    let best = crate::secure_dns::best_interface()?;
    let tunnel = adapters
        .iter()
        .find(|a| a.index == best && windows_tunnel(a.if_type, &a.description))?;
    let around = adapters
        .iter()
        .filter(|a| a.up && a.gateway && !windows_tunnel(a.if_type, &a.description))
        .filter_map(|a| Some((a.metric, a.ipv4?)))
        .min_by_key(|(metric, _)| *metric)
        .map(|(_, address)| Route::Source(address.into()));
    Some(Vpn {
        tunnel: tunnel.description.clone(),
        around,
    })
}

/// A WinDivert filter that leaves out every tunnel adapter, for winws2's
/// `--wf-raw-filter`; `None` when there is none (or the list is unreadable).
#[cfg(windows)]
pub fn windows_filter() -> Option<String> {
    let mut tunnels: Vec<u32> = crate::secure_dns::all_adapters()?
        .iter()
        .filter(|a| windows_tunnel(a.if_type, &a.description))
        .map(|a| a.index)
        .collect();
    tunnels.sort_unstable();
    tunnels.dedup();
    tunnel_filter(&tunnels)
}

/// WinDivert filter that leaves out these interface indexes.
pub fn tunnel_filter(indexes: &[u32]) -> Option<String> {
    (!indexes.is_empty()).then(|| {
        indexes
            .iter()
            .map(|i| format!("ifIdx!={i}"))
            .collect::<Vec<_>>()
            .join(" and ")
    })
}

/// What `crate::secure_dns` reads about a Windows network adapter.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) struct Adapter {
    pub index: u32,
    pub if_type: u32,
    pub description: String,
    pub up: bool,
    pub gateway: bool,
    pub ipv4: Option<std::net::Ipv4Addr>,
    pub metric: u32,
}

#[cfg(target_os = "linux")]
fn ip(args: &[&str]) -> String {
    std::process::Command::new("ip")
        .args(args)
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default()
}

#[cfg(target_os = "linux")]
fn detect() -> Option<Vpn> {
    // Asks the kernel, so policy routing (wg-quick) is followed.
    let route = ip(&["-o", "route", "get", "1.1.1.1"]);
    let device = route_device(&route)?;
    if !linux_tunnel(device) {
        return None;
    }
    // VPNs leave the main table's default route on the real interface.
    let defaults = ip(&["-o", "-4", "route", "show", "default"]);
    let around = defaults
        .lines()
        .filter_map(route_device)
        .find(|d| !linux_tunnel(d))
        .map(|d| Route::Device(d.to_owned()));
    Some(Vpn {
        tunnel: device.to_owned(),
        around,
    })
}

/// Tunnel interfaces the Linux engine leaves alone, sorted.
#[cfg(target_os = "linux")]
pub fn linux_tunnels() -> Vec<String> {
    let mut tunnels: Vec<String> = std::fs::read_dir("/sys/class/net")
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|name| linux_tunnel(name))
        .collect();
    tunnels.sort();
    tunnels
}

/// tun and tap devices, and kernel WireGuard.
#[cfg(target_os = "linux")]
fn linux_tunnel(device: &str) -> bool {
    let sys = std::path::Path::new("/sys/class/net").join(device);
    sys.join("tun_flags").exists()
        || std::fs::read_to_string(sys.join("uevent"))
            .is_ok_and(|u| u.contains("DEVTYPE=wireguard"))
}

#[cfg(not(any(windows, target_os = "linux")))]
fn detect() -> Option<Vpn> {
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
    fn filter_leaves_out_each_tunnel() {
        assert_eq!(tunnel_filter(&[]), None);
        assert_eq!(
            tunnel_filter(&[12, 40]).as_deref(),
            Some("ifIdx!=12 and ifIdx!=40")
        );
    }

    #[test]
    fn route_names_the_device() {
        let wg = "1.1.1.1 dev wg0 table 51820 src 10.0.0.2 uid 0 \\    cache";
        assert_eq!(route_device(wg), Some("wg0"));
        let lan = "1.1.1.1 via 192.168.1.1 dev enp3s0 src 192.168.1.5 uid 0";
        assert_eq!(route_device(lan), Some("enp3s0"));
        assert_eq!(route_device("RTNETLINK answers: unreachable"), None);
        assert_eq!(route_device("x dev ../etc"), None);
        let default = "default via 192.168.1.1 dev wlp2s0 proto dhcp src 192.168.1.5 metric 600";
        assert_eq!(route_device(default), Some("wlp2s0"));
    }
}
