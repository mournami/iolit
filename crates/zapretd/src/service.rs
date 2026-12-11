//! Transport-independent daemon state and fixed command dispatch.
use crate::{
    engine::Engine,
    logging::log_tail,
    operation::{Mode, OperationManager},
    selector::{Backend, NetworkProbes},
};
use anyhow::{Context, Result, bail};
use std::{path::PathBuf, sync::Arc};
use tokio::sync::Mutex;
use zapret_core::{VERSION, api::*, strategy, targets::TargetList, youtube_ws};

/// The writable user list; strategies get it in place of `list-general-user.txt`.
const USER_DOMAINS: &str = "user-domains.txt";
/// Strategy assembled by selection from several bundle strategies.
const COMPOSITE: &str = "composite.json";
/// The user's YouTube video mode, if it is not the bundle's default.
const YOUTUBE_WS: &str = "youtube-ws";
/// Written once the first enable has started a selection, so it never repeats.
const FIRST_SELECTION: &str = "first-selection";
/// The engine (winws or winws2) the saved strategy was chosen for. Flowseal
/// 2.0 kept the 1.x strategy names for different strategies, so a choice made
/// for the other engine (or before this file existed) is selected again.
const STRATEGY_ENGINE: &str = "strategy-engine";
/// "1" when automatic switching is on (experimental, off by default).
const AUTO_SWITCH: &str = "auto-switch";

