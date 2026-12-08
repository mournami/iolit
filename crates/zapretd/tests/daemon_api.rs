use anyhow::Result;
use std::{path::Path, sync::Arc};
use tokio::sync::Mutex;
use zapret_core::{api::*, ipc::MAX_MESSAGE};
use zapretd::{
    engine::{Engine, EngineState},
    operation::OperationManager,
    service::{Controller, Daemon},
};

#[derive(Default)]
struct TestEngine {
    running: bool,
}
impl Engine for TestEngine {
    const PLATFORM: &'static str = "test";
    const NAME: &'static str = "test engine";
    const CAPABILITIES: Capabilities = Capabilities {
        tcp: true,
        udp: true,
        ipv6: false,
        packet_injection: false,
    };
    async fn start(&mut self, _: &Strategy, _: &Path, _: &Path) -> Result<()> {
        self.running = true;
        Ok(())
    }
    fn stop(&mut self) -> Result<()> {
        self.running = false;
        Ok(())
    }
    fn is_ready(&mut self) -> Result<EngineState> {
        Ok(EngineState {
            running: self.running,
            uptime_secs: 0,
            warnings: vec!["192.0.2.4 private.example".into()],
        })
    }
    fn cleanup(&mut self) -> Result<()> {
        self.stop()
    }
}

#[tokio::test]
async fn commands_preserve_preferences_busy_gate_and_report_privacy() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("bundle");
    let data = dir.path().join("data");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(
        root.join("strategies.json"),
        serde_json::to_vec(&vec![Strategy {
            id: "general".into(),
            name: "General".into(),
            description: String::new(),
            supported: true,
            arguments: vec!["--test".into()],
        }])
        .unwrap(),
    )
    .unwrap();
    let controller = Controller::new(root.clone(), data.clone(), TestEngine::default()).unwrap();
    let daemon = Daemon {
        controller: Arc::new(Mutex::new(controller)),
        operations: Arc::new(OperationManager::new(data.clone())),
        telegram: Arc::new(zapretd::telegram::Manager::new(data.clone())),
    };
    let DaemonResponse::Snapshot(initial) = daemon.dispatch(DaemonCommand::Snapshot).await.unwrap()
    else {
        panic!()
    };
    assert!(!initial.service.running);
    assert!(!data.join("enabled").exists());
    daemon.dispatch(DaemonCommand::Enable).await.unwrap();
    assert_eq!(std::fs::read(data.join("enabled")).unwrap(), b"1");
    daemon
        .dispatch(DaemonCommand::SetStrategy {
            strategy_id: "general".into(),
        })
        .await
        .unwrap();
    assert_eq!(
        std::fs::read_to_string(data.join("strategy")).unwrap(),
        "general"
    );
    assert!(
        daemon
            .dispatch(DaemonCommand::SetStrategy {
                strategy_id: "../escape".into()
            })
            .await
            .is_err()
    );
    assert!(
        daemon
            .dispatch(DaemonCommand::AddDomain {
                domain: "example.com\n--debug".into()
            })
            .await
            .is_err()
    );
    daemon
        .dispatch(DaemonCommand::AddDomain {
            domain: "private.example".into(),
        })
        .await
        .unwrap();
    std::fs::write(data.join("engine.log"), "192.0.2.4 private.example raw log").unwrap();
    daemon.operations.operation.lock().await.results = vec![ProbeResult {
        id: "youtube".into(),
        name: "private.example".into(),
        protocol: "TCP".into(),
        ok: false,
        latency_ms: 1,
        detail: "192.0.2.4 private.example".into(),
        warning: None,
    }];
    let report =
        serde_json::to_string(&daemon.dispatch(DaemonCommand::Report).await.unwrap()).unwrap();
    assert!(!report.contains("192.0.2.4"));
    assert!(!report.contains("private.example"));
    assert!(!report.contains("raw log"));
    assert!(report.contains("youtube"));
    assert!(report.len() < MAX_MESSAGE);
    let _gate = daemon.operations.gate.lock().await;
    assert!(daemon.dispatch(DaemonCommand::Disable).await.is_err());
    assert!(daemon.dispatch(DaemonCommand::Snapshot).await.is_ok());
    assert!(
        daemon
            .dispatch(DaemonCommand::CancelOperation)
            .await
            .is_ok()
    );
    drop(_gate);
    daemon.dispatch(DaemonCommand::Disable).await.unwrap();
    assert_eq!(std::fs::read(data.join("enabled")).unwrap(), b"0");
    // Disabling still stops the engine when persisting the preference fails.
    daemon.dispatch(DaemonCommand::Enable).await.unwrap();
    std::fs::remove_file(data.join("enabled")).unwrap();
    std::fs::create_dir(data.join("enabled")).unwrap();
    assert!(daemon.dispatch(DaemonCommand::Disable).await.is_err());
    let DaemonResponse::Snapshot(final_state) =
        daemon.dispatch(DaemonCommand::Snapshot).await.unwrap()
    else {
        panic!()
    };
    assert!(!final_state.service.running);
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
#[tokio::test]
async fn unsupported_platform_never_reports_engine_success() {
    use zapretd::engine::UnsupportedEngine;
    let mut engine = UnsupportedEngine;
    let s = Strategy {
        id: "test".into(),
        name: String::new(),
        description: String::new(),
        supported: true,
        arguments: vec![],
    };
    assert!(
        engine
            .start(&s, Path::new("."), Path::new("."))
            .await
            .is_err()
    );
    assert!(engine.is_ready().is_err());
    assert!(engine.stop().is_err());
    assert!(engine.cleanup().is_err());
    assert!(
        zapret_core::ipc::request_command::<Snapshot>(DaemonCommand::Snapshot)
            .await
            .is_err()
    );
}

