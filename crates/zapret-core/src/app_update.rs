//! Signed application updates: the installer of a newer Iolit.
//!
//! Published in the rolling GitHub release `app` as `app-manifest.json` (a
//! [`SignedManifest`] whose payload is an [`AppManifest`]) next to the installer
//! it names. Signed with the bundle key; `product` and the different required
//! fields keep a bundle manifest from passing as an app manifest and back.
use crate::bundle::{self, FileHash, SignedManifest};
use anyhow::{Context, Result, bail};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub const MANIFEST_NAME: &str = "app-manifest.json";
pub const SCHEMA: u32 = 1;
pub const PRODUCT: &str = "zapret-desktop-windows";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AppManifest {
    pub schema: u32,
    /// Always [`PRODUCT`].
    pub product: String,
    /// Application version, dot-separated numbers (`0.2.0`).
    pub version: String,
    /// `Zapret-Desktop-Setup-<version>.exe` and its hash.
    pub installer: FileHash,
}

/// File name of the installer for `version` in the `app` release. Like
/// [`PRODUCT`] it keeps the old name for good: every installed version
/// rejects a manifest whose installer is named otherwise, so a new name would
/// cut all of them off from updates. People never see it; the public release
/// carries the same file as `Iolit-Setup.exe`.
pub fn installer_name(version: &str) -> String {
    format!("Zapret-Desktop-Setup-{version}.exe")
}

fn valid_version(version: &str) -> bool {
    let parts: Vec<_> = version.split('.').collect();
    (1..=4).contains(&parts.len())
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.len() <= 9 && p.bytes().all(|b| b.is_ascii_digit()))
}

impl AppManifest {
    pub fn new(version: &str, installer: &[u8]) -> Result<Self> {
        let manifest = Self {
            schema: SCHEMA,
            product: PRODUCT.into(),
            version: version.into(),
            installer: FileHash {
                path: installer_name(version),
                sha256: bundle::sha256_hex(installer),
            },
        };
        manifest.validate()?;
        Ok(manifest)
    }

    pub fn validate(&self) -> Result<()> {
        if self.schema != SCHEMA || self.product != PRODUCT {
            bail!("Это не манифест обновления Iolit для Windows");
        }
        if !valid_version(&self.version) {
            bail!("Некорректная версия приложения {:?}", self.version);
        }
        if self.installer.path != installer_name(&self.version) {
            bail!("Неожиданное имя установщика {:?}", self.installer.path);
        }
        if !valid_hash(&self.installer.sha256) {
            bail!("Некорректная контрольная сумма установщика");
        }
        Ok(())
    }

    /// Newer than the running application.
    pub fn newer_than(&self, current: &str) -> bool {
        bundle::compare_versions(&self.version, current).is_gt()
    }

    pub fn check_installer(&self, bytes: &[u8]) -> Result<()> {
        if bundle::sha256_hex(bytes) != self.installer.sha256 {
            bail!("Контрольная сумма установщика не совпала");
        }
        Ok(())
    }
}

/// Linux release for one architecture (owner's decision, 8.12.2026), in the
/// same `app` release as `app-manifest-linux-<arch>.json`. One manifest names
/// every Linux file of the version: the service takes the one its
/// installation was made from, the AppImage window takes the AppImage.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LinuxAppManifest {
    pub schema: u32,
    /// Always [`linux_product`] of the architecture.
    pub product: String,
    pub version: String,
    /// `Iolit-<version>-linux-<arch>.tar.gz`, installed by its `install.sh`.
    pub archive: FileHash,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deb: Option<FileHash>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rpm: Option<FileHash>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub appimage: Option<FileHash>,
}

/// How a Linux installation was made, which decides the file it updates from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinuxPackage {
    Archive,
    Deb,
    Rpm,
    AppImage,
}

impl LinuxPackage {
    pub fn file_name(self, version: &str, arch: &str) -> String {
        let extension = match self {
            Self::Archive => "tar.gz",
            Self::Deb => "deb",
            Self::Rpm => "rpm",
            Self::AppImage => "AppImage",
        };
        format!("Iolit-{version}-linux-{arch}.{extension}")
    }
}

pub fn linux_product(arch: &str) -> String {
    format!("iolit-linux-{arch}")
}

pub fn linux_manifest_name(arch: &str) -> String {
    format!("app-manifest-linux-{arch}.json")
}

