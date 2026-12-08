use anyhow::{Result, bail};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use ed25519_dalek::{Signer, SigningKey};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex as SyncMutex},
    time::Duration,
};
use zapret_core::{
    app_update::{AppManifest, LinuxAppManifest, LinuxPackage, installer_name},
    bundle::SignedManifest,
};
use zapretd::{
    app_update::{AppUpdater, Channel},
    operation::OperationManager,
    updater::Fetch,
};

/// Test-only seed; never used for real releases.
const TEST_ONLY_SEED: [u8; 32] = [0x6b; 32];
const SOURCE: &str = "https://mirror.test/";
const SECOND: &str = "https://second.test/";
const ARCH: &str = std::env::consts::ARCH;

#[derive(Default)]
struct FakeFetch(SyncMutex<HashMap<String, Vec<u8>>>);
impl FakeFetch {
    fn put(&self, name: &str, bytes: Vec<u8>) {
        self.put_at(SOURCE, name, bytes);
    }
    fn put_at(&self, source: &str, name: &str, bytes: Vec<u8>) {
        self.0
            .lock()
            .unwrap()
            .insert(format!("{source}{name}"), bytes);
    }
    fn clear(&self) {
        self.0.lock().unwrap().clear();
    }
}
struct SharedFetch(Arc<FakeFetch>);
impl Fetch for SharedFetch {
    async fn get(&self, url: &str, _: usize) -> Result<Vec<u8>> {
        match self.0.0.lock().unwrap().get(url) {
            Some(bytes) => Ok(bytes.clone()),
            None => bail!("connection reset"),
        }
    }
}

static LAUNCHED: SyncMutex<Vec<PathBuf>> = SyncMutex::new(Vec::new());
fn record_launch(path: &Path) -> Result<()> {
    LAUNCHED.lock().unwrap().push(path.to_path_buf());
    Ok(())
}
fn launched(dir: &Path) -> usize {
    LAUNCHED
        .lock()
        .unwrap()
        .iter()
        .filter(|p| p.starts_with(dir))
        .count()
}

fn signed(manifest: &impl serde::Serialize, key: &SigningKey) -> Vec<u8> {
    let payload = serde_json::to_vec(manifest).unwrap();
    serde_json::to_vec(&SignedManifest {
        payload: STANDARD.encode(&payload),
        signature: STANDARD.encode(key.sign(&payload).to_bytes()),
    })
    .unwrap()
}

struct Fixture {
    dir: tempfile::TempDir,
    operations: Arc<OperationManager>,
    fetch: Arc<FakeFetch>,
    updater: AppUpdater<SharedFetch>,
}

impl Fixture {
    fn new(current: &str) -> Self {
        Self::with_channel(current, Channel::Windows)
    }
    fn with_channel(current: &str, channel: Channel) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let operations = Arc::new(OperationManager::new(dir.path().join("data")));
        let fetch = Arc::new(FakeFetch::default());
        let updater = AppUpdater::new(
            operations.clone(),
            channel,
            dir.path().join("updates"),
            SharedFetch(fetch.clone()),
            SigningKey::from_bytes(&TEST_ONLY_SEED)
                .verifying_key()
                .to_bytes(),
            vec![SOURCE.into(), SECOND.into()],
            current,
        )
        .with_appimage(dir.path().join("cache"))
        .with_launcher(record_launch, Duration::from_millis(10));
        Self {
            dir,
            operations,
            fetch,
            updater,
        }
    }
    fn publish(&self, version: &str, installer: &[u8]) {
        let manifest = AppManifest::new(version, installer).unwrap();
        self.fetch.put(
            "app-manifest.json",
            signed(&manifest, &SigningKey::from_bytes(&TEST_ONLY_SEED)),
        );
        self.fetch.put(&installer_name(version), installer.to_vec());
    }
    /// Linux files of `version`: the archive, the .deb and the AppImage.
    fn publish_linux(&self, version: &str) {
        let files = [
            (LinuxPackage::Archive, format!("tar {version}").into_bytes()),
            (LinuxPackage::Deb, format!("deb {version}").into_bytes()),
            (
                LinuxPackage::AppImage,
                format!("img {version}").into_bytes(),
            ),
        ];
        let refs: Vec<_> = files.iter().map(|(k, b)| (*k, b.as_slice())).collect();
        let manifest = LinuxAppManifest::new(version, ARCH, &refs).unwrap();
        self.fetch.put(
            &format!("app-manifest-linux-{ARCH}.json"),
            signed(&manifest, &SigningKey::from_bytes(&TEST_ONLY_SEED)),
        );
        for (kind, bytes) in files {
            self.fetch.put(&kind.file_name(version, ARCH), bytes);
        }
    }
    fn updates(&self) -> PathBuf {
        self.dir.path().join("updates")
    }
    fn cache(&self) -> PathBuf {
        self.dir.path().join("cache")
    }
}

