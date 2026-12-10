//! Controlled probes exercise rollback without changing this machine's network.
use anyhow::{Result, bail};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex as SyncMutex},
};
use tokio::sync::{Mutex, Notify};
use zapret_core::{ProbeResult, ServiceStatus, Strategy, probe::VIDEO_CHECK};
use zapretd::{
    operation::{Mode, OperationManager},
    selector::{self, Backend, Probes},
    vpn::Vpn,
};

struct FakeBackend {
    running: bool,
    active: String,
    events: Vec<String>,
    /// Strategies whose engine never starts.
    fail_start: Vec<String>,
    /// The packet driver cannot start, whatever the strategy.
    driver_broken: bool,
    fail_restore: bool,
    /// Replaces the two plain candidates.
    catalog: Option<Vec<Strategy>>,
    /// The bundle's video modes, and the one in use.
    modes: Vec<&'static str>,
    mode: &'static str,
}
impl FakeBackend {
    fn new(running: bool) -> Self {
        Self {
            running,
            active: "original".into(),
            events: vec![],
            fail_start: vec![],
            driver_broken: false,
            fail_restore: false,
            catalog: None,
            modes: vec![],
            mode: "",
        }
    }
}
impl Backend for FakeBackend {
    fn status(&mut self) -> Result<ServiceStatus> {
        let mut status = ServiceStatus::unavailable(String::new());
        status.installed = true;
        status.running = self.running;
        status.strategy = self.active.clone();
        Ok(status)
    }
    fn strategies(&self) -> Result<Vec<Strategy>> {
        if let Some(catalog) = &self.catalog {
            return Ok(catalog.clone());
        }
        Ok(["candidate-1", "candidate-2"]
            .iter()
            .map(|id| Strategy {
                id: id.to_string(),
                name: id.to_string(),
                description: String::new(),
                supported: true,
                arguments: vec!["--test".into()],
            })
            .collect())
    }
    fn disable(&mut self) -> Result<()> {
        self.events.push("disable".into());
        self.running = false;
        Ok(())
    }
    async fn enable(&mut self) -> Result<()> {
        self.events.push(format!("enable:{}", self.active));
        if self.fail_start.contains(&self.active) {
            bail!("engine startup failed\nlog tail");
        }
        if self.driver_broken && self.active != "original" {
            bail!(
                "winws2.exe exited\nLoaded 13 ip/subnets\nwindivert: error opening filter: The service cannot be started, either because it is disabled or because it has no enabled devices associated with it."
            );
        }
        self.running = true;
        Ok(())
    }
    fn video_modes(&mut self) -> Vec<String> {
        let mut modes = self.modes.clone();
        modes.sort_by_key(|m| *m != self.mode);
        modes.into_iter().map(str::to_owned).collect()
    }
    fn use_video_mode(&mut self, id: &str) -> Result<()> {
        self.mode = self.modes.iter().find(|m| **m == id).expect("known mode");
        self.events.push(format!("mode:{id}"));
        Ok(())
    }
    fn keep_video_mode(&mut self) -> Result<()> {
        self.events.push(format!("keep:{}", self.mode));
        Ok(())
    }
    async fn set_strategy(&mut self, id: &str) -> Result<()> {
        self.events.push(format!("strategy:{id}"));
        if self.fail_restore && id == "original" {
            bail!("restore failed");
        }
        self.active = id.into();
        Ok(())
    }
    fn set_composite(&mut self, composite: Option<Strategy>) -> Result<()> {
        self.events.push(format!(
            "composite:{}",
            composite.map_or("none".into(), |c| c.description)
        ));
        Ok(())
    }
}