fn valid_hash(hash: &str) -> bool {
    hash.len() == 64
        && hash
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

impl LinuxAppManifest {
    /// `files` holds the archive and any of the other packages, by kind.
    pub fn new(version: &str, arch: &str, files: &[(LinuxPackage, &[u8])]) -> Result<Self> {
        let hash = |kind: LinuxPackage| {
            files
                .iter()
                .find(|(k, _)| *k == kind)
                .map(|(_, bytes)| FileHash {
                    path: kind.file_name(version, arch),
                    sha256: bundle::sha256_hex(bytes),
                })
        };
        let manifest = Self {
            schema: SCHEMA,
            product: linux_product(arch),
            version: version.into(),
            archive: hash(LinuxPackage::Archive).context("Нет архива для Linux")?,
            deb: hash(LinuxPackage::Deb),
            rpm: hash(LinuxPackage::Rpm),
            appimage: hash(LinuxPackage::AppImage),
        };
        manifest.validate(arch)?;
        Ok(manifest)
    }

    pub fn validate(&self, arch: &str) -> Result<()> {
        if self.schema != SCHEMA || self.product != linux_product(arch) {
            bail!("Это не манифест обновления Iolit для Linux {arch}");
        }
        if !valid_version(&self.version) {
            bail!("Некорректная версия приложения {:?}", self.version);
        }
        for kind in [
            LinuxPackage::Archive,
            LinuxPackage::Deb,
            LinuxPackage::Rpm,
            LinuxPackage::AppImage,
        ] {
            let Some(file) = self.file(kind) else {
                continue;
            };
            if file.path != kind.file_name(&self.version, arch) {
                bail!("Неожиданное имя файла обновления {:?}", file.path);
            }
            if !valid_hash(&file.sha256) {
                bail!("Некорректная контрольная сумма {:?}", file.path);
            }
        }
        Ok(())
    }

    pub fn file(&self, kind: LinuxPackage) -> Option<&FileHash> {
        match kind {
            LinuxPackage::Archive => Some(&self.archive),
            LinuxPackage::Deb => self.deb.as_ref(),
            LinuxPackage::Rpm => self.rpm.as_ref(),
            LinuxPackage::AppImage => self.appimage.as_ref(),
        }
    }

    pub fn newer_than(&self, current: &str) -> bool {
        bundle::compare_versions(&self.version, current).is_gt()
    }
}

pub fn verify_linux(
    envelope: &SignedManifest,
    key: &[u8; 32],
    arch: &str,
) -> Result<LinuxAppManifest> {
    let payload = bundle::signed_payload(envelope, key)
        .context("Подпись обновления приложения недействительна")?;
    let manifest: LinuxAppManifest =
        serde_json::from_slice(&payload).context("Манифест обновления приложения повреждён")?;
    manifest.validate(arch)?;
    Ok(manifest)
}

/// The AppImage file in [`crate::LINUX_APPIMAGE_DIR`], next to the signed
/// Linux manifest it came with.
pub const APPIMAGE: &str = "Iolit.AppImage";

/// The AppImage waiting in `dir` and its version, if its manifest verifies
/// and the file matches. The service checks it after downloading, the window
/// again before swapping its own file for it.
pub fn verified_appimage(
    dir: &std::path::Path,
    key: &[u8; 32],
    arch: &str,
) -> Result<(std::path::PathBuf, String)> {
    let envelope: SignedManifest = serde_json::from_slice(
        &std::fs::read(dir.join(linux_manifest_name(arch))).context("Нет скачанного AppImage")?,
    )?;
    let manifest = verify_linux(&envelope, key, arch)?;
    let hash = manifest.appimage.context("В обновлении нет AppImage")?;
    let path = dir.join(APPIMAGE);
    if !matches(&hash, &std::fs::read(&path)?) {
        bail!("Контрольная сумма AppImage не совпала");
    }
    Ok((path, manifest.version))
}

/// macOS release for one architecture, in the same `app` release as
/// `app-manifest-macos-<arch>.json`: the zipped Iolit.app, which carries the
/// service and its installer. The service installs its part from it; the
/// window replaces its own app with it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MacAppManifest {
    pub schema: u32,
    /// Always [`mac_product`] of the architecture.
    pub product: String,
    pub version: String,
    /// `Iolit-<version>-macos-<arch>.zip`.
    pub app: FileHash,
}

/// The Mac architecture as the release names it: `arm64`, `x86_64`.
pub fn mac_arch() -> &'static str {
    match std::env::consts::ARCH {
        "aarch64" => "arm64",
        other => other,
    }
}

