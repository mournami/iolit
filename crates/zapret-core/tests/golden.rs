//! Golden inputs are data: read as text by the strategy compiler, never executed.
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{fs, path::Path};
use zapret_core::{
    Strategy, compiler, composite, nfqws, strategy, targets::TargetList, youtube_ws,
};

#[derive(Deserialize)]
struct Source {
    version: String,
    archive_sha256: String,
    /// Flowseal 2.0: `service.bat`, read for the YouTube WS settings.
    service: Option<BatchSource2>,
    sources: Vec<BatchSource>,
}
#[derive(Deserialize)]
struct BatchSource2 {
    file: String,
    sha256: String,
}
#[derive(Deserialize)]
struct BatchSource {
    id: String,
    file: String,
    sha256: String,
}
#[derive(Deserialize)]
struct Arguments {
    id: String,
    arguments: Vec<String>,
}
fn digest(bytes: impl AsRef<[u8]>) -> String {
    hex::encode(Sha256::digest(bytes))
}
fn portable(path: &Path) -> String {
    path.to_string_lossy()
        .replace('\\', "/")
        .trim_start_matches("//?/")
        .to_owned()
}

/// The pinned release: Flowseal 2.0 (zapret2, `winws2` with Lua).
#[test]
fn pinned_flowseal_catalog_and_final_winws2_arguments_match() {
    let project = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let golden = project.join("contracts/golden/flowseal-2.0.0");
    let source: Source =
        serde_json::from_slice(&fs::read(golden.join("source.json")).unwrap()).unwrap();
    let lock: serde_json::Value =
        serde_json::from_slice(&fs::read(project.join("resources/upstream.lock.json")).unwrap())
            .unwrap();
    assert_eq!(source.version, lock["flowseal"]["version"]);
    assert_eq!(source.archive_sha256, lock["flowseal"]["sha256"]);
    check_release(
        &golden,
        "winws2-argv.json",
        24,
        strategy::WindowsEngine::Winws2,
    );
}

/// Flowseal 1.10.4 (zapret, `winws`): the last bundle on the `bundle` channel,
/// which copies before 0.5.0 keep running.
#[test]
fn flowseal_1_catalog_and_final_winws_arguments_still_match() {
    let golden =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../contracts/golden/flowseal-1.10.4");
    check_release(
        &golden,
        "winws-argv.json",
        22,
        strategy::WindowsEngine::Winws,
    );
}

