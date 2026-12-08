//! The window's side of Linux updates (owner's decision, 8.12.2026).
//!
//! The service downloads and installs updates. Two things only the window can
//! do: an AppImage window swaps its own file for the AppImage the service
//! downloaded (checked here again against the signed manifest; the window
//! never downloads anything), and a window whose program was replaced starts
//! the new one.
use std::{
    os::unix::{fs::MetadataExt, process::CommandExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::OnceLock,
    time::Duration,
};
use zapret_core::{
    DaemonCommand, LINUX_APPIMAGE_DIR, Snapshot, VERSION,
    app_update::verified_appimage,
    bundle::{compare_versions, public_key},
    ipc::request_command,
};

/// What this process was started from, noted at start: the AppImage file
/// (`$APPIMAGE`, set by the AppImage runtime) or the program file, and the
/// program file's inode, to tell later that an update replaced it.
struct Origin {
    appimage: Option<PathBuf>,
    exe: Option<(PathBuf, u64)>,
}

fn origin() -> &'static Origin {
    static ORIGIN: OnceLock<Origin> = OnceLock::new();
    ORIGIN.get_or_init(|| Origin {
        appimage: std::env::var_os("APPIMAGE")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute() && p.is_file()),
        exe: std::env::current_exe()
            .ok()
            .and_then(|p| Some((p.clone(), std::fs::metadata(&p).ok()?.ino()))),
    })
}

/// Notes where the window was started from; call before anything can
/// replace the program.
pub fn init() {
    origin();
}

pub fn is_appimage() -> bool {
    origin().appimage.is_some()
}

/// The verified AppImage the service keeps, if it is newer than this window.
pub fn waiting_appimage(snapshot: &Snapshot) -> Option<String> {
    is_appimage().then_some(())?;
    let version = snapshot.app.appimage.as_ref()?;
    compare_versions(version, VERSION)
        .is_gt()
        .then(|| version.clone())
}

/// Shows an AppImage update the window can install on its own like any other
/// update: the banner offers `available`.
pub fn offer(snapshot: &mut Snapshot) {
    if snapshot.app.available.is_none() {
        snapshot.app.available = waiting_appimage(snapshot);
    }
}

/// Asks the service to look for an update now. An AppImage window also asks
/// it to keep the newest AppImage. Older services do not know the command.
pub fn check_now() {
    tauri::async_runtime::spawn(async {
        let _ = request_command::<()>(DaemonCommand::CheckAppUpdate {
            appimage: is_appimage(),
        })
        .await;
    });
}

/// «Обновить»: swaps the AppImage when it has a newer one, then lets the
/// service install its own update, then starts the new window.
pub async fn update(app: tauri::AppHandle) -> Result<(), String> {
    let snapshot: Snapshot = request_command(DaemonCommand::Snapshot)
        .await
        .map_err(|e| e.to_string())?;
    let swapped = match waiting_appimage(&snapshot) {
        Some(_) => {
            swap_appimage()?;
            true
        }
        None => false,
    };
    if snapshot.app.available.is_some() {
        request_command::<()>(DaemonCommand::UpdateApp)
            .await
            .map_err(|e| e.to_string())?;
        // The service restarts in its new version, replacing this program
        // unless it runs from an AppImage.
        tauri::async_runtime::spawn(async move {
            if wait_for_new_service(&snapshot.version).await && (swapped || replaced()) {
                restart(&app);
            }
        });
    } else if swapped {
        restart(&app);
    }
    Ok(())
}

fn swap_appimage() -> Result<(), String> {
    let target = origin()
        .appimage
        .clone()
        .ok_or("Окно запущено не из AppImage")?;
    let key = public_key().ok_or("Ключ подписи обновлений повреждён")?;
    let (source, version) =
        verified_appimage(Path::new(LINUX_APPIMAGE_DIR), &key, std::env::consts::ARCH)
            .map_err(|e| format!("Скачанный AppImage не прошёл проверку: {e:#}"))?;
    if !compare_versions(&version, VERSION).is_gt() {
        return Err("Скачанный AppImage не новее этого окна".into());
    }
    let bytes = std::fs::read(&source).map_err(|e| e.to_string())?;
    let dir = target.parent().ok_or("Нет папки AppImage")?;
    let name = target.file_name().ok_or("Нет имени AppImage")?;
    let mut tmp_name = std::ffi::OsString::from(".");
    tmp_name.push(name);
    tmp_name.push(".update");
    let tmp = dir.join(tmp_name);
    let denied = |e: std::io::Error| {
        let _ = std::fs::remove_file(&tmp);
        format!(
            "Не удалось заменить {}: {e}. Скачайте новую версию AppImage с GitHub вручную.",
            target.display()
        )
    };
    std::fs::write(&tmp, &bytes).map_err(denied)?;
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755)).map_err(denied)?;
    // Same folder, so the swap is atomic: the old file stays mounted for this
    // process until it exits.
    std::fs::rename(&tmp, &target).map_err(denied)?;
    Ok(())
}

/// True once the service answers in a version other than `old`; gives up
/// after five minutes.
async fn wait_for_new_service(old: &str) -> bool {
    for _ in 0..300 {
        tokio::time::sleep(Duration::from_secs(1)).await;
        if let Ok(snapshot) = request_command::<Snapshot>(DaemonCommand::Snapshot).await
            && snapshot.version != old
        {
            return true;
        }
    }
    false
}

/// The program file is not the one this window was started from.
fn replaced() -> bool {
    origin()
        .exe
        .as_ref()
        .is_some_and(|(path, ino)| !std::fs::metadata(path).is_ok_and(|m| m.ino() == *ino))
}

/// Starts the new window once this one has exited (a second instance would
/// only hand over to this one), then exits.
fn restart(app: &tauri::AppHandle) {
    let origin = origin();
    let Some(program) = origin
        .appimage
        .clone()
        .or_else(|| origin.exe.as_ref().map(|(p, _)| p.clone()))
    else {
        return;
    };
    let mut command = Command::new("/bin/sh");
    command
        .args([
            "-c",
            "while kill -0 \"$1\" 2>/dev/null; do sleep 0.2; done; exec \"$2\"",
            "sh",
        ])
        .arg(std::process::id().to_string())
        .arg(&program)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0);
    clean_appimage_env(&mut command);
    if command.spawn().is_ok() {
        app.exit(0);
    }
}

/// The AppImage runtime points variables at its mount of the old file, which
/// goes away with this process; the new AppImage sets its own.
fn clean_appimage_env(command: &mut Command) {
    let Some(appdir) = std::env::var_os("APPDIR").map(PathBuf::from) else {
        return;
    };
    for name in ["APPDIR", "APPIMAGE", "ARGV0", "OWD"] {
        command.env_remove(name);
    }
    for (name, value) in std::env::vars_os() {
        let Some(text) = value.to_str() else { continue };
        if !text.contains(appdir.to_string_lossy().as_ref()) {
            continue;
        }
        let kept: Vec<&str> = text
            .split(':')
            .filter(|part| !Path::new(part).starts_with(&appdir))
            .collect();
        if kept.iter().all(|p| p.is_empty()) {
            command.env_remove(&name);
        } else {
            command.env(&name, kept.join(":"));
        }
    }
}
