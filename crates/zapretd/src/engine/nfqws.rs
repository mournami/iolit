//! Linux packet engine. Owns one child and the inet iolit nftables table, or
//! the IOLIT_* mangle chains where only iptables exists (Keenetic).
use super::{Engine, EngineState, capture_output};
use crate::logging::log_tail;
use anyhow::{Context, Result, bail, ensure};
use std::{
    fs,
    io::Write,
    os::unix::{
        fs::{PermissionsExt, chown},
        process::CommandExt,
    },
    path::Path,
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use zapret_core::{Capabilities, Strategy, nfqws};

mod recovery;

fn engine_data() -> &'static str {
    if zapret_core::entware() {
        "/opt/var/run/iolit-nfqws"
    } else {
        "/run/iolit-nfqws"
    }
}

#[derive(Default)]
pub struct Nfqws {
    child: Option<Child>,
    started: Option<Instant>,
    owner: Option<(std::path::PathBuf, recovery::Owner)>,
    warning: Option<String>,
    /// VPN interfaces the rules leave out.
    tunnels: Vec<String>,
    firewall: Option<Firewall>,
}

fn nft(script: &str) -> Result<()> {
    let mut child = Command::new("nft")
        .args(["-f", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .context("Не найден nft: установите nftables")?;
    let written = child
        .stdin
        .take()
        .context("Нет stdin nft")?
        .write_all(script.as_bytes());
    let output = child.wait_with_output()?;
    written?;
    ensure!(
        output.status.success(),
        "nftables: {}",
        String::from_utf8_lossy(&output.stderr).trim()
    );
    Ok(())
}

/// The packet filter the capture rules go to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Firewall {
    Nft,
    Iptables,
}

fn runs(program: &str, args: &[&str]) -> bool {
    Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// nftables where it exists, iptables otherwise.
pub(crate) fn firewall() -> Option<Firewall> {
    if runs("nft", &["list", "tables"]) {
        Some(Firewall::Nft)
    } else if runs("iptables", &["-w", "-t", "mangle", "-L", "-n"]) {
        Some(Firewall::Iptables)
    } else {
        None
    }
}

/// iptables, plus ip6tables where the system has IPv6 tables.
fn iptables_programs() -> Vec<&'static str> {
    let mut programs = vec!["iptables"];
    if runs("ip6tables", &["-w", "-t", "mangle", "-L", "-n"]) {
        programs.push("ip6tables");
    }
    programs
}

fn iptables(rules: &[Vec<String>]) -> Result<()> {
    for program in iptables_programs() {
        for rule in rules {
            let output = Command::new(program)
                .arg("-w")
                .args(rule)
                .stdin(Stdio::null())
                .output()
                .with_context(|| format!("Не найден {program}"))?;
            ensure!(
                output.status.success(),
                "{program}: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            );
        }
    }
    Ok(())
}

/// Removes the IOLIT_* chains; parts that are already gone are skipped.
pub(crate) fn iptables_teardown() {
    for program in iptables_programs() {
        for rule in nfqws::iptables_teardown() {
            // A jump may have been inserted twice by an interrupted start.
            for _ in 0..4 {
                let removed = Command::new(program)
                    .arg("-w")
                    .args(&rule)
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status()
                    .is_ok_and(|s| s.success());
                if !removed || rule[2] != "-D" {
                    break;
                }
            }
        }
    }
}

/// The IOLIT_POST chain exists in the IPv4 mangle table.
pub(crate) fn iptables_present() -> bool {
    runs(
        "iptables",
        &["-w", "-t", "mangle", "-S", nfqws::IPTABLES_CHAINS[0].1],
    )
}

fn sync_domains(data: &Path) -> Result<()> {
    // nfqws drops privileges. Its runtime copy contains only user domains.
    let passwd = fs::read_to_string("/etc/passwd")?;
    let row = passwd
        .lines()
        .find(|s| s.starts_with("nobody:"))
        .context("Нет пользователя nobody")?;
    let gid: u32 = row
        .split(':')
        .nth(3)
        .context("Нет группы nobody")?
        .parse()?;
    fs::create_dir_all(engine_data())?;
    chown(engine_data(), Some(0), Some(gid))?;
    fs::set_permissions(engine_data(), fs::Permissions::from_mode(0o750))?;
    let contents = match fs::read(data.join("user-domains.txt")) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(e) => return Err(e.into()),
    };
    let fresh = Path::new(engine_data()).join("user-domains.new");
    fs::write(&fresh, contents)?;
    chown(&fresh, Some(0), Some(gid))?;
    fs::set_permissions(&fresh, fs::Permissions::from_mode(0o640))?;
    fs::rename(fresh, Path::new(engine_data()).join("user-domains.txt"))?;
    Ok(())
}

impl Nfqws {
    pub async fn recover(data: &Path) -> Result<Self> {
        recovery::recover(data).await?;
        Ok(Self::default())
    }
    fn remove_table(&self) -> Result<()> {
        if let Some((_, owner)) = &self.owner {
            match self.firewall {
                Some(Firewall::Iptables) => iptables_teardown(),
                _ => owner.remove_table()?,
            }
        }
        Ok(())
    }
    fn clear_owner(&mut self) -> Result<()> {
        if let Some((data, owner)) = &self.owner {
            owner.remove_record(data)?;
        }
        self.owner = None;
        Ok(())
    }
}

impl Engine for Nfqws {
    const PLATFORM: &'static str = "linux";
    const NAME: &'static str = "nfqws";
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
        ensure!(strategy.supported, "Стратегия недоступна на Linux");
        let root = root.canonicalize()?;
        let profile = nfqws::translate(
            strategy,
            root.to_str().context("Некорректный путь набора")?,
            engine_data(),
        )?;
        self.stop()?;
        sync_domains(data)?;
        let log = fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(data.join("engine.log"))?;
        let log = Arc::new(Mutex::new(log));
        let engine = crate::platform::unix::engine_binary(profile.engine())?;
        let owner = recovery::Owner::new(&engine, data)?;
        let pid_arg = format!("--pidfile={}", owner.pidfile(data).display());
        self.tunnels = crate::vpn::linux_tunnels();
        let firewall = firewall().context("Не найден nft или iptables: установите nftables")?;
        self.firewall = Some(firewall);
        let rules = owner.rules(&nfqws::nft_rules(&profile, &self.tunnels));
        let chains = nfqws::iptables_rules(&profile, &self.tunnels);
        self.owner = Some((data.to_path_buf(), owner));
        let mut cmd = Command::new(engine);
        cmd.arg(pid_arg);
        cmd.args(["--qnum=200", profile.fwmark_option(), "--user=nobody"])
            .args(&profile.arguments)
            // zapret2's blobs.lua loads its .bin files relative to here.
            .current_dir(&root)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        // Cover parent death during exec. Linux clears this flag on credential changes.
        let parent = unsafe { libc::getpid() };
        unsafe {
            cmd.pre_exec(move || {
                if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
                if libc::getppid() != parent {
                    return Err(std::io::Error::other("Service exited"));
                }
                Ok(())
            });
        }
        let mut child = cmd.spawn().context("Не удалось запустить nfqws")?;
        if let Some(stdout) = child.stdout.take() {
            capture_output(stdout, log.clone());
        }
        if let Some(stderr) = child.stderr.take() {
            capture_output(stderr, log);
        }
        self.child = Some(child);
        self.started = Some(Instant::now());
        self.warning = None;
        tokio::time::sleep(Duration::from_millis(800)).await;
        if !self.is_ready()?.running {
            bail!(
                "nfqws завершился при запуске: {}.\n{}",
                self.warning.as_deref().unwrap_or(""),
                log_tail(&data.join("engine.log")).join("\n")
            );
        }
        let applied = match firewall {
            Firewall::Nft => nft(&rules),
            Firewall::Iptables => {
                // Chains left by a crash would make -N fail.
                iptables_teardown();
                iptables(&chains)
            }
        };
        if let Err(error) = applied {
            let _ = self.stop();
            return Err(error);
        }
        Ok(())
    }
    fn stop(&mut self) -> Result<()> {
        let rules = self.remove_table();
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            child.wait()?;
        }
        self.started = None;
        rules?;
        self.clear_owner()
    }
    fn is_ready(&mut self) -> Result<EngineState> {
        if let Some(child) = &mut self.child
            && let Some(exit) = child.try_wait()?
        {
            self.child = None;
            self.started = None;
            self.warning = Some(format!("nfqws завершился: {exit}"));
            self.remove_table()?;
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
    fn tunnels_changed(&mut self) -> bool {
        self.child.is_some()
            && (crate::vpn::linux_tunnels() != self.tunnels
                // Keenetic rebuilds its iptables rules on network changes and
                // drops ours with them; a restart puts them back.
                || (self.firewall == Some(Firewall::Iptables) && !iptables_present()))
    }
    fn cleanup(&mut self) -> Result<()> {
        self.stop()
    }
}
impl Drop for Nfqws {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}
