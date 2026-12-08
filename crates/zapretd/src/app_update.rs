//! Application updates (owner's decision, 14.11.2026; Linux since 8.12.2026).
//! The service looks for a newer signed version in the rolling GitHub release
//! `app`, downloads and verifies it on its own, and installs it only when the
//! user presses «Обновить» (`DaemonCommand::UpdateApp`).
//!
//! - Windows: runs the installer, which replaces the files, restarts the
//!   service, puts the previous version back if the new service does not
//!   start, and opens the window again.
//! - Linux: starts `zapretd --apply-update` outside the service (under systemd
//!   as a transient unit, since the service's own sandbox cannot write the
//!   program folder). It installs the archive with the new `install.sh`, which
//!   rolls back on failure, or the `.deb`/`.rpm` with dpkg/rpm.
//! - The Linux AppImage window: the service keeps the newest AppImage in a
//!   folder anyone may read; the window checks its signature again and swaps
//!   its own file (`src-tauri`).
//!
//! Downloads wait under a folder only administrators can write, and are
//! checked against the signed manifest again right before they run.
use crate::{operation::OperationManager, updater::Fetch};
use anyhow::{Context, Result, bail};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, atomic::Ordering},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use zapret_core::{
    app_update::{self, LinuxPackage, MANIFEST_NAME},
    bundle::{FileHash, SignedManifest},
};

/// The GitHub release, then the `mirror-app` branch on
/// raw.githubusercontent.com. jsDelivr is not used here: it serves the
/// manifest but answers 403 for the installer (checked 2026-11-17). The
/// mirror has no AppImage; files are tried from every source.
pub const DEFAULT_SOURCES: [&str; 2] = [
    "https://github.com/mournami/iolit/releases/download/app/",
    "https://raw.githubusercontent.com/mournami/iolit/mirror-app/",
];
pub const DIR: &str = "updates";
const INSTALLER: &str = "Iolit-Setup.exe";
/// The name versions up to 0.2.6 downloaded to; cleared with the rest.
const OLD_INSTALLER: &str = "Zapret-Desktop-Setup.exe";
pub use zapret_core::app_update::APPIMAGE;
/// Touched when an AppImage window asks; the AppImage is kept up to date
/// while it is younger than [`APPIMAGE_WANTED_FOR`].
const APPIMAGE_WANTED: &str = "appimage-wanted";
const APPIMAGE_WANTED_FOR: Duration = Duration::from_secs(30 * 24 * 3600);
/// Written by `zapretd --apply-update` when it fails; shown once.
pub const APPLY_ERROR: &str = "apply-error";
/// Exists while `zapretd --apply-update` runs. The service it restarts (the
/// new version, or the old one put back) waits for it to learn the result.
pub const APPLYING: &str = "applying";
const MAX_MANIFEST: usize = 1 << 20;
const MAX_INSTALLER: usize = 64 << 20;
const MAX_APPIMAGE: usize = 256 << 20;
pub const FIRST_CHECK: Duration = Duration::from_secs(30);
pub const INTERVAL: Duration = Duration::from_secs(10 * 60);
/// A check the window asks for runs at most this often.
pub const CHECK_NOW_MIN: Duration = Duration::from_secs(60);
/// A successful installer stops this service well before that.
pub const INSTALL_TIMEOUT: Duration = Duration::from_secs(180);

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Where the update comes from and what installs it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Channel {
    /// `app-manifest.json` and the installer it names.
    Windows,
    /// The Linux manifest and the file this installation was made from:
    /// [`LinuxPackage::Archive`], [`LinuxPackage::Deb`] or [`LinuxPackage::Rpm`].
    Linux(LinuxPackage),
    /// The macOS manifest and the zipped Iolit.app.
    Mac,
}

/// What a verified manifest offers this installation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub version: String,
    pub file: FileHash,
    pub appimage: Option<FileHash>,
}

impl Channel {
    pub fn manifest_name(self) -> String {
        match self {
            Self::Windows => MANIFEST_NAME.into(),
            Self::Linux(_) => app_update::linux_manifest_name(std::env::consts::ARCH),
            Self::Mac => app_update::mac_manifest_name(app_update::mac_arch()),
        }
    }

