//! Unprivileged desktop shell: one daemon request per action, plus native dialogs.
mod report;
mod router;
pub use iolit_router::answer_askpass as answer_router_askpass;
#[cfg(target_os = "linux")]
mod self_update;
#[cfg(target_os = "macos")]
#[path = "self_update_macos.rs"]
mod self_update;

use std::path::PathBuf;
use tauri::Manager;
use zapret_core::{ipc::request_command, *};

type ApiResult<T> = Result<T, String>;
fn msg(e: impl std::fmt::Display) -> String {
    e.to_string()
}

#[tauri::command]
async fn snapshot() -> ApiResult<Snapshot> {
    // Presentation of an unavailable service keeps the installation UI usable.
    #[allow(unused_mut)]
    let mut snapshot = request_command(DaemonCommand::Snapshot)
        .await
        .unwrap_or_else(|e| Snapshot {
            version: VERSION.into(),
            service: ServiceStatus::unavailable(e.to_string()),
            strategies: vec![],
            operation: Operation::default(),
            bundle: BundleStatus::default(),
            health: Default::default(),
            app: Default::default(),
            telegram: Default::default(),
            youtube_ws: None,
            auto_switch: None,
        });
    #[cfg(target_os = "linux")]
    self_update::offer(&mut snapshot);
    Ok(snapshot)
}
#[tauri::command]
async fn enable() -> ApiResult<()> {
    request_command(DaemonCommand::Enable).await.map_err(msg)
}
#[tauri::command]
async fn disable() -> ApiResult<()> {
    request_command(DaemonCommand::Disable).await.map_err(msg)
}
#[tauri::command(rename_all = "snake_case")]
async fn set_strategy(strategy_id: String) -> ApiResult<()> {
    request_command(DaemonCommand::SetStrategy { strategy_id })
        .await
        .map_err(msg)
}
#[tauri::command]
async fn set_youtube_ws(mode: String) -> ApiResult<()> {
    request_command(DaemonCommand::SetYoutubeWs { mode })
        .await
        .map_err(msg)
}
#[tauri::command]
async fn set_auto_switch(enabled: bool) -> ApiResult<()> {
    request_command(DaemonCommand::SetAutoSwitch { enabled })
        .await
        .map_err(msg)
}
#[tauri::command]
async fn diagnose() -> ApiResult<()> {
    request_command(DaemonCommand::Diagnose).await.map_err(msg)
}
#[tauri::command]
async fn select_strategy() -> ApiResult<()> {
    request_command(DaemonCommand::SelectStrategy)
        .await
        .map_err(msg)
}
#[tauri::command]
async fn repair_strategy() -> ApiResult<()> {
    request_command(DaemonCommand::RepairStrategy)
        .await
        .map_err(msg)
}
#[tauri::command]
async fn update_app(app: tauri::AppHandle) -> ApiResult<()> {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        self_update::update(app).await
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        let _ = app;
        request_command(DaemonCommand::UpdateApp).await.map_err(msg)
    }
}

/// Asks the service to look for an application update now; it does so at
/// most once a minute. Sent when the window opens and gets focus.
fn check_app_update() {
    #[cfg(target_os = "linux")]
    self_update::check_now();
    #[cfg(not(target_os = "linux"))]
    tauri::async_runtime::spawn(async {
        // Older services do not know the command.
        let _ = request_command::<()>(DaemonCommand::CheckAppUpdate { appimage: false }).await;
    });
}
#[tauri::command]
async fn cancel_operation() -> ApiResult<()> {
    request_command(DaemonCommand::CancelOperation)
        .await
        .map_err(msg)
}
#[tauri::command]
async fn add_domain(domain: String) -> ApiResult<()> {
    request_command(DaemonCommand::AddDomain { domain })
        .await
        .map_err(msg)
}
#[tauri::command]
async fn set_secure_dns(enabled: bool) -> ApiResult<()> {
    request_command(DaemonCommand::SetSecureDns { enabled })
        .await
        .map_err(msg)
}
#[tauri::command]
async fn set_telegram_proxy(enabled: bool) -> ApiResult<()> {
    request_command(DaemonCommand::SetTelegramProxy { enabled })
        .await
        .map_err(msg)
}
/// Hands the service's own `tg://proxy` link to the system, which opens
/// Telegram Desktop on its "add proxy" prompt. The link is asked from the
/// service here and checked, never taken from the window.
#[tauri::command]
async fn open_telegram() -> ApiResult<()> {
    let snapshot: Snapshot = request_command(DaemonCommand::Snapshot)
        .await
        .map_err(msg)?;
    let link = snapshot
        .telegram
        .own_link()
        .ok_or("Сначала включите прокси для Telegram")?;
    #[cfg(windows)]
    let mut command = {
        let mut command = tokio::process::Command::new("rundll32.exe");
        command.arg("url.dll,FileProtocolHandler");
        command
    };
    #[cfg(target_os = "macos")]
    let mut command = tokio::process::Command::new("/usr/bin/open");
    #[cfg(target_os = "linux")]
    let mut command = tokio::process::Command::new("xdg-open");
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    return Err("Открытие Telegram на этой платформе недоступно".into());
    let status = command.arg(link).status().await.map_err(msg)?;
    if !status.success() {
        return Err(
            "Telegram не открылся. Скопируйте ссылку и откройте её в Telegram вручную.".into(),
        );
    }
    Ok(())
}
#[tauri::command]
async fn remove_domain(domain: String) -> ApiResult<()> {
    request_command(DaemonCommand::RemoveDomain { domain })
        .await
        .map_err(msg)
}
#[tauri::command]
async fn domains() -> ApiResult<Vec<String>> {
    request_command(DaemonCommand::Domains).await.map_err(msg)
}
#[tauri::command]
async fn doctor() -> ApiResult<DoctorResult> {
    request_command(DaemonCommand::Doctor).await.map_err(msg)
}
#[tauri::command]
async fn logs() -> ApiResult<Vec<String>> {
    request_command(DaemonCommand::Logs).await.map_err(msg)
}
#[tauri::command]
async fn report() -> ApiResult<Report> {
    request_command(DaemonCommand::Report).await.map_err(msg)
}
#[tauri::command]
async fn export_report(path: PathBuf) -> ApiResult<()> {
    if path.extension().and_then(|e| e.to_str()) != Some("txt") {
        return Err("Отчёт нужно сохранить как .txt".into());
    }
    tokio::fs::write(path, report::build().await)
        .await
        .map_err(msg)
}

