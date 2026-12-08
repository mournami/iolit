//! Prepare the built-in Linux and macOS runtimes from the same pinned input as
//! Windows. Both run nfqws2 with the same arguments; macOS sees incoming
//! packets like Linux, so automatic switching rotates the same way.
use crate::{
    USER_LISTS, compile_strategies, copy_tree, flowseal_archive, single_release_root,
    write_youtube_ws,
};
use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::{fs, path::Path, process::Command};
use zapret_core::{bundle::extract_tar_gz, compiler, nfqws, rotation, targets};

#[derive(Clone, Copy, PartialEq)]
pub enum Os {
    Linux,
    Macos,
}

impl Os {
    fn name(self) -> &'static str {
        match self {
            Os::Linux => "Linux",
            Os::Macos => "macOS",
        }
    }
}

/// `source`: a Flowseal release other than the pinned one (URL, SHA-256),
/// for the bundle workflow.
pub fn prepare(
    root: &Path,
    out: &Path,
    engine: Option<&Path>,
    os: Os,
    source: Option<(&str, &str)>,
) -> Result<()> {
    let name = os.name();
    let archive = flowseal_archive(root, source)?;
    let scratch = tempfile::tempdir()?;
    let extracted = scratch.path().join("flowseal");
    extract_tar_gz(&fs::read(archive)?, &extracted)?;
    let source = single_release_root(&extracted)?;
    let (mut catalog, youtube) = compile_strategies(&source)?;
    ensure!(
        !out.exists(),
        "{name} runtime destination already exists: {}",
        out.display()
    );
    let parent = out
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(parent)?;
    let staging = tempfile::tempdir_in(parent)?;
    fs::create_dir(staging.path().join("runtime"))?;
    let runtime = staging.path().join("runtime").canonicalize()?;
    let runtime_str = runtime.to_str().context("Non-UTF-8 staging path")?;
    let data = scratch.path().to_str().context("Non-UTF-8 scratch path")?;
    fs::write(scratch.path().join("user-domains.txt"), [])?;
    // Flowseal 2.x (zapret2): the Lua scripts, and the .bin files blobs.lua
    // loads by name relative to the engine's working directory.
    if source.join("lua").is_dir() {
        copy_tree(&source.join("lua"), &runtime.join("lua"))?;
        fs::create_dir_all(runtime.join("bin"))?;
        for entry in fs::read_dir(source.join("bin"))? {
            let path = entry?.path();
            if path.extension().is_some_and(|e| e == "bin") {
                fs::copy(&path, runtime.join("bin").join(path.file_name().unwrap()))?;
            }
        }
        // zapret2's automation library for automatic switching, from the
        // pinned zapret2 release: Flowseal does not ship it.
        add_auto_lua(root, &runtime)?;
    }
    for strategy in &mut catalog {
        let profile = match nfqws::translate(strategy, runtime_str, data) {
            // The macOS engine is zapret2's nfqws2 only.
            Ok(p) if os == Os::Macos && !p.zapret2 => {
                strategy.supported = false;
                strategy.description = "На macOS работают только стратегии Flowseal 2.0".into();
                continue;
            }
            Ok(p) => p,
            Err(e) => {
                strategy.supported = false;
                strategy.description = format!("Недоступно в {name}: {e}");
                continue;
            }
        };
        add_payloads(&profile, &source, &runtime)?;
        if let Some(engine) = engine {
            dry_run(engine, &profile, &runtime, &strategy.id, os)?;
        }
    }
    // Every "YouTube WS" mode must translate and start too.
    if let Some(youtube) = &youtube {
        let base = catalog
            .iter()
            .find(|s| s.supported)
            .with_context(|| format!("No supported {name} strategies"))?;
        for mode in &youtube.modes {
            let variant = youtube.apply(base, &mode.id)?;
            let profile = nfqws::translate(&variant, runtime_str, data)
                .with_context(|| format!("YouTube mode {}", mode.id))?;
            add_payloads(&profile, &source, &runtime)?;
            if let Some(engine) = engine {
                dry_run(engine, &profile, &runtime, &mode.id, os)?;
            }
        }
        write_youtube_ws(&runtime, youtube)?;
    }
    // Automatic switching: every strategy with the others' techniques as
    // fallbacks must start too.
    if runtime.join("lua").join(rotation::LUA).is_file() {
        for strategy in catalog.iter().filter(|s| s.supported) {
            if let Some(rotated) =
                rotation::from_catalog(strategy, &catalog, rotation::Platform::Linux)
            {
                let profile = nfqws::translate(&rotated, runtime_str, data)
                    .with_context(|| format!("Automatic switching for {}", strategy.id))?;
                add_payloads(&profile, &source, &runtime)?;
                if let Some(engine) = engine {
                    dry_run(
                        engine,
                        &profile,
                        &runtime,
                        &format!("{} with switching", strategy.id),
                        os,
                    )?;
                }
            }
        }
    }
    let count = catalog.iter().filter(|s| s.supported).count();
    ensure!(count > 0, "No supported {name} strategies");
    fs::write(
        runtime.join("strategies.json"),
        compiler::catalog_json(&catalog)?,
    )?;
    let checks = fs::read(root.join("resources").join(targets::FILE))?;
    targets::TargetList::parse(&checks)?;
    fs::write(runtime.join(targets::FILE), checks)?;
    fs::rename(&runtime, out)?;
    println!(
        "Translated {count}/{} pinned strategies for {name}",
        catalog.len()
    );
    Ok(())
}