struct ScriptedProbes {
    rounds: SyncMutex<VecDeque<bool>>,
    seen: SyncMutex<Vec<(bool, String)>>,
    backend: Arc<Mutex<FakeBackend>>,
    state: Arc<OperationManager>,
    cancel_on: usize,
}
impl Probes for ScriptedProbes {
    async fn run(&self) -> Vec<ProbeResult> {
        let backend = self.backend.lock().await;
        let mut seen = self.seen.lock().unwrap();
        seen.push((backend.running, backend.active.clone()));
        if seen.len() == self.cancel_on {
            self.state.cancel();
        }
        let ok = self
            .rounds
            .lock()
            .unwrap()
            .pop_front()
            .expect("unexpected probe round");
        vec![ProbeResult {
            id: "test".into(),
            name: "test".into(),
            protocol: "TCP".into(),
            ok,
            latency_ms: 1,
            detail: String::new(),
            warning: None,
        }]
    }
}
fn setup(
    running: bool,
    rounds: &[bool],
    cancel_on: usize,
) -> (
    tempfile::TempDir,
    Arc<Mutex<FakeBackend>>,
    Arc<OperationManager>,
    ScriptedProbes,
) {
    let data = tempfile::tempdir().unwrap();
    let backend = Arc::new(Mutex::new(FakeBackend::new(running)));
    let state = Arc::new(OperationManager::new(data.path().into()));
    let probes = ScriptedProbes {
        rounds: SyncMutex::new(rounds.iter().copied().collect()),
        seen: SyncMutex::new(vec![]),
        backend: backend.clone(),
        state: state.clone(),
        cancel_on,
    };
    (data, backend, state, probes)
}

#[tokio::test]
async fn baseline_restores_the_original_enabled_state() {
    let (data, backend, state, probes) = setup(true, &[true], 0);
    selector::auto_select(&state, &backend, &probes, None)
        .await
        .unwrap();
    assert_eq!(*probes.seen.lock().unwrap(), [(false, "original".into())]);
    assert!(backend.lock().await.running);
    assert_eq!(backend.lock().await.active, "original");
    assert!(state.operation.lock().await.notice.is_some());
    assert!(!data.path().join("selection-recovery.json").exists());
}
#[tokio::test]
async fn winner_requires_two_successful_rounds() {
    let (_data, backend, state, probes) = setup(false, &[false, true, false, true, true], 0);
    selector::auto_select(&state, &backend, &probes, None)
        .await
        .unwrap();
    assert_eq!(
        *probes.seen.lock().unwrap(),
        [
            (false, "original".into()),
            (true, "candidate-1".into()),
            (true, "candidate-1".into()),
            (true, "candidate-2".into()),
            (true, "candidate-2".into()),
        ]
    );
    assert_eq!(
        state.operation.lock().await.winner.as_deref(),
        Some("candidate-2")
    );
    assert!(backend.lock().await.running);
}
#[tokio::test]
async fn cancellation_during_confirmation_rolls_back() {
    let (data, backend, state, probes) = setup(false, &[false, true, true], 3);
    selector::auto_select(&state, &backend, &probes, None)
        .await
        .unwrap();
    assert_eq!(backend.lock().await.active, "original");
    assert!(!backend.lock().await.running);
    assert!(state.operation.lock().await.winner.is_none());
    assert!(!data.path().join("selection-recovery.json").exists());
}
#[tokio::test]
async fn failed_candidates_restore_the_original_state() {
    let (_data, backend, state, probes) = setup(true, &[false, false, false], 0);
    assert!(
        selector::auto_select(&state, &backend, &probes, None)
            .await
            .is_err()
    );
    assert_eq!(backend.lock().await.active, "original");
    assert!(backend.lock().await.running);
}
#[tokio::test]
async fn candidate_that_fails_to_start_is_skipped() {
    let (data, backend, state, probes) = setup(true, &[false, true, true], 0);
    backend.lock().await.fail_start = vec!["candidate-1".into()];
    selector::auto_select(&state, &backend, &probes, None)
        .await
        .unwrap();
    assert_eq!(
        *probes.seen.lock().unwrap(),
        [
            (false, "original".into()),
            (true, "candidate-2".into()),
            (true, "candidate-2".into()),
        ]
    );
    let op = state.operation.lock().await;
    assert_eq!(op.winner.as_deref(), Some("candidate-2"));
    let notice = op.notice.as_deref().unwrap();
    assert!(notice.starts_with("Подбор занял 0 мин"), "{notice}");
    assert!(
        notice.ends_with("Не запустились и пропущены: candidate-1 (engine startup failed)."),
        "{notice}"
    );
    assert!(backend.lock().await.running);
    assert!(!data.path().join("selection-recovery.json").exists());
}
#[tokio::test]
async fn no_startable_candidate_rolls_back_and_failed_restore_keeps_recovery() {
    let (data, backend, state, probes) = setup(true, &[false], 0);
    backend.lock().await.fail_start = vec!["candidate-1".into(), "candidate-2".into()];
    let error = selector::auto_select(&state, &backend, &probes, None)
        .await
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("candidate-1 (engine startup failed); candidate-2"),
        "{error}"
    );
    assert_eq!(backend.lock().await.active, "original");
    assert!(backend.lock().await.running);
    assert!(!data.path().join("selection-recovery.json").exists());

    let (data, backend, state, probes) = setup(true, &[false, false, false], 0);
    backend.lock().await.fail_restore = true;
    assert!(
        selector::auto_select(&state, &backend, &probes, None)
            .await
            .is_err()
    );
    assert!(data.path().join("selection-recovery.json").exists());
    backend.lock().await.fail_restore = false;
    assert!(state.recover(&backend).await.unwrap());
    assert_eq!(backend.lock().await.active, "original");
    assert!(backend.lock().await.running);
    assert!(!state.recover(&backend).await.unwrap());
}

