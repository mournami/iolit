//! The service under bad conditions: damaged data files, an engine that will
//! not start or stop, a strategy bundle that is broken, and many commands at
//! once. None of these may stop the service from answering or leave it in a
//! state the window cannot show.
use anyhow::{Result, bail};
use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use tokio::sync::Mutex;
use zapret_core::api::*;
use zapretd::{
    engine::{Engine, EngineState},
    operation::OperationManager,
    service::{Controller, Daemon},
};

/// An engine whose start and stop can be made to fail from the test.
#[derive(Default, Clone)]
struct Flaky {
    running: Arc<AtomicBool>,
    fail_start: Arc<AtomicBool>,
    fail_stop: Arc<AtomicBool>,
}
impl Engine for Flaky {
    const PLATFORM: &'static str = "test";
    const NAME: &'static str = "flaky engine";
    const CAPABILITIES: Capabilities = Capabilities {
        tcp: true,
        udp: true,
        ipv6: false,
        packet_injection: false,
    };
    async fn start(&mut self, _: &Strategy, _: &Path, _: &Path) -> Result<()> {
        if self.fail_start.load(Ordering::SeqCst) {
            bail!("engine exited with code 34");
        }
        self.running.store(true, Ordering::SeqCst);
        Ok(())
    }
    fn stop(&mut self) -> Result<()> {
        if self.fail_stop.load(Ordering::SeqCst) {
            bail!("engine does not stop");
        }
        self.running.store(false, Ordering::SeqCst);
        Ok(())
    }
    fn is_ready(&mut self) -> Result<EngineState> {
        Ok(EngineState {
            running: self.running.load(Ordering::SeqCst),
            uptime_secs: 0,
            warnings: vec![],
        })
    }
    fn cleanup(&mut self) -> Result<()> {
        self.running.store(false, Ordering::SeqCst);
        Ok(())
    }
}

fn strategy(id: &str) -> Strategy {
    Strategy {
        id: id.into(),
        name: id.into(),
        description: String::new(),
        supported: true,
        arguments: vec!["--test".into()],
    }
}

fn bundle(dir: &Path) -> std::path::PathBuf {
    let root = dir.join("bundle");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(
        root.join("strategies.json"),
        serde_json::to_vec(&vec![strategy("general"), strategy("alt")]).unwrap(),
    )
    .unwrap();
    root
}

fn daemon(root: &Path, data: &Path, engine: Flaky) -> Daemon<Flaky> {
    // No first selection: it would probe the real network.
    std::fs::create_dir_all(data).unwrap();
    std::fs::write(data.join("first-selection"), b"1").unwrap();
    if !data.join("strategy-engine").exists() {
        std::fs::write(data.join("strategy-engine"), b"winws").unwrap();
    }
    let controller = Controller::new(root.to_path_buf(), data.to_path_buf(), engine).unwrap();
    Daemon {
        controller: Arc::new(Mutex::new(controller)),
        operations: Arc::new(OperationManager::new(data.to_path_buf())),
        telegram: Arc::new(zapretd::telegram::Manager::new(data.to_path_buf())),
    }
}

async fn snapshot(daemon: &Daemon<Flaky>) -> Snapshot {
    match daemon.dispatch(DaemonCommand::Snapshot).await.unwrap() {
        DaemonResponse::Snapshot(s) => s,
        _ => panic!("not a snapshot"),
    }
}

