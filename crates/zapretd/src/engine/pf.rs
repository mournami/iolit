//! macOS packet engine: zapret2's nfqws2 built with our interception patch
//! (engines/nfqws2-macos). The service owns the pf side: a pflog interface,
//! the rules in the `com.apple/iolit` anchor and a reference on pf's enable
//! count. nfqws2 reads the logged packets and sends through BPF.
use super::{Engine, EngineState, capture_output};
use crate::logging::log_tail;
use anyhow::{Context, Result, bail, ensure};
use std::{
    fs,
    io::Write,
    os::unix::fs::{PermissionsExt, chown},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use zapret_core::{Capabilities, Strategy, nfqws};

/// The engine's copy of the user domains; nfqws2 drops root before reading.
const ENGINE_DATA: &str = "/var/run/iolit-nfqws";
/// The user nfqws2 switches to when it drops root (zapret2's default).
const ENGINE_UID: u32 = 0x7FFF_FFFF;
/// pflog interface, pf token: what to undo after a crash.
const STATE: &str = "pf-state";
const PIDFILE: &str = "nfqws2.pid";

const PFCTL: &str = "/sbin/pfctl";
const IFCONFIG: &str = "/sbin/ifconfig";
const ROUTE: &str = "/sbin/route";
const ARP: &str = "/usr/sbin/arp";

/// The default route: interface, gateway and the gateway's Ethernet address.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Uplink {
    pub interface: String,
    pub gateway: String,
    pub mac: String,
}

fn output(program: &str, args: &[&str]) -> Result<String> {
    let out = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .with_context(|| format!("Не удалось запустить {program}"))?;
    ensure!(
        out.status.success(),
        "{program}: {}",
        String::from_utf8_lossy(&out.stderr).trim()
    );
    // pfctl writes its messages, the token included, to stderr.
    Ok(format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    ))
}

fn field<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    text.lines()
        .find_map(|l| l.trim().strip_prefix(key))
        .map(str::trim)
}

/// `route -n get default` and `arp -n <gateway>`.
fn parse_uplink(route: &str, arp: &str) -> Option<Uplink> {
    let interface = field(route, "interface:")?.to_owned();
    let gateway = field(route, "gateway:")?.to_owned();
    // "? (192.168.0.1) at 8:a1:b2:c3:d4:e5 on en0 ifscope [ethernet]"
    let mac = arp.split_whitespace().skip_while(|w| *w != "at").nth(1)?;
    let parts: Vec<&str> = mac.split(':').collect();
    let valid = parts.len() == 6
        && parts
            .iter()
            .all(|p| (1..=2).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_hexdigit()));
    valid.then(|| Uplink {
        interface,
        gateway,
        mac: mac.to_owned(),
    })
}

/// The real network under any VPN: a VPN that takes the default route leaves
/// the adapter's own default route in place, and the bypass works there, as
/// on Windows and Linux. The tunnel's traffic is left alone.
pub(crate) fn uplink() -> Result<Uplink> {
    let mut route = output(ROUTE, &["-n", "get", "default"]).context("Нет подключения к сети")?;
    if field(&route, "interface:").is_some_and(crate::vpn::mac_tunnel) {
        let (gateway, interface) =
            crate::vpn::mac_physical_default().context("Нет подключения к сети помимо VPN")?;
        route = format!("gateway: {gateway}\ninterface: {interface}\n");
    }
    let gateway = field(&route, "gateway:").context("Нет шлюза по умолчанию")?;
    ensure!(
        gateway.parse::<std::net::Ipv4Addr>().is_ok(),
        "Шлюз по умолчанию не IPv4: {gateway}"
    );
    let arp = output(ARP, &["-n", gateway])?;
    parse_uplink(&route, &arp).context("Не удалось узнать адрес роутера в сети")
}

/// The token in `pfctl -E` output.
fn parse_token(text: &str) -> Option<String> {
    let token = field(text, "Token :")?;
    token
        .bytes()
        .all(|b| b.is_ascii_digit())
        .then(|| token.to_owned())
}

