//! One engine per daemon. Adapters own only their packet-engine resources.
use anyhow::Result;
use std::{future::Future, path::Path};
use zapret_core::{Capabilities, Strategy};

#[cfg(target_os = "linux")]
pub mod nfqws;
#[cfg(target_os = "macos")]
pub mod pf;
#[cfg(windows)]
pub mod winws;

pub struct EngineState {
    pub running: bool,
    pub uptime_secs: u64,
    pub warnings: Vec<String>,
}

pub trait Engine: Send {
    const PLATFORM: &'static str;
    const NAME: &'static str;
    const CAPABILITIES: Capabilities;
    fn start(
        &mut self,
        strategy: &Strategy,
        root: &Path,
        data: &Path,
    ) -> impl Future<Output = Result<()>> + Send;
    fn stop(&mut self) -> Result<()>;
    fn is_ready(&mut self) -> Result<EngineState>;
    fn domains_changed(&mut self, _: &Path) -> Result<()> {
        Ok(())
    }
    /// The running engine left out other VPN tunnels than there are now, or
    /// the system dropped its firewall rules: it needs a restart.
    fn tunnels_changed(&mut self) -> bool {
        false
    }
    fn cleanup(&mut self) -> Result<()>;
}

/// Unsupported platforms must fail rather than simulate a running engine.
#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
pub struct UnsupportedEngine;
#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
impl Engine for UnsupportedEngine {
    const PLATFORM: &'static str = std::env::consts::OS;
    const NAME: &'static str = "unsupported";
    const CAPABILITIES: Capabilities = Capabilities {
        tcp: false,
        udp: false,
        ipv6: false,
        packet_injection: false,
    };
    async fn start(&mut self, _: &Strategy, _: &Path, _: &Path) -> Result<()> {
        anyhow::bail!("Платформа не поддерживается")
    }
    fn stop(&mut self) -> Result<()> {
        anyhow::bail!("Платформа не поддерживается")
    }
    fn is_ready(&mut self) -> Result<EngineState> {
        anyhow::bail!("Платформа не поддерживается")
    }
    fn cleanup(&mut self) -> Result<()> {
        anyhow::bail!("Платформа не поддерживается")
    }
}

#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
// Cygwin binaries reliably inherit pipes. Drain both streams even when logging
// fails, and bound the on-disk diagnostic data independently of engine output.
pub(super) fn capture_output<R: std::io::Read + Send + 'static>(
    mut input: R,
    log: std::sync::Arc<std::sync::Mutex<std::fs::File>>,
) {
    std::thread::spawn(move || {
        use std::io::{Seek, SeekFrom, Write};
        let mut bytes = [0u8; 4096];
        loop {
            let n = match input.read(&mut bytes) {
                Ok(0) | Err(_) => break,
                Ok(n) => n,
            };
            if let Ok(mut file) = log.lock() {
                if file.metadata().map(|m| m.len()).unwrap_or(0) + n as u64 > 2 * 1024 * 1024 {
                    let _ = file.set_len(0);
                    let _ = file.seek(SeekFrom::Start(0));
                    let _ = file.write_all(b"[Older engine output truncated]\n");
                }
                let _ = file.write_all(&bytes[..n]);
            }
        }
    });
}