/// A rejected Linux strategy must leave the engine stopped.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn linux_rejects_invalid_strategy_without_starting() {
    use zapretd::engine::nfqws::Nfqws;
    let mut engine = Nfqws::default();
    let s = Strategy {
        id: "test".into(),
        name: String::new(),
        description: String::new(),
        supported: true,
        arguments: vec![],
    };
    assert!(
        engine
            .start(&s, Path::new("."), Path::new("."))
            .await
            .is_err()
    );
    assert!(!engine.is_ready().unwrap().running);
    let caps = Nfqws::CAPABILITIES;
    assert!(caps.tcp && caps.udp && caps.ipv6 && caps.packet_injection);
}

/// Counts engine starts so tests can tell an engine restart apart.
struct CountingEngine {
    running: bool,
    starts: Arc<std::sync::atomic::AtomicUsize>,
}
impl Engine for CountingEngine {
    const PLATFORM: &'static str = "test";
    const NAME: &'static str = "counting engine";
    const CAPABILITIES: Capabilities = Capabilities {
        tcp: true,
        udp: true,
        ipv6: false,
        packet_injection: false,
    };
    async fn start(&mut self, _: &Strategy, _: &Path, _: &Path) -> Result<()> {
        self.starts
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.running = true;
        Ok(())
    }
    fn stop(&mut self) -> Result<()> {
        self.running = false;
        Ok(())
    }
    fn is_ready(&mut self) -> Result<EngineState> {
        Ok(EngineState {
            running: self.running,
            uptime_secs: 0,
            warnings: vec![],
        })
    }
    fn cleanup(&mut self) -> Result<()> {
        self.stop()
    }
}

