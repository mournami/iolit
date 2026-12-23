//! The wizard is separate from the local daemon and unavailable to HTTP clients.
use iolit_router::{Connection, Package, RouterInfo, SetupOutcome};
use serde::Serialize;
use std::sync::Mutex;
use tauri::{Manager, State};
use tokio::sync::Mutex as AsyncMutex;

include!(concat!(env!("OUT_DIR"), "/router_payloads.rs"));

#[derive(Clone, Serialize)]
pub struct View {
    phase: String,
    error: String,
    info: Option<RouterInfo>,
    setup: Option<SetupOutcome>,
}
impl Default for View {
    fn default() -> Self {
        Self {
            phase: "connect".into(),
            error: String::new(),
            info: None,
            setup: None,
        }
    }
}
struct Session {
    connection: Connection,
    installed: bool,
    package: Option<Package>,
}
#[derive(Default)]
pub struct RouterState {
    session: AsyncMutex<Option<Session>>,
    view: Mutex<View>,
}
impl RouterState {
    fn set(&self, phase: &str, error: String, info: Option<RouterInfo>) {
        *self.view.lock().unwrap_or_else(|e| e.into_inner()) = View {
            phase: phase.into(),
            error,
            info,
            ..View::default()
        };
    }
    fn view(&self) -> View {
        self.view.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
    fn phase(&self, phase: &str) {
        let mut view = self.view.lock().unwrap_or_else(|e| e.into_inner());
        view.phase = phase.into();
        view.error.clear();
    }
    fn error(&self, error: String, phase: &str) {
        let mut view = self.view.lock().unwrap_or_else(|e| e.into_inner());
        view.phase = phase.into();
        view.error = error;
    }
}
#[tauri::command]
pub async fn router_discover() -> Vec<String> {
    iolit_router::discover().await
}
#[tauri::command]
pub fn router_state(state: State<'_, RouterState>) -> View {
    state.view()
}
#[tauri::command]
pub async fn router_check(
    app: tauri::AppHandle,
    state: State<'_, RouterState>,
    host: String,
    port: u16,
    password: String,
    entware: bool,
) -> Result<View, String> {
    let mut session = state
        .session
        .try_lock()
        .map_err(|_| "Дождитесь завершения текущего действия")?;
    *session = None;
    state.set("checking", String::new(), None);
    let result = async {
        let connection = Connection::new(
            &host,
            port,
            password,
            app.path()
                .app_data_dir()
                .map_err(|e| e.to_string())?
                .join("router/known_hosts"),
            std::env::current_exe().map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?
        .with_entware(entware);
        let (info, package) = connection
            .prepare(PAYLOADS, SIGNED)
            .await
            .map_err(|e| format!("{e:#}"))?;
        // A verified installed service can be opened even when the desktop
        // has no package for this CPU. Installation still requires all checks.
        *session = Some(Session {
            connection,
            package,
            installed: false,
        });
        state.set("ready", String::new(), Some(info));
        Ok::<(), String>(())
    }
    .await;
    if let Err(error) = result {
        state.set("connect", error, None);
    }
    Ok(state.view())
}
// A repeat check reuses the authenticated session for this address only.
#[tauri::command]
pub async fn router_recheck(state: State<'_, RouterState>) -> Result<View, String> {
    let mut guard = state
        .session
        .try_lock()
        .map_err(|_| "Дождитесь завершения текущего действия")?;
    let session = guard
        .as_mut()
        .filter(|_| state.view().phase == "ready")
        .ok_or("Сначала подключитесь к роутеру")?;
    state.phase("checking");
    match session.connection.prepare(PAYLOADS, SIGNED).await {
        Ok((info, package)) => {
            session.package = package;
            state.set("ready", String::new(), Some(info));
        }
        Err(error) => {
            *guard = None;
            state.set("connect", format!("{error:#}"), None);
        }
    }
    Ok(state.view())
}

async fn configure(state: &RouterState, connection: &Connection) {
    state.phase("configuring");
    match connection.setup().await {
        Ok(outcome) => {
            let mut view = state.view.lock().unwrap_or_else(|e| e.into_inner());
            view.phase = "done".into();
            view.error.clear();
            view.setup = Some(outcome);
        }
        Err(error) => state.error(format!("{error:#}"), "installed"),
    }
}

#[tauri::command]
pub async fn router_install(
    state: State<'_, RouterState>,
    auto_setup: bool,
) -> Result<View, String> {
    let mut session = state
        .session
        .try_lock()
        .map_err(|_| "Дождитесь завершения текущего действия")?;
    let session = session
        .as_mut()
        .ok_or("Сначала проверьте подключение к роутеру")?;
    if session.installed {
        return Err("Iolit уже установлен. Откройте управление роутером".into());
    }
    let previous = state
        .view()
        .info
        .filter(|info| info.ready)
        .ok_or("Сначала пройдите проверку совместимости")?;
    state.phase("installing");
    let result = async {
        let package = session.package.as_ref().ok_or("Нет сборки для роутера")?;
        // Recheck immediately before the first write: flash, RAM, conflicts may change.
        let info = session
            .connection
            .check(std::slice::from_ref(package))
            .await
            .map_err(|e| format!("{e:#}"))?;
        if !info.ready
            || info.installed != previous.installed
            || info.arch != previous.arch
            || info.saved != previous.saved
            || info.needs_internet != previous.needs_internet
            || info.model != previous.model
        {
            state.set(
                "ready",
                "Условия изменились. Проверьте результаты перед установкой".into(),
                Some(info),
            );
            return Ok(());
        }
        session
            .connection
            .install(package)
            .await
            .map_err(|e| format!("{e:#}"))?;
        let configure_now = info.first_setup(auto_setup);
        session.installed = true;
        let mut info = info;
        info.saved |= info.installed.is_some();
        info.installed = Some(package.version.clone());
        session.package = None;
        if configure_now {
            state.set("configuring", String::new(), Some(info));
            configure(&state, &session.connection).await;
        } else {
            state.set("installed", String::new(), Some(info));
        }
        Ok::<(), String>(())
    }
    .await;
    if let Err(error) = result {
        state.error(error, "ready");
    }
    Ok(state.view())
}
#[tauri::command]
pub async fn router_uninstall(
    state: State<'_, RouterState>,
    address: String,
    version: String,
) -> Result<View, String> {
    let mut session = state
        .session
        .try_lock()
        .map_err(|_| "Дождитесь завершения текущего действия")?;
    let current = session.as_ref().ok_or("Сначала подключитесь к роутеру")?;
    let view = state.view();
    if !matches!(view.phase.as_str(), "ready" | "installed" | "done")
        || !view
            .info
            .is_some_and(|i| i.address == address && i.installed.as_ref() == Some(&version))
    {
        return Err("Подключение изменилось. Проверьте адрес роутера".into());
    }
    state.phase("removing");
    match current.connection.uninstall(&version).await {
        Ok(()) => {
            *session = None;
            state.set("removed", String::new(), None);
        }
        Err(error) => state.error(format!("{error:#}"), &view.phase),
    }
    Ok(state.view())
}

#[tauri::command]
pub async fn router_setup(state: State<'_, RouterState>) -> Result<View, String> {
    let session = state
        .session
        .try_lock()
        .map_err(|_| "Дождитесь завершения текущего действия")?;
    let session = session
        .as_ref()
        .filter(|s| s.installed)
        .ok_or("Сначала установите Iolit")?;
    configure(&state, &session.connection).await;
    Ok(state.view())
}
#[tauri::command]
pub async fn router_open(state: State<'_, RouterState>) -> Result<(), String> {
    let session = state
        .session
        .try_lock()
        .map_err(|_| "Дождитесь завершения текущего действия")?;
    // A verified existing installation can be opened without running the installer.
    let view = state.view();
    let existing = view.phase == "ready"
        && view
            .info
            .as_ref()
            .is_some_and(|info| info.installed.is_some());
    let session = session
        .as_ref()
        .filter(|s| s.installed || existing)
        .ok_or("Сначала установите Iolit")?;
    let url = session
        .connection
        .web_url()
        .await
        .map_err(|e| e.to_string())?;
    #[cfg(target_os = "linux")]
    let mut cmd = tokio::process::Command::new("xdg-open");
    #[cfg(target_os = "macos")]
    let mut cmd = tokio::process::Command::new("/usr/bin/open");
    #[cfg(windows)]
    let mut cmd = {
        let mut cmd = tokio::process::Command::new("rundll32.exe");
        cmd.arg("url.dll,FileProtocolHandler");
        cmd
    };
    cmd.arg(url)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|_| "Не удалось открыть браузер")?;
    Ok(())
}
#[tauri::command]
pub async fn router_forget(state: State<'_, RouterState>) -> Result<(), String> {
    let mut session = state
        .session
        .try_lock()
        .map_err(|_| "Дождитесь завершения текущего действия")?;
    *session = None;
    state.set("connect", String::new(), None);
    Ok(())
}