struct PausedProbes {
    started: Notify,
    release: Notify,
}
impl Probes for PausedProbes {
    async fn run(&self) -> Vec<ProbeResult> {
        self.started.notify_one();
        self.release.notified().await;
        vec![]
    }
}
#[tokio::test]
async fn daemon_owns_operation_and_snapshot_remains_readable() {
    let data = tempfile::tempdir().unwrap();
    let state = Arc::new(OperationManager::new(data.path().into()));
    let observer = state.clone();
    let backend = Arc::new(Mutex::new(FakeBackend::new(false)));
    let probes = Arc::new(PausedProbes {
        started: Notify::new(),
        release: Notify::new(),
    });
    state
        .launch(backend.clone(), probes.clone(), Mode::Diagnose)
        .await
        .unwrap();
    probes.started.notified().await;
    assert!(
        state
            .launch(backend, probes.clone(), Mode::Select)
            .await
            .is_err()
    );
    assert!(state.gate.try_lock().is_err());
    assert!(
        tokio::time::timeout(std::time::Duration::from_secs(1), state.operation.lock())
            .await
            .unwrap()
            .busy
    );
    drop(state);
    observer.cancel();
    probes.release.notify_one();
    let _finished = observer.gate.lock().await;
    let op = observer.operation.lock().await;
    assert!(!op.busy);
    assert_eq!(op.stage, "Проверка отменена");
}

/// Per-service results: each strategy makes a fixed set of checks pass.
struct ServiceProbes {
    backend: Arc<Mutex<FakeBackend>>,
    passes: Vec<(&'static str, Vec<&'static str>)>,
    /// Strategies with which the plain internet check fails.
    no_internet: Vec<&'static str>,
    seen: SyncMutex<Vec<String>>,
}
impl Probes for ServiceProbes {
    async fn run(&self) -> Vec<ProbeResult> {
        let backend = self.backend.lock().await;
        let active = if backend.running {
            backend.active.clone()
        } else {
            "off".into()
        };
        self.seen.lock().unwrap().push(active.clone());
        let ok: Vec<&str> = self
            .passes
            .iter()
            .find(|(id, _)| *id == active)
            .map(|(_, ok)| ok.clone())
            .unwrap_or_default();
        ["internet", "youtube", "discord"]
            .iter()
            .map(|id| ProbeResult {
                id: id.to_string(),
                name: id.to_string(),
                protocol: "TCP".into(),
                ok: if *id == "internet" {
                    !self.no_internet.contains(&active.as_str())
                } else {
                    ok.contains(id)
                },
                latency_ms: 1,
                detail: String::new(),
                warning: None,
            })
            .collect()
    }
}

