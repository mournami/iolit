//! Linux and macOS hosting: a plain foreground process for any init system
//! (systemd, OpenRC, runit, procd, launchd) and a unix socket for the window
//! and `iolitctl`.
//!
//! Layout (see the Linux plan): the program in `/opt/iolit` (`bin/zapretd`,
//! `runtime/linux`) or the app bundle on macOS (`runtime/macos`), data in
//! [`zapret_core::UNIX_DATA`], the socket in [`zapret_core::UNIX_SOCKET`].
//! Nothing depends on systemd: no sd_notify, no socket activation, the service
//! creates its own runtime folder.
use crate::app_update::Channel;
#[cfg(target_os = "linux")]
use crate::engine::nfqws::Nfqws as PlatformEngine;
#[cfg(target_os = "macos")]
use crate::engine::pf::Pf as PlatformEngine;
use crate::{
    operation::OperationManager,
    selector::NetworkProbes,
    service::{Controller, Daemon},
    updater::{Store, Updater},
};
use anyhow::{Context, Result, bail};
use std::{
    fs,
    os::unix::fs::{PermissionsExt, chown},
    path::{Path, PathBuf},
    sync::Arc,
};
use tokio::{
    net::UnixListener,
    signal::unix::{SignalKind, signal},
    sync::{Mutex, watch},
};
#[cfg(target_os = "linux")]
use zapret_core::app_update::LinuxPackage;

/// `web`: also serve the browser interface (`zapretd --web`, routers).
pub fn entry(web: bool) -> Result<()> {
    if euid()? != 0 {
        bail!("Служба Iolit работает только от root. Установите её через install.sh.");
    }
    let rt = tokio::runtime::Runtime::new()?;
    rt.block_on(async {
        let (tx, rx) = watch::channel(false);
        let mut term = signal(SignalKind::terminate())?;
        let mut int = signal(SignalKind::interrupt())?;
        tokio::spawn(async move {
            tokio::select! { _ = term.recv() => {}, _ = int.recv() => {} }
            let _ = tx.send(true);
        });
        run(rx, web).await
    })
}

fn euid() -> Result<u32> {
    Ok(unsafe { libc::geteuid() })
}

/// The strategies this platform's engine runs.
#[cfg(target_os = "macos")]
const RUNTIME: &str = "runtime/macos";
#[cfg(target_os = "linux")]
const RUNTIME: &str = "runtime/linux";

/// Group id of `name` from an `/etc/group`-format text.
fn parse_gid(group_file: &str, name: &str) -> Option<u32> {
    group_file.lines().find_map(|line| {
        let mut fields = line.split(':');
        (fields.next()? == name).then_some(())?;
        fields.nth(1)?.parse().ok()
    })
}

/// `/opt/iolit` for `/opt/iolit/bin/zapretd`.
fn install_dir() -> Result<PathBuf> {
    let exe = std::env::current_exe()?;
    exe.parent()
        .and_then(Path::parent)
        .map(Path::to_path_buf)
        .context("Нет папки программы")
}

/// The engine program (`nfqws2`, `nfqws`) of the installed program. A
/// downloaded strategy bundle brings strategies and Lua scripts only; the
/// engine always comes from the installation.
pub(crate) fn engine_binary(name: &str) -> Result<PathBuf> {
    Ok(install_dir()?.join(RUNTIME).join("bin").join(name))
}

/// Binds the control socket: folder `root:iolit 0750`, socket `0660`. Without
/// the group only root may connect.
fn bind_socket() -> Result<UnixListener> {
    let socket = Path::new(zapret_core::unix_socket());
    let folder = socket.parent().context("Нет папки сокета")?;
    fs::create_dir_all(folder)?;
    let gid = fs::read_to_string("/etc/group")
        .ok()
        .and_then(|text| parse_gid(&text, zapret_core::UNIX_GROUP));
    if gid.is_none() {
        eprintln!(
            "Группы {} нет: управлять службой сможет только root",
            zapret_core::UNIX_GROUP
        );
    }
    let mode = if gid.is_some() { 0o750 } else { 0o700 };
    chown(folder, Some(0), gid)?;
    fs::set_permissions(folder, fs::Permissions::from_mode(mode))?;
    // A socket left by a crashed run blocks bind; nobody else writes here.
    match fs::remove_file(socket) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
        _ => {}
    }
    let listener = UnixListener::bind(socket).context("Не удалось открыть сокет службы")?;
    chown(socket, Some(0), gid)?;
    // Connecting needs write access to the socket.
    let socket_mode = if gid.is_some() { 0o660 } else { 0o600 };
    fs::set_permissions(socket, fs::Permissions::from_mode(socket_mode))?;
    Ok(listener)
}