pub struct Controller<E: Engine> {
    pub(crate) root: PathBuf,
    pub(crate) data: PathBuf,
    catalog: Vec<Strategy>,
    active: String,
    engine: E,
    /// Checks of the active bundle, see `zapret_core::targets`.
    pub(crate) targets: TargetList,
    /// Why the bundle's checks were not loaded, shown until the bundle changes.
    targets_warning: Option<String>,
    /// YouTube video modes of the active bundle, see `zapret_core::youtube_ws`.
    youtube: Option<youtube_ws::Modes>,
    youtube_warning: Option<String>,
    /// The mode the user picked; kept even while a bundle lacks it.
    youtube_choice: Option<String>,
    pub(crate) warning: Option<String>,
    pub bundle: BundleStatus,
}
impl<E: Engine> Controller<E> {
    pub fn new(root: PathBuf, data: PathBuf, engine: E) -> Result<Self> {
        std::fs::create_dir_all(&data)?;
        let catalog = with_composite(strategy::load_catalog(&root)?, &data);
        let saved = std::fs::read_to_string(data.join("strategy")).unwrap_or_default();
        let active = catalog
            .iter()
            .find(|s| s.id == saved.trim())
            .or_else(|| catalog.first())
            .context("Нет стратегий")?
            .id
            .clone();
        let (targets, targets_warning) = load_targets(&root);
        let (youtube, youtube_warning) = load_youtube(&root);
        let youtube_choice = std::fs::read_to_string(data.join(YOUTUBE_WS))
            .ok()
            .map(|id| id.trim().to_owned());
        Ok(Self {
            root,
            data,
            catalog,
            active,
            engine,
            targets,
            targets_warning,
            youtube,
            youtube_warning,
            youtube_choice,
            warning: None,
            bundle: BundleStatus::default(),
        })
    }
    pub fn root(&self) -> &std::path::Path {
        &self.root
    }
    /// Use the strategy bundle at `root`. The catalog is loaded before anything is
    /// stopped; if the engine was running and fails to start from the new bundle,
    /// the previous bundle, strategy and engine state are restored.
    pub(crate) async fn switch_root(&mut self, root: PathBuf) -> Result<()> {
        let catalog = with_composite(strategy::load_catalog(&root)?, &self.data);
        let active = catalog
            .iter()
            .find(|s| s.id == self.active)
            .or_else(|| catalog.first())
            .context("Нет стратегий")?
            .id
            .clone();
        let running = self.engine.is_ready()?.running;
        self.stop()?;
        let old_root = std::mem::replace(&mut self.root, root);
        let old_catalog = std::mem::replace(&mut self.catalog, catalog);
        let old_active = std::mem::replace(&mut self.active, active);
        let (targets, targets_warning) = load_targets(&self.root);
        let old_targets = std::mem::replace(&mut self.targets, targets);
        let old_targets_warning = std::mem::replace(&mut self.targets_warning, targets_warning);
        let (youtube, youtube_warning) = load_youtube(&self.root);
        let old_youtube = std::mem::replace(&mut self.youtube, youtube);
        let old_youtube_warning = std::mem::replace(&mut self.youtube_warning, youtube_warning);
        if running && let Err(e) = self.start().await {
            let _ = self.stop();
            self.root = old_root;
            self.catalog = old_catalog;
            self.active = old_active;
            self.targets = old_targets;
            self.targets_warning = old_targets_warning;
            self.youtube = old_youtube;
            self.youtube_warning = old_youtube_warning;
            let _ = self.start().await;
            return Err(e.context("Новый набор стратегий не запустился"));
        }
        if self.active != old_active {
            crate::write_atomic(self.data.join("strategy"), &self.active)?;
        }
        Ok(())
    }
    pub(crate) fn status(&mut self) -> Result<ServiceStatus> {
        let state = self.engine.is_ready()?;
        let mut warnings = state.warnings;
        warnings.extend(self.warning.clone());
        warnings.extend(self.targets_warning.clone());
        warnings.extend(self.youtube_warning.clone());
        if state.running
            && let Some(vpn) = crate::vpn::active()
        {
            warnings.push(zapret_core::doctor::vpn_note(&vpn.tunnel));
        }
        Ok(ServiceStatus {
            installed: true,
            running: state.running,
            platform: E::PLATFORM.into(),
            engine: E::NAME.into(),
            strategy: self.active.clone(),
            uptime_secs: state.uptime_secs,
            capabilities: E::CAPABILITIES,
            warnings,
            packets: 0,
            modified_packets: 0,
            errors: 0,
            secure_dns: crate::secure_dns::state(&self.data),
        })
    }
    pub(crate) fn stop(&mut self) -> Result<()> {
        self.engine.stop()
    }
    /// The active strategy as the engine gets it: in the user's video mode,
    /// with the others' techniques as fallbacks when automatic switching is on.
    fn engine_strategy(&self) -> Result<Strategy> {
        let strategy = self
            .catalog
            .iter()
            .find(|s| s.id == self.active)
            .context("Стратегия не найдена")?;
        let video = |s: &Strategy| match (&self.youtube, self.youtube_status()) {
            (Some(modes), Some(status)) => modes.apply(s, &status.mode),
            _ => Ok(s.clone()),
        };
        let mut strategy = video(strategy)?;
        if self.auto_switch() == Some(true) {
            // The others in the user's video mode too, so it never rotates away.
            let catalog: Vec<Strategy> = self
                .catalog
                .iter()
                .filter(|s| s.supported)
                .map(video)
                .collect::<Result<_>>()?;
            if let Some(rotated) = zapret_core::rotation::from_catalog(
                &strategy,
                &catalog,
                zapret_core::rotation::Platform::current(),
            ) {
                strategy = rotated;
            }
        }
        Ok(strategy)
    }
    pub(crate) async fn start(&mut self) -> Result<()> {
        let strategy = self.engine_strategy()?;
        self.engine.start(&strategy, &self.root, &self.data).await?;
        self.warning = None;
        Ok(())
    }
    fn disable(&mut self) -> Result<()> {
        let persisted = crate::write_atomic(self.data.join("enabled"), b"0");
        self.stop()?;
        persisted.context("Движок остановлен, но сохранить настройку не удалось")
    }
    async fn enable(&mut self) -> Result<()> {
        self.start().await?;
        crate::write_atomic(self.data.join("enabled"), b"1")?;
        Ok(())
    }
    async fn set_strategy(&mut self, id: &str) -> Result<()> {
        if !strategy::valid_id(id) || !self.catalog.iter().any(|s| s.id == id) {
            bail!("Неизвестная стратегия");
        }
        let old = self.active.clone();
        let running = self.status()?.running;
        self.stop()?;
        self.active = id.into();
        if running && let Err(e) = self.start().await {
            self.active = old;
            let _ = self.start().await;
            return Err(e);
        }
        self.save_strategy()
    }
    /// Store the active strategy and the engine it was chosen for.
    fn save_strategy(&self) -> Result<()> {
        crate::write_atomic(self.data.join("strategy"), &self.active)?;
        self.save_engine()
    }
    fn save_engine(&self) -> Result<()> {
        if let Some(engine) = catalog_engine(&self.catalog) {
            crate::write_atomic(self.data.join(STRATEGY_ENGINE), engine)?;
        }
        Ok(())
    }
    /// A strategy was chosen, but for the other engine or by a version that
    /// did not record the engine: its name may now mean another strategy.
    fn chosen_for_other_engine(&self) -> Result<bool> {
        let chosen = [FIRST_SELECTION, "strategy", COMPOSITE]
            .iter()
            .map(|name| self.data.join(name).try_exists())
            .collect::<std::io::Result<Vec<_>>>()?
            .into_iter()
            .any(|exists| exists);
        // A damaged record counts as missing: one selection again, not an
        // error on every enable.
        let saved = match std::fs::read_to_string(self.data.join(STRATEGY_ENGINE)) {
            Ok(engine) => Some(engine.trim().to_owned()),
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::NotFound | std::io::ErrorKind::InvalidData
                ) =>
            {
                None
            }
            Err(e) => return Err(e.into()),
        };
        Ok(chosen && saved.as_deref() != catalog_engine(&self.catalog))
    }
    /// The YouTube video mode in use: the user's, or the bundle's default.
    fn youtube_status(&self) -> Option<YoutubeWsStatus> {
        let modes = self.youtube.as_ref()?;
        let mode = self
            .youtube_choice
            .as_deref()
            .filter(|id| modes.get(id).is_some())
            .unwrap_or(&modes.default);
        Some(YoutubeWsStatus {
            mode: mode.to_owned(),
            default: modes.default.clone(),
            modes: modes.modes.iter().map(|m| m.id.clone()).collect(),
        })
    }
    /// Whether automatic switching is on; `None` where the runtime lacks it.
    pub(crate) fn auto_switch(&self) -> Option<bool> {
        let available =
            self.root
                .join("lua")
                .join(zapret_core::rotation::LUA)
                .is_file()
                && self.catalog.first().is_some_and(|s| {
                    strategy::windows_engine(s) == strategy::WindowsEngine::Winws2
                });
        available.then(|| {
            std::fs::read_to_string(self.data.join(AUTO_SWITCH)).is_ok_and(|v| v.trim() == "1")
        })
    }
    async fn set_auto_switch(&mut self, enabled: bool) -> Result<()> {
        let Some(old) = self.auto_switch() else {
            bail!("В этом наборе стратегий нет автоматического переключения");
        };
        if old == enabled {
            return Ok(());
        }
        let file = self.data.join(AUTO_SWITCH);
        let write = |on: bool| crate::write_atomic(&file, if on { "1" } else { "0" });
        write(enabled)?;
        let running = self.status()?.running;
        self.stop()?;
        if running && let Err(e) = self.start().await {
            write(old)?;
            let _ = self.start().await;
            return Err(e);
        }
        Ok(())
    }
    async fn set_youtube_ws(&mut self, id: &str) -> Result<()> {
        let modes = self
            .youtube
            .as_ref()
            .context("В этом наборе стратегий нет режимов видео YouTube")?;
        if modes.get(id).is_none() {
            bail!("Неизвестный режим видео YouTube");
        }
        // The default is not stored, so a bundle may later change it.
        let choice = (id != modes.default).then(|| id.to_owned());
        let old = std::mem::replace(&mut self.youtube_choice, choice);
        let running = self.status()?.running;
        self.stop()?;
        if running && let Err(e) = self.start().await {
            self.youtube_choice = old;
            let _ = self.start().await;
            return Err(e);
        }
        self.store_youtube_choice()
    }
    fn store_youtube_choice(&self) -> Result<()> {
        let file = self.data.join(YOUTUBE_WS);
        match &self.youtube_choice {
            Some(id) => crate::write_atomic(file, id)?,
            None => match std::fs::remove_file(file) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
                _ => {}
            },
        }
        Ok(())
    }
    /// True once, on the first enable of an installation that has never had a
    /// strategy chosen or selected, and once after the engine changed under a
    /// chosen strategy (see `STRATEGY_ENGINE`): the caller then starts a
    /// selection. A bundle with a single strategy has nothing to choose from.
    pub(crate) fn take_first_selection(&self) -> Result<bool> {
        let chosen = [FIRST_SELECTION, "strategy", COMPOSITE]
            .iter()
            .map(|name| self.data.join(name).try_exists())
            .collect::<std::io::Result<Vec<_>>>()?
            .into_iter()
            .any(|exists| exists);
        let stale = self.chosen_for_other_engine()?;
        let choices = self
            .catalog
            .iter()
            .filter(|s| s.supported && s.id != zapret_core::composite::ID)
            .count();
        if (chosen && !stale) || choices < 2 {
            return Ok(false);
        }
        crate::write_atomic(self.data.join(FIRST_SELECTION), b"1")?;
        // Recorded now, so a cancelled or failed selection is not repeated.
        self.save_engine()?;
        Ok(true)
    }
    /// Stored user domains, one per line, in the form winws matches.
    fn stored_domains(&self) -> Result<Vec<String>> {
        // Damaged lines (not text after a power cut or a full disk) are
        // dropped, so the user can still see and edit the rest.
        match std::fs::read(self.data.join(USER_DOMAINS)) {
            Ok(bytes) => Ok(String::from_utf8_lossy(&bytes)
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty() && !l.contains(char::REPLACEMENT_CHARACTER))
                .map(str::to_owned)
                .collect()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(vec![]),
            Err(e) => Err(e.into()),
        }
    }
    fn domains(&self) -> Result<Vec<String>> {
        Ok(self
            .stored_domains()?
            .iter()
            .map(|d| strategy::display_domain(d))
            .collect())
    }
    /// winws re-reads a hostlist when its size or time changes, so the running
    /// engine is not restarted: a restart dropped bypass for a second or two.
    /// The file is replaced in one rename so winws never reads half of it.
    fn write_domains(&mut self, domains: &[String]) -> Result<()> {
        let file = self.data.join(USER_DOMAINS);
        let fresh = self.data.join(format!("{USER_DOMAINS}.new"));
        let mut text = domains.join("\n");
        if !text.is_empty() {
            text.push('\n');
        }
        std::fs::write(&fresh, text)?;
        std::fs::rename(&fresh, &file)?;
        self.engine.domains_changed(&self.data)
    }
    fn add_domain(&mut self, domain: &str) -> Result<()> {
        let domain = strategy::normalize_domain(domain)?;
        let mut domains = self.stored_domains()?;
        if !domains.contains(&domain) {
            domains.push(domain);
            self.write_domains(&domains)?;
        }
        Ok(())
    }
    fn remove_domain(&mut self, domain: &str) -> Result<()> {
        let domain = strategy::normalize_domain(domain)?;
        let mut domains = self.stored_domains()?;
        let count = domains.len();
        domains.retain(|d| *d != domain);
        if domains.len() == count {
            bail!(
                "Домена {} нет в вашем списке",
                strategy::display_domain(&domain)
            );
        }
        self.write_domains(&domains)
    }
    /// Replace (or with `None` remove) the composite strategy in the catalog
    /// and on disk. The active strategy is not changed here.
    fn set_composite(&mut self, composite: Option<Strategy>) -> Result<()> {
        let file = self.data.join(COMPOSITE);
        self.catalog.retain(|s| s.id != zapret_core::composite::ID);
        match composite {
            Some(composite) => {
                strategy::validate(&composite)?;
                let fresh = self.data.join(format!("{COMPOSITE}.new"));
                std::fs::write(&fresh, serde_json::to_vec_pretty(&composite)?)?;
                std::fs::rename(&fresh, &file)?;
                self.catalog.push(composite);
            }
            None => match std::fs::remove_file(&file) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
                _ => {}
            },
        }
        Ok(())
    }
    /// The controller's part of Doctor's facts; `crate::doctor` adds the rest.
    fn doctor_facts(&mut self) -> Result<zapret_core::doctor::Facts> {
        let s = self.status()?;
        Ok(zapret_core::doctor::Facts {
            enabled: std::fs::read(self.data.join("enabled")).is_ok_and(|v| v == b"1"),
            engine_running: s.running,
            engine_warnings: s.warnings,
            ..Default::default()
        })
    }
}
impl<E: Engine> Drop for Controller<E> {
    fn drop(&mut self) {
        let _ = self.engine.cleanup();
    }
}
impl<E: Engine> Backend for Controller<E> {
    fn status(&mut self) -> Result<ServiceStatus> {
        Controller::status(self)
    }
    fn strategies(&self) -> Result<Vec<Strategy>> {
        Ok(self.catalog.clone())
    }
    fn disable(&mut self) -> Result<()> {
        Controller::disable(self)
    }
    async fn enable(&mut self) -> Result<()> {
        Controller::enable(self).await
    }
    async fn set_strategy(&mut self, id: &str) -> Result<()> {
        Controller::set_strategy(self, id).await
    }
    fn set_composite(&mut self, composite: Option<Strategy>) -> Result<()> {
        Controller::set_composite(self, composite)
    }
    /// The one in use, the bundle's default, the others; "disabled" last,
    /// since it hands video to the strategy's own profile.
    fn video_modes(&mut self) -> Vec<String> {
        let Some(status) = self.youtube_status() else {
            return Vec::new();
        };
        let mut modes = vec![status.mode, status.default];
        modes.extend(status.modes);
        let in_use = modes[0].clone();
        modes[1..].sort_by_key(|m| m == youtube_ws::DISABLED);
        let mut seen = std::collections::HashSet::from([in_use]);
        let rest: Vec<String> = modes
            .drain(1..)
            .filter(|m| seen.insert(m.clone()))
            .collect();
        modes.extend(rest);
        modes
    }
    fn use_video_mode(&mut self, id: &str) -> Result<()> {
        let modes = self.youtube.as_ref().context("Нет режимов видео YouTube")?;
        if modes.get(id).is_none() {
            bail!("Неизвестный режим видео YouTube");
        }
        self.youtube_choice = (id != modes.default).then(|| id.to_owned());
        Ok(())
    }
    fn keep_video_mode(&mut self) -> Result<()> {
        self.store_youtube_choice()
    }
    async fn refresh_tunnels(&mut self) -> Result<bool> {
        if !self.engine.tunnels_changed() {
            return Ok(false);
        }
        self.stop()?;
        if let Err(e) = self.start().await {
            self.warning = Some(format!(
                "Движок не перезапустился после включения или выключения VPN: {e:#}"
            ));
            return Err(e);
        }
        Ok(true)
    }
}

