#![cfg(windows)]
//! Starts the real zapret2 engine (`winws2.exe`) from a prepared Flowseal 2.x
//! runtime with every strategy and with composites of them. `--interpreter`
//! parses the options, loads the blobs, runs the Lua init scripts and checks
//! that every `--lua-desync` function exists, without opening WinDivert
//! (`--intercept=0` would still open it on Windows) and without packets.
//! CI prepares the runtime with `zbuild prepare-windows --root <dir> ...`.
use std::{
    collections::BTreeMap,
    path::PathBuf,
    process::{Command, Stdio},
    time::{Duration, Instant},
};
use zapret_core::{composite, strategy, targets::TargetList};

fn run(root: &std::path::Path, data: &std::path::Path, s: &zapret_core::Strategy, run: usize) {
    let args = strategy::resolve_winws_arguments(s, root, &data.join("user-domains.txt"))
        .unwrap_or_else(|e| panic!("{}: {e:#}", s.id));
    // The debug log goes to a file of its own: console output may stay in a
    // buffer while the engine keeps running.
    let log = data.join(format!("{run}.log"));
    let console = data.join(format!("{run}.console"));
    let mut child = Command::new(root.join("bin").join(strategy::windows_engine(s).file()))
        .arg("--interpreter")
        .arg(format!("--debug=@{}", log.display()))
        .args(&args)
        .current_dir(root)
        .stdin(Stdio::null())
        .stdout(std::fs::File::create(&console).unwrap())
        .stderr(std::fs::File::create(console.with_extension("err")).unwrap())
        .spawn()
        .unwrap();
    // Lua timers may keep it running after the init; the init is what counts.
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break Some(status);
        }
        let text = std::fs::read_to_string(&log).unwrap_or_default();
        if text.contains("LUA INIT DONE") || started.elapsed() > Duration::from_secs(20) {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    let text = std::fs::read_to_string(&log).unwrap_or_default()
        + &std::fs::read_to_string(&console).unwrap_or_default()
        + &std::fs::read_to_string(console.with_extension("err")).unwrap_or_default();
    assert!(
        text.contains("LUA INIT DONE") && status.is_none_or(|s| s.success()),
        "{} ({}), exit {status:?}:\n{text}",
        s.id,
        s.description
    );
}

#[test]
#[ignore = "needs IOLIT_WINWS2_RUNTIME, a Flowseal 2.x runtime prepared by zbuild"]
fn every_flowseal_2_strategy_and_composite_starts_winws2() {
    let root = PathBuf::from(std::env::var_os("IOLIT_WINWS2_RUNTIME").expect("runtime folder"));
    let data = tempfile::tempdir().unwrap();
    std::fs::write(data.path().join("user-domains.txt"), "example.com\n").unwrap();
    let catalog = strategy::load_catalog(&root).unwrap();
    assert!(catalog.len() >= 20);
    let mut runs = 0;
    for s in &catalog {
        assert_eq!(
            strategy::windows_engine(s),
            strategy::WindowsEngine::Winws2,
            "{}",
            s.id
        );
        runs += 1;
        run(&root, data.path(), s, runs);
    }
    // Composites, where the merged global options (Lua files, blobs) must
    // start too: every strategy lending to `general`, and the strategies with
    // extra globals (quic-upgrade.lua, a 0x0F blob, inline Lua) lending to
    // every base. All pairs would be 300+ distinct runs.
    let targets = TargetList::built_in();
    let find = |id: &str| catalog.iter().find(|s| s.id == id).expect(id);
    let mut pairs = Vec::new();
    for s in &catalog {
        pairs.push((find("general"), s));
        for donor in ["general-alt7", "general-fake-tls-auto-alt3", "general-exp"] {
            pairs.push((s, find(donor)));
        }
    }
    let mut seen = std::collections::BTreeSet::new();
    let mut composites = 0;
    for (base, donor) in pairs {
        let winners: BTreeMap<String, &zapret_core::Strategy> = targets
            .targets
            .iter()
            .filter(|t| !t.slots.is_empty())
            .map(|t| (t.id.clone(), donor))
            .collect();
        if let Some(c) = composite::compose(base, &winners, &targets)
            && seen.insert(c.arguments.clone())
        {
            runs += 1;
            run(&root, data.path(), &c, runs);
            composites += 1;
        }
    }
    assert!(composites > 0);
    eprintln!(
        "{} strategies and {composites} composites started",
        catalog.len()
    );
}
