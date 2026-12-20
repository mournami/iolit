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
        driver::enable_own()?;
        let log = std::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(data.join("engine.log"))?;
        let log = Arc::new(std::sync::Mutex::new(log));
        let exe = engine.file();
        let mut attempt = 0;
        let (child, job) = loop {
            attempt += 1;
            let job = Job::new()?;
            // Flowseal 2.0 strategies run on zapret2's winws2.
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
                capture_output(stderr, log.clone());
            }
            if unsafe { AssignProcessToJobObject(job.0, child.as_raw_handle() as HANDLE) } == 0 {
                let _ = child.kill();
                let _ = child.wait();
                return Err(std::io::Error::last_os_error().into());
            }
            tokio::time::sleep(Duration::from_millis(800)).await;
            if let Some(exit) = child.try_wait()? {
                let details = log_tail(&data.join("engine.log")).join("\n");
                if retry_dll_init(exe, exit.code(), &details, attempt) {
                    drop(job);
                    tokio::time::sleep(Duration::from_secs(1)).await;
                    continue;
                }
                bail!("{exe} завершился при запуске (попытка {attempt}): {exit}.\n{details}");
            }
            break (child, job);
        };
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

/// A WinDivert driver service whose start type was set to "Disabled" (by a
/// cleaner or another zapret's removal script) makes every winws start fail
/// with ERROR_SERVICE_DISABLED. Ours is switched back to start on demand, as
/// WinDivert registers it; another program's is left alone and named.
mod driver {
    use anyhow::Result;
    use std::path::{Path, PathBuf};
    use windows_service::{
        service::{ServiceAccess, ServiceStartType},
        service_manager::{ServiceManager, ServiceManagerAccess},
    };
    use windows_sys::Win32::{
        Foundation::ERROR_SERVICE_MARKED_FOR_DELETE,
        System::Services::{ChangeServiceConfigW, SERVICE_DEMAND_START, SERVICE_NO_CHANGE},
    };
    use zapret_core::{
        ErrorCode,
        codes::coded,
        doctor::{DRIVER_SERVICES, path_inside},
    };

    /// The folder the service runs from: every bundle's driver lies inside.
    fn install_dir() -> Option<PathBuf> {
        std::env::current_exe()
            .ok()?
            .parent()
            .map(Path::to_path_buf)
    }

    pub fn enable_own() -> Result<()> {
        let Ok(manager) =
            ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT)
        else {
            return Ok(());
        };
        let install = install_dir();
        for name in DRIVER_SERVICES {
            let Ok(driver) = manager.open_service(
                name,
                ServiceAccess::QUERY_CONFIG | ServiceAccess::CHANGE_CONFIG,
            ) else {
                continue;
            };
            let Ok(config) = driver.query_config() else {
                continue;
            };
            if config.start_type != ServiceStartType::Disabled {
                continue;
            }
            let image = config.executable_path.to_string_lossy();
            if !install
                .as_deref()
                .is_some_and(|dir| path_inside(&image, dir))
            {
                return Err(coded(
                    ErrorCode::WdDisabled,
                    format!(
                        "Служба драйвера {name} отключена в Windows, и драйвер принадлежит \
                         другой программе. Откройте меню «Пуск», запустите «Iolit — остановить \
                         WinDivert» и включите обход."
                    ),
                )
                .into());
            }
            let changed = unsafe {
                ChangeServiceConfigW(
                    driver.raw_handle() as _,
                    SERVICE_NO_CHANGE,
                    SERVICE_DEMAND_START,
                    SERVICE_NO_CHANGE,
                    std::ptr::null(),
                    std::ptr::null(),
                    std::ptr::null_mut(),
                    std::ptr::null(),
                    std::ptr::null(),
                    std::ptr::null(),
                    std::ptr::null(),
                )
            };
            // A loaded WinDivert marks its own service for deletion, and the
            // service manager then reports it as disabled. Nothing to fix:
            // WinDivert reopens the loaded driver.
            if changed == 0
                && std::io::Error::last_os_error().raw_os_error()
                    == Some(ERROR_SERVICE_MARKED_FOR_DELETE as i32)
            {
                continue;
            }
            if changed == 0 {
                return Err(coded(
                    ErrorCode::WdDisabled,
                    format!(
                        "Служба драйвера {name} отключена в Windows, а включить её не удалось \
                         ({}). Откройте меню «Пуск», запустите «Iolit — остановить WinDivert» и \
                         включите обход. Не помогло — перезагрузите компьютер.",
                        std::io::Error::last_os_error()
                    ),
                )
                .into());
            }
            eprintln!("Служба драйвера {name} была отключена в Windows; Iolit включил её снова");
        }
        Ok(())
    }
}

// Retry only a silent loader failure, never an engine/configuration error.
fn retry_dll_init(exe: &str, code: Option<i32>, output: &str, attempt: usize) -> bool {
    exe == "winws2.exe"
        && code.map(|c| c as u32) == Some(0xC000_0142)
        && output.trim().is_empty()
        && attempt < 3
}

#[cfg(test)]
mod startup_tests {
    use super::retry_dll_init;

    #[test]
    fn retry_is_limited_to_silent_winws2_loader_failures() {
        let code = Some(0xC000_0142u32 as i32);
        assert!(retry_dll_init("winws2.exe", code, "", 1));
        assert!(retry_dll_init("winws2.exe", code, "", 2));
        assert!(!retry_dll_init("winws2.exe", code, "", 3));
        assert!(!retry_dll_init("winws.exe", code, "", 1));
        assert!(!retry_dll_init("winws2.exe", Some(1), "", 1));
        assert!(!retry_dll_init("winws2.exe", None, "", 1));
        assert!(!retry_dll_init("winws2.exe", code, "engine error", 1));
    }
}
