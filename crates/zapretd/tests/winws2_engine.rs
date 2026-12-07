#![cfg(windows)]
//! Starts the real zapret2 engine (`winws2.exe`) from a prepared Flowseal 2.x
//! runtime with every strategy and with composites of them. `--dry-run`
//! checks the options, lists and blob files; `--intercept=0` then runs the Lua
//! init (scripts, blobs, every `--lua-desync` function must exist) and quits
//! without capturing packets. It still opens WinDivert with the filter
//! `false`, so CI runs this test after the installer checks.
//! CI prepares the runtime with `zbuild prepare-windows --root <dir> ...`.
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    process::{Command, ExitStatus, Stdio},
    time::{Duration, Instant},
};
use zapret_core::{composite, strategy, targets::TargetList, youtube_ws};

/// Starts the engine with `mode` before the strategy's arguments and waits
/// until it exits or, if given, `done` appears in its output. Returns the exit status
/// (None if it was ended) and all it wrote.
fn start(
    root: &Path,
    data: &Path,
    s: &zapret_core::Strategy,
    name: &str,
    mode: &str,
    done: Option<&str>,
) -> (Option<ExitStatus>, String) {
    let args = strategy::resolve_winws_arguments(s, root, &data.join("user-domains.txt"))
        .unwrap_or_else(|e| panic!("{}: {e:#}", s.id));
    // The debug log goes to a file of its own: console output may stay in a
    // buffer while the engine keeps running.
    let log = data.join(format!("{name}.log"));
    let console = data.join(format!("{name}.console"));
    let errors = data.join(format!("{name}.err"));
    let mut child = Command::new(root.join("bin").join(strategy::windows_engine(s).file()))
        .arg(mode)
        .arg(format!("--debug=@{}", log.display()))
        .args(&args)
        .current_dir(root)
        .stdin(Stdio::null())
        .stdout(std::fs::File::create(&console).unwrap())
        .stderr(std::fs::File::create(&errors).unwrap())
        .spawn()
        .unwrap();
    let output = || {
        std::fs::read_to_string(&log).unwrap_or_default()
            + &std::fs::read_to_string(&console).unwrap_or_default()
            + &std::fs::read_to_string(&errors).unwrap_or_default()
    };
    // Lua timers may keep it running after the init; the init is what counts.
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break Some(status);
        }
        if done.is_some_and(|d| output().contains(d)) || started.elapsed() > Duration::from_secs(20)
        {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    (status, output())
}

/// STATUS_DLL_INIT_FAILED: the engine did not get as far as its own code
/// (cygwin1.dll did not start).
const DLL_INIT_FAILED: u32 = 0xC000_0142;

/// `start`, repeated up to three times when the engine fails to load before
/// writing anything. Every repeat is printed: CI shows how often it happens
/// and after what.
fn attempt(
    root: &Path,
    data: &Path,
    s: &zapret_core::Strategy,
    name: &str,
    mode: &str,
    done: Option<&str>,
) -> (Option<ExitStatus>, String) {
    for n in 1.. {
        let (status, text) = start(root, data, s, &format!("{name}-{n}"), mode, done);
        let failed_to_load = status.and_then(|s| s.code()).map(|c| c as u32)
            == Some(DLL_INIT_FAILED)
            && text.trim().is_empty();
        if !failed_to_load || n == 3 {
            eprintln!(
                "{name} {} {mode}: {}",
                s.id,
                status.map_or("ended after the init".into(), |s| format!("exit {s:?}"))
            );
            return (status, text);
        }
        eprintln!(
            "{name} {} {mode}: 0xC0000142 without output, attempt {n}; retrying",
            s.id
        );
        std::thread::sleep(Duration::from_secs(1));
    }
    unreachable!()
}

fn run(root: &Path, data: &Path, s: &zapret_core::Strategy, run: usize) {
    let what = format!("{} ({})", s.id, s.description);
    let (status, text) = attempt(root, data, s, &format!("{run}-dry"), "--dry-run", None);
    assert!(
        status.is_some_and(|s| s.success()),
        "{what}: --dry-run exit {status:?}:\n{text}"
    );
    let (status, text) = attempt(
        root,
        data,
        s,
        &run.to_string(),
        "--intercept=0",
        Some("LUA INIT DONE"),
    );
    assert!(
        text.contains("LUA INIT DONE") && status.is_none_or(|s| s.success()),
        "{what}: --intercept=0 exit {status:?}:\n{text}"
    );
}

/// The filter that keeps the engine off VPN tunnels must compile in WinDivert
/// itself, which `--intercept=0` never asks. The extra condition names no
/// existing interface, so the runner's traffic is not captured.
fn tunnel_filter_opens_windivert(root: &Path, data: &Path, s: &zapret_core::Strategy) {
    eprintln!(
        "tunnels on this runner: {:?}",
        zapretd::vpn::windows_filter()
    );
    let filter = zapretd::vpn::tunnel_filter(&[4_000_000, 4_000_001]).unwrap();
    let mode = format!("--wf-raw-filter={filter} and ifIdx==4000002");
    let started = "windivert initialized. capture is started.";
    let (status, text) = attempt(root, data, s, "tunnels", &mode, Some(started));
    assert!(
        text.contains(started) && status.is_none(),
        "tunnel filter: exit {status:?}:\n{text}"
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
    // Every other YouTube video mode, on the base strategy.
    let modes = youtube_ws::Modes::load(&root)
        .unwrap()
        .expect("youtube-ws.json");
    let mut switched = 0;
    for mode in modes.modes.iter().filter(|m| m.id != modes.default) {
        let mut s = modes.apply(find("general"), &mode.id).unwrap();
        assert_ne!(s.arguments, find("general").arguments, "{}", mode.id);
        s.description = format!("YouTube video mode {}", mode.id);
        runs += 1;
        run(&root, data.path(), &s, runs);
        switched += 1;
    }
    assert!(switched > 0);
    tunnel_filter_opens_windivert(&root, data.path(), find("general"));
    eprintln!(
        "{} strategies, {composites} composites and {switched} YouTube modes started",
        catalog.len()
    );
}