fn flowseal_like(id: &str, google: &str, general: &str) -> Strategy {
    let args = format!(
        "--wf-tcp=80,443 --filter-tcp=443 --hostlist=@lists/list-google.txt \
         --dpi-desync={google} --new --filter-tcp=80,443 --hostlist=@lists/list-general.txt \
         --dpi-desync={general}"
    );
    Strategy {
        id: id.into(),
        name: id.into(),
        description: String::new(),
        supported: true,
        arguments: args.split_whitespace().map(String::from).collect(),
    }
}

/// One profile for every TCP connection, like Flowseal's "general (ALT5)".
fn catch_all_like(id: &str) -> Strategy {
    Strategy {
        id: id.into(),
        name: id.into(),
        description: String::new(),
        supported: true,
        arguments: "--wf-tcp=80,443 --filter-tcp=80,443 --dpi-desync=syndata"
            .split_whitespace()
            .map(String::from)
            .collect(),
    }
}

fn service_setup(
    passes: Vec<(&'static str, Vec<&'static str>)>,
) -> (
    tempfile::TempDir,
    Arc<Mutex<FakeBackend>>,
    Arc<OperationManager>,
    ServiceProbes,
) {
    let data = tempfile::tempdir().unwrap();
    let mut fake = FakeBackend::new(false);
    fake.catalog = Some(vec![
        flowseal_like("a", "split", "fake"),
        flowseal_like("b", "fake", "split"),
        flowseal_like("c", "disorder", "disorder"),
    ]);
    let backend = Arc::new(Mutex::new(fake));
    let state = Arc::new(OperationManager::new(data.path().into()));
    let probes = ServiceProbes {
        backend: backend.clone(),
        passes,
        no_internet: vec![],
        seen: SyncMutex::new(vec![]),
    };
    (data, backend, state, probes)
}

#[tokio::test]
async fn services_fixed_by_different_strategies_get_a_composite() {
    // a fixes Discord, b fixes YouTube, c is never reached.
    let (_data, backend, state, probes) = service_setup(vec![
        ("a", vec!["discord"]),
        ("b", vec!["youtube"]),
        ("composite", vec!["youtube", "discord"]),
    ]);
    selector::auto_select(&state, &backend, &probes, None)
        .await
        .unwrap();
    assert_eq!(
        *probes.seen.lock().unwrap(),
        ["off", "a", "b", "composite", "composite"],
        "stops scanning once every service has a strategy"
    );
    assert_eq!(
        state.operation.lock().await.winner.as_deref(),
        Some("composite")
    );
    let backend = backend.lock().await;
    assert!(backend.running);
    assert!(
        backend
            .events
            .contains(&"composite:основа a; YouTube: b".to_string()),
        "{:?}",
        backend.events
    );
}

#[tokio::test]
async fn catch_all_winner_becomes_the_composite_base() {
    // a fixes Discord; b, with one profile for all TCP, fixes YouTube. b has
    // no YouTube profile to lend, so a cannot be the base: b is, with a's
    // profiles for Discord in front of its catch-all one.
    let (_data, backend, state, probes) = service_setup(vec![
        ("a", vec!["discord"]),
        ("b", vec!["youtube"]),
        ("composite", vec!["youtube", "discord"]),
    ]);
    backend.lock().await.catalog = Some(vec![
        flowseal_like("a", "split", "fake"),
        catch_all_like("b"),
    ]);
    selector::auto_select(&state, &backend, &probes, None)
        .await
        .unwrap();
    assert_eq!(
        state.operation.lock().await.winner.as_deref(),
        Some("composite")
    );
    let backend = backend.lock().await;
    assert!(
        backend
            .events
            .contains(&"composite:основа b; Discord API: a".to_string()),
        "{:?}",
        backend.events
    );
}

#[tokio::test]
async fn failing_composite_restores_the_previous_composite() {
    let (data, backend, state, probes) = service_setup(vec![
        ("a", vec!["discord"]),
        ("b", vec!["youtube"]),
        ("composite", vec!["youtube"]),
    ]);
    assert!(
        selector::auto_select(&state, &backend, &probes, None)
            .await
            .is_err()
    );
    let backend = backend.lock().await;
    assert_eq!(backend.active, "original");
    assert!(!backend.running);
    assert_eq!(backend.events.last().unwrap(), "strategy:original");
    assert!(backend.events.contains(&"composite:none".to_string()));
    assert!(!data.path().join("selection-recovery.json").exists());
}

