//! Root-owned generation markers identify resources left by an interrupted service.
use super::{Firewall, firewall, iptables_teardown, nft};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    os::{
        fd::{AsRawFd, FromRawFd, OwnedFd},
        unix::fs::MetadataExt,
    },
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

const STATE: &str = "nfqws-owner.json";

#[derive(Serialize, Deserialize)]
pub(super) struct Owner {
    token: String,
    device: u64,
    inode: u64,
}

impl Owner {
    pub fn new(engine: &Path, data: &Path) -> Result<Self> {
        let mut random = [0; 16];
        getrandom::fill(&mut random)?;
        let meta = fs::metadata(engine)?;
        let owner = Self {
            token: hex::encode(random),
            device: meta.dev(),
            inode: meta.ino(),
        };
        let fresh = data.join("nfqws-owner.new");
        fs::write(&fresh, serde_json::to_vec(&owner)?)?;
        fs::rename(fresh, data.join(STATE))?;
        Ok(owner)
    }
    pub fn pidfile(&self, data: &Path) -> PathBuf {
        data.join(format!("nfqws-{}.pid", self.token))
    }
    pub fn rules(&self, rules: &str) -> String {
        rules.replacen(
            "create table inet iolit\n",
            &format!(
                "create table inet iolit {{ comment \"iolit:{}\"; }}\n",
                self.token
            ),
            1,
        )
    }
    pub fn remove_table(&self) -> Result<()> {
        match firewall() {
            Some(Firewall::Nft) => self.remove_nft_table(),
            // IOLIT_* chain names are reserved for Iolit, so no owner check.
            Some(Firewall::Iptables) => {
                iptables_teardown();
                Ok(())
            }
            None => Ok(()),
        }
    }
    fn remove_nft_table(&self) -> Result<()> {
        let output = Command::new("nft")
            .args(["-j", "list", "tables"])
            .output()?;
        ensure!(
            output.status.success(),
            "Не удалось проверить таблицы nftables: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let tables: serde_json::Value = serde_json::from_slice(&output.stdout)?;
        if !tables["nftables"]
            .as_array()
            .context("Нет списка таблиц nftables")?
            .iter()
            .any(|v| v["table"]["name"] == "iolit" && v["table"]["family"] == "inet")
        {
            return Ok(());
        }
        let output = Command::new("nft")
            .args(["-j", "list", "table", "inet", "iolit"])
            .output()?;
        ensure!(
            output.status.success(),
            "Не удалось проверить владельца inet iolit"
        );
        let table: serde_json::Value = serde_json::from_slice(&output.stdout)?;
        let expected = format!("iolit:{}", self.token);
        let ours = table["nftables"]
            .as_array()
            .context("Нет таблицы nftables")?
            .iter()
            .any(|v| v["table"]["comment"] == expected);
        // An existing table may belong to another program or generation.
        if ours {
            nft("delete table inet iolit\n")?;
        }
        Ok(())
    }
    pub fn remove_record(&self, data: &Path) -> Result<()> {
        for file in [self.pidfile(data), data.join(STATE)] {
            match fs::remove_file(file) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e.into()),
            }
        }
        Ok(())
    }
    fn matches(&self, proc: &Path, pid_arg: &[u8]) -> bool {
        let Ok(meta) = fs::metadata(proc.join("exe")) else {
            return false;
        };
        meta.dev() == self.device
            && meta.ino() == self.inode
            && fs::read(proc.join("cmdline"))
                .is_ok_and(|args| args.split(|b| *b == 0).any(|a| a == pid_arg))
    }
    /// Without pidfd: the identity is checked right before the signal, so
    /// only a PID reused in that instant could be hit.
    async fn kill_by_pid(&self, pid: i32, proc: &Path, pid_arg: &[u8]) -> Result<()> {
        if !self.matches(proc, pid_arg) {
            return Ok(());
        }
        if unsafe { libc::kill(pid, libc::SIGKILL) } < 0 {
            let error = std::io::Error::last_os_error();
            ensure!(
                error.raw_os_error() == Some(libc::ESRCH),
                "Не удалось остановить прежний nfqws: {error}"
            );
        }
        // A killed process loses its exe link, even while it waits to be reaped.
        for _ in 0..100 {
            if !self.matches(proc, pid_arg) {
                return Ok(());
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        anyhow::bail!("Не удалось остановить прежний nfqws")
    }
    async fn terminate_leftovers(&self, data: &Path) -> Result<()> {
        let arg = format!("--pidfile={}", self.pidfile(data).display());
        for entry in fs::read_dir("/proc")? {
            let entry = entry?;
            let Ok(pid) = entry.file_name().to_string_lossy().parse::<i32>() else {
                continue;
            };
            // A pidfd pins the process identity even if its numeric PID is reused.
            let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid, 0) };
            if fd < 0 {
                let error = std::io::Error::last_os_error();
                match error.raw_os_error() {
                    Some(libc::ESRCH) => continue,
                    // Kernels before 5.3 (Keenetic runs 3.10 and 4.9).
                    Some(libc::ENOSYS) => {
                        self.kill_by_pid(pid, &entry.path(), arg.as_bytes()).await?;
                        continue;
                    }
                    _ => return Err(error.into()),
                }
            }
            let fd = unsafe { OwnedFd::from_raw_fd(fd as i32) };
            if !self.matches(&entry.path(), arg.as_bytes()) {
                continue;
            }
            let killed = unsafe {
                libc::syscall(
                    libc::SYS_pidfd_send_signal,
                    fd.as_raw_fd(),
                    libc::SIGKILL,
                    std::ptr::null::<libc::siginfo_t>(),
                    0,
                )
            };
            if killed < 0 && std::io::Error::last_os_error().raw_os_error() != Some(libc::ESRCH) {
                return Err(std::io::Error::last_os_error().into());
            }
            let mut poll = libc::pollfd {
                fd: fd.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            };
            for _ in 0..100 {
                let ready = unsafe { libc::poll(&mut poll, 1, 0) };
                if ready > 0 {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            ensure!(
                poll.revents & libc::POLLIN != 0,
                "Не удалось остановить прежний nfqws"
            );
        }
        Ok(())
    }
}

pub(super) async fn recover(data: &Path) -> Result<()> {
    let bytes = match fs::read(data.join(STATE)) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e.into()),
    };
    let owner: Owner = serde_json::from_slice(&bytes)?;
    ensure!(
        owner.token.len() == 32 && owner.token.bytes().all(|b| b.is_ascii_hexdigit()),
        "Некорректная запись владельца nfqws"
    );
    owner.remove_table()?;
    owner.terminate_leftovers(data).await?;
    owner.remove_record(data)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{os::unix::process::ExitStatusExt, process::Stdio};
    use tokio::{
        io::AsyncReadExt,
        process::{Child, Command},
        time::timeout,
    };

    async fn process(arg: &str) -> Child {
        let mut child = Command::new("/bin/sh")
            .args(["-c", "printf R; read -r answer", arg])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        // Wait until the shell is running before checking /proc/exe and cmdline.
        let mut stdout = child.stdout.take().unwrap();
        let ready = timeout(Duration::from_secs(5), stdout.read_u8())
            .await
            .expect("test shell did not report readiness")
            .expect("test shell exited before reporting readiness");
        assert_eq!(ready, b'R');
        child
    }

    async fn assert_killed(child: &mut Child) {
        let status = timeout(Duration::from_secs(5), child.wait())
            .await
            .expect("registered process was not stopped")
            .unwrap();
        assert_eq!(status.signal(), Some(libc::SIGKILL));
    }

    #[tokio::test]
    async fn recovery_kills_only_the_registered_generation() {
        let data = tempfile::tempdir().unwrap();
        let owner = Owner::new(Path::new("/bin/sh"), data.path()).unwrap();
        let arg = format!("--pidfile={}", owner.pidfile(data.path()).display());
        let mut ours = process(&arg).await;
        let mut other = process("--pidfile=/unrelated").await;
        assert!(owner.matches(
            &PathBuf::from(format!("/proc/{}", ours.id().unwrap())),
            arg.as_bytes()
        ));
        assert!(!owner.matches(
            &PathBuf::from(format!("/proc/{}", other.id().unwrap())),
            arg.as_bytes()
        ));
        owner.terminate_leftovers(data.path()).await.unwrap();
        assert_killed(&mut ours).await;
        assert!(other.try_wait().unwrap().is_none());
    }

    #[tokio::test]
    async fn old_kernels_kill_by_pid_after_checking_identity() {
        let data = tempfile::tempdir().unwrap();
        let owner = Owner::new(Path::new("/bin/sh"), data.path()).unwrap();
        let arg = format!("--pidfile={}", owner.pidfile(data.path()).display());
        let mut ours = process(&arg).await;
        let mut other = process("--pidfile=/unrelated").await;
        for child in [&other, &ours] {
            let pid = child.id().unwrap() as i32;
            let proc = PathBuf::from(format!("/proc/{pid}"));
            owner.kill_by_pid(pid, &proc, arg.as_bytes()).await.unwrap();
        }
        assert_killed(&mut ours).await;
        assert!(other.try_wait().unwrap().is_none());
    }
}