fn pfctl_load(rules: &str) -> Result<()> {
    let mut child = Command::new(PFCTL)
        .args(["-a", nfqws::PF_ANCHOR, "-f", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .context("Не найден pfctl")?;
    let written = child
        .stdin
        .take()
        .context("Нет stdin pfctl")?
        .write_all(rules.as_bytes());
    let out = child.wait_with_output()?;
    written?;
    ensure!(
        out.status.success(),
        "pf: {}",
        String::from_utf8_lossy(&out.stderr).trim()
    );
    Ok(())
}

/// A free `pflogN`, created and up.
fn create_pflog() -> Result<String> {
    for n in 9..32 {
        let name = format!("pflog{n}");
        if output(IFCONFIG, &[&name, "create"]).is_ok() {
            output(IFCONFIG, &[&name, "up"])?;
            return Ok(name);
        }
    }
    bail!("Нет свободного интерфейса pflog")
}

/// What `start` set up in pf, written down so a crash can be undone.
#[derive(Clone, Debug, PartialEq, Eq)]
struct PfState {
    pflog: String,
    token: Option<String>,
}

impl PfState {
    fn parse(text: &str) -> Option<Self> {
        let mut words = text.split_whitespace();
        let pflog = words.next()?.to_owned();
        let valid = pflog
            .strip_prefix("pflog")
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
        let token = words.next().map(str::to_owned);
        (valid
            && token
                .as_deref()
                .is_none_or(|t| t.bytes().all(|b| b.is_ascii_digit())))
        .then_some(Self { pflog, token })
    }
    fn text(&self) -> String {
        format!("{} {}\n", self.pflog, self.token.as_deref().unwrap_or(""))
    }
    /// Rules out, pf's enable count back, the interface gone. Each step runs
    /// even if an earlier one fails: the others may still be in place.
    fn undo(&self) {
        let _ = output(PFCTL, &["-a", nfqws::PF_ANCHOR, "-F", "all"]);
        if let Some(token) = &self.token {
            let _ = output(PFCTL, &["-X", token]);
        }
        let _ = output(IFCONFIG, &[&self.pflog, "destroy"]);
    }
}

fn sync_domains(data: &Path) -> Result<()> {
    fs::create_dir_all(ENGINE_DATA)?;
    fs::set_permissions(ENGINE_DATA, fs::Permissions::from_mode(0o711))?;
    let contents = match fs::read(data.join("user-domains.txt")) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(e) => return Err(e.into()),
    };
    let fresh = Path::new(ENGINE_DATA).join("user-domains.new");
    fs::write(&fresh, contents)?;
    chown(&fresh, Some(ENGINE_UID), None)?;
    fs::set_permissions(&fresh, fs::Permissions::from_mode(0o600))?;
    fs::rename(fresh, Path::new(ENGINE_DATA).join("user-domains.txt"))?;
    Ok(())
}

/// Stops an nfqws2 left by a crashed service: the pid file names it, `ps`
/// confirms it is ours before the kill.
fn kill_stale(data: &Path) {
    let Ok(text) = fs::read_to_string(data.join(PIDFILE)) else {
        return;
    };
    if let Ok(pid) = text.trim().parse::<i32>()
        && pid > 1
        && output("/bin/ps", &["-p", &pid.to_string(), "-o", "comm="])
            .is_ok_and(|c| c.trim().ends_with("/nfqws2"))
    {
        unsafe { libc::kill(pid, libc::SIGTERM) };
    }
    let _ = fs::remove_file(data.join(PIDFILE));
}

#[derive(Default)]
pub struct Pf {
    child: Option<Child>,
    started: Option<Instant>,
    warning: Option<String>,
    data: Option<PathBuf>,
    state: Option<PfState>,
    uplink: Option<Uplink>,
    /// The bypass is meant to be on, but its last start found no network
    /// (right after boot, or while Wi-Fi was changing).
    awaiting_network: bool,
}

/// Whether to start the engine again: another network under a running one, or
/// a network at last after a start that found none. With no network at all
/// the engine is left as it is.
fn restart_needed(
    running: bool,
    awaiting: bool,
    used: Option<&Uplink>,
    now: Option<&Uplink>,
) -> bool {
    match now {
        Some(now) if running => used != Some(now),
        Some(_) => awaiting,
        None => false,
    }
}

impl Pf {
    /// Undoes what a crashed service left in pf.
    pub fn recover(data: &Path) -> Result<Self> {
        kill_stale(data);
        if let Ok(text) = fs::read_to_string(data.join(STATE)) {
            if let Some(state) = PfState::parse(&text) {
                state.undo();
            }
            fs::remove_file(data.join(STATE))?;
        }
        Ok(Self::default())
    }
    fn teardown(&mut self) {
        if let Some(state) = self.state.take() {
            state.undo();
        }
        if let Some(data) = &self.data {
            let _ = fs::remove_file(data.join(STATE));
        }
    }
    fn setup(&mut self, profile: &nfqws::Profile, uplink: &Uplink, data: &Path) -> Result<()> {
        let pflog = self
            .state
            .as_ref()
            .map(|s| s.pflog.clone())
            .context("Нет интерфейса pflog")?;
        let rules = nfqws::pf_rules(profile, &pflog, &uplink.interface)
            .context("Недопустимое имя сетевого интерфейса")?;
        // Enable is reference counted: our token keeps pf on only for us.
        let token = parse_token(&output(PFCTL, &["-E"])?).context("pfctl не вернул токен")?;
        if let Some(state) = &mut self.state {
            state.token = Some(token);
            fs::write(data.join(STATE), state.text())?;
        }
        pfctl_load(&rules)
    }
}

impl Engine for Pf {
    const PLATFORM: &'static str = "macos";
    const NAME: &'static str = "nfqws2 / pf";
    const CAPABILITIES: Capabilities = Capabilities {
        tcp: true,
        udp: true,
        ipv6: true,
        packet_injection: true,
    };
    async fn start(&mut self, strategy: &Strategy, root: &Path, data: &Path) -> Result<()> {
        if self.is_ready()?.running {
            return Ok(());
        }
        ensure!(strategy.supported, "Стратегия недоступна на macOS");
        let root = root.canonicalize()?;
        let mut profile = nfqws::translate(
            strategy,
            root.to_str().context("Некорректный путь набора")?,
            ENGINE_DATA,
        )?;
        nfqws::without_client_reset(&mut profile);
        ensure!(
            profile.zapret2,
            "На macOS работают только стратегии Flowseal 2.0"
        );
        self.stop()?;
        sync_domains(data)?;
        let uplink = uplink().inspect_err(|_| {
            self.awaiting_network =
                fs::read_to_string(data.join("enabled")).is_ok_and(|s| s.trim() == "1");
        })?;
        let log = fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(data.join("engine.log"))?;
        let log = Arc::new(Mutex::new(log));
        self.data = Some(data.to_path_buf());
        let pflog = create_pflog()?;
        self.state = Some(PfState { pflog, token: None });
        fs::write(
            data.join(STATE),
            self.state.as_ref().map(PfState::text).unwrap_or_default(),
        )?;
        let state = self.state.clone().context("Нет состояния pf")?;
        let spawned = Command::new(crate::platform::unix::engine_binary(profile.engine())?)
            .arg(format!("--pidfile={}", data.join(PIDFILE).display()))
            .args(&profile.arguments)
            .env("IOLIT_PFLOG", &state.pflog)
            .env("IOLIT_UPLINK", &uplink.interface)
            .env("IOLIT_GWMAC", &uplink.mac)
            // zapret2's blobs.lua loads its .bin files relative to here.
            .current_dir(&root)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn();
        let mut child = match spawned {
            Ok(child) => child,
            Err(e) => {
                self.teardown();
                return Err(anyhow::Error::from(e).context("Не удалось запустить nfqws2"));
            }
        };
        if let Some(stdout) = child.stdout.take() {
            capture_output(stdout, log.clone());
        }
        if let Some(stderr) = child.stderr.take() {
            capture_output(stderr, log);
        }
        self.child = Some(child);
        self.started = Some(Instant::now());
        self.warning = None;
        // Rules only once nfqws2 reads: until then they would drop the packets.
        tokio::time::sleep(Duration::from_millis(800)).await;
        if !self.is_ready()?.running {
            bail!(
                "nfqws2 завершился при запуске: {}.\n{}",
                self.warning.as_deref().unwrap_or(""),
                log_tail(&data.join("engine.log")).join("\n")
            );
        }
        if let Err(error) = self.setup(&profile, &uplink, data) {
            let _ = self.stop();
            return Err(error);
        }
        self.uplink = Some(uplink);
        Ok(())
    }
    fn stop(&mut self) -> Result<()> {
        self.teardown();
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            child.wait()?;
        }
        if let Some(data) = &self.data {
            let _ = fs::remove_file(data.join(PIDFILE));
        }
        self.started = None;
        self.uplink = None;
        self.awaiting_network = false;
        Ok(())
    }
    fn is_ready(&mut self) -> Result<EngineState> {
        if let Some(child) = &mut self.child
            && let Some(exit) = child.try_wait()?
        {
            self.child = None;
            self.started = None;
            self.warning = Some(format!("nfqws2 завершился: {exit}"));
            // Without a reader the rules would cut the connection.
            self.teardown();
        }
        Ok(EngineState {
            running: self.child.is_some(),
            uptime_secs: self.started.map(|s| s.elapsed().as_secs()).unwrap_or(0),
            warnings: self.warning.clone().into_iter().collect(),
        })
    }
    fn domains_changed(&mut self, data: &Path) -> Result<()> {
        if self.child.is_some() {
            sync_domains(data)?;
        }
        Ok(())
    }
    /// Another network (Wi-Fi, cable, router): the rules name the old
    /// interface and nfqws2 sends to the old router.
    fn tunnels_changed(&mut self) -> bool {
        let running = self.child.is_some();
        (running || self.awaiting_network)
            && restart_needed(
                running,
                self.awaiting_network,
                self.uplink.as_ref(),
                uplink().ok().as_ref(),
            )
    }
    fn cleanup(&mut self) -> Result<()> {
        self.stop()
    }
}