pub fn mac_product(arch: &str) -> String {
    format!("iolit-macos-{arch}")
}

pub fn mac_manifest_name(arch: &str) -> String {
    format!("app-manifest-macos-{arch}.json")
}

pub fn mac_file_name(version: &str, arch: &str) -> String {
    format!("Iolit-{version}-macos-{arch}.zip")
}

impl MacAppManifest {
    pub fn new(version: &str, arch: &str, app: &[u8]) -> Result<Self> {
        let manifest = Self {
            schema: SCHEMA,
            product: mac_product(arch),
            version: version.into(),
            app: FileHash {
                path: mac_file_name(version, arch),
                sha256: bundle::sha256_hex(app),
            },
        };
        manifest.validate(arch)?;
        Ok(manifest)
    }

    pub fn validate(&self, arch: &str) -> Result<()> {
        if self.schema != SCHEMA || self.product != mac_product(arch) {
            bail!("Это не манифест обновления Iolit для macOS {arch}");
        }
        if !valid_version(&self.version) {
            bail!("Некорректная версия приложения {:?}", self.version);
        }
        if self.app.path != mac_file_name(&self.version, arch) {
            bail!("Неожиданное имя файла обновления {:?}", self.app.path);
        }
        if !valid_hash(&self.app.sha256) {
            bail!("Некорректная контрольная сумма {:?}", self.app.path);
        }
        Ok(())
    }
}

pub fn verify_mac(envelope: &SignedManifest, key: &[u8; 32], arch: &str) -> Result<MacAppManifest> {
    let payload = bundle::signed_payload(envelope, key)
        .context("Подпись обновления приложения недействительна")?;
    let manifest: MacAppManifest =
        serde_json::from_slice(&payload).context("Манифест обновления приложения повреждён")?;
    manifest.validate(arch)?;
    Ok(manifest)
}

/// The downloaded app in [`crate::MAC_UPDATES`], next to its signed manifest.
pub const MAC_APP: &str = "update.zip";

/// The app waiting in `dir` and its version, if its manifest verifies and the
/// file matches. The service checks it before installing, the window again
/// before replacing its own app with it.
pub fn verified_mac_app(
    dir: &std::path::Path,
    key: &[u8; 32],
    arch: &str,
) -> Result<(std::path::PathBuf, String)> {
    let envelope: SignedManifest = serde_json::from_slice(
        &std::fs::read(dir.join(mac_manifest_name(arch))).context("Нет скачанного обновления")?,
    )?;
    let manifest = verify_mac(&envelope, key, arch)?;
    let path = dir.join(MAC_APP);
    if !matches(&manifest.app, &std::fs::read(&path)?) {
        bail!("Контрольная сумма скачанного обновления не совпала");
    }
    Ok((path, manifest.version))
}

/// Whether `bytes` is the file `hash` names.
pub fn matches(hash: &FileHash, bytes: &[u8]) -> bool {
    bundle::sha256_hex(bytes) == hash.sha256
}

pub fn verify(envelope: &SignedManifest, key: &[u8; 32]) -> Result<AppManifest> {
    let payload = bundle::signed_payload(envelope, key)
        .context("Подпись обновления приложения недействительна")?;
    let manifest: AppManifest =
        serde_json::from_slice(&payload).context("Манифест обновления приложения повреждён")?;
    manifest.validate()?;
    Ok(manifest)
}

#[cfg(test)]
mod tests {

    #[test]
    fn update_file_names_stay_what_installed_versions_accept() {
        // Versions up to 0.2.6 check exactly this name and this product.
        assert_eq!(installer_name("0.3.0"), "Zapret-Desktop-Setup-0.3.0.exe");
        assert_eq!(PRODUCT, "zapret-desktop-windows");
    }
    use super::*;
    use base64::{Engine, engine::general_purpose::STANDARD};
    use ed25519_dalek::{Signer, SigningKey};

    fn sign(payload: &[u8], key: &SigningKey) -> SignedManifest {
        SignedManifest {
            payload: STANDARD.encode(payload),
            signature: STANDARD.encode(key.sign(payload).to_bytes()),
        }
    }