#[tokio::test]
async fn composite_that_breaks_what_worked_without_bypass_is_rolled_back() {
    // The composite fixes YouTube and Discord but the plain internet check,
    // which passed without bypass, fails with it.
    let (_data, backend, state, mut probes) = service_setup(vec![
        ("a", vec!["discord"]),
        ("b", vec!["youtube"]),
        ("composite", vec!["youtube", "discord"]),
    ]);
    probes.no_internet = vec!["composite"];
    assert!(
        selector::auto_select(&state, &backend, &probes, None)
            .await
            .is_err()
    );
    let fake = backend.lock().await;
    assert_eq!(fake.active, "original");
    assert!(!fake.running);
    assert!(fake.events.contains(&"composite:none".to_string()));
}

#[tokio::test]
async fn service_nothing_fixes_is_named_and_the_rest_is_kept() {
    // Only YouTube can be fixed; Discord fails with every strategy.
    let (_data, backend, state, probes) = service_setup(vec![("b", vec!["youtube"])]);
    selector::auto_select(&state, &backend, &probes, None)
        .await
        .unwrap();
    // All three tried, then b alone is confirmed twice (nothing to combine).
    assert_eq!(
        *probes.seen.lock().unwrap(),
        ["off", "a", "b", "c", "b", "b"]
    );
    let op = state.operation.lock().await;
    assert_eq!(op.winner.as_deref(), Some("b"));
    let notice = op.notice.as_deref().unwrap();
    assert!(
        notice.contains("Не помогла ни одна стратегия: discord"),
        "{notice}"
    );
}

#[tokio::test]
async fn repair_swaps_only_the_broken_service_into_the_running_strategy() {
    // "a" runs; YouTube broke, Discord still works. b fixes YouTube.
    let (_data, backend, state, probes) = service_setup(vec![
        ("a", vec!["discord"]),
        ("b", vec!["youtube"]),
        ("composite", vec!["youtube", "discord"]),
    ]);
    {
        let mut fake = backend.lock().await;
        fake.active = "a".into();
        fake.running = true;
    }
    let focus = ["youtube".to_string()].into_iter().collect();
    selector::auto_select(&state, &backend, &probes, Some(focus))
        .await
        .unwrap();
    assert_eq!(
        *probes.seen.lock().unwrap(),
        ["a", "b", "composite", "composite"],
        "no run without bypass, the running strategy is not retried"
    );
    assert_eq!(
        state.operation.lock().await.winner.as_deref(),
        Some("composite")
    );
    assert!(
        backend
            .lock()
            .await
            .events
            .contains(&"composite:основа a; YouTube: b".to_string())
    );
}

#[tokio::test]
async fn repair_that_breaks_a_working_service_is_rolled_back() {
    let (_data, backend, state, probes) = service_setup(vec![
        ("a", vec!["discord"]),
        ("b", vec!["youtube"]),
        // The composite fixes YouTube but loses Discord.
        ("composite", vec!["youtube"]),
    ]);
    {
        let mut fake = backend.lock().await;
        fake.active = "a".into();
        fake.running = true;
    }
    let focus = ["youtube".to_string()].into_iter().collect();
    assert!(
        selector::auto_select(&state, &backend, &probes, Some(focus))
            .await
            .is_err()
    );
    let fake = backend.lock().await;
    assert_eq!(fake.active, "a");
    assert!(fake.running);
}