/// The bundle's checks; a broken file falls back to the built-in list with a
/// warning instead of leaving the service without checks.
fn load_targets(root: &std::path::Path) -> (TargetList, Option<String>) {
    match TargetList::load(root) {
        Ok(targets) => (targets, None),
        Err(e) => (
            TargetList::built_in(),
            Some(format!(
                "Список проверок из набора не загружен ({e:#}); используется встроенный"
            )),
        ),
    }
}

/// The bundle's YouTube video modes; a broken file leaves the strategies as
/// compiled, with a warning.
fn load_youtube(root: &std::path::Path) -> (Option<youtube_ws::Modes>, Option<String>) {
    match youtube_ws::Modes::load(root) {
        Ok(modes) => (modes, None),
        Err(e) => (
            None,
            Some(format!(
                "Режимы видео YouTube из набора не загружены: {e:#}"
            )),
        ),
    }
}

/// The engine of a catalog's bundle strategies, as stored in `STRATEGY_ENGINE`.
fn catalog_engine(catalog: &[Strategy]) -> Option<&'static str> {
    catalog
        .iter()
        .find(|s| s.id != zapret_core::composite::ID)
        .map(|s| strategy::windows_engine(s).file().trim_end_matches(".exe"))
}

/// The bundle catalog plus the saved composite, if it is valid. A composite
/// for the other engine (made before a Flowseal 2.0 bundle, or the other way
/// round) cannot run on this bundle and is left out.
fn with_composite(mut catalog: Vec<Strategy>, data: &std::path::Path) -> Vec<Strategy> {
    let engine = catalog
        .iter()
        .find(|s| s.id != zapret_core::composite::ID)
        .map(strategy::windows_engine);
    let saved = std::fs::read(data.join(COMPOSITE))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Strategy>(&bytes).ok())
        .filter(|s| s.id == zapret_core::composite::ID && strategy::validate(s).is_ok())
        .filter(|s| engine.is_none_or(|e| strategy::windows_engine(s) == e));
    catalog.retain(|s| s.id != zapret_core::composite::ID);
    catalog.extend(saved);
    catalog
}

