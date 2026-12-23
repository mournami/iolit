//! Per-CPU manifests use the project's pinned Ed25519 key. Neither the router,
//! the UI nor the manifest supplies a download URL.
use super::{MAX_ARCHIVE, Package};
use anyhow::{Context, Result, ensure};
use reqwest::Client;
use semver::Version;
use serde::{Deserialize, Serialize};
use std::time::Duration;
use zapret_core::bundle::{SignedManifest, public_key, sha256_hex, signed_payload};

const CHANNEL: &str = "https://github.com/mournami/iolit/releases/download/router/";
const FORMAT: &str = "iolit-openwrt-v1";

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Release {
    format: String,
    arch: String,
    version: String,
    sha256: String,
}

fn stable(s: &str) -> Result<Version> {
    let v = Version::parse(s).context("Не удалось определить версию Iolit")?;
    ensure!(
        v.pre.is_empty() && v.build.is_empty(),
        "Нужна стабильная версия Iolit"
    );
    Ok(v)
}

pub(crate) fn check_version(version: &str, installed: Option<&str>) -> Result<bool> {
    let candidate = stable(version)?;
    let current = installed.map(stable).transpose()?;
    ensure!(
        current.as_ref().is_none_or(|v| v <= &candidate),
        "На роутере уже установлена более новая версия Iolit"
    );
    Ok(current.is_some_and(|v| v < candidate))
}

impl Release {
    pub fn from_package(p: &Package) -> Result<Self> {
        ensure!(
            p.version == env!("CARGO_PKG_VERSION"),
            "Версия архива отличается от версии проекта"
        );
        Ok(Self {
            format: FORMAT.into(),
            arch: p.arch.clone(),
            version: p.version.clone(),
            sha256: p.hash.clone(),
        })
    }

    pub fn manifest_name(arch: &str) -> Result<String> {
        ensure!(
            matches!(arch, "aarch64" | "armv7l"),
            "Для процессора {arch} пока нет сборки Iolit"
        );
        Ok(format!("router-{arch}.json"))
    }

    pub fn archive_name(&self) -> String {
        format!("iolit-openwrt-{}-{}.tar.gz", self.arch, self.version)
    }

    fn verify(raw: &[u8], key: &[u8; 32], arch: &str, installed: Option<&str>) -> Result<Self> {
        let envelope: SignedManifest =
            serde_json::from_slice(raw).context("Некорректное описание сборки Iolit")?;
        let payload = signed_payload(&envelope, key)
            .context("Не удалось подтвердить подпись сборки Iolit")?;
        let release: Self =
            serde_json::from_slice(&payload).context("Неизвестный формат сборки Iolit")?;
        ensure!(
            release.format == FORMAT && release.arch == arch,
            "Сборка не подходит для этого роутера"
        );
        ensure!(
            stable(&release.version)? >= stable(env!("CARGO_PKG_VERSION"))?,
            "Сборка роутера устарела"
        );
        check_version(&release.version, installed)?;
        Ok(release)
    }

    fn inspect(&self, bytes: &[u8]) -> Result<Package> {
        ensure!(
            sha256_hex(bytes) == self.sha256,
            "Контрольная сумма загруженного архива не совпала"
        );
        let p = Package::inspect(bytes).context("Архив Iolit повреждён")?;
        ensure!(
            p.arch == self.arch && p.version == self.version,
            "Архив не соответствует подписанному описанию"
        );
        Ok(p)
    }
}

