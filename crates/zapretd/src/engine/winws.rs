//! Existing winws process and Job Object lifecycle, moved from service.rs.
use super::{Engine, EngineState, capture_output};
use crate::logging::log_tail;
use anyhow::{Context, Result, bail};
use std::{
    os::windows::{io::AsRawHandle, process::CommandExt},
    path::Path,
    process::{Child, Command, Stdio},
    sync::Arc,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, HANDLE},
    System::{
        JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
            SetInformationJobObject,
        },
        Threading::CREATE_NO_WINDOW,
    },
};
use zapret_core::{Capabilities, Strategy, strategy};

struct Job(HANDLE);
unsafe impl Send for Job {}
impl Drop for Job {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}
impl Job {
    fn new() -> Result<Self> {
        unsafe {
            let handle = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if handle.is_null() {
                return Err(std::io::Error::last_os_error().into());
            }
            let job = Self(handle);
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            if SetInformationJobObject(
                job.0,
                JobObjectExtendedLimitInformation,
                &info as *const _ as *const _,
                std::mem::size_of_val(&info) as u32,
            ) == 0
            {
                return Err(std::io::Error::last_os_error().into());
            }
            Ok(job)
        }
    }
}

#[derive(Default)]
pub struct Winws {
    child: Option<Child>,
    job: Option<Job>,
    started: Option<Instant>,
    warning: Option<String>,
    /// The tunnel filter winws2 runs with; see `crate::vpn::windows_filter`.
    tunnels: Option<String>,
    winws2: bool,
}
impl Engine for Winws {
    const PLATFORM: &'static str = "windows";
    const NAME: &'static str = "winws / WinDivert";
    const CAPABILITIES: Capabilities = Capabilities {
        tcp: true,
        udp: true,
        ipv6: true,
        packet_injection: true,
    };
    fn is_ready(&mut self) -> Result<EngineState> {
        if let Some(child) = &mut self.child
            && let Some(exit) = child.try_wait()?
        {
            self.warning = Some(format!(
                "Движок завершился: {exit}. Проверьте конфликт с другим zapret или WinDivert."
            ));
            self.child = None;
            self.job = None;
            self.started = None;
        }
        Ok(EngineState {
            running: self.child.is_some(),
            uptime_secs: self.started.map(|s| s.elapsed().as_secs()).unwrap_or(0),
            warnings: self.warning.clone().into_iter().collect(),
        })
    }
    fn stop(&mut self) -> Result<()> {
        if let Some(mut child) = self.child.take() {
            // Closing the job kills owned processes even if an explicit kill fails.
            drop(self.job.take());
            let _ = child.kill();
            child.wait()?;
        }
        self.job = None;
        self.started = None;
        Ok(())
    }
    async fn start(&mut self, strategy: &Strategy, root: &Path, data: &Path) -> Result<()> {
        if self.is_ready()?.running {
            return Ok(());
        }
        let list = data.join("user-domains.txt");
        let mut args = strategy::resolve_winws_arguments(strategy, root, &list)?;
        // Leave VPN tunnels alone. winws (Flowseal 1.x) has no such option.
        let engine = strategy::windows_engine(strategy);
        self.winws2 = engine == strategy::WindowsEngine::Winws2;
        self.tunnels = if self.winws2 && !args.iter().any(|a| a.starts_with("--wf-raw-filter=")) {
            crate::vpn::windows_filter()
        } else {
            None
        };
        if let Some(filter) = &self.tunnels {
            args.insert(0, format!("--wf-raw-filter={filter}"));
        }
        if !list.exists() {
            std::fs::write(&list, b"")?;
        }
        let log = std::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(data.join("engine.log"))?;
        let log = Arc::new(std::sync::Mutex::new(log));
        let job = Job::new()?;
        // Flowseal 2.0 strategies run on zapret2's winws2.
        let exe = engine.file();
        let mut child = Command::new(root.join("bin").join(exe))
            .args(&args)
            .current_dir(root)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .with_context(|| {
                format!("Не удалось запустить {exe}. Проверьте драйвер WinDivert и антивирус.")
            })?;
        if let Some(stdout) = child.stdout.take() {
            capture_output(stdout, log.clone());
        }
        if let Some(stderr) = child.stderr.take() {
            capture_output(stderr, log);
        }
        if unsafe { AssignProcessToJobObject(job.0, child.as_raw_handle() as HANDLE) } == 0 {
            let _ = child.kill();
            let _ = child.wait();
            return Err(std::io::Error::last_os_error().into());
        }
        tokio::time::sleep(Duration::from_millis(800)).await;
        if let Some(exit) = child.try_wait()? {
            let details = log_tail(&data.join("engine.log")).join("\n");
            bail!("{exe} завершился при запуске: {exit}.\n{details}");
        }
        self.child = Some(child);
        self.job = Some(job);
        self.started = Some(Instant::now());
        self.warning = None;
        Ok(())
    }
    fn tunnels_changed(&mut self) -> bool {
        self.child.is_some() && self.winws2 && crate::vpn::windows_filter() != self.tunnels
    }
    fn cleanup(&mut self) -> Result<()> {
        self.stop()
    }
}
impl Drop for Winws {
    fn drop(&mut self) {
        let _ = self.cleanup();
    }
}