#[tokio::test]
async fn newer_version_is_downloaded_once_and_offered() {
    let f = Fixture::new("0.1.0");
    f.publish("0.2.0", b"setup 0.2.0");
    assert_eq!(f.updater.check().await.unwrap().as_deref(), Some("0.2.0"));
    let app = f.operations.app.lock().await.clone();
    assert_eq!(app.available.as_deref(), Some("0.2.0"));
    assert!(app.last_check.is_some() && app.error.is_none());
    assert_eq!(
        std::fs::read(f.updates().join("Iolit-Setup.exe")).unwrap(),
        b"setup 0.2.0"
    );
    // Only the manifest is fetched again; a network error keeps the offer.
    f.fetch.clear();
    f.publish("0.2.0", b"setup 0.2.0");
    f.fetch
        .0
        .lock()
        .unwrap()
        .remove(&format!("{SOURCE}{}", installer_name("0.2.0")));
    assert_eq!(f.updater.check().await.unwrap().as_deref(), Some("0.2.0"));
    f.fetch.clear();
    assert!(f.updater.check().await.is_err());
    let app = f.operations.app.lock().await.clone();
    assert_eq!(app.available.as_deref(), Some("0.2.0"));
    assert!(app.error.is_some());
}

#[tokio::test]
async fn same_or_older_version_is_not_offered_and_files_go() {
    let f = Fixture::new("0.1.0");
    f.publish("0.2.0", b"setup");
    f.updater.check().await.unwrap();
    let f2 = AppUpdater::new(
        f.operations.clone(),
        Channel::Windows,
        f.updates(),
        SharedFetch(f.fetch.clone()),
        SigningKey::from_bytes(&TEST_ONLY_SEED)
            .verifying_key()
            .to_bytes(),
        vec![SOURCE.into()],
        "0.2.0",
    );
    // The installer a version before the rename left behind goes too.
    std::fs::write(f.updates().join("Zapret-Desktop-Setup.exe"), b"old").unwrap();
    // After the update the same release is current: nothing to offer.
    f2.startup().await;
    assert!(!f.updates().join("Zapret-Desktop-Setup.exe").exists());
    assert!(f.operations.app.lock().await.available.is_none());
    assert!(!f.updates().join("Iolit-Setup.exe").exists());
    assert_eq!(f2.check().await.unwrap(), None);
}

#[tokio::test]
async fn bad_signature_or_hash_writes_nothing() {
    let f = Fixture::new("0.1.0");
    let manifest = AppManifest::new("0.2.0", b"setup").unwrap();
    f.fetch.put(
        "app-manifest.json",
        signed(&manifest, &SigningKey::from_bytes(&[1; 32])),
    );
    f.fetch.put(&installer_name("0.2.0"), b"setup".to_vec());
    let err = f.updater.check().await.unwrap_err();
    assert!(format!("{err:#}").contains("Подпись"), "{err:#}");

    f.publish("0.2.0", b"setup");
    f.fetch.put(&installer_name("0.2.0"), b"tampered".to_vec());
    let err = f.updater.check().await.unwrap_err();
    assert!(format!("{err:#}").contains("контрольная сумма"), "{err:#}");
    assert!(!f.updates().join("Iolit-Setup.exe").exists());
    assert!(f.operations.app.lock().await.available.is_none());
}

#[tokio::test]
async fn install_runs_the_verified_installer_only() {
    let f = Fixture::new("0.1.0");
    assert!(f.updater.install().await.is_err(), "nothing downloaded");
    f.publish("0.2.0", b"setup");
    f.updater.check().await.unwrap();

    {
        let _selection = f.operations.gate.lock().await;
        assert!(f.updater.install().await.is_err());
    }
    assert_eq!(launched(&f.updates()), 0);

    // The installer would stop the service; here it does not, so the wait
    // ends with an error and the offer stays.
    let err = f.updater.install().await.unwrap_err();
    assert!(format!("{err:#}").contains("не установилось"), "{err:#}");
    assert_eq!(launched(&f.updates()), 1);
    // The next check does not hide why.
    f.updater.check().await.unwrap();
    let error = f
        .operations
        .app
        .lock()
        .await
        .error
        .clone()
        .unwrap_or_default();
    assert!(error.contains("не установилось"), "{error}");
    let app = f.operations.app.lock().await.clone();
    assert!(!app.installing && app.available.is_some() && app.error.is_some());

    // A file changed on disk is never started.
    std::fs::write(f.updates().join("Iolit-Setup.exe"), b"evil").unwrap();
    assert!(f.updater.install().await.is_err());
    assert_eq!(launched(&f.updates()), 1);
    assert!(f.operations.app.lock().await.available.is_none());
}