impl Drop for Pf {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uplink_comes_from_route_and_arp() {
        let route = "   route to: default\ndestination: default\n       mask: default\n    gateway: 192.168.0.1\n  interface: en0\n      flags: <UP,GATEWAY,DONE,STATIC,PRCLONING,GLOBAL>\n";
        let arp = "? (192.168.0.1) at 8:a1:b2:c3:d4:e5 on en0 ifscope [ethernet]\n";
        assert_eq!(
            parse_uplink(route, arp),
            Some(Uplink {
                interface: "en0".into(),
                gateway: "192.168.0.1".into(),
                mac: "8:a1:b2:c3:d4:e5".into(),
            })
        );
        assert_eq!(
            parse_uplink(
                route,
                "? (192.168.0.1) at (incomplete) on en0 ifscope [ethernet]\n"
            ),
            None
        );
    }

    #[test]
    fn restarts_for_a_new_network_and_waits_for_a_missing_one() {
        let at = |mac: &str| Uplink {
            interface: "en0".into(),
            gateway: "192.168.0.1".into(),
            mac: mac.into(),
        };
        let (home, cafe) = (at("8:a1:b2:c3:d4:e5"), at("0:11:22:33:44:55"));
        assert!(!restart_needed(true, false, Some(&home), Some(&home)));
        assert!(restart_needed(true, false, Some(&home), Some(&cafe)));
        // Between two networks the engine is not torn down for nothing.
        assert!(!restart_needed(true, false, Some(&home), None));
        // A start that found no network is tried again once there is one.
        assert!(!restart_needed(false, true, None, None));
        assert!(restart_needed(false, true, None, Some(&home)));
        assert!(!restart_needed(false, false, None, Some(&home)));
    }

    #[test]
    fn token_and_state_are_parsed_strictly() {
        let enabled = "No ALTQ support in kernel\nALTQ related functions disabled\npf enabled\nToken : 13218591392104353591\n";
        assert_eq!(
            parse_token(enabled).as_deref(),
            Some("13218591392104353591")
        );
        assert_eq!(parse_token("Token : 1; rm -rf /"), None);
        let state = PfState {
            pflog: "pflog9".into(),
            token: Some("42".into()),
        };
        assert_eq!(PfState::parse(&state.text()), Some(state));
        assert_eq!(
            PfState::parse("pflog9 \n"),
            Some(PfState {
                pflog: "pflog9".into(),
                token: None
            })
        );
        assert_eq!(PfState::parse("en0 42"), None);
        assert_eq!(PfState::parse("pflog9 4x2"), None);
    }
}