#[tokio::test]
async fn user_domains_are_listed_removed_and_applied_without_restart() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("bundle");
    let data = dir.path().join("data");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(
        root.join("strategies.json"),
        serde_json::to_vec(&vec![Strategy {
            id: "general".into(),
            name: "General".into(),
            description: String::new(),
            supported: true,
            arguments: vec!["--test".into()],
        }])
        .unwrap(),
    )
    .unwrap();
    let starts = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let engine = CountingEngine {
        running: false,
        starts: starts.clone(),
    };
    let daemon = Daemon {
        controller: Arc::new(Mutex::new(
            Controller::new(root, data.clone(), engine).unwrap(),
        )),
        operations: Arc::new(OperationManager::new(data.clone())),
        telegram: Arc::new(zapretd::telegram::Manager::new(data.clone())),
    };
    let domains = || async {
        match daemon.dispatch(DaemonCommand::Domains).await.unwrap() {
            DaemonResponse::Domains(list) => list,
            other => panic!("{other:?}"),
        }
    };
    assert!(domains().await.is_empty());
    daemon.dispatch(DaemonCommand::Enable).await.unwrap();
    for domain in ["Example.com", "пример.рф", "example.com."] {
        daemon
            .dispatch(DaemonCommand::AddDomain {
                domain: domain.into(),
            })
            .await
            .unwrap();
    }
    // winws reloads the changed file itself; a restart would drop bypass.
    assert_eq!(starts.load(std::sync::atomic::Ordering::SeqCst), 1);
    assert_eq!(
        std::fs::read_to_string(data.join("user-domains.txt")).unwrap(),
        "example.com\nxn--e1afmkfd.xn--p1ai\n"
    );
    assert_eq!(domains().await, ["example.com", "пример.рф"]);
    daemon
        .dispatch(DaemonCommand::RemoveDomain {
            domain: "ПРИМЕР.РФ".into(),
        })
        .await
        .unwrap();
    assert_eq!(domains().await, ["example.com"]);
    for bad in ["missing.example", "example.com\n--debug"] {
        assert!(
            daemon
                .dispatch(DaemonCommand::RemoveDomain { domain: bad.into() })
                .await
                .is_err(),
            "{bad}"
        );
    }
    daemon
        .dispatch(DaemonCommand::RemoveDomain {
            domain: "example.com".into(),
        })
        .await
        .unwrap();
    assert_eq!(
        std::fs::read_to_string(data.join("user-domains.txt")).unwrap(),
        ""
    );
    assert_eq!(starts.load(std::sync::atomic::Ordering::SeqCst), 1);
}

#[tokio::test]
async fn doctor_reports_a_broken_engine_and_missing_files() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("bundle");
    let data = dir.path().join("data");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(
        root.join("strategies.json"),
        serde_json::to_vec(&vec![Strategy {
            id: "general".into(),
            name: "General".into(),
            description: String::new(),
            supported: true,
            arguments: vec!["--test".into()],
        }])
        .unwrap(),
    )
    .unwrap();
    std::fs::create_dir_all(&data).unwrap();
    // Turned on earlier, but the engine is not running now.
    std::fs::write(data.join("enabled"), b"1").unwrap();
    let daemon = Daemon {
        controller: Arc::new(Mutex::new(
            Controller::new(root, data.clone(), TestEngine::default()).unwrap(),
        )),
        operations: Arc::new(OperationManager::new(data.clone())),
        telegram: Arc::new(zapretd::telegram::Manager::new(data.clone())),
    };
    let DaemonResponse::Doctor(result) = daemon.dispatch(DaemonCommand::Doctor).await.unwrap()
    else {
        panic!("not a Doctor result");
    };
    let find = |name: &str| result.checks.iter().find(|c| c.name == name).unwrap();
    assert!(find("Системная служба").ok);
    assert!(!find("Движок").ok);
    assert!(!find("Файлы движка").ok);
    assert!(find("Другие программы обхода").ok);
}