#[tokio::test]
async fn damaged_data_files_do_not_stop_the_service() {
    let dir = tempfile::tempdir().unwrap();
    // One strategy: the damaged engine record would otherwise start a
    // selection over the real network.
    let root = dir.path().join("bundle");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(
        root.join("strategies.json"),
        serde_json::to_vec(&vec![strategy("general")]).unwrap(),
    )
    .unwrap();
    let data = dir.path().join("data");
    std::fs::create_dir_all(&data).unwrap();
    // What a power cut or a full disk can leave behind.
    std::fs::write(data.join("strategy"), b"\xff\xfe\x00garbage").unwrap();
    std::fs::write(data.join("youtube-ws"), b"\x00\x00\x00").unwrap();
    std::fs::write(data.join("enabled"), b"maybe").unwrap();
    std::fs::write(data.join("composite.json"), b"{\"id\": ").unwrap();
    std::fs::write(data.join("strategy-engine"), b"\xff").unwrap();
    std::fs::write(data.join("auto-switch"), b"").unwrap();
    std::fs::write(data.join("operation.json"), b"[[[").unwrap();
    std::fs::write(data.join("health.json"), b"null").unwrap();
    let daemon = daemon(&root, &data, Flaky::default());
    let s = snapshot(&daemon).await;
    assert_eq!(
        s.service.strategy, "general",
        "falls back to the first strategy"
    );
    assert!(!s.service.running);
    daemon.dispatch(DaemonCommand::Enable).await.unwrap();
    assert!(snapshot(&daemon).await.service.running);
    daemon.dispatch(DaemonCommand::Disable).await.unwrap();
    assert!(!snapshot(&daemon).await.service.running);
}

#[tokio::test]
async fn user_domains_that_are_not_text_can_be_replaced() {
    let dir = tempfile::tempdir().unwrap();
    let root = bundle(dir.path());
    let data = dir.path().join("data");
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(data.join("user-domains.txt"), b"example.com\n\xff\xfe\n").unwrap();
    let daemon = daemon(&root, &data, Flaky::default());
    // The service still runs and the user can get back to a working list.
    daemon.dispatch(DaemonCommand::Enable).await.unwrap();
    let added = daemon
        .dispatch(DaemonCommand::AddDomain {
            domain: "example.org".into(),
        })
        .await;
    let listed = daemon.dispatch(DaemonCommand::Domains).await;
    assert!(
        added.is_ok() && listed.is_ok(),
        "a damaged domain list locks the user out: add {added:?}, list {listed:?}"
    );
}

#[tokio::test]
async fn an_engine_that_will_not_start_leaves_a_consistent_state() {
    let dir = tempfile::tempdir().unwrap();
    let root = bundle(dir.path());
    let data = dir.path().join("data");
    let engine = Flaky::default();
    let daemon = daemon(&root, &data, engine.clone());
    engine.fail_start.store(true, Ordering::SeqCst);
    let error = daemon.dispatch(DaemonCommand::Enable).await.unwrap_err();
    assert!(format!("{error:#}").contains("code 34"), "{error:#}");
    let s = snapshot(&daemon).await;
    assert!(!s.service.running);
    // Changing the strategy while the engine is broken keeps the old one.
    let _ = daemon
        .dispatch(DaemonCommand::SetStrategy {
            strategy_id: "alt".into(),
        })
        .await;
    engine.fail_start.store(false, Ordering::SeqCst);
    daemon.dispatch(DaemonCommand::Enable).await.unwrap();
    assert!(snapshot(&daemon).await.service.running);
}

#[tokio::test]
async fn an_engine_that_will_not_stop_is_reported_not_hidden() {
    let dir = tempfile::tempdir().unwrap();
    let root = bundle(dir.path());
    let data = dir.path().join("data");
    let engine = Flaky::default();
    let daemon = daemon(&root, &data, engine.clone());
    daemon.dispatch(DaemonCommand::Enable).await.unwrap();
    engine.fail_stop.store(true, Ordering::SeqCst);
    let off = daemon.dispatch(DaemonCommand::Disable).await;
    let s = snapshot(&daemon).await;
    // Either the stop failed and says so, or it worked: never "off" while
    // the engine still runs.
    assert!(
        off.is_err() || !s.service.running,
        "Disable said ok while the engine still runs"
    );
    engine.fail_stop.store(false, Ordering::SeqCst);
    daemon.dispatch(DaemonCommand::Disable).await.unwrap();
    assert!(!snapshot(&daemon).await.service.running);
}