fn service_lock(data: &Path) -> Result<fs::File> {
    use std::os::fd::AsRawFd;
    let lock = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(data.join("service.lock"))?;
    // The file is retained so every process locks the same inode after a crash.
    if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        bail!("Служба Iolit уже запущена");
    }
    Ok(lock)
}

/// Installer recovery after the init system has stopped the service.
pub fn cleanup() -> Result<()> {
    if euid()? != 0 {
        bail!("Очистка службы требует root");
    }
    let data = Path::new(zapret_core::unix_data());
    if !data.exists() {
        return Ok(());
    }
    let _lock = service_lock(data)?;
    #[cfg(target_os = "linux")]
    tokio::runtime::Runtime::new()?.block_on(PlatformEngine::recover(data))?;
    #[cfg(target_os = "macos")]
    PlatformEngine::recover(data)?;
    Ok(())
}

async fn run(mut shutdown: watch::Receiver<bool>, web: bool) -> Result<()> {
    // The browser interface is for routers.
    #[cfg(not(target_os = "linux"))]
    let _ = web;
    // Executable paths come only from the installed program folder.
    let install = install_dir()?;
    let data = PathBuf::from(zapret_core::unix_data());
    fs::create_dir_all(&data)?;
    // Settings, user domains and the Telegram proxy secret: root only.
    fs::set_permissions(&data, fs::Permissions::from_mode(0o700))?;
    let _lock = service_lock(&data)?;
    let recover = async || {
        #[cfg(target_os = "linux")]
        return PlatformEngine::recover(&data).await;
        #[cfg(target_os = "macos")]
        return PlatformEngine::recover(&data);
    };
    // Downloaded strategy bundles, as on Windows; the built-in one is the
    // fallback. Routers keep the bundle of their archive.
    let key = crate::updater::public_key();
    let store = Store::new(
        PathBuf::from(zapret_core::UNIX_BUNDLES),
        install.join(RUNTIME),
        zapret_core::UNIX_PLATFORM,
    );
    let (root, bundle, warning) = if web {
        (install.join(RUNTIME), Default::default(), None)
    } else {
        store.startup(key.as_ref())
    };
    let mut controller = match Controller::new(root, data.clone(), recover().await?) {
        Ok(controller) => controller,
        Err(e) => {
            let engine = recover().await?;
            let mut controller = Controller::new(install.join(RUNTIME), data, engine)?;
            controller.warning = Some(format!(
                "Скачанный набор стратегий не загрузился, используется встроенный: {e:#}"
            ));
            controller
        }
    };
    controller.bundle = bundle;
    if controller.warning.is_none() {
        controller.warning = warning;
    }
    let operations = Arc::new(OperationManager::new(controller.data.clone()));
    let controller = Arc::new(Mutex::new(controller));
    let recovered = operations.recover(&controller).await;
    // A selection the recovery resumed must not be followed by another.
    let idle = matches!(recovered, Ok(false));
    match recovered {
        Ok(false) => {
            let controller = &mut *controller.lock().await;
            if fs::read_to_string(controller.data.join("enabled")).is_ok_and(|s| s.trim() == "1")
                && let Err(e) = controller.start().await
            {
                controller.warning = Some(e.to_string());
            }
        }
        Ok(true) => {}
        Err(_) => {} // Recovery failure is visible in snapshot; never enable a half-selected state.
    }
    if idle
        && let Err(e) = crate::service::select_after_engine_change(&operations, &controller).await
    {
        controller.lock().await.warning = Some(format!(
            "Подбор после обновления движка не запустился: {e:#}"
        ));
    }
    if !web && let Some(key) = key {
        match (
            crate::updater::HttpFetch::new(),
            crate::updater::load_sources(&install),
        ) {
            (Ok(fetch), Ok(sources)) => {
                let updater = Arc::new(Updater::new(
                    controller.clone(),
                    operations.clone(),
                    store,
                    fetch,
                    // Same checks before and after a bundle switch, so the
                    // results compare; the built-in list never changes mid-run.
                    Arc::new(NetworkProbes {
                        targets: zapret_core::targets::TargetList::built_in(),
                    }),
                    key,
                    sources,
                ));
                tokio::spawn(updater.run());
            }
            (fetch, sources) => {
                let error = fetch.err().or(sources.err()).map(|e| format!("{e:#}"));
                controller.lock().await.bundle.error = error;
            }
        }
    }
    tokio::spawn(crate::health::run(
        operations.clone(),
        controller.clone(),
        |c: &mut Controller<PlatformEngine>| NetworkProbes {
            targets: c.targets.clone(),
        },
        shutdown.clone(),
    ));
    // The program updates itself where it knows how it was installed
    // (owner's decision, 8.12.2026); routers keep updating by archive.
    if !web && let Some(channel) = channel(&install) {
        spawn_app_updater(&operations, channel).await;
    }
    let telegram = Arc::new(crate::telegram::Manager::new(
        controller.lock().await.data.clone(),
    ));
    telegram.restore().await;
    let daemon = Arc::new(Daemon {
        controller: controller.clone(),
        operations: operations.clone(),
        telegram,
    });
    #[cfg(target_os = "linux")]
    if web {
        // Without the browser interface the router is still managed over SSH.
        if let Err(e) = crate::web::serve(
            daemon.clone(),
            &install.join("web"),
            &controller.lock().await.data.clone(),
            shutdown.clone(),
        )
        .await
        {
            eprintln!("Веб-интерфейс не запущен: {e:#}");
        }
    }
    let listener = bind_socket()?;
    eprintln!("Служба Iolit {} запущена", zapret_core::VERSION);
    loop {
        let stream = tokio::select! {
            r = listener.accept() => r?.0,
            _ = shutdown.changed() => break,
        };
        tokio::spawn(super::serve::client(daemon.clone(), stream));
    }
    let _ = fs::remove_file(zapret_core::unix_socket());
    super::serve::shutdown(&daemon, &operations).await
}