    /// The downloaded file's name in the updates folder.
    pub fn file_name(self) -> &'static str {
        match self {
            Self::Windows => INSTALLER,
            Self::Linux(LinuxPackage::Deb) => "update.deb",
            Self::Linux(LinuxPackage::Rpm) => "update.rpm",
            Self::Linux(_) => "update.tar.gz",
            Self::Mac => app_update::MAC_APP,
        }
    }

    pub fn release(self, envelope: &SignedManifest, key: &[u8; 32]) -> Result<Release> {
        match self {
            Self::Windows => {
                let manifest = app_update::verify(envelope, key)?;
                Ok(Release {
                    version: manifest.version,
                    file: manifest.installer,
                    appimage: None,
                })
            }
            Self::Linux(package) => {
                let manifest = app_update::verify_linux(envelope, key, std::env::consts::ARCH)?;
                let file = manifest.file(package).cloned().with_context(|| {
                    format!("В версии {} нет файла для этой установки", manifest.version)
                })?;
                Ok(Release {
                    version: manifest.version,
                    file,
                    appimage: manifest.appimage,
                })
            }
            Self::Mac => {
                let manifest = app_update::verify_mac(envelope, key, app_update::mac_arch())?;
                Ok(Release {
                    version: manifest.version,
                    file: manifest.app,
                    appimage: None,
                })
            }
        }
    }
}

fn newer(version: &str, current: &str) -> bool {
    zapret_core::bundle::compare_versions(version, current).is_gt()
}

/// The waiting download, if its stored manifest verifies, names a version
/// newer than `current` and matches the file.
pub fn verified(
    channel: Channel,
    dir: &Path,
    key: &[u8; 32],
    current: &str,
) -> Result<(PathBuf, Release)> {
    let envelope: SignedManifest = serde_json::from_slice(
        &fs::read(dir.join(channel.manifest_name())).context("Нет скачанного обновления")?,
    )?;
    let release = channel.release(&envelope, key)?;
    if !newer(&release.version, current) {
        bail!("Скачанное обновление не новее установленной версии");
    }
    let path = dir.join(channel.file_name());
    if !app_update::matches(&release.file, &fs::read(&path)?) {
        bail!("Контрольная сумма скачанного обновления не совпала");
    }
    Ok((path, release))
}

pub use zapret_core::app_update::verified_appimage;

/// Starts the installer so that it outlives this service.
pub type Launcher = fn(&Path) -> Result<()>;

pub struct AppUpdater<F: Fetch> {
    operations: Arc<OperationManager>,
    channel: Channel,
    dir: PathBuf,
    /// Linux: the folder the AppImage window reads (`/var/cache/iolit`).
    appimage_dir: Option<PathBuf>,
    fetch: F,
    key: [u8; 32],
    sources: Vec<String>,
    current: String,
    launch: Launcher,
    install_timeout: Duration,
    /// The last install failed: its reason stays on screen until the next
    /// attempt, instead of giving way to the next check's result.
    install_failed: std::sync::atomic::AtomicBool,
}