async fn fetch(client: &Client, name: &str, limit: usize) -> Result<Vec<u8>> {
    let mut res = client
        .get(format!("{CHANNEL}{name}"))
        .send()
        .await?
        .error_for_status()?;
    let mut bytes = Vec::new();
    while let Some(chunk) = res.chunk().await? {
        ensure!(chunk.len() <= limit - bytes.len(), "Слишком большой файл");
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

pub struct Included {
    pub arch: &'static str,
    pub manifest: &'static [u8],
    pub bytes: &'static [u8],
}

impl Included {
    fn open(&self, key: &[u8; 32], arch: &str, installed: Option<&str>) -> Result<Package> {
        ensure!(
            self.manifest.len() <= 64 * 1024 && self.bytes.len() <= MAX_ARCHIVE,
            "Слишком большой файл"
        );
        let release = Release::verify(self.manifest, key, arch, installed)?;
        release.inspect(self.bytes)
    }
}

pub(crate) async fn resolve(
    arch: &str,
    installed: Option<&str>,
    signed: &[Included],
) -> Result<Package> {
    let name = Release::manifest_name(arch)?;
    let key = public_key().context("Нет ключа для проверки обновлений")?;
    let local = signed.iter().find(|p| p.arch == arch);
    // An included, signed first install needs no network round trip.
    if installed.is_none()
        && let Some(local) = local
    {
        return local.open(&key, arch, installed);
    }
    let client = Client::builder()
        .https_only(true)
        .user_agent("Iolit-Router")
        .connect_timeout(Duration::from_secs(6))
        .timeout(Duration::from_secs(45))
        .build()?;
    // Network unavailability can fall back to the included release. A bad
    // signature or a rejected version must always stop the operation.
    let raw = match tokio::time::timeout(Duration::from_secs(10), fetch(&client,&name,64*1024)).await {
        Ok(Ok(bytes)) => bytes,
        _ => return local.context("Не удалось получить сборку Iolit. Проверьте интернет на компьютере и повторите проверку")?.open(&key,arch,installed),
    };
    let release = Release::verify(&raw, &key, arch, installed)?;
    if let Some(local) = local
        && sha256_hex(local.bytes) == release.sha256
    {
        return release.inspect(local.bytes);
    }
    let bytes = fetch(&client, &release.archive_name(), MAX_ARCHIVE)
        .await
        .context("Не удалось скачать Iolit с GitHub. Повторите проверку позже")?;
    release.inspect(&bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::{Engine, engine::general_purpose::STANDARD};
    use ed25519_dalek::{Signer, SigningKey};

    #[test]
    fn only_signed_matching_releases_pass() {
        let bytes = crate::tests::archive(false);
        let mut release = Release::from_package(&Package::inspect(bytes).unwrap()).unwrap();
        let signing = SigningKey::from_bytes(&[9; 32]);
        let key = signing.verifying_key().to_bytes();
        let payload = serde_json::to_vec(&release).unwrap();
        let raw = serde_json::to_vec(&SignedManifest {
            payload: STANDARD.encode(&payload),
            signature: STANDARD.encode(signing.sign(&payload).to_bytes()),
        })
        .unwrap();
        let local = Included {
            arch: "aarch64",
            manifest: Box::leak(raw.clone().into_boxed_slice()),
            bytes,
        };
        assert!(local.open(&key, "aarch64", None).is_ok());
        assert!(local.open(&key, "armv7l", None).is_err());
        assert!(local.open(&key, "aarch64", Some("999.0.0")).is_err());
        assert!(local.open(&[0; 32], "aarch64", None).is_err());
        let valid = Release::verify(&raw, &key, "aarch64", None).unwrap();
        valid.inspect(bytes).unwrap();
        assert!(valid.inspect(b"changed").is_err());
        assert!(Release::verify(&raw, &[0; 32], "aarch64", None).is_err());
        assert!(Release::verify(&raw, &key, "armv7l", None).is_err());
        assert!(Release::verify(&raw, &key, "aarch64", Some("999.0.0")).is_err());
        release.version = "999.0.0".into();
        assert!(release.inspect(bytes).is_err());
        assert!(Release::manifest_name("../other").is_err());
        assert!(check_version("0.10.0", Some("0.9.9")).unwrap());
        assert!(!check_version("0.9.9", Some("0.9.9")).unwrap());
        assert!(check_version("0.9.9", Some("unknown")).is_err());
    }
}
