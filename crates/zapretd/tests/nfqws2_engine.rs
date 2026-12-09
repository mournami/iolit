#![cfg(unix)]
//! Loads the real zapret2 engine (`nfqws2`) of a prepared Linux or macOS
//! runtime with every strategy in every YouTube video mode. `--intercept=0`
//! runs the Lua init (scripts, blobs, every `--lua-desync` function must
//! exist) and quits without capturing packets. On Linux the engine opens a
//! raw socket first, so the test needs root there.
use std::{
    path::PathBuf,
    process::{Command, Stdio},
};
use zapret_core::{nfqws, strategy, youtube_ws};

#[test]
#[ignore = "needs IOLIT_NFQWS2_RUNTIME, a Linux or macOS runtime with its engine"]
fn every_strategy_loads_in_every_video_mode() {
    let root = PathBuf::from(std::env::var_os("IOLIT_NFQWS2_RUNTIME").expect("runtime folder"))
        .canonicalize()
        .unwrap();
    let data = tempfile::tempdir().unwrap();
    std::fs::write(data.path().join("user-domains.txt"), "").unwrap();
    let catalog = strategy::load_catalog(&root).unwrap();
    let modes = youtube_ws::Modes::load(&root)
        .unwrap()
        .expect("video modes");
    let mut failed = Vec::new();
    for s in &catalog {
        for mode in &modes.modes {
            let applied = modes.apply(s, &mode.id).unwrap();
            let mut profile = nfqws::translate(
                &applied,
                root.to_str().unwrap(),
                data.path().to_str().unwrap(),
            )
            .unwrap();
            if cfg!(target_os = "macos") {
                nfqws::without_client_reset(&mut profile);
            }
            let output = Command::new(root.join("bin").join(profile.engine()))
                .arg("--intercept=0")
                .args(&profile.arguments)
                .current_dir(&root)
                .stdin(Stdio::null())
                .output()
                .unwrap();
            if !output.status.success() {
                let text = String::from_utf8_lossy(&output.stdout).into_owned()
                    + &String::from_utf8_lossy(&output.stderr);
                let tail: Vec<_> = text.lines().rev().take(3).collect();
                failed.push(format!("{} / {}: {tail:?}", s.id, mode.id));
            }
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
    println!(
        "{} strategies in {} video modes load",
        catalog.len(),
        modes.modes.len()
    );
}