#[tauri::command]
async fn install_service(app: tauri::AppHandle) -> ApiResult<()> {
    #[cfg(target_os = "macos")]
    {
        // The service archive ships inside the app; its installer needs root,
        // which macOS grants through its own password prompt.
        let script = app
            .path()
            .resource_dir()
            .map_err(msg)?
            .join("service/install.sh");
        if !script.is_file() {
            return Err("Установщик службы не найден. Скачайте Iolit заново.".into());
        }
        let output = tokio::process::Command::new("/usr/bin/osascript")
            .args([
                "-e",
                "on run argv",
                "-e",
                "do shell script \"/bin/sh \" & quoted form of (item 1 of argv) with administrator privileges",
                "-e",
                "end run",
            ])
            .arg(&script)
            .output()
            .await
            .map_err(msg)?;
        if !output.status.success() {
            let error = String::from_utf8_lossy(&output.stderr);
            // -128: the password prompt was cancelled.
            if error.contains("(-128)") {
                return Err("Установка отменена".into());
            }
            return Err(format!("Служба не установилась: {}", error.trim()));
        }
        Ok(())
    }
    #[cfg(target_os = "linux")]
    {
        let _ = app;
        Err("Установите службу из распакованного архива командой sudo ./install.sh. После добавления в группу iolit перелогиньтесь.".into())
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        let _ = app;
        Err("Запустите установщик Iolit от имени администратора, чтобы установить службу.".into())
    }
}

pub fn run() {
    #[cfg(target_os = "linux")]
    self_update::init();
    tauri::Builder::default()
        .manage(router::RouterState::default())
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.show();
                let _ = w.set_focus();
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .on_window_event(|_, event| {
            if let tauri::WindowEvent::Focused(true) = event {
                check_app_update();
            }
        })
        .invoke_handler(tauri::generate_handler![
            snapshot,
            enable,
            disable,
            set_strategy,
            set_youtube_ws,
            set_auto_switch,
            diagnose,
            select_strategy,
            repair_strategy,
            update_app,
            cancel_operation,
            add_domain,
            remove_domain,
            set_secure_dns,
            set_telegram_proxy,
            open_telegram,
            domains,
            doctor,
            logs,
            report,
            install_service,
            export_report,
            router::router_discover,
            router::router_state,
            router::router_check,
            router::router_recheck,
            router::router_install,
            router::router_uninstall,
            router::router_setup,
            router::router_open,
            router::router_forget
        ])
        .setup(|app| {
            use tauri::{
                image::Image,
                menu::{Menu, MenuItem},
                tray::TrayIconBuilder,
            };
            let show = MenuItem::with_id(app, "show", "Открыть Iolit", true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", "Выйти из приложения", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&show, &quit])?;
            let icon = Image::from_bytes(include_bytes!("../icons/128x128.png"))?;
            TrayIconBuilder::with_id("iolit")
                .icon(icon)
                .menu(&menu)
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "show" => {
                        if let Some(w) = app.get_webview_window("main") {
                            let _ = w.show();
                            let _ = w.set_focus();
                        }
                    }
                    "quit" => app.exit(0),
                    _ => {}
                })
                .build(app)?;
            check_app_update();
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("Не удалось запустить Iolit");
}