#[tokio::test]
async fn linux_archive_installation_takes_the_archive() {
    let f = Fixture::with_channel("0.1.0", Channel::Linux(LinuxPackage::Archive));
    f.publish_linux("0.2.0");
    assert_eq!(f.updater.check().await.unwrap().as_deref(), Some("0.2.0"));
    assert_eq!(
        std::fs::read(f.updates().join("update.tar.gz")).unwrap(),
        b"tar 0.2.0"
    );
    // No AppImage until an AppImage window asks for it.
    assert!(!f.cache().join("Iolit.AppImage").exists());
    assert!(f.operations.app.lock().await.appimage.is_none());

    // A .deb installation takes the .deb; an .rpm one finds none.
    let deb = Fixture::with_channel("0.1.0", Channel::Linux(LinuxPackage::Deb));
    deb.publish_linux("0.2.0");
    deb.updater.check().await.unwrap();
    assert_eq!(
        std::fs::read(deb.updates().join("update.deb")).unwrap(),
        b"deb 0.2.0"
    );
    let rpm = Fixture::with_channel("0.1.0", Channel::Linux(LinuxPackage::Rpm));
    rpm.publish_linux("0.2.0");
    let err = rpm.updater.check().await.unwrap_err();
    assert!(format!("{err:#}").contains("нет файла"), "{err:#}");
}

#[tokio::test]
async fn appimage_is_kept_for_the_window_even_when_the_service_is_current() {
    let f = Fixture::with_channel("0.2.0", Channel::Linux(LinuxPackage::Archive));
    f.publish_linux("0.2.0");
    assert!(f.updater.want_appimage(), "first request");
    assert!(!f.updater.want_appimage(), "already wanted");
    // The release has it, the mirror does not: the second source is tried.
    let name = LinuxPackage::AppImage.file_name("0.2.0", ARCH);
    let bytes = f
        .fetch
        .0
        .lock()
        .unwrap()
        .remove(&format!("{SOURCE}{name}"))
        .unwrap();
    f.fetch.put_at(SECOND, &name, bytes);
    assert_eq!(f.updater.check().await.unwrap(), None);
    assert_eq!(
        f.operations.app.lock().await.appimage.as_deref(),
        Some("0.2.0")
    );
    let image = f.cache().join("Iolit.AppImage");
    assert_eq!(std::fs::read(&image).unwrap(), b"img 0.2.0");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&image).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o644);
    }
    let (path, version) = zapretd::app_update::verified_appimage(
        &f.cache(),
        &SigningKey::from_bytes(&TEST_ONLY_SEED)
            .verifying_key()
            .to_bytes(),
        ARCH,
    )
    .unwrap();
    assert_eq!((path, version.as_str()), (image.clone(), "0.2.0"));
    // A changed file is dropped at the next start.
    std::fs::write(&image, b"evil").unwrap();
    f.updater.startup().await;
    assert!(f.operations.app.lock().await.appimage.is_none());
    assert!(!image.exists());
}

fn failing_apply(path: &Path) -> Result<()> {
    std::fs::write(
        path.parent().unwrap().join("apply-error"),
        "dpkg: dependency problems",
    )?;
    Ok(())
}

#[tokio::test]
async fn a_failed_apply_says_why() {
    let mut f = Fixture::with_channel("0.1.0", Channel::Linux(LinuxPackage::Deb));
    f.publish_linux("0.2.0");
    f.updater.check().await.unwrap();
    f.updater = f
        .updater
        .with_launcher(failing_apply, Duration::from_secs(30));
    let started = std::time::Instant::now();
    let err = f.updater.install().await.unwrap_err();
    assert!(started.elapsed() < Duration::from_secs(10));
    assert!(
        format!("{err:#}").contains("dependency problems"),
        "{err:#}"
    );
    assert!(!f.updates().join("apply-error").exists());

    // An apply that failed after the service stopped is shown after restart.
    std::fs::write(
        f.updates().join("apply-error"),
        "install.sh: служба не отвечает",
    )
    .unwrap();
    f.updater.startup().await;
    let app = f.operations.app.lock().await.clone();
    assert!(app.error.unwrap().contains("служба не отвечает"));
    assert_eq!(app.available.as_deref(), Some("0.2.0"));
}

#[tokio::test(start_paused = true)]
async fn a_restart_during_the_update_waits_for_its_result() {
    let f = Arc::new(Fixture::with_channel(
        "0.1.0",
        Channel::Linux(LinuxPackage::Archive),
    ));
    std::fs::create_dir_all(f.updates()).unwrap();
    std::fs::write(f.updates().join("applying"), "42").unwrap();
    let fixture = f.clone();
    let finish = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(5)).await;
        std::fs::write(fixture.updates().join("apply-error"), "install.sh: откат").unwrap();
        std::fs::remove_file(fixture.updates().join("applying")).unwrap();
    });
    // The service started by the rollback, before the result was written.
    let updater = Arc::new(AppUpdater::new(
        f.operations.clone(),
        Channel::Linux(LinuxPackage::Archive),
        f.updates(),
        SharedFetch(f.fetch.clone()),
        SigningKey::from_bytes(&TEST_ONLY_SEED)
            .verifying_key()
            .to_bytes(),
        vec![SOURCE.into()],
        "0.1.0",
    ));
    let run = tokio::spawn(updater.run());
    finish.await.unwrap();
    tokio::time::sleep(Duration::from_secs(3)).await;
    let error = f
        .operations
        .app
        .lock()
        .await
        .error
        .clone()
        .unwrap_or_default();
    assert!(error.contains("откат"), "{error}");
    run.abort();
}