#[tokio::test]
async fn composite_strategy_survives_a_service_restart() {
    use zapretd::selector::Backend;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("bundle");
    let data = dir.path().join("data");
    std::fs::create_dir_all(&root).unwrap();
    let general = Strategy {
        id: "general".into(),
        name: "General".into(),
        description: String::new(),
        supported: true,
        arguments: vec!["--test".into()],
    };
    std::fs::write(
        root.join("strategies.json"),
        serde_json::to_vec(&vec![general.clone()]).unwrap(),
    )
    .unwrap();
    let mut controller =
        Controller::new(root.clone(), data.clone(), TestEngine::default()).unwrap();
    let composite = Strategy {
        id: zapret_core::composite::ID.into(),
        name: zapret_core::composite::NAME.into(),
        description: "основа general".into(),
        ..general.clone()
    };
    // A file with a bad argument is refused, not stored.
    let bad = Strategy {
        arguments: vec!["rm -rf".into()],
        ..composite.clone()
    };
    assert!(controller.set_composite(Some(bad)).is_err());
    controller.set_composite(Some(composite)).unwrap();
    controller.set_strategy("composite").await.unwrap();
    drop(controller);
    let mut controller = Controller::new(root, data.clone(), TestEngine::default()).unwrap();
    assert_eq!(controller.status().unwrap().strategy, "composite");
    assert_eq!(controller.strategies().unwrap().len(), 2);
    controller.set_composite(None).unwrap();
    assert!(!data.join("composite.json").exists());
}

#[tokio::test]
async fn update_app_only_when_a_download_waits() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("bundle");
    let data = dir.path().join("data");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(
        root.join("strategies.json"),
        serde_json::to_vec(&vec![Strategy {
            id: "general".into(),
            name: "General".into(),
            description: String::new(),
            supported: true,
            arguments: vec!["--test".into()],
        }])
        .unwrap(),
    )
    .unwrap();
    let controller = Controller::new(root, data.clone(), TestEngine::default()).unwrap();
    let daemon = Daemon {
        controller: Arc::new(Mutex::new(controller)),
        operations: Arc::new(OperationManager::new(data.clone())),
        telegram: Arc::new(zapretd::telegram::Manager::new(data.clone())),
    };
    assert!(daemon.dispatch(DaemonCommand::UpdateApp).await.is_err());

    daemon.operations.app.lock().await.available = Some("0.2.0".into());
    {
        let _selection = daemon.operations.gate.lock().await;
        assert!(daemon.dispatch(DaemonCommand::UpdateApp).await.is_err());
    }
    daemon.dispatch(DaemonCommand::UpdateApp).await.unwrap();
    tokio::time::timeout(
        std::time::Duration::from_secs(1),
        daemon.operations.install_app.notified(),
    )
    .await
    .unwrap();
    let DaemonResponse::Snapshot(snapshot) =
        daemon.dispatch(DaemonCommand::Snapshot).await.unwrap()
    else {
        panic!()
    };
    assert_eq!(snapshot.app.available.as_deref(), Some("0.2.0"));

    // The window asks for a check when it opens; an AppImage window says so.
    daemon
        .dispatch(DaemonCommand::CheckAppUpdate { appimage: true })
        .await
        .unwrap();
    tokio::time::timeout(
        std::time::Duration::from_secs(1),
        daemon.operations.check_app.notified(),
    )
    .await
    .unwrap();
    assert!(
        daemon
            .operations
            .appimage_window
            .load(std::sync::atomic::Ordering::Acquire)
    );
}

fn two_strategy_daemon(dir: &Path) -> (Daemon<TestEngine>, std::path::PathBuf) {
    let root = dir.join("bundle");
    let data = dir.join("data");
    std::fs::create_dir_all(&root).unwrap();
    let strategy = |id: &str| Strategy {
        id: id.into(),
        name: id.into(),
        description: String::new(),
        supported: true,
        arguments: vec!["--test".into()],
    };
    std::fs::write(
        root.join("strategies.json"),
        serde_json::to_vec(&vec![strategy("general"), strategy("alt")]).unwrap(),
    )
    .unwrap();
    let controller = Controller::new(root, data.clone(), TestEngine::default()).unwrap();
    let daemon = Daemon {
        controller: Arc::new(Mutex::new(controller)),
        operations: Arc::new(OperationManager::new(data.clone())),
        telegram: Arc::new(zapretd::telegram::Manager::new(data.clone())),
    };
    (daemon, data)
}