fn check_release(golden: &Path, argv_file: &str, count: usize, engine: strategy::WindowsEngine) {
    let source: Source =
        serde_json::from_slice(&fs::read(golden.join("source.json")).unwrap()).unwrap();
    let expected: Vec<Strategy> =
        serde_json::from_slice(&fs::read(golden.join("strategies.json")).unwrap()).unwrap();
    let argv: Vec<Arguments> =
        serde_json::from_slice(&fs::read(golden.join(argv_file)).unwrap()).unwrap();
    let service = match &source.service {
        Some(service) => {
            let bytes = fs::read(golden.join(&service.file)).unwrap();
            assert_eq!(digest(&bytes), service.sha256);
            compiler::ServiceSettings::parse(&bytes).unwrap()
        }
        None => compiler::ServiceSettings::default(),
    };
    assert_eq!(source.sources.len(), count);
    assert_eq!(expected.len(), source.sources.len());
    assert_eq!(argv.len(), expected.len());
    let batches: Vec<_> = source
        .sources
        .iter()
        .map(|input| {
            (
                input.file.as_str(),
                fs::read(golden.join(&input.file)).unwrap(),
            )
        })
        .collect();
    for ((input, strategy), (_, bytes)) in source.sources.iter().zip(&expected).zip(&batches) {
        assert_eq!(input.id, strategy.id);
        assert_eq!(digest(bytes), input.sha256);
    }
    // The Rust compiler must reproduce the pinned catalog byte for byte.
    let compiled = compiler::compile_catalog_with(
        batches
            .iter()
            .map(|(name, bytes)| (*name, bytes.as_slice())),
        &service,
    )
    .unwrap();
    assert!(
        compiled
            .iter()
            .all(|s| strategy::windows_engine(s) == engine),
        "every strategy is for {engine:?}"
    );
    assert_eq!(
        compiler::catalog_json(&compiled).unwrap(),
        fs::read_to_string(golden.join("strategies.json")).unwrap()
    );
    let dir = tempfile::tempdir().unwrap();
    let bundle = dir.path().join("bundle with spaces");
    let data = dir.path().join("service data");
    fs::create_dir_all(&bundle).unwrap();
    fs::create_dir_all(&data).unwrap();
    fs::copy(
        golden.join("strategies.json"),
        bundle.join("strategies.json"),
    )
    .unwrap();
    // Resolve only paths referenced by the fixed JSON. No engine payload is executed.
    for s in &expected {
        for arg in &s.arguments {
            if let Some((_, _, relative)) = strategy::bundle_file(arg) {
                let path = bundle.join(relative);
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(path, []).unwrap();
            }
        }
    }
    let loaded = strategy::load_catalog(&bundle).unwrap();
    assert_eq!(
        serde_json::to_value(&loaded).unwrap(),
        serde_json::to_value(&expected).unwrap()
    );
    let root_path = portable(&bundle.canonicalize().unwrap());
    let data_path = portable(&data);
    for (s, expected) in loaded.iter().zip(argv) {
        assert_eq!(s.id, expected.id);
        let args =
            strategy::resolve_winws_arguments(s, &bundle, &data.join("user-domains.txt")).unwrap();
        let normalized: Vec<_> = args
            .iter()
            .map(|arg| {
                assert!(
                    !arg.contains(r"\\?\"),
                    "Cygwin cannot receive verbatim Windows paths"
                );
                arg.replace('\\', "/")
                    .replace(&root_path, "$BUNDLE")
                    .replace(&data_path, "$DATA")
            })
            .collect();
        assert_eq!(normalized, expected.arguments, "{}", s.id);
    }
}

/// Switching the YouTube video mode in the service must give exactly what
/// Flowseal's own `service.bat` would give with that mode chosen.
#[test]
fn youtube_modes_match_flowseal_compiled_in_that_mode() {
    let golden =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../contracts/golden/flowseal-2.0.0");
    let source: Source =
        serde_json::from_slice(&fs::read(golden.join("source.json")).unwrap()).unwrap();
    let service = fs::read_to_string(golden.join(&source.service.unwrap().file)).unwrap();
    let batches: Vec<_> = source
        .sources
        .iter()
        .map(|input| {
            (
                input.file.clone(),
                fs::read(golden.join(&input.file)).unwrap(),
            )
        })
        .collect();
    let compile = |service: &str| {
        let service = compiler::ServiceSettings::parse(service.as_bytes()).unwrap();
        compiler::compile_catalog_with(
            batches.iter().map(|(n, b)| (n.as_str(), b.as_slice())),
            &service,
        )
        .unwrap()
    };
    let modes = compiler::ServiceSettings::parse(service.as_bytes())
        .unwrap()
        .youtube_ws_modes()
        .unwrap()
        .unwrap();
    assert_eq!(
        serde_json::to_string_pretty(&modes).unwrap() + "\n",
        fs::read_to_string(golden.join(youtube_ws::FILE)).unwrap()
    );
    let ids: Vec<_> = modes.modes.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(ids, ["disabled", "ws-fake", "ws-disorder", "ws-disorder2"]);
    assert_eq!(modes.default, "ws-disorder");
    let catalog = compile(&service);
    let requested = r#"set "YoutubeWSRequestedMode=ws-disorder""#;
    assert_eq!(service.matches(requested).count(), 1);
    let targets = TargetList::built_in();
    for id in ids {
        let expected =
            compile(&service.replace(requested, &format!(r#"set "YoutubeWSRequestedMode={id}""#)));
        for (s, expected) in catalog.iter().zip(&expected) {
            let applied = modes.apply(s, id).unwrap();
            assert_eq!(applied.arguments, expected.arguments, "{} {id}", s.id);
            nfqws::translate(&applied, "/opt/iolit/runtime/linux", "/var/lib/iolit")
                .unwrap_or_else(|e| panic!("{} {id}: {e:#}", s.id));
        }
        // Composites keep the profile, so the switch works on them too.
        let donor = &catalog[1];
        let winners = targets
            .targets
            .iter()
            .filter(|t| !t.slots.is_empty())
            .map(|t| (t.id.clone(), donor))
            .collect();
        let composite = composite::compose(&catalog[0], &winners, &targets).unwrap();
        let applied = modes.apply(&composite, id).unwrap();
        assert_eq!(
            applied.arguments == composite.arguments,
            id == modes.default,
            "composite {id}"
        );
    }
}