pub(crate) fn add_auto_lua(root: &Path, runtime: &Path) -> Result<()> {
    let lock: serde_json::Value =
        serde_json::from_slice(&fs::read(root.join("resources/upstream.lock.json"))?)?;
    let digest = lock["zapret2"]["auto_lua_sha256"]
        .as_str()
        .context("lock: zapret2.auto_lua_sha256")?;
    let bytes = fs::read(root.join("resources/zapret2").join(rotation::LUA))?;
    ensure!(
        hex::encode(Sha256::digest(&bytes)) == digest,
        "{} differs from the pinned zapret2 release",
        rotation::LUA
    );
    fs::write(runtime.join("lua").join(rotation::LUA), bytes)?;
    Ok(())
}

/// Copies the bundle files `profile` names into the runtime being built.
fn add_payloads(profile: &nfqws::Profile, source: &Path, runtime: &Path) -> Result<()> {
    for arg in &profile.arguments {
        let Some((_, value)) = arg.split_once('=') else {
            continue;
        };
        // `--lua-init=@/path`, `--blob=name:@/path`.
        let value = value.rsplit_once('@').map_or(value, |(_, path)| path);
        let Ok(rel) = Path::new(value).strip_prefix(runtime) else {
            continue;
        };
        let dest = runtime.join(rel);
        if dest.is_file() {
            continue;
        }
        fs::create_dir_all(dest.parent().context("Missing payload parent")?)?;
        let src = source.join(rel);
        if !src.exists()
            && USER_LISTS
                .iter()
                .any(|name| rel == Path::new("lists").join(name))
        {
            fs::write(dest, [])?;
        } else {
            fs::copy(&src, dest).with_context(|| format!("Missing payload: {}", src.display()))?;
        }
    }
    Ok(())
}

fn dry_run(
    engine: &Path,
    profile: &nfqws::Profile,
    runtime: &Path,
    what: &str,
    os: Os,
) -> Result<()> {
    let mut command = Command::new(engine);
    command.arg("--dry-run");
    // The macOS build has no queue to pick: pf and BPF are set by environment.
    if os == Os::Linux {
        command.arg("--qnum=200");
    }
    let status = command
        .args(&profile.arguments)
        .current_dir(runtime)
        .status()?;
    ensure!(status.success(), "nfqws rejected {what}");
    Ok(())
}