async fn busy(daemon: &Daemon<TestEngine>) -> bool {
    let DaemonResponse::Snapshot(s) = daemon.dispatch(DaemonCommand::Snapshot).await.unwrap()
    else {
        panic!()
    };
    s.operation.busy
}

#[tokio::test]
async fn first_enable_starts_a_selection_once() {
    let dir = tempfile::tempdir().unwrap();
    let (daemon, data) = two_strategy_daemon(dir.path());
    daemon.dispatch(DaemonCommand::Enable).await.unwrap();
    assert_eq!(std::fs::read(data.join("enabled")).unwrap(), b"1");
    assert!(data.join("first-selection").exists());
    assert!(
        busy(&daemon).await,
        "the first enable must start a selection"
    );
    daemon
        .dispatch(DaemonCommand::CancelOperation)
        .await
        .unwrap();

    // Never a second time, even when that selection was cancelled.
    let again = tempfile::tempdir().unwrap();
    let (daemon, data) = two_strategy_daemon(again.path());
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(data.join("first-selection"), b"1").unwrap();
    std::fs::write(data.join("strategy-engine"), "winws").unwrap();
    daemon.dispatch(DaemonCommand::Enable).await.unwrap();
    assert!(!busy(&daemon).await);
}

#[tokio::test]
async fn enable_after_a_chosen_strategy_does_not_select() {
    let dir = tempfile::tempdir().unwrap();
    let (daemon, data) = two_strategy_daemon(dir.path());
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(data.join("strategy"), "alt").unwrap();
    std::fs::write(data.join("strategy-engine"), "winws").unwrap();
    daemon.dispatch(DaemonCommand::Enable).await.unwrap();
    assert!(!busy(&daemon).await);
    assert!(!data.join("first-selection").exists());
}