impl<F: Fetch + 'static> AppUpdater<F> {
    pub fn new(
        operations: Arc<OperationManager>,
        channel: Channel,
        dir: PathBuf,
        fetch: F,
        key: [u8; 32],
        sources: Vec<String>,
        current: &str,
    ) -> Self {
        Self {
            operations,
            channel,
            dir,
            appimage_dir: None,
            fetch,
            key,
            sources,
            current: current.into(),
            launch,
            install_timeout: INSTALL_TIMEOUT,
            install_failed: std::sync::atomic::AtomicBool::new(false),
        }
    }

    /// Keeps the newest AppImage in `dir` while an AppImage window asks for it.
    pub fn with_appimage(mut self, dir: PathBuf) -> Self {
        self.appimage_dir = Some(dir);
        self
    }

    /// For tests: another launcher and a short wait for the service to stop.
    pub fn with_launcher(mut self, launch: Launcher, install_timeout: Duration) -> Self {
        self.launch = launch;
        self.install_timeout = install_timeout;
        self
    }

    fn clear(&self) {
        let _ = fs::remove_file(self.dir.join(self.channel.manifest_name()));
        let _ = fs::remove_file(self.dir.join(self.channel.file_name()));
        if self.channel == Channel::Windows {
            let _ = fs::remove_file(self.dir.join(OLD_INSTALLER));
        }
    }

    fn clear_appimage(&self) {
        if let Some(dir) = &self.appimage_dir {
            let _ =
                fs::remove_file(dir.join(app_update::linux_manifest_name(std::env::consts::ARCH)));
            let _ = fs::remove_file(dir.join(APPIMAGE));
        }
    }

    /// The AppImage window asked recently enough.
    fn appimage_wanted(&self) -> bool {
        self.appimage_dir.is_some()
            && fs::metadata(self.dir.join(APPIMAGE_WANTED))
                .and_then(|m| m.modified())
                .is_ok_and(|t| t.elapsed().is_ok_and(|age| age < APPIMAGE_WANTED_FOR))
    }

    /// Records that an AppImage window runs here. True if it was not wanted
    /// before, so the AppImage should be fetched now.
    pub fn want_appimage(&self) -> bool {
        if self.appimage_dir.is_none() {
            return false;
        }
        let was = self.appimage_wanted();
        let _ = fs::create_dir_all(&self.dir);
        let _ = fs::write(self.dir.join(APPIMAGE_WANTED), b"");
        !was
    }

    fn waiting_appimage(&self) -> Option<String> {
        let dir = self.appimage_dir.as_ref()?;
        verified_appimage(dir, &self.key, std::env::consts::ARCH)
            .ok()
            .map(|(_, v)| v)
    }

    /// Offers a download made before the restart, or removes files of a
    /// version that is installed now or no longer verifies. Shows once why
    /// the last attempt to install failed.
    pub async fn startup(&self) {
        let available = match verified(self.channel, &self.dir, &self.key, &self.current) {
            Ok((_, release)) => Some(release.version),
            Err(_) => {
                self.clear();
                None
            }
        };
        let appimage = if self.appimage_wanted() {
            self.waiting_appimage()
        } else {
            None
        };
        if appimage.is_none() {
            self.clear_appimage();
        }
        let error = fs::read_to_string(self.dir.join(APPLY_ERROR)).ok();
        let _ = fs::remove_file(self.dir.join(APPLY_ERROR));
        let mut app = self.operations.app.lock().await;
        app.available = available;
        app.appimage = appimage;
        if let Some(error) = error {
            app.error = Some(format!("Обновление не установилось: {}", error.trim()));
        }
    }

    /// Waits for an update that restarted this service to finish, then shows
    /// why it failed, if it did.
    async fn watch_apply(&self) {
        let applying = self.dir.join(APPLYING);
        let deadline = tokio::time::Instant::now() + Duration::from_secs(300);
        while applying.exists() && tokio::time::Instant::now() < deadline {
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
        let _ = fs::remove_file(&applying);
        if let Ok(error) = fs::read_to_string(self.dir.join(APPLY_ERROR)) {
            let _ = fs::remove_file(self.dir.join(APPLY_ERROR));
            self.operations.app.lock().await.error =
                Some(format!("Обновление не установилось: {}", error.trim()));
        }
    }

    pub async fn run(self: Arc<Self>) {
        self.startup().await;
        if self.dir.join(APPLYING).exists() {
            let updater = self.clone();
            tokio::spawn(async move { updater.watch_apply().await });
        }
        let mut next = tokio::time::Instant::now() + FIRST_CHECK;
        let mut last: Option<tokio::time::Instant> = None;
        loop {
            tokio::select! {
                _ = tokio::time::sleep_until(next) => {}
                _ = self.operations.check_app.notified() => {
                    let new_window = self.operations.appimage_window.swap(false, Ordering::AcqRel)
                        && self.want_appimage();
                    if !new_window && last.is_some_and(|t| t.elapsed() < CHECK_NOW_MIN) {
                        continue;
                    }
                }
                _ = self.operations.install_app.notified() => {
                    let _ = self.install().await;
                    continue;
                }
            }
            let _ = self.check().await;
            last = Some(tokio::time::Instant::now());
            next = tokio::time::Instant::now() + INTERVAL;
        }
    }

    /// Looks for a newer version and downloads it, and the AppImage for an
    /// AppImage window. A network error keeps a download that is already
    /// waiting.
    pub async fn check(&self) -> Result<Option<String>> {
        let (available, appimage) = match self.fetch_manifest().await {
            Ok((envelope, release, source)) => (
                self.update_package(&envelope, &release, source).await,
                Some(self.update_appimage(&envelope, &release, source).await),
            ),
            Err(e) => (Err(e), None),
        };
        let mut app = self.operations.app.lock().await;
        app.last_check = Some(now());
        let mut error = None;
        match &available {
            Ok(version) => app.available = version.clone(),
            Err(e) => error = Some(format!("{e:#}")),
        }
        match appimage {
            Some(Ok(version)) => app.appimage = version,
            Some(Err(e)) if error.is_none() => error = Some(format!("{e:#}")),
            _ => {}
        }
        if !self.install_failed.load(Ordering::Acquire) {
            app.error = error;
        }
        available
    }

    async fn fetch_manifest(&self) -> Result<(Vec<u8>, Release, &str)> {
        let mut errors = Vec::new();
        let name = self.channel.manifest_name();
        for source in &self.sources {
            let attempt = async {
                let bytes = self
                    .fetch
                    .get(&format!("{source}{name}"), MAX_MANIFEST)
                    .await?;
                let envelope: SignedManifest = serde_json::from_slice(&bytes)?;
                Ok::<_, anyhow::Error>((bytes.clone(), self.channel.release(&envelope, &self.key)?))
            };
            match attempt.await {
                Ok((bytes, release)) => return Ok((bytes, release, source)),
                Err(e) => errors.push(format!("{source}: {e:#}")),
            }
        }
        bail!(
            "Не удалось проверить обновление приложения: {}",
            errors.join("; ")
        )
    }

    /// The file from the source the manifest came from, then from the others.
    async fn fetch_file(&self, first: &str, file: &FileHash, limit: usize) -> Result<Vec<u8>> {
        let mut errors = Vec::new();
        let others = self
            .sources
            .iter()
            .map(String::as_str)
            .filter(|s| *s != first);
        for source in std::iter::once(first).chain(others) {
            match self
                .fetch
                .get(&format!("{source}{}", file.path), limit)
                .await
            {
                Ok(bytes) if app_update::matches(file, &bytes) => return Ok(bytes),
                Ok(_) => errors.push(format!("{source}: контрольная сумма не совпала")),
                Err(e) => errors.push(format!("{source}: {e:#}")),
            }
        }
        bail!("{}", errors.join("; "))
    }

    async fn update_package(
        &self,
        envelope: &[u8],
        release: &Release,
        source: &str,
    ) -> Result<Option<String>> {
        if !newer(&release.version, &self.current) {
            self.clear();
            return Ok(None);
        }
        if verified(self.channel, &self.dir, &self.key, &self.current)
            .is_ok_and(|(_, waiting)| waiting == *release)
        {
            return Ok(Some(release.version.clone()));
        }
        let bytes = self
            .fetch_file(source, &release.file, MAX_INSTALLER)
            .await
            .context("Не удалось скачать обновление приложения")?;
        fs::create_dir_all(&self.dir)?;
        // The manifest goes last: a half-written pair never verifies.
        self.clear();
        // The Mac window replaces its own app with this file, so it is
        // readable; it is the signed public release either way.
        let mode = if self.channel == Channel::Mac {
            0o644
        } else {
            0o600
        };
        write_atomic(&self.dir.join(self.channel.file_name()), &bytes, mode)?;
        fs::write(self.dir.join(self.channel.manifest_name()), envelope)?;
        Ok(Some(release.version.clone()))
    }

    /// Keeps the AppImage of `release` for the window, whatever version the
    /// service has: the window may be older than the service. Its version,
    /// if it is there.
    async fn update_appimage(
        &self,
        envelope: &[u8],
        release: &Release,
        source: &str,
    ) -> Result<Option<String>> {
        let Some(dir) = &self.appimage_dir else {
            return Ok(None);
        };
        if !self.appimage_wanted() {
            self.clear_appimage();
            return Ok(None);
        }
        let Some(hash) = &release.appimage else {
            return Ok(None);
        };
        let manifest = dir.join(app_update::linux_manifest_name(std::env::consts::ARCH));
        // Already there: the same signed manifest next to its file. The file
        // is hashed at start and by the window, not every ten minutes.
        if fs::read(&manifest).is_ok_and(|m| m == envelope) && dir.join(APPIMAGE).is_file() {
            return Ok(Some(release.version.clone()));
        }
        let bytes = self
            .fetch_file(source, hash, MAX_APPIMAGE)
            .await
            .context("Не удалось скачать AppImage")?;
        fs::create_dir_all(dir)?;
        self.clear_appimage();
        // Readable by the window, which runs as the user. The manifest goes
        // last, as above.
        write_atomic(&dir.join(APPIMAGE), &bytes, 0o644)?;
        write_atomic(&manifest, envelope, 0o644)?;
        Ok(Some(release.version.clone()))
    }

    /// Runs the waiting installer. Holds the operation gate so no selection
    /// starts while the service is being replaced.
    pub async fn install(&self) -> Result<()> {
        let result = self.install_inner().await;
        let mut app = self.operations.app.lock().await;
        app.installing = false;
        self.install_failed
            .store(result.is_err(), Ordering::Release);
        if let Err(e) = &result {
            // Also for the service log: the window may not be open.
            eprintln!("Обновление приложения: {e:#}");
            app.error = Some(format!("{e:#}"));
        }
        result
    }

    async fn install_inner(&self) -> Result<()> {
        let Ok(_gate) = self.operations.gate.clone().try_lock_owned() else {
            bail!("Дождитесь завершения проверки или отмените её");
        };
        let (installer, _) = match verified(self.channel, &self.dir, &self.key, &self.current) {
            Ok(found) => found,
            Err(e) => {
                self.clear();
                self.operations.app.lock().await.available = None;
                return Err(e.context("Скачанное обновление не прошло проверку, скачаем заново"));
            }
        };
        {
            let mut app = self.operations.app.lock().await;
            app.installing = true;
            app.error = None;
        }
        let _ = fs::remove_file(self.dir.join(APPLY_ERROR));
        (self.launch)(&installer).context("Не удалось запустить установщик")?;
        // A working installer stops this service; still running means it gave
        // up before changing anything. On Linux it writes why.
        let deadline = tokio::time::Instant::now() + self.install_timeout;
        while tokio::time::Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(500).min(self.install_timeout)).await;
            if let Ok(error) = fs::read_to_string(self.dir.join(APPLY_ERROR)) {
                let _ = fs::remove_file(self.dir.join(APPLY_ERROR));
                bail!("Обновление не установилось: {}", error.trim());
            }
        }
        bail!("Обновление не установилось. Попробуйте ещё раз или скачайте установщик с GitHub.")
    }
}

