//! Selection moved from the Tauri client; rounds and rollback retain their order.
use crate::{operation::OperationManager, vpn::Vpn};
use anyhow::Result;
use std::{
    collections::{BTreeMap, BTreeSet},
    future::Future,
    sync::{Arc, atomic::Ordering},
};
use tokio::{sync::Mutex, time::Duration};
use zapret_core::{
    ErrorCode, ProbeResult, ServiceStatus, Strategy, codes::coded, composite, probe::VIDEO_CHECK,
    targets::TargetList, youtube_ws::DISABLED,
};

/// No new candidate starts after this. One more candidate (engine start up to
/// 7 s, a round up to 7 s) and what follows it (the two final rounds of a
/// composite, or the confirmation, the strict checks of up to 10 s and one
/// restart) fit in the rest, so selection ends within 3 minutes, the phase 1
/// target. With 22 Flowseal strategies and every check stalled, the list would
/// take about 3:15.
pub const CANDIDATE_DEADLINE: Duration = Duration::from_secs(140);

/// How many strategies may pass the checks and fail the strict ones before
/// selection settles for the best of them: some failures (a service blocked by
/// address) no strategy can fix.
const DOUBTFUL_LIMIT: usize = 6;

/// No new video mode is tried after this: it costs one engine start and one
/// check, like a candidate, and the time limit above still has to hold.
const VIDEO_MODE_DEADLINE: Duration = Duration::from_secs(115);

pub trait Backend: Send {
    fn status(&mut self) -> Result<ServiceStatus>;
    fn strategies(&self) -> Result<Vec<Strategy>>;
    fn disable(&mut self) -> Result<()>;
    fn enable(&mut self) -> impl Future<Output = Result<()>> + Send;
    fn set_strategy(&mut self, id: &str) -> impl Future<Output = Result<()>> + Send;
    /// Store (or remove) the strategy selection assembled from several.
    fn set_composite(&mut self, composite: Option<Strategy>) -> Result<()>;
    /// YouTube video modes selection may try, the one in use first. Empty
    /// where the bundle has none.
    fn video_modes(&mut self) -> Vec<String> {
        Vec::new()
    }
    /// Use a video mode from the next engine start on, without storing it.
    fn use_video_mode(&mut self, _id: &str) -> Result<()> {
        Ok(())
    }
    /// Store the video mode in use.
    fn keep_video_mode(&mut self) -> Result<()> {
        Ok(())
    }
    /// Restart the running engine if VPN tunnels came or went since it
    /// started, so it leaves the new ones alone; true if it did.
    fn refresh_tunnels(&mut self) -> impl Future<Output = Result<bool>> + Send {
        async { Ok(false) }
    }
}

pub trait Probes: Send + Sync {
    fn run(&self) -> impl Future<Output = Vec<ProbeResult>> + Send;
    /// Stricter checks for a strategy that passed `run` twice: a browser can
    /// still fail where small requests succeed. Empty means nothing to add.
    fn thorough(&self) -> impl Future<Output = Vec<ProbeResult>> + Send {
        async { Vec::new() }
    }
    /// The video check of `thorough` alone.
    fn video(&self) -> impl Future<Output = Option<ProbeResult>> + Send {
        async { None }
    }
    /// The VPN that carries the internet connection, if any.
    fn vpn(&self) -> Option<Vpn> {
        None
    }
    /// What the checks test; tells selection which profiles each depends on.
    fn targets(&self) -> TargetList {
        TargetList::built_in()
    }
}
/// The checks of the active bundle's `targets.json`.
pub struct NetworkProbes {
    pub targets: TargetList,
}
impl Probes for NetworkProbes {
    async fn run(&self) -> Vec<ProbeResult> {
        zapret_core::probe::run(&self.targets, &crate::vpn::route()).await
    }
    async fn thorough(&self) -> Vec<ProbeResult> {
        zapret_core::probe::thorough(&crate::vpn::route()).await
    }
    async fn video(&self) -> Option<ProbeResult> {
        zapret_core::probe::video(&crate::vpn::route()).await
    }
    fn vpn(&self) -> Option<Vpn> {
        crate::vpn::active()
    }
    fn targets(&self) -> TargetList {
        self.targets.clone()
    }
}