    #[test]
    fn signed_manifest_verifies_and_checks_the_installer() {
        let key = SigningKey::from_bytes(&[7; 32]);
        let public = key.verifying_key().to_bytes();
        let manifest = AppManifest::new("0.2.0", b"setup").unwrap();
        let envelope = sign(&serde_json::to_vec(&manifest).unwrap(), &key);
        let verified = verify(&envelope, &public).unwrap();
        assert_eq!(verified, manifest);
        assert!(verified.newer_than("0.1.0"));
        assert!(!verified.newer_than("0.2.0"));
        assert!(!verified.newer_than("0.10.0"));
        assert!(verified.check_installer(b"setup").is_ok());
        assert!(verified.check_installer(b"evil").is_err());

        let other = SigningKey::from_bytes(&[8; 32]);
        assert!(
            verify(
                &sign(&serde_json::to_vec(&manifest).unwrap(), &other),
                &public
            )
            .is_err()
        );
    }

    #[test]
    fn linux_manifest_names_its_files_and_refuses_other_products() {
        let key = SigningKey::from_bytes(&[7; 32]);
        let public = key.verifying_key().to_bytes();
        let manifest = LinuxAppManifest::new(
            "0.6.0",
            "x86_64",
            &[
                (LinuxPackage::Archive, b"tar"),
                (LinuxPackage::Deb, b"deb"),
                (LinuxPackage::AppImage, b"img"),
            ],
        )
        .unwrap();
        assert_eq!(manifest.archive.path, "Iolit-0.6.0-linux-x86_64.tar.gz");
        assert_eq!(
            manifest.file(LinuxPackage::Deb).unwrap().path,
            "Iolit-0.6.0-linux-x86_64.deb"
        );
        assert!(manifest.file(LinuxPackage::Rpm).is_none());
        let envelope = sign(&serde_json::to_vec(&manifest).unwrap(), &key);
        let verified = verify_linux(&envelope, &public, "x86_64").unwrap();
        assert_eq!(verified, manifest);
        assert!(matches(&verified.archive, b"tar"));
        assert!(!matches(&verified.archive, b"evil"));
        // Another architecture, the Windows manifest and back.
        assert!(verify_linux(&envelope, &public, "aarch64").is_err());
        assert!(verify(&envelope, &public).is_err());
        let windows = AppManifest::new("0.6.0", b"setup").unwrap();
        let windows = sign(&serde_json::to_vec(&windows).unwrap(), &key);
        assert!(verify_linux(&windows, &public, "x86_64").is_err());
        let mut odd = manifest.clone();
        odd.archive.path = "../iolit.tar.gz".into();
        assert!(odd.validate("x86_64").is_err());
        assert!(LinuxAppManifest::new("0.6.0", "x86_64", &[(LinuxPackage::Deb, b"deb")]).is_err());
    }

    #[test]
    fn bundle_manifests_and_odd_names_are_refused() {
        let key = SigningKey::from_bytes(&[7; 32]);
        let public = key.verifying_key().to_bytes();
        let bundle = br#"{"schema":1,"version":"2026.11.14.1200","flowseal":"1.10.5","archive":{"path":"a","sha256":"00"},"files":[]}"#;
        assert!(verify(&sign(bundle, &key), &public).is_err());
        let mut m = AppManifest::new("0.2.0", b"setup").unwrap();
        m.installer.path = "../evil.exe".into();
        assert!(m.validate().is_err());
        for bad in ["", "1..2", "v1", "1.2.3.4.5", "1.-2"] {
            assert!(AppManifest::new(bad, b"x").is_err(), "{bad}");
        }
    }

    #[test]
    fn mac_manifest_names_its_app_and_refuses_linux_ones() {
        let key = SigningKey::from_bytes(&[3; 32]);
        let public = *key.verifying_key().as_bytes();
        let manifest = MacAppManifest::new("0.6.0", "arm64", b"app").unwrap();
        assert_eq!(manifest.app.path, "Iolit-0.6.0-macos-arm64.zip");
        let envelope = sign(&serde_json::to_vec(&manifest).unwrap(), &key);
        assert_eq!(verify_mac(&envelope, &public, "arm64").unwrap(), manifest);
        assert!(verify_mac(&envelope, &public, "x86_64").is_err());
        let linux = LinuxAppManifest::new(
            "0.6.0",
            "arm64",
            &[(LinuxPackage::Archive, b"a".as_slice())],
        )
        .unwrap();
        let envelope = sign(&serde_json::to_vec(&linux).unwrap(), &key);
        assert!(verify_mac(&envelope, &public, "arm64").is_err());
    }
}