#[tokio::test]
async fn a_broken_strategy_bundle_is_refused_at_start() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    for (name, contents) in [
        ("empty", &b""[..]),
        ("truncated", b"[{\"id\":\"general\""),
        ("no strategies", b"[]"),
        ("wrong type", b"{\"general\": 1}"),
    ] {
        let root = dir.path().join(name);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("strategies.json"), contents).unwrap();
        // The caller falls back to the built-in strategies on an error; it
        // must be an error, not a panic or an empty catalog.
        let result = Controller::new(root, data.clone(), Flaky::default());
        assert!(result.is_err(), "{name}: accepted");
    }
}

#[tokio::test]
async fn many_commands_at_once_neither_deadlock_nor_tear_state() {
    let dir = tempfile::tempdir().unwrap();
    let root = bundle(dir.path());
    let data = dir.path().join("data");
    let daemon = Arc::new(daemon(&root, &data, Flaky::default()));
    let mut tasks = Vec::new();
    for i in 0..200 {
        let daemon = daemon.clone();
        tasks.push(tokio::spawn(async move {
            let command = match i % 7 {
                0 => DaemonCommand::Enable,
                1 => DaemonCommand::Disable,
                2 => DaemonCommand::SetStrategy {
                    strategy_id: if i % 2 == 0 { "general" } else { "alt" }.into(),
                },
                3 => DaemonCommand::AddDomain {
                    domain: format!("d{i}.example.com"),
                },
                4 => DaemonCommand::Domains,
                5 => DaemonCommand::Snapshot,
                _ => DaemonCommand::Logs,
            };
            // Busy-gate refusals are fine; hanging or panicking is not.
            let _ = daemon.dispatch(command).await;
        }));
    }
    tokio::time::timeout(std::time::Duration::from_secs(20), async {
        for t in tasks {
            t.await.unwrap();
        }
    })
    .await
    .expect("commands hung");
    // Every domain that was accepted is in the file once.
    let DaemonResponse::Domains(domains) = daemon.dispatch(DaemonCommand::Domains).await.unwrap()
    else {
        panic!()
    };
    let mut unique = domains.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), domains.len(), "duplicated domains");
    // The saved strategy is one of the two and matches the snapshot.
    let saved = std::fs::read_to_string(data.join("strategy")).unwrap();
    assert_eq!(saved.trim(), snapshot(&daemon).await.service.strategy);
    // The saved switch matches the engine.
    let enabled = std::fs::read(data.join("enabled")).is_ok_and(|v| v == b"1");
    assert_eq!(enabled, snapshot(&daemon).await.service.running);
}

#[tokio::test]
async fn hostile_domain_inputs_are_refused_before_reaching_the_engine() {
    let dir = tempfile::tempdir().unwrap();
    let root = bundle(dir.path());
    let data = dir.path().join("data");
    let daemon = daemon(&root, &data, Flaky::default());
    for domain in [
        "",
        " ",
        "example.com\n--lua-init=os.execute('id')",
        "example.com --dpi-desync=fake",
        "--hostlist=/etc/shadow",
        "../../etc/passwd",
        "example.com\0evil.com",
        "a".repeat(300).as_str(),
        &format!("{}.com", "a".repeat(64)),
        "127.0.0.1",
        "[::1]",
        "*.example.com",
        "https://example.com/path",
        "exam ple.com",
        "example..com",
        "-example.com",
        "localhost",
    ] {
        let result = daemon
            .dispatch(DaemonCommand::AddDomain {
                domain: domain.into(),
            })
            .await;
        assert!(result.is_err(), "accepted {domain:?}");
    }
    let stored = std::fs::read_to_string(data.join("user-domains.txt")).unwrap_or_default();
    assert!(stored.is_empty(), "{stored:?}");
}