async fn wait_ready<B: Backend>(backend: &Arc<Mutex<B>>) -> anyhow::Result<()> {
    for _ in 0..30 {
        if backend.lock().await.status()?.running {
            return Ok(());
        }
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    }
    anyhow::bail!("Движок не запустился")
}

pub async fn restore_service<B: Backend>(
    backend: &Arc<Mutex<B>>,
    original: &ServiceStatus,
) -> anyhow::Result<()> {
    backend.lock().await.disable()?;
    if !original.strategy.is_empty() {
        backend
            .lock()
            .await
            .set_strategy(&original.strategy)
            .await?;
    }
    if original.running {
        backend.lock().await.enable().await?;
    }
    Ok(())
}

/// How one candidate went: which checks passed in the first round.
struct Round {
    id: String,
    passed: BTreeSet<String>,
}

/// A candidate that passed every check twice but not the strict ones.
struct Doubtful {
    id: String,
    name: String,
    results: Vec<ProbeResult>,
    /// Strict checks it passed.
    score: usize,
    failed: Vec<String>,
    /// The video mode the checks ran in.
    mode: Option<String>,
    video_ok: bool,
}

/// Start `id` and wait until the engine runs; the reason on failure.
async fn try_start<B: Backend>(backend: &Arc<Mutex<B>>, id: &str) -> Result<()> {
    backend.lock().await.disable()?;
    backend.lock().await.set_strategy(id).await?;
    let enabled = backend.lock().await.enable().await;
    match enabled {
        Ok(()) => wait_ready(backend).await,
        Err(e) => Err(e),
    }
}

/// The video profile is the same in every strategy, so when the video check
/// fails another strategy rarely helps and another video mode may. Restarts
/// `id` in each of `modes` until the check passes and leaves it running so;
/// otherwise the engine is back in `current`.
async fn other_video_mode<B: Backend, P: Probes>(
    state: &OperationManager,
    backend: &Arc<Mutex<B>>,
    probes: &P,
    id: &str,
    modes: &[String],
    current: &str,
    started_at: tokio::time::Instant,
) -> Result<Option<String>> {
    let mut changed = false;
    for mode in modes {
        if state.cancelled.load(Ordering::Acquire) || started_at.elapsed() >= VIDEO_MODE_DEADLINE {
            break;
        }
        state.operation.lock().await.stage = "Проверяем другой режим видео YouTube".into();
        // A mode that does not fit this strategy says nothing about the next.
        if backend.lock().await.use_video_mode(mode).is_err() {
            continue;
        }
        changed = true;
        if try_start(backend, id).await.is_err() {
            continue;
        }
        if probes.video().await.is_some_and(|r| r.ok) {
            return Ok(Some(mode.clone()));
        }
    }
    if changed {
        backend.lock().await.use_video_mode(current)?;
        try_start(backend, id).await?;
    }
    Ok(None)
}

fn first_line(e: &anyhow::Error) -> String {
    let reason = e.to_string();
    reason.lines().next().unwrap_or_default().trim().to_owned()
}

/// The packet driver itself refuses to start (WinDivert on Windows): no other
/// strategy can do better, so selection stops with the reason instead of
/// trying them all.
fn driver_failure(e: &anyhow::Error) -> Option<anyhow::Error> {
    if let Some(coded) = e
        .chain()
        .find_map(|c| c.downcast_ref::<zapret_core::codes::Coded>())
        .filter(|c| c.code == zapret_core::ErrorCode::WdDisabled)
    {
        return Some(zapret_core::codes::coded(coded.code, coded.message.clone()).into());
    }
    let text = format!("{e:#}");
    let line = text
        .lines()
        .find(|l| {
            l.trim_start()
                .starts_with("windivert: error opening filter")
        })?
        .trim();
    let message = format!(
        "Драйвер WinDivert не запускается, поэтому ни одна стратегия не заработает ({line}). \
         Откройте меню «Пуск», запустите «Iolit — остановить WinDivert» и повторите подбор. \
         Не помогло — перезагрузите компьютер."
    );
    Some(if line.contains("disabled") {
        zapret_core::codes::coded(zapret_core::ErrorCode::WdDisabled, message).into()
    } else {
        anyhow::anyhow!(message)
    })
}

