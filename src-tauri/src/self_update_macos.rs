//! The window's side of macOS updates, as for the Linux AppImage.
//!
//! The service downloads the signed zip of Iolit.app and installs the service
//! part from it. The app itself belongs to the user, so the window replaces
//! its own Iolit.app with the app from that zip (checked here again against
//! the signed manifest; the window never downloads anything) and starts the
//! new one.
use std::{
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::Duration,
};
use zapret_core::{
    DaemonCommand, MAC_UPDATES, Snapshot, VERSION,
    app_update::{mac_arch, verified_mac_app},
    bundle::{compare_versions, public_key},
    ipc::request_command,
};

/// The `.app` folder this window runs from.
fn own_app() -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    // Iolit.app/Contents/MacOS/<program>
    exe.ancestors()
        .nth(3)
        .filter(|p| p.extension().is_some_and(|e| e == "app"))
        .map(Path::to_path_buf)
        .ok_or_else(|| "Окно запущено не из Iolit.app".into())
}

/// «Обновить»: replaces this app with the new one first, so a failure
/// changes nothing; then the service installs its part and the new window
/// starts.
pub async fn update(app: tauri::AppHandle) -> Result<(), String> {
    let snapshot: Snapshot = request_command(DaemonCommand::Snapshot)
        .await
        .map_err(|e| e.to_string())?;
    if snapshot.app.available.is_none() {
        return Err("Обновления нет".into());
    }
    let target = own_app()?;
    swap_app(&target)?;
    request_command::<()>(DaemonCommand::UpdateApp)
        .await
        .map_err(|e| e.to_string())?;
    tauri::async_runtime::spawn(async move {
        if wait_for_new_service(&snapshot.version).await {
            restart(&app, &target);
        }
    });
    Ok(())
}

fn swap_app(target: &Path) -> Result<(), String> {
    let key = public_key().ok_or("Ключ подписи обновлений повреждён")?;
    let (zip, version) = verified_mac_app(Path::new(MAC_UPDATES), &key, mac_arch())
        .map_err(|e| format!("Скачанное обновление не прошло проверку: {e:#}"))?;
    if !compare_versions(&version, VERSION).is_gt() {
        return Err("Скачанное обновление не новее этого окна".into());
    }
    let dir = target.parent().ok_or("Нет папки приложения")?;
    // Same folder, so both renames stay on one volume.
    let stage = dir.join(".iolit-update");
    let old = dir.join(".Iolit.app.old");
    let _ = std::fs::remove_dir_all(&stage);
    let _ = std::fs::remove_dir_all(&old);
    let denied = |e: String| {
        let _ = std::fs::remove_dir_all(&stage);
        format!(
            "Не удалось заменить {}: {e}. Скачайте новую версию с GitHub и перетащите её в «Программы».",
            target.display()
        )
    };
    let status = Command::new("/usr/bin/ditto")
        .args(["-x", "-k"])
        .arg(&zip)
        .arg(&stage)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .status()
        .map_err(|e| denied(e.to_string()))?;
    if !status.success() {
        return Err(denied(format!("ditto завершился с ошибкой ({status})")));
    }
    let new = stage.join("Iolit.app");
    if !new.join("Contents/Info.plist").is_file() {
        return Err(denied("в архиве нет Iolit.app".into()));
    }
    // This process keeps running from the moved files until it exits.
    std::fs::rename(target, &old).map_err(|e| denied(e.to_string()))?;
    if let Err(e) = std::fs::rename(&new, target) {
        let _ = std::fs::rename(&old, target);
        return Err(denied(e.to_string()));
    }
    let _ = std::fs::remove_dir_all(&stage);
    let _ = std::fs::remove_dir_all(&old);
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

/// Opens the new app once this window has exited (a second instance would
/// only hand over to this one), then exits.
fn restart(app: &tauri::AppHandle, target: &Path) {
    let mut command = Command::new("/bin/sh");
    command
        .args([
            "-c",
            "while kill -0 \"$1\" 2>/dev/null; do sleep 0.2; done; exec /usr/bin/open \"$2\"",
            "sh",
        ])
        .arg(std::process::id().to_string())
        .arg(target)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0);
    if command.spawn().is_ok() {
        app.exit(0);
    }
}