fn write_atomic(path: &Path, bytes: &[u8], mode: u32) -> Result<()> {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    fs::write(&tmp, bytes)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&tmp, fs::Permissions::from_mode(mode))?;
    }
    #[cfg(not(unix))]
    let _ = mode;
    fs::rename(&tmp, path)?;
    Ok(())
}

/// Starts the installer detached from the service, so stopping the service
/// does not end it.
#[cfg(windows)]
fn launch(installer: &Path) -> Result<()> {
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    const DETACHED_PROCESS: u32 = 0x0000_0008;
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
    const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
    let command = |flags: u32| {
        Command::new(installer)
            .args(["--quiet", "--update"])
            .current_dir(installer.parent().unwrap_or(Path::new(".")))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(flags)
            .spawn()
    };
    let flags = DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP;
    // Breaking away fails inside a job that forbids it; then start it plainly.
    command(flags | CREATE_BREAKAWAY_FROM_JOB)
        .or_else(|_| command(flags))
        .map(drop)
        .map_err(Into::into)
}

/// Starts `zapretd --apply-update` (this program, a fixed command) where
/// stopping the service does not end it. Under systemd that is a transient
/// unit: the service's sandbox cannot write the program folder and its
/// control group is killed on stop. OpenRC and runit stop only the service
/// process, so a new session is enough there.
#[cfg(target_os = "linux")]
fn launch(_: &Path) -> Result<()> {
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};
    let exe = std::env::current_exe()?;
    if Path::new("/run/systemd/system").is_dir() {
        let output = Command::new("systemd-run")
            .args([
                "--unit=iolit-update",
                "--description=Iolit update",
                "--collect",
                "--no-block",
                "--quiet",
            ])
            .arg(&exe)
            .arg("--apply-update")
            .stdin(Stdio::null())
            .output()
            .context("Не найден systemd-run")?;
        if !output.status.success() {
            bail!(
                "systemd-run: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            );
        }
        return Ok(());
    }
    let log = fs::File::create(
        Path::new(zapret_core::LINUX_DATA)
            .join(DIR)
            .join("apply.log"),
    )?;
    let mut command = Command::new(&exe);
    command
        .arg("--apply-update")
        .stdin(Stdio::null())
        .stdout(log.try_clone()?)
        .stderr(log);
    // SAFETY: setsid is async-signal-safe and touches no memory.
    unsafe {
        command.pre_exec(|| {
            if libc::setsid() < 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    command.spawn()?;
    Ok(())
}

/// Starts `zapretd --apply-update` in its own session: launchd ends the
/// service's process group when the installer stops the service.
#[cfg(target_os = "macos")]
fn launch(_: &Path) -> Result<()> {
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};
    let log = fs::File::create(Path::new(zapret_core::MAC_UPDATES).join("apply.log"))?;
    let mut command = Command::new(std::env::current_exe()?);
    command
        .arg("--apply-update")
        .stdin(Stdio::null())
        .stdout(log.try_clone()?)
        .stderr(log);
    // SAFETY: setsid is async-signal-safe and touches no memory.
    unsafe {
        command.pre_exec(|| {
            if libc::setsid() < 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    command.spawn()?;
    Ok(())
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
fn launch(_: &Path) -> Result<()> {
    bail!("Обновление приложения на этой системе не поддерживается")
}