/// How this installation was made: `install.sh` leaves `.init-system` in
/// `/opt/iolit`, the native packages carry `PACKAGE`. Anything else (Nix, a
/// distribution's package) is updated by its package manager.
#[cfg(target_os = "linux")]
fn channel(install: &Path) -> Option<Channel> {
    if install.join(".init-system").is_file() {
        return Some(Channel::Linux(LinuxPackage::Archive));
    }
    match fs::read_to_string(install.join("PACKAGE")).ok()?.trim() {
        "deb" => Some(Channel::Linux(LinuxPackage::Deb)),
        "rpm" => Some(Channel::Linux(LinuxPackage::Rpm)),
        _ => None,
    }
}

/// `install.sh` puts the launchd job's file in the program folder; a build
/// run from elsewhere is not updated.
#[cfg(target_os = "macos")]
fn channel(install: &Path) -> Option<Channel> {
    install.join("launchd").is_dir().then_some(Channel::Mac)
}

/// Where the update and its markers wait. On a Mac the window reads it too.
fn updates_dir() -> PathBuf {
    #[cfg(target_os = "linux")]
    return Path::new(zapret_core::LINUX_DATA).join(crate::app_update::DIR);
    #[cfg(target_os = "macos")]
    return PathBuf::from(zapret_core::MAC_UPDATES);
}

async fn spawn_app_updater(operations: &Arc<OperationManager>, channel: Channel) {
    let key = crate::updater::public_key();
    #[cfg(target_os = "macos")]
    {
        // Root writes, everyone reads: the window takes its new app from here.
        let _ = fs::create_dir_all(updates_dir());
        let _ = fs::set_permissions(updates_dir(), fs::Permissions::from_mode(0o755));
    }
    match (crate::updater::HttpFetch::new(), key) {
        (Ok(fetch), Some(key)) => {
            let updater = crate::app_update::AppUpdater::new(
                operations.clone(),
                channel,
                updates_dir(),
                fetch,
                key,
                crate::app_update::DEFAULT_SOURCES
                    .map(String::from)
                    .to_vec(),
                zapret_core::VERSION,
            );
            #[cfg(target_os = "linux")]
            let updater = updater.with_appimage(PathBuf::from(zapret_core::LINUX_APPIMAGE_DIR));
            tokio::spawn(Arc::new(updater).run());
        }
        (Err(e), _) => operations.app.lock().await.error = Some(format!("{e:#}")),
        (_, None) => {
            operations.app.lock().await.error = Some("Ключ подписи обновлений повреждён".into())
        }
    }
}