/// Every round waits for the check timeout, as with a DPI stall.
/// Without bypass the check fails, with any strategy it passes; what the
/// strict checks say depends on the strategy.
struct StrictProbes {
    backend: Arc<Mutex<FakeBackend>>,
    /// Strict results per strategy; one not listed passes both.
    strict: Vec<(&'static str, [bool; 2])>,
}
fn result(id: &str, ok: bool) -> ProbeResult {
    ProbeResult {
        id: id.into(),
        name: id.into(),
        protocol: "TCP".into(),
        ok,
        latency_ms: 1,
        detail: String::new(),
        warning: None,
    }
}
impl Probes for StrictProbes {
    async fn run(&self) -> Vec<ProbeResult> {
        vec![result("test", self.backend.lock().await.running)]
    }
    async fn thorough(&self) -> Vec<ProbeResult> {
        let active = self.backend.lock().await.active.clone();
        let ok = self
            .strict
            .iter()
            .find(|(id, _)| *id == active)
            .map_or([true; 2], |(_, ok)| *ok);
        vec![result("video", ok[0]), result("page", ok[1])]
    }
}

async fn strict_selection(
    strict: Vec<(&'static str, [bool; 2])>,
) -> (Arc<Mutex<FakeBackend>>, Arc<OperationManager>) {
    let (_data, backend, state, _) = setup(false, &[], 0);
    let probes = StrictProbes {
        backend: backend.clone(),
        strict,
    };
    selector::auto_select(&state, &backend, &probes, None)
        .await
        .unwrap();
    (backend, state)
}

#[tokio::test]
async fn green_strategy_that_fails_the_strict_checks_is_passed_over() {
    let (backend, state) = strict_selection(vec![("candidate-1", [false, true])]).await;
    let op = state.operation.lock().await;
    assert_eq!(op.winner.as_deref(), Some("candidate-2"));
    assert!(!op.notice.as_ref().unwrap().contains("как в браузере"));
    assert_eq!(backend.lock().await.active, "candidate-2");
}

#[tokio::test]
async fn best_green_strategy_is_kept_when_none_passes_the_strict_checks() {
    let (backend, state) = strict_selection(vec![
        ("candidate-1", [false, false]),
        ("candidate-2", [false, true]),
    ])
    .await;
    let op = state.operation.lock().await;
    assert_eq!(op.winner.as_deref(), Some("candidate-2"));
    let notice = op.notice.as_ref().unwrap();
    assert!(notice.contains("(не прошло: video)"), "{notice}");
    assert_eq!(op.results.len(), 1, "only the shown checks are reported");
    let backend = backend.lock().await;
    assert!(backend.running);
    assert_eq!(backend.active, "candidate-2");
}

#[tokio::test]
async fn first_of_equally_doubtful_strategies_is_started_again() {
    let (backend, state) = strict_selection(vec![
        ("candidate-1", [true, false]),
        ("candidate-2", [false, true]),
    ])
    .await;
    assert_eq!(
        state.operation.lock().await.winner.as_deref(),
        Some("candidate-1")
    );
    let backend = backend.lock().await;
    assert!(backend.running);
    assert_eq!(backend.active, "candidate-1");
}

/// Sites open whenever `sites` says so; video only in the listed modes.
struct VideoProbes {
    backend: Arc<Mutex<FakeBackend>>,
    sites_without_bypass: bool,
    video_modes_that_work: Vec<&'static str>,
}
impl VideoProbes {
    async fn video_ok(&self) -> bool {
        let backend = self.backend.lock().await;
        backend.running && self.video_modes_that_work.contains(&backend.mode)
    }
}
impl Probes for VideoProbes {
    async fn run(&self) -> Vec<ProbeResult> {
        let ok = self.sites_without_bypass || self.backend.lock().await.running;
        vec![result("test", ok)]
    }
    async fn thorough(&self) -> Vec<ProbeResult> {
        vec![
            result(VIDEO_CHECK, self.video_ok().await),
            result("page", true),
        ]
    }
    async fn video(&self) -> Option<ProbeResult> {
        Some(result(VIDEO_CHECK, self.video_ok().await))
    }
}

async fn video_selection(
    sites_without_bypass: bool,
    video_modes_that_work: Vec<&'static str>,
) -> (Arc<Mutex<FakeBackend>>, Arc<OperationManager>) {
    let (data, backend, state, _) = setup(false, &[], 0);
    {
        let mut backend = backend.lock().await;
        backend.modes = vec!["first", "second", "disabled"];
        backend.mode = "first";
    }
    let probes = VideoProbes {
        backend: backend.clone(),
        sites_without_bypass,
        video_modes_that_work,
    };
    selector::auto_select(&state, &backend, &probes, None)
        .await
        .unwrap();
    drop(data);
    (backend, state)
}

#[tokio::test]
async fn video_mode_is_switched_when_the_video_server_fails() {
    let (backend, state) = video_selection(false, vec!["second"]).await;
    let op = state.operation.lock().await;
    assert_eq!(op.winner.as_deref(), Some("candidate-1"));
    let notice = op.notice.as_ref().unwrap();
    assert!(notice.contains("переключён на «second»"), "{notice}");
    assert!(!notice.contains("не прошло"), "{notice}");
    let backend = backend.lock().await;
    assert!(backend.running);
    assert_eq!(backend.mode, "second");
    assert_eq!(backend.events.last().unwrap(), "keep:second");
}

#[tokio::test]
async fn video_mode_stays_when_no_mode_helps() {
    let (backend, state) = video_selection(false, vec![]).await;
    let op = state.operation.lock().await;
    assert_eq!(op.winner.as_deref(), Some("candidate-1"));
    assert!(op.notice.as_ref().unwrap().contains("не прошло"));
    let backend = backend.lock().await;
    assert_eq!(backend.mode, "first");
    let events = &backend.events;
    assert!(!events.iter().any(|e| e.starts_with("keep:")), "{events:?}");
    // The other modes once; later only "disabled", which depends on the strategy.
    let tried = |mode: &str| events.iter().filter(|e| *e == mode).count();
    assert_eq!(tried("mode:second"), 1, "{events:?}");
    assert_eq!(tried("mode:disabled"), 2, "{events:?}");
}

#[tokio::test]
async fn blocked_video_alone_is_enough_to_select() {
    let (backend, state) = video_selection(true, vec!["first"]).await;
    assert_eq!(
        state.operation.lock().await.winner.as_deref(),
        Some("candidate-1")
    );
    assert!(backend.lock().await.running);
}

#[tokio::test]
async fn bypass_stays_off_when_nothing_helps_the_video() {
    let (backend, state) = video_selection(true, vec![]).await;
    let op = state.operation.lock().await;
    assert_eq!(op.winner, None);
    assert!(
        op.notice
            .as_ref()
            .unwrap()
            .contains("видеосервер YouTube не отвечает")
    );
    let backend = backend.lock().await;
    assert!(!backend.running);
    assert_eq!(backend.active, "original");
    assert_eq!(backend.mode, "first");
}

struct VpnProbes;
impl Probes for VpnProbes {
    async fn run(&self) -> Vec<ProbeResult> {
        panic!("nothing is checked through a VPN")
    }
    fn vpn(&self) -> Option<Vpn> {
        Some(Vpn {
            tunnel: "WireGuard Tunnel".into(),
            around: None,
        })
    }
}

#[tokio::test]
async fn selection_through_a_vpn_changes_nothing() {
    let (data, backend, state, _) = setup(true, &[], 0);
    let error = selector::auto_select(&state, &backend, &VpnProbes, None)
        .await
        .unwrap_err()
        .to_string();
    assert!(error.contains("WireGuard Tunnel"), "{error}");
    assert!(backend.lock().await.events.is_empty());
    assert!(!data.path().join("selection-recovery.json").exists());
}

/// A VPN the checks can go past; with a kill switch nothing passes there.
struct AroundProbes {
    backend: Arc<Mutex<FakeBackend>>,
    kill_switch: bool,
}
impl Probes for AroundProbes {
    async fn run(&self) -> Vec<ProbeResult> {
        let running = self.backend.lock().await.running;
        vec![
            result("internet", !self.kill_switch),
            result("test", running && !self.kill_switch),
        ]
    }
    fn vpn(&self) -> Option<Vpn> {
        Some(Vpn {
            tunnel: "sing-tun Tunnel".into(),
            around: Some(zapret_core::probe::Route::Source(
                std::net::Ipv4Addr::new(192, 0, 2, 5).into(),
            )),
        })
    }
}

#[tokio::test]
async fn selection_goes_past_a_vpn_and_says_so() {
    let (_data, backend, state, _) = setup(false, &[], 0);
    let probes = AroundProbes {
        backend: backend.clone(),
        kill_switch: false,
    };
    selector::auto_select(&state, &backend, &probes, None)
        .await
        .unwrap();
    let op = state.operation.lock().await;
    assert_eq!(op.winner.as_deref(), Some("candidate-1"));
    let notice = op.notice.as_deref().unwrap();
    assert!(notice.contains("мимо VPN (sing-tun Tunnel)"), "{notice}");
}

#[tokio::test]
async fn vpn_kill_switch_stops_selection_and_restores() {
    let (data, backend, state, _) = setup(true, &[], 0);
    let probes = AroundProbes {
        backend: backend.clone(),
        kill_switch: true,
    };
    let error = selector::auto_select(&state, &backend, &probes, None)
        .await
        .unwrap_err()
        .to_string();
    assert!(error.contains("не пускает соединения мимо себя"), "{error}");
    let backend = backend.lock().await;
    assert!(backend.running);
    assert_eq!(backend.active, "original");
    assert!(!data.path().join("selection-recovery.json").exists());
}

struct StalledProbes;
impl Probes for StalledProbes {
    async fn run(&self) -> Vec<ProbeResult> {
        tokio::time::sleep(std::time::Duration::from_secs(7)).await;
        vec![ProbeResult {
            id: "test".into(),
            name: "test".into(),
            protocol: "TCP".into(),
            ok: false,
            latency_ms: 7000,
            detail: String::new(),
            warning: None,
        }]
    }
}

#[tokio::test(start_paused = true)]
async fn selection_stops_taking_candidates_to_finish_within_three_minutes() {
    let data = tempfile::tempdir().unwrap();
    let mut fake = FakeBackend::new(true);
    fake.catalog = Some(
        (1..=30)
            .map(|i| Strategy {
                id: format!("candidate-{i}"),
                name: format!("candidate-{i}"),
                description: String::new(),
                supported: true,
                arguments: vec!["--test".into()],
            })
            .collect(),
    );
    let backend = Arc::new(Mutex::new(fake));
    let state = Arc::new(OperationManager::new(data.path().into()));
    let started = tokio::time::Instant::now();
    let error = selector::auto_select(&state, &backend, &StalledProbes, None)
        .await
        .unwrap_err()
        .to_string();
    let took = started.elapsed();
    assert!(took < std::time::Duration::from_secs(180), "took {took:?}");
    // Baseline at 0-7 s, then one 7 s round per candidate until 140 s.
    assert!(
        error.contains("Подбор ограничен 3 минутами: проверено 19 из 30 стратегий."),
        "{error}"
    );
    assert_eq!(backend.lock().await.active, "original");
    assert!(backend.lock().await.running);
}

#[tokio::test]
async fn a_driver_that_cannot_start_ends_selection_at_once() {
    let (data, backend, state, probes) = setup(true, &[false], 0);
    // A third candidate that would never be reached.
    backend.lock().await.catalog = Some(
        ["candidate-1", "candidate-2", "candidate-3"]
            .iter()
            .map(|id| Strategy {
                id: id.to_string(),
                name: id.to_string(),
                description: String::new(),
                supported: true,
                arguments: vec!["--test".into()],
            })
            .collect(),
    );
    backend.lock().await.driver_broken = true;
    let error = selector::auto_select(&state, &backend, &probes, None)
        .await
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("Драйвер WinDivert не запускается"),
        "{error}"
    );
    assert!(error.ends_with("[WD-DISABLED]"), "{error}");
    // The second candidate confirms it is the driver, not a fluke.
    let events = backend.lock().await.events.clone();
    assert!(
        events.iter().any(|e| e == "enable:candidate-2"),
        "{events:?}"
    );
    assert!(
        !events.iter().any(|e| e == "enable:candidate-3"),
        "{events:?}"
    );
    assert_eq!(backend.lock().await.active, "original");
    assert!(backend.lock().await.running);
    assert!(!data.path().join("selection-recovery.json").exists());
}