/// Flowseal 2.0 kept the 1.x names for other strategies: a choice made for
/// another engine, or before the engine was recorded, is selected again once.
#[tokio::test]
async fn a_strategy_chosen_for_another_engine_is_selected_again_once() {
    for saved in [None, Some("winws2")] {
        let dir = tempfile::tempdir().unwrap();
        let (daemon, data) = two_strategy_daemon(dir.path());
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(data.join("strategy"), "alt").unwrap();
        if let Some(engine) = saved {
            std::fs::write(data.join("strategy-engine"), engine).unwrap();
        }
        daemon.dispatch(DaemonCommand::Enable).await.unwrap();
        assert!(
            busy(&daemon).await,
            "saved engine {saved:?} must select again"
        );
        // Recorded at the start, so a cancelled selection is not repeated.
        assert_eq!(
            std::fs::read(data.join("strategy-engine")).unwrap(),
            b"winws"
        );
        daemon
            .dispatch(DaemonCommand::CancelOperation)
            .await
            .unwrap();
        while busy(&daemon).await {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        daemon.dispatch(DaemonCommand::Disable).await.unwrap();
        daemon.dispatch(DaemonCommand::Enable).await.unwrap();
        assert!(!busy(&daemon).await);
    }
}

#[tokio::test]
async fn choosing_a_strategy_records_its_engine() {
    let dir = tempfile::tempdir().unwrap();
    let (daemon, data) = two_strategy_daemon(dir.path());
    daemon
        .dispatch(DaemonCommand::SetStrategy {
            strategy_id: "alt".into(),
        })
        .await
        .unwrap();
    assert_eq!(
        std::fs::read(data.join("strategy-engine")).unwrap(),
        b"winws"
    );
    daemon.dispatch(DaemonCommand::Enable).await.unwrap();
    assert!(!busy(&daemon).await);
}

/// Remembers what the engine was started with; refuses `--broken`.
struct RecordingEngine {
    running: bool,
    last: Arc<std::sync::Mutex<Vec<String>>>,
}
impl Engine for RecordingEngine {
    const PLATFORM: &'static str = "test";
    const NAME: &'static str = "recording engine";
    const CAPABILITIES: Capabilities = Capabilities {
        tcp: true,
        udp: true,
        ipv6: false,
        packet_injection: false,
    };
    async fn start(&mut self, s: &Strategy, _: &Path, _: &Path) -> Result<()> {
        anyhow::ensure!(!s.arguments.iter().any(|a| a == "--broken"), "refused");
        *self.last.lock().unwrap() = s.arguments.clone();
        self.running = true;
        Ok(())
    }
    fn stop(&mut self) -> Result<()> {
        self.running = false;
        Ok(())
    }
    fn is_ready(&mut self) -> Result<EngineState> {
        Ok(EngineState {
            running: self.running,
            uptime_secs: 0,
            warnings: vec![],
        })
    }
    fn cleanup(&mut self) -> Result<()> {
        self.stop()
    }
}

#[tokio::test]
async fn youtube_video_mode_is_applied_kept_and_reverted() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("bundle");
    let data = dir.path().join("data");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(
        root.join("strategies.json"),
        serde_json::to_vec(&vec![Strategy {
            id: "general".into(),
            name: "General".into(),
            description: String::new(),
            supported: true,
            arguments: vec!["--name=WS".into(), "--a".into()],
        }])
        .unwrap(),
    )
    .unwrap();
    std::fs::write(
        root.join("youtube-ws.json"),
        r#"{"schema":1,"default":"a","modes":[
            {"id":"a","options":[],"profile":["--name=WS","--a"]},
            {"id":"b","options":[],"profile":["--name=WS","--b"]},
            {"id":"bad","options":[],"profile":["--name=WS","--broken"]}]}"#,
    )
    .unwrap();
    let last = Arc::new(std::sync::Mutex::new(Vec::new()));
    let daemon = |last: &Arc<std::sync::Mutex<Vec<String>>>| {
        let engine = RecordingEngine {
            running: false,
            last: last.clone(),
        };
        Daemon {
            controller: Arc::new(Mutex::new(
                Controller::new(root.clone(), data.clone(), engine).unwrap(),
            )),
            operations: Arc::new(OperationManager::new(data.clone())),
            telegram: Arc::new(zapretd::telegram::Manager::new(data.clone())),
        }
    };
    async fn mode(daemon: &Daemon<RecordingEngine>) -> String {
        let DaemonResponse::Snapshot(s) = daemon.dispatch(DaemonCommand::Snapshot).await.unwrap()
        else {
            panic!()
        };
        s.youtube_ws.unwrap().mode
    }
    let set = |mode: &str| DaemonCommand::SetYoutubeWs { mode: mode.into() };
    let first = daemon(&last);
    assert_eq!(mode(&first).await, "a");
    first.dispatch(DaemonCommand::Enable).await.unwrap();
    first.dispatch(set("b")).await.unwrap();
    assert_eq!(*last.lock().unwrap(), ["--name=WS", "--b"]);
    // A mode the engine refuses leaves the previous one running and saved.
    assert!(first.dispatch(set("bad")).await.is_err());
    assert!(first.dispatch(set("c")).await.is_err());
    assert_eq!(mode(&first).await, "b");
    assert_eq!(*last.lock().unwrap(), ["--name=WS", "--b"]);
    drop(first);
    let again = daemon(&last);
    assert_eq!(mode(&again).await, "b");
    // Back to the default: nothing stored.
    again.dispatch(set("a")).await.unwrap();
    assert!(!data.join("youtube-ws").exists());
}