/// After the service starts with the bypass on: select again if the saved
/// strategy was chosen for another engine (see `STRATEGY_ENGINE`). The
/// selection keeps the bypass on and restores it if nothing works.
#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
pub(crate) async fn select_after_engine_change<E: Engine + 'static>(
    operations: &Arc<OperationManager>,
    controller: &Arc<Mutex<Controller<E>>>,
) -> Result<()> {
    let targets = {
        let controller = controller.lock().await;
        let enabled =
            std::fs::read(controller.data.join("enabled")).is_ok_and(|v| v.trim_ascii() == b"1");
        // With no way past a VPN there is nothing to select by; the next
        // enable or restart does it.
        if !enabled
            || !crate::vpn::active().is_none_or(|v| v.around.is_some())
            || !controller.take_first_selection()?
        {
            return Ok(());
        }
        controller.targets.clone()
    };
    operations
        .launch(
            controller.clone(),
            Arc::new(NetworkProbes { targets }),
            Mode::Select,
        )
        .await
}

pub struct Daemon<E: Engine> {
    pub controller: Arc<Mutex<Controller<E>>>,
    pub operations: Arc<OperationManager>,
    pub telegram: Arc<crate::telegram::Manager>,
}
impl<E: Engine + 'static> Daemon<E> {
    pub async fn dispatch(&self, command: DaemonCommand) -> Result<DaemonResponse> {
        match command {
            DaemonCommand::Snapshot => {
                let controller = &mut *self.controller.lock().await;
                Ok(DaemonResponse::Snapshot(Snapshot {
                    version: VERSION.into(),
                    service: controller.status()?,
                    strategies: controller.catalog.clone(),
                    operation: self.operations.operation.lock().await.clone(),
                    bundle: controller.bundle.clone(),
                    health: self.operations.health.lock().await.clone(),
                    app: self.operations.app.lock().await.clone(),
                    telegram: self.telegram.status().await,
                    youtube_ws: controller.youtube_status(),
                    auto_switch: controller.auto_switch(),
                }))
            }
            // Its own switch: no engine restart, so no need to wait for a check.
            DaemonCommand::SetTelegramProxy { enabled } => {
                self.telegram.set(enabled).await?;
                Ok(DaemonResponse::Empty(()))
            }
            DaemonCommand::Diagnose
            | DaemonCommand::SelectStrategy
            | DaemonCommand::RepairStrategy => {
                let mode = match command {
                    DaemonCommand::Diagnose => Mode::Diagnose,
                    DaemonCommand::SelectStrategy => Mode::Select,
                    _ => {
                        let mut broken = self.operations.health.lock().await.broken.clone();
                        // The background check runs every ten minutes and may
                        // not have seen what the user sees: check everything.
                        if broken.is_empty() {
                            let targets = &self.controller.lock().await.targets;
                            broken = targets.targets.iter().map(|t| t.id.clone()).collect();
                        }
                        Mode::Repair(broken.into_iter().collect())
                    }
                };
                self.operations
                    .launch(
                        self.controller.clone(),
                        Arc::new(NetworkProbes {
                            targets: self.controller.lock().await.targets.clone(),
                        }),
                        mode,
                    )
                    .await?;
                Ok(DaemonResponse::Empty(()))
            }
            DaemonCommand::UpdateApp => {
                let app = self.operations.app.lock().await.clone();
                if app.available.is_none() {
                    bail!("Новой версии приложения пока нет");
                }
                if !app.installing {
                    if self.operations.gate.try_lock().is_err() {
                        bail!("Дождитесь завершения проверки или отмените её");
                    }
                    // The updater verifies the installer again and starts it.
                    self.operations.install_app.notify_one();
                }
                Ok(DaemonResponse::Empty(()))
            }
            DaemonCommand::CheckAppUpdate { appimage } => {
                if appimage {
                    self.operations
                        .appimage_window
                        .store(true, std::sync::atomic::Ordering::Release);
                }
                self.operations.check_app.notify_one();
                Ok(DaemonResponse::Empty(()))
            }
            // On the first enable the service also picks the strategy, so a
            // new user needs one button, not two.
            DaemonCommand::Enable => {
                let select = {
                    let _gate = self.operations.gate.try_lock().map_err(|_| {
                        anyhow::anyhow!("Дождитесь завершения проверки или отмените её")
                    })?;
                    let controller = &mut *self.controller.lock().await;
                    controller.enable().await?;
                    // With no way past a VPN there is nothing to select by;
                    // the next first enable does it.
                    crate::vpn::active().is_none_or(|v| v.around.is_some())
                        && controller.take_first_selection()?
                };
                if select {
                    // Selection restores this enabled state if nothing works.
                    self.operations
                        .launch(
                            self.controller.clone(),
                            Arc::new(NetworkProbes {
                                targets: self.controller.lock().await.targets.clone(),
                            }),
                            Mode::Select,
                        )
                        .await?;
                }
                Ok(DaemonResponse::Empty(()))
            }
            DaemonCommand::CancelOperation => {
                self.operations.cancel();
                Ok(DaemonResponse::Empty(()))
            }
            DaemonCommand::Domains => Ok(DaemonResponse::Domains(
                self.controller.lock().await.domains()?,
            )),
            DaemonCommand::Logs => Ok(DaemonResponse::Logs(log_tail(
                &self.controller.lock().await.data.join("engine.log"),
            ))),
            DaemonCommand::Report => {
                let service = self.controller.lock().await.status()?;
                let operation = self.operations.operation.lock().await.clone();
                Ok(DaemonResponse::Report(Report {
                    app_version: VERSION.into(),
                    platform: service.platform,
                    engine: service.engine,
                    running: service.running,
                    strategy: service.strategy,
                    capabilities: service.capabilities,
                    packets: service.packets,
                    errors: service.errors,
                    checks: operation
                        .results
                        .iter()
                        .map(|r| ReportCheck {
                            service: r.id.clone(),
                            protocol: r.protocol.clone(),
                            ok: r.ok,
                            latency_ms: r.latency_ms,
                        })
                        .collect(),
                }))
            }
            other => {
                let _gate = self.operations.gate.try_lock().map_err(|_| {
                    anyhow::anyhow!("Дождитесь завершения проверки или отмените её")
                })?;
                // Applying and checking secure DNS takes seconds; status requests
                // keep working meanwhile, so it runs off the controller lock.
                if let DaemonCommand::SetSecureDns { enabled } = other {
                    let data = self.controller.lock().await.data.clone();
                    tokio::task::spawn_blocking(move || crate::secure_dns::set(&data, enabled))
                        .await??;
                    return Ok(DaemonResponse::Empty(()));
                }
                // Doctor queries DNS and the service manager: off the lock too.
                if let DaemonCommand::Doctor = other {
                    let (root, data, facts) = {
                        let controller = &mut *self.controller.lock().await;
                        let facts = controller.doctor_facts()?;
                        (controller.root.clone(), controller.data.clone(), facts)
                    };
                    let checks = tokio::task::spawn_blocking(move || {
                        crate::doctor::checks(&root, &data, facts, E::PLATFORM)
                    })
                    .await?;
                    return Ok(DaemonResponse::Doctor(DoctorResult { checks }));
                }
                let controller = &mut *self.controller.lock().await;
                match other {
                    DaemonCommand::Disable => controller.disable()?,
                    DaemonCommand::SetStrategy { strategy_id } => {
                        controller.set_strategy(&strategy_id).await?
                    }
                    DaemonCommand::SetYoutubeWs { mode } => {
                        controller.set_youtube_ws(&mode).await?
                    }
                    DaemonCommand::SetAutoSwitch { enabled } => {
                        controller.set_auto_switch(enabled).await?
                    }
                    DaemonCommand::AddDomain { domain } => controller.add_domain(&domain)?,
                    DaemonCommand::RemoveDomain { domain } => controller.remove_domain(&domain)?,
                    _ => unreachable!(),
                }
                Ok(DaemonResponse::Empty(()))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strategy(id: &str, args: &[&str]) -> Strategy {
        Strategy {
            id: id.into(),
            name: id.into(),
            description: String::new(),
            supported: true,
            arguments: args.iter().map(|a| a.to_string()).collect(),
        }
    }

    #[test]
    fn composite_for_the_other_engine_is_left_out() {
        let data = tempfile::tempdir().unwrap();
        let old = strategy(zapret_core::composite::ID, &["--dpi-desync=fake"]);
        std::fs::write(
            data.path().join(COMPOSITE),
            serde_json::to_vec(&old).unwrap(),
        )
        .unwrap();
        // A Flowseal 2.0 bundle: the saved 1.x composite cannot run on winws2.
        let catalog = vec![strategy("general", &["--lua-desync=fake"])];
        assert_eq!(with_composite(catalog, data.path()).len(), 1);
        // The same engine keeps it.
        let catalog = vec![strategy("general", &["--dpi-desync=split"])];
        let loaded = with_composite(catalog, data.path());
        assert_eq!(loaded.len(), 2);
        assert_eq!(loaded[1].id, zapret_core::composite::ID);
    }
}