/// `zapretd --apply-update`: installs the update the service downloaded,
/// outside the service (see `app_update::launch`). On failure the reason is
/// left for the service, which shows it in the window.
pub fn apply_update() -> Result<()> {
    if euid()? != 0 {
        bail!("Обновление ставится только от root");
    }
    let dir = updates_dir();
    let applying = dir.join(crate::app_update::APPLYING);
    fs::write(&applying, std::process::id().to_string())?;
    let result = channel(&install_dir()?)
        .context("Эту установку обновляет пакетный менеджер")
        .and_then(|channel| apply(channel, &dir));
    if let Err(e) = &result {
        eprintln!("Обновление не установилось: {e:#}");
        let _ = fs::write(dir.join(crate::app_update::APPLY_ERROR), format!("{e:#}"));
    }
    // Last: the restarted service reads the error once this is gone.
    let _ = fs::remove_file(&applying);
    result
}

fn apply(channel: Channel, dir: &Path) -> Result<()> {
    use std::process::Command;
    let key = crate::updater::public_key().context("Ключ подписи обновлений повреждён")?;
    // The same check the service ran before starting this process.
    let (file, release) = crate::app_update::verified(channel, dir, &key, zapret_core::VERSION)?;
    eprintln!("Ставим Iolit {}", release.version);
    match channel {
        #[cfg(target_os = "macos")]
        Channel::Mac => {
            // The new app carries the service and its install.sh, which
            // replaces /Library/Iolit, restarts the service and puts the
            // previous version back on failure.
            let stage = dir.join("stage");
            let _ = fs::remove_dir_all(&stage);
            fs::create_dir_all(&stage)?;
            run_command(
                Command::new("/usr/bin/ditto")
                    .args(["-x", "-k"])
                    .arg(&file)
                    .arg(&stage),
            )?;
            let result = run_command(
                Command::new("/bin/sh")
                    .arg(stage.join("Iolit.app/Contents/Resources/service/install.sh")),
            );
            let _ = fs::remove_dir_all(&stage);
            result
        }
        #[cfg(target_os = "linux")]
        Channel::Linux(LinuxPackage::Deb) => run_command(Command::new("dpkg").arg("-i").arg(&file)),
        #[cfg(target_os = "linux")]
        Channel::Linux(LinuxPackage::Rpm) => run_command(Command::new("rpm").arg("-U").arg(&file)),
        _ => {
            let stage = dir.join("stage");
            let _ = fs::remove_dir_all(&stage);
            fs::create_dir_all(&stage)?;
            run_command(
                Command::new("tar")
                    .arg("-xzf")
                    .arg(&file)
                    .arg("-C")
                    .arg(&stage),
            )?;
            // install.sh of the new version: it replaces /opt/iolit, restarts
            // the service and puts the previous version back on failure.
            let result = run_command(Command::new("/bin/sh").arg(stage.join("iolit/install.sh")));
            let _ = fs::remove_dir_all(&stage);
            result
        }
    }
}

/// Runs a fixed command, passing its output on to the log. The error names
/// the last lines it wrote to stderr.
fn run_command(command: &mut std::process::Command) -> Result<()> {
    let name = command.get_program().to_string_lossy().into_owned();
    let output = command
        .stdin(std::process::Stdio::null())
        .output()
        .with_context(|| format!("Не удалось запустить {name}"))?;
    use std::io::Write;
    let _ = std::io::stdout().write_all(&output.stdout);
    let _ = std::io::stderr().write_all(&output.stderr);
    if output.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    let tail: Vec<&str> = stderr
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    let tail = tail[tail.len().saturating_sub(3)..].join(" ");
    bail!("{name} завершился с ошибкой ({}). {tail}", output.status)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "linux")]
    #[test]
    fn installation_kind_decides_the_update_file() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(channel(dir.path()), None);
        fs::write(dir.path().join("PACKAGE"), "rpm\n").unwrap();
        assert_eq!(channel(dir.path()), Some(Channel::Linux(LinuxPackage::Rpm)));
        fs::write(dir.path().join("PACKAGE"), "deb\n").unwrap();
        assert_eq!(channel(dir.path()), Some(Channel::Linux(LinuxPackage::Deb)));
        fs::write(dir.path().join("PACKAGE"), "nix\n").unwrap();
        assert_eq!(channel(dir.path()), None);
        fs::write(dir.path().join(".init-system"), "systemd\n").unwrap();
        assert_eq!(
            channel(dir.path()),
            Some(Channel::Linux(LinuxPackage::Archive))
        );
    }

    #[test]
    fn group_id_is_found_by_exact_name() {
        let groups = "root:x:0:\niolit-old:x:900:\niolit:x:975:alice,bob\n";
        assert_eq!(parse_gid(groups, "iolit"), Some(975));
        assert_eq!(parse_gid(groups, "nobody"), None);
        assert_eq!(parse_gid("iolit:x:abc:\n", "iolit"), None);
    }
}