fn passed(results: &[ProbeResult]) -> BTreeSet<String> {
    results
        .iter()
        .filter(|r| r.ok)
        .map(|r| r.id.clone())
        .collect()
}

/// `focus`: repair only these checks, keeping the running strategy as the
/// base for everything else; `None`: full selection.
pub async fn auto_select<B: Backend, P: Probes>(
    state: &OperationManager,
    backend: &Arc<Mutex<B>>,
    probes: &P,
    focus: Option<BTreeSet<String>>,
) -> anyhow::Result<()> {
    let original = backend.lock().await.status()?;
    if focus.is_some() && !original.running {
        anyhow::bail!("Включите обход, чтобы починить отдельный сервис");
    }
    let vpn = probes.vpn();
    if let Some(Vpn {
        tunnel,
        around: None,
    }) = &vpn
    {
        anyhow::bail!(
            "Интернет идёт через VPN ({tunnel}), а другого пути в интернет не найдено: через VPN подбор ничего не покажет. Выключите VPN на время подбора."
        );
    }
    let targets = probes.targets();
    let catalog = backend.lock().await.strategies()?;
    // The previous composite comes back if this selection is rolled back.
    let previous_composite = catalog.iter().find(|s| s.id == composite::ID).cloned();
    let current = catalog.iter().find(|s| s.id == original.strategy).cloned();
    let candidates: Vec<_> = catalog
        .into_iter()
        .filter(|s| s.supported && s.id != composite::ID)
        .collect();
    if candidates.is_empty() {
        anyhow::bail!("Нет совместимых стратегий");
    }
    let video_modes = backend.lock().await.video_modes();
    // The mode in use now: restored unless selection settles on another.
    let video_mode = video_modes.first().cloned();
    let recovery_path = state.recovery_path.clone();
    tokio::fs::write(&recovery_path, serde_json::to_vec(&original)?).await?;
    state.operation.lock().await.total = candidates.len();
    let started_at = tokio::time::Instant::now();
    // Candidates whose engine did not start, with the first line of the reason.
    let mut skipped = Vec::new();
    // Candidates tried before the time limit stopped the search.
    let mut stopped_after: Option<usize> = None;
    // Checks that nothing made pass, for the final notice.
    let mut unhelped: Vec<String> = Vec::new();
    // Strict checks the chosen strategy failed, when none passed them all.
    let mut shortfall: Vec<String> = Vec::new();
    // Always roll back on cancellation, failed probes, or a service/IPC error.
    let outcome = async {
        // Full selection starts from no bypass; a repair from the strategy
        // that runs now, whose working checks must keep working.
        if focus.is_none() {
            backend.lock().await.disable()?;
        }
        state.operation.lock().await.stage = if focus.is_some() {
            "Проверяем, что перестало работать".into()
        } else {
            "Проверяем доступность без обхода".into()
        };
        let baseline = probes.run().await;
        let names: BTreeMap<String, String> = baseline
            .iter()
            .map(|r| (r.id.clone(), r.name.clone()))
            .collect();
        // What works now must keep working: in a repair with the running
        // strategy, in a full selection without bypass. Otherwise a composite
        // that fixes YouTube could be kept although it broke the plain
        // internet check (`www.gstatic.com` is on the Google list).
        let keep: BTreeSet<String> = passed(&baseline);
        // Past a VPN not even the plain checks pass: it blocks traffic
        // outside the tunnel (a kill switch).
        if let Some(vpn) = &vpn
            && keep.is_empty()
        {
            anyhow::bail!(
                "VPN ({}) не пускает соединения мимо себя, поэтому проверить обход нельзя. Выключите VPN на время подбора или разрешите в нём трафик вне туннеля.",
                vpn.tunnel
            );
        }
        // Checks that fail now: what selection has to fix.
        let needed: BTreeSet<String> = baseline
            .iter()
            .filter(|r| !r.ok && focus.as_ref().is_none_or(|f| f.contains(&r.id)))
            .map(|r| r.id.clone())
            .collect();
        state.operation.lock().await.results = baseline;
        // The sites open without bypass, but the video servers may not.
        let video_only = needed.is_empty()
            && focus.is_none()
            && video_modes.len() > 1
            && probes.video().await.is_some_and(|r| !r.ok);
        if needed.is_empty() && !video_only {
            state.operation.lock().await.notice = Some(if focus.is_some() {
                "Сейчас всё работает, текущая стратегия оставлена.".into()
            } else {
                "Все проверенные соединения доступны без обхода. Исходная настройка сохранена."
                    .into()
            });
            return Ok(None);
        }
        let mut rounds: Vec<Round> = Vec::new();
        // First candidate that made each needed check pass.
        let mut winners: BTreeMap<String, String> = BTreeMap::new();
        let mut doubtful: Vec<Doubtful> = Vec::new();
        // Every video mode but the one in use; after one full pass only
        // "disabled" depends on the strategy.
        let mut other_modes: Vec<String> = video_modes.iter().skip(1).cloned().collect();
        // The last candidate's engine failed because of the packet driver.
        let mut driver_failed = false;
        for (index, s) in candidates.iter().enumerate() {
            if state.cancelled.load(Ordering::Acquire) {
                return Ok(None);
            }
            if started_at.elapsed() >= CANDIDATE_DEADLINE {
                stopped_after = Some(index);
                break;
            }
            // A repair already knows how the running strategy does.
            if focus.is_some() && s.id == original.strategy {
                continue;
            }
            {
                let mut op = state.operation.lock().await;
                op.current = index + 1;
                op.stage = format!("Проверяем {}", s.name);
            }
            // One strategy the engine rejects must not end the whole search.
            if let Err(e) = try_start(backend, &s.id).await {
                // A driver that cannot start fails every candidate alike.
                // Once can be a fluke of a first driver load; twice in a
                // row it is not.
                if let Some(fatal) = driver_failure(&e) {
                    if driver_failed {
                        return Err(fatal);
                    }
                    driver_failed = true;
                } else {
                    driver_failed = false;
                }
                skipped.push(format!("{} ({})", s.name, first_line(&e)));
                continue;
            }
            // New clients and sockets per round prevent connection reuse between candidates.
            let first = probes.run().await;
            let first_pass = first.iter().all(|r| r.ok);
            let ok = passed(&first);
            state.operation.lock().await.results = first;
            if first_pass && !state.cancelled.load(Ordering::Acquire) {
                let confirmation = probes.run().await;
                let all = confirmation.iter().all(|r| r.ok);
                state.operation.lock().await.results = confirmation.clone();
                if all {
                    state.operation.lock().await.stage =
                        format!("Проверяем {} как в браузере", s.name);
                    let mut strict = probes.thorough().await;
                    let video = strict.iter().position(|r| r.id == VIDEO_CHECK);
                    let mut mode = video_mode.clone();
                    if let (Some(at), Some(current)) = (video, &video_mode)
                        && !strict[at].ok
                    {
                        let found = other_video_mode(
                            state, backend, probes, &s.id, &other_modes, current, started_at,
                        )
                        .await?;
                        other_modes.retain(|m| m == DISABLED);
                        if let Some(found) = found {
                            strict[at].ok = true;
                            mode = Some(found);
                        }
                    }
                    let video_ok = video.is_none_or(|at| strict[at].ok);
                    let failed: Vec<String> = strict
                        .iter()
                        .filter(|r| !r.ok)
                        .map(|r| r.name.clone())
                        .collect();
                    if failed.is_empty() {
                        return Ok::<_, anyhow::Error>(Some(s.id.clone()));
                    }
                    doubtful.push(Doubtful {
                        id: s.id.clone(),
                        name: s.name.clone(),
                        results: confirmation,
                        score: strict.len() - failed.len(),
                        failed,
                        mode: mode.clone(),
                        video_ok,
                    });
                    // The next candidate starts in the user's mode again.
                    if mode != video_mode
                        && let Some(current) = &video_mode
                    {
                        backend.lock().await.use_video_mode(current)?;
                    }
                    if doubtful.len() == DOUBTFUL_LIMIT {
                        break;
                    }
                    continue;
                }
            }
            for check in needed.intersection(&ok) {
                winners.entry(check.clone()).or_insert_with(|| s.id.clone());
            }
            rounds.push(Round {
                id: s.id.clone(),
                passed: ok,
            });
            // Every needed check has its strategy and each can be swapped in:
            // the rest of the list cannot do better than the composite.
            let composable = needed
                .iter()
                .all(|c| winners.contains_key(c) && !targets.slots(c).is_empty());
            let distinct: BTreeSet<_> = winners.values().collect();
            // A strategy that passed everything by itself beats a composite.
            if doubtful.is_empty() && composable && (distinct.len() > 1 || focus.is_some()) {
                break;
            }
        }
        if state.cancelled.load(Ordering::Acquire) {
            return Ok(None);
        }
        // Turning the bypass on only helps the video if the video passed.
        if video_only {
            doubtful.retain(|d| d.video_ok);
            if doubtful.is_empty() {
                state.operation.lock().await.notice = Some(
                    "Сайты открываются и без обхода, а видеосервер YouTube не отвечает ни с одной из проверенных настроек. Исходная настройка сохранена."
                        .into(),
                );
                return Ok(None);
            }
        }
        // Nothing passed the strict checks: the one that passed the most of
        // them, the first among equals.
        let top = doubtful.iter().map(|d| d.score).max();
        if let Some(best) = doubtful.into_iter().find(|d| Some(d.score) == top) {
            state.operation.lock().await.stage = format!("Включаем {}", best.name);
            if let Some(mode) = &best.mode {
                backend.lock().await.use_video_mode(mode)?;
            }
            if let Err(e) = try_start(backend, &best.id).await {
                skipped.push(format!("{} ({})", best.name, first_line(&e)));
                return Ok(None);
            }
            state.operation.lock().await.results = best.results;
            shortfall = best.failed;
            return Ok(Some(best.id));
        }
        if winners.is_empty() {
            return Ok(None);
        }
        // Nobody passed everything: best strategy as the base, each check's
        // profile from the strategy that made it pass.
        // The first strategy, in bundle order, that fixed the most checks.
        let fixed = |r: &Round| needed.intersection(&r.passed).count();
        let top = rounds.iter().map(fixed).max().unwrap_or(0);
        let base_id = rounds
            .iter()
            .find(|r| fixed(r) == top)
            .map(|r| r.id.clone())
            .expect("a winner implies a round");
        let donors: BTreeMap<String, &Strategy> = winners
            .iter()
            .filter_map(|(check, id)| {
                Some((check.clone(), candidates.iter().find(|s| &s.id == id)?))
            })
            .collect();
        let base = match (&focus, &current) {
            (Some(_), Some(current)) => current,
            _ => {
                let best = candidates
                    .iter()
                    .find(|s| s.id == base_id)
                    .expect("candidate");
                // A winner without per-service profiles (one profile for all
                // TCP) cannot lend them to another base, but can be the base
                // itself: take the first base that every winner can complete.
                std::iter::once(best)
                    .chain(rounds.iter().filter_map(|r| {
                        let s = donors.values().find(|s| s.id == r.id)?;
                        Some(*s)
                    }))
                    .find(|b| composite::unfilled(b, &donors, &targets).is_empty())
                    .unwrap_or(best)
            }
        };
        let tested = match composite::compose(base, &donors, &targets) {
            Some(assembled) => {
                backend.lock().await.set_composite(Some(assembled))?;
                composite::ID.to_owned()
            }
            None => base.id.clone(),
        };
        state.operation.lock().await.stage = if tested == composite::ID {
            "Проверяем стратегию, собранную по сервисам".into()
        } else {
            format!("Проверяем {} ещё раз", base.name)
        };
        if let Err(e) = try_start(backend, &tested).await {
            skipped.push(format!("{} ({})", composite::NAME, first_line(&e)));
            return Ok(None);
        }
        // The composite must pass, twice, everything some strategy fixed and
        // everything that worked before.
        let reachable: BTreeSet<String> = winners.keys().cloned().collect();
        let required: BTreeSet<String> = reachable.union(&keep).cloned().collect();
        for _ in 0..2 {
            if state.cancelled.load(Ordering::Acquire) {
                return Ok(None);
            }
            let results = probes.run().await;
            let ok = passed(&results);
            state.operation.lock().await.results = results;
            if !required.is_subset(&ok) {
                return Ok(None);
            }
        }
        if let Some(current) = &video_mode
            && probes.video().await.is_some_and(|r| !r.ok)
        {
            other_video_mode(
                state, backend, probes, &tested, &other_modes, current, started_at,
            )
            .await?;
        }
        unhelped = needed
            .difference(&reachable)
            .map(|c| names.get(c).cloned().unwrap_or_else(|| c.clone()))
            .collect();
        Ok(Some(tested))
    }
    .await;
    let elapsed = started_at.elapsed().as_secs();
    let took = format!("Подбор занял {} мин {} с.", elapsed / 60, elapsed % 60);
    let limit = stopped_after.map(|tried| {
        format!(
            "Подбор ограничен 3 минутами: проверено {tried} из {} стратегий.",
            candidates.len()
        )
    });
    match outcome {
        Ok(Some(winner)) if !state.cancelled.load(Ordering::Acquire) => {
            if winner != composite::ID {
                // A single strategy won; an old composite is no longer used.
                backend.lock().await.set_composite(None)?;
            }
            let mut notes = vec![took];
            notes.extend(limit.clone());
            let chosen_mode = backend.lock().await.video_modes().first().cloned();
            if chosen_mode != video_mode
                && let Some(mode) = chosen_mode
            {
                backend.lock().await.keep_video_mode()?;
                let mode = if mode == DISABLED {
                    "Выключен"
                } else {
                    mode.as_str()
                };
                notes.push(format!(
                    "Режим видео YouTube переключён на «{mode}»: в прежнем видеосервер не отвечал."
                ));
            }
            if let Some(vpn) = &vpn {
                notes.push(format!(
                    "Проверки шли мимо VPN ({}), напрямую через сетевой адаптер.",
                    vpn.tunnel
                ));
            }
            if !shortfall.is_empty() {
                notes.push(format!(
                    "Дополнительную проверку «как в браузере» не прошла ни одна из стратегий, выбрана лучшая (не прошло: {}). Если что-то не открывается, выберите другую вручную.",
                    shortfall.join(", ")
                ));
            }
            if !unhelped.is_empty() {
                notes.push(format!(
                    "Не помогла ни одна стратегия: {}. Возможно, блокировка по адресу, обход её не снимает.",
                    unhelped.join(", ")
                ));
            }
            if !skipped.is_empty() {
                notes.push(format!(
                    "Не запустились и пропущены: {}.",
                    skipped.join("; ")
                ));
            }
            let mut op = state.operation.lock().await;
            op.winner = Some(winner);
            op.notice = Some(notes.join(" "));
            drop(op);
            tokio::fs::remove_file(&recovery_path).await?;
            Ok(())
        }
        other => {
            let restored = async {
                backend.lock().await.set_composite(previous_composite)?;
                if let Some(mode) = &video_mode {
                    backend.lock().await.use_video_mode(mode)?;
                }
                restore_service(backend, &original).await
            }
            .await;
            restored.map_err(|e| {
                anyhow::anyhow!("Не удалось восстановить исходную настройку: {e:#}")
            })?;
            tokio::fs::remove_file(&recovery_path).await?;
            let took = match &limit {
                Some(limit) => format!("{took} {limit}"),
                None => took,
            };
            match other {
                Err(e) => Err(e),
                _ if state.cancelled.load(Ordering::Acquire) => Ok(()),
                _ if state.operation.lock().await.notice.is_some() => Ok(()),
                _ if skipped.is_empty() => Err(coded(
                    ErrorCode::StrategyNone,
                    format!(
                        "Ни одна стратегия не прошла все проверки. {took} Исходная настройка восстановлена."
                    ),
                )
                .into()),
                _ => Err(coded(
                    ErrorCode::StrategyNone,
                    format!(
                        "Ни одна стратегия не прошла все проверки. Не запустились: {}. {took} Исходная настройка восстановлена.",
                        skipped.join("; ")
                    ),
                )
                .into()),
            }
        }
    }
}
