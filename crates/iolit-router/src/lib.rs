//! Desktop-to-router installer. Fixed remote commands, OpenSSH host-key pinning,
//! bounded I/O, and signed releases or embedded test packages (never UI paths).
pub mod release;
use anyhow::{Context, Result, bail};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, io::Read, net::Ipv4Addr, path::PathBuf, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::Command,
};

const MAX_ARCHIVE: usize = 32 * 1024 * 1024;
const MAX_UNPACKED: u64 = 128 * 1024 * 1024;

#[derive(Clone, Serialize)]
pub struct Check {
    pub label: String,
    pub ok: bool,
    pub detail: String,
}
#[derive(Clone, Serialize)]
pub struct RouterInfo {
    pub entware: bool,
    pub address: String,
    pub model: String,
    pub release: String,
    pub arch: String,
    pub installed: Option<String>,
    pub saved: bool,
    pub available: Option<String>,
    pub update: bool,
    pub checks: Vec<Check>,
    pub ready: bool,
    pub needs_internet: bool,
}

impl RouterInfo {
    /// Never change a previous installation's strategy, even if a stale
    /// frontend requests automatic configuration.
    pub fn first_setup(&self, requested: bool) -> bool {
        requested && self.ready && self.installed.is_none() && !self.saved
    }
}

#[derive(Clone, Serialize)]
pub struct SetupOutcome {
    pub changed: bool,
    pub enabled: bool,
    pub notice: Option<String>,
}

/// A successful selection may intentionally keep the original configuration.
fn selection_outcome(snapshot: &serde_json::Value) -> Result<SetupOutcome> {
    let operation = &snapshot["operation"];
    if let Some(error) = operation["error"].as_str().filter(|s| !s.is_empty()) {
        if internet_check_failed(operation) {
            bail!(
                "Роутер не прошёл проверку доступа к интернету. Проверьте подключение роутера, затем повторите настройку. {error}"
            );
        }
        bail!("Подбор не завершился: {error}");
    }
    let changed = operation["winner"].as_str().is_some_and(|s| !s.is_empty());
    let notice = operation["notice"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .map(str::to_owned);
    if !changed && notice.is_none() {
        bail!("Подбор не дал результата. Откройте управление роутером и проверьте соединение");
    }
    let enabled = snapshot["service"]["running"]
        .as_bool()
        .context("Не удалось проверить состояние обхода")?;
    Ok(SetupOutcome {
        changed,
        enabled,
        notice,
    })
}

fn internet_check_failed(operation: &serde_json::Value) -> bool {
    operation["results"].as_array().is_some_and(|results| {
        results
            .iter()
            .any(|result| result["id"] == "internet" && result["ok"] == false)
    })
}

/// iolitctl intentionally exits nonzero for a structured application error.
/// Keep that error distinct from OpenSSH's transport failure (exit 255).
fn command_failure(exit: Option<i32>, stdout: &[u8], stderr: &[u8]) -> String {
    if exit != Some(255)
        && let Ok(reply) = serde_json::from_slice::<serde_json::Value>(stdout)
        && reply["ok"] == false
        && let Some(error) = reply["error"].as_str().filter(|s| !s.trim().is_empty())
    {
        return error.chars().take(4096).collect();
    }
    ssh_error(&String::from_utf8_lossy(stderr)).into()
}

/// The password is deliberately neither Debug nor Serialize and never an argument.
pub struct Connection {
    entware: bool,
    host: Ipv4Addr,
    port: u16,
    password: String,
    known_hosts: PathBuf,
    askpass: PathBuf,
    #[cfg(test)]
    runner: Option<PathBuf>,
}
impl Connection {
    pub fn new(
        host: &str,
        port: u16,
        password: String,
        known_hosts: PathBuf,
        askpass: PathBuf,
    ) -> Result<Self> {
        let host: Ipv4Addr = host
            .trim()
            .parse()
            .context("Введите адрес роутера, например 192.168.1.1")?;
        if !(host.is_private() || host.is_loopback()) || port == 0 {
            bail!("Укажите адрес роутера в домашней сети и порт от 1 до 65535");
        }
        if password.contains(['\0', '\n', '\r']) || password.len() > 1024 {
            bail!("Некорректный пароль");
        }
        Ok(Self {
            entware: false,
            host,
            port,
            password,
            known_hosts,
            askpass,
            #[cfg(test)]
            runner: None,
        })
    }
    pub fn with_entware(mut self, enabled: bool) -> Self {
        self.entware = enabled;
        self
    }
    fn probe(&self) -> String {
        shell(if self.entware {
            include_str!("entware-probe.sh")
        } else {
            include_str!("probe.sh")
        })
    }
    fn entware_command(&self, action: &str) -> String {
        let script =
            include_str!("entware-install.sh").replace("@INIT@", include_str!("entware-init.sh"));
        format!("{} sh {action}", shell(&script))
    }
    fn command(&self, remote: &str) -> Command {
        #[cfg(not(test))]
        let mut cmd = Command::new("ssh");
        #[cfg(test)]
        let mut cmd = Command::new(
            self.runner
                .as_deref()
                .unwrap_or(std::path::Path::new("ssh")),
        );
        cmd.args([
            "-T",
            "-x",
            "-a",
            "-p",
            &self.port.to_string(),
            "-o",
            "ConnectTimeout=8",
            "-o",
            "ConnectionAttempts=1",
            "-o",
            "StrictHostKeyChecking=accept-new",
            "-o",
            "ClearAllForwardings=yes",
            "-o",
            "PermitLocalCommand=no",
            "-o",
            "ControlMaster=no",
            "-o",
            "ControlPath=none",
            "-o",
            "ServerAliveInterval=10",
            "-o",
            "ServerAliveCountMax=2",
            "-o",
            "NumberOfPasswordPrompts=1",
        ]);
        cmd.arg("-o").arg(format!(
            "UserKnownHostsFile=\"{}\"",
            self.known_hosts.display()
        ));
        // Do not change or bypass the machine's SSH configuration.
        if self.password.is_empty() {
            cmd.args(["-o", "BatchMode=yes"]);
        } else {
            cmd.args([
                "-o",
                "PubkeyAuthentication=no",
                "-o",
                "PreferredAuthentications=password,keyboard-interactive",
            ])
            .env("SSH_ASKPASS", &self.askpass)
            .env("SSH_ASKPASS_REQUIRE", "force")
            .env("DISPLAY", ":0")
            .env("IOLIT_ROUTER_ASKPASS", "1")
            .env("IOLIT_ROUTER_PASSWORD", &self.password);
        }
        cmd.arg(format!("root@{}", self.host));
        if self.entware && remote.starts_with("/opt/iolit/bin/iolitctl ") {
            cmd.arg(format!("IOLIT_ENTWARE=1 {remote}"));
        } else {
            cmd.arg(remote);
        }
        #[cfg(windows)]
        cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
        cmd.kill_on_drop(true);
        cmd
    }
    async fn run(&self, remote: &str, input: &[u8], seconds: u64) -> Result<String> {
        if let Some(parent) = self.known_hosts.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }
        let mut cmd = self.command(remote);
        cmd.stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
        let mut child = cmd
            .spawn()
            .context("Не найден SSH-клиент. Установите OpenSSH Client и откройте Iolit заново")?;
        let mut stdin = child.stdin.take().context("SSH: нет входного потока")?;
        let stdout = child.stdout.take().context("SSH: нет выходного потока")?;
        let stderr = child.stderr.take().context("SSH: нет потока ошибок")?;
        let result = tokio::time::timeout(Duration::from_secs(seconds), async {
            let write = async move { stdin.write_all(input).await?; stdin.shutdown().await?; drop(stdin); Ok::<(), std::io::Error>(()) };
            let read = async {
                let mut out = Vec::new(); let mut err = Vec::new();
                let mut stdout = stdout.take(2 * 1024 * 1024);
                let mut stderr = stderr.take(32768);
                tokio::try_join!(stdout.read_to_end(&mut out), stderr.read_to_end(&mut err))?;
                anyhow::Ok((out, err))
            };
            let (_, (out, err), status) = tokio::try_join!(write, async { read.await.map_err(std::io::Error::other) }, child.wait())?;
            if !status.success() { bail!(command_failure(status.code(), &out, &err)); }
            String::from_utf8(out).context("Роутер вернул непонятный ответ")
        }).await.context("Роутер долго не отвечает. Установка могла продолжиться: проверьте подключение перед повтором")??;
        Ok(result)
    }
    // Fetch on the desktop only after identifying a supported OpenWrt CPU.
    // A missing release must not lock users out of their existing installation.
    pub async fn prepare(
        &self,
        embedded: &[&[u8]],
        signed: &[release::Included],
    ) -> Result<(RouterInfo, Option<Package>)> {
        let raw = self.run(&self.probe(), &[], 25).await?;
        let initial = self.check_output(&raw, &[])?;
        let result = if embedded.is_empty() {
            release::resolve(&initial.arch, initial.installed.as_deref(), signed).await
        } else {
            embedded
                .iter()
                .map(|bytes| Package::inspect(bytes))
                .find(|p| p.as_ref().is_ok_and(|p| p.arch == initial.arch))
                .unwrap_or_else(|| {
                    anyhow::bail!("Нет подходящей тестовой сборки для {}", initial.arch)
                })
        };
        let (package, error) = match result {
            Ok(p) => (Some(p), None),
            Err(e) => (None, Some(e.to_string())),
        };
        let mut info = self.finish_check(&raw, package.as_slice()).await?;
        if let (Some(error), Some(check)) = (
            error,
            info.checks.iter_mut().find(|c| c.label == "Сборка Iolit"),
        ) && !initial.arch.starts_with("mips")
        {
            check.detail = error;
        }
        Ok((info, package))
    }

    pub async fn check(&self, packages: &[Package]) -> Result<RouterInfo> {
        let raw = self.run(&self.probe(), &[], 25).await?;
        self.finish_check(&raw, packages).await
    }
    async fn finish_check(&self, raw: &str, packages: &[Package]) -> Result<RouterInfo> {
        let mut info = self.check_output(raw, packages)?;
        if info.installed.is_some() {
            let snapshot = self.snapshot().await?;
            let idle = snapshot["operation"]["busy"] == false;
            info.checks.push(Check {
                label: "Готовность установленного Iolit".into(),
                ok: idle,
                detail: if idle {
                    "Текущих проверок и подбора нет".into()
                } else {
                    "Дождитесь завершения проверки или подбора стратегии".into()
                },
            });
            info.ready &= idle;
        }
        Ok(info)
    }
    fn check_output(&self, raw: &str, packages: &[Package]) -> Result<RouterInfo> {
        let fields = parse_fields(raw);
        if self.entware {
            if fields.get("ENTWARE").map(String::as_str) != Some("yes") {
                bail!(
                    "Нужна оболочка Entware с OPKG и автозапуском. Проверьте порт SSH и подключение хранилища /opt"
                );
            }
        } else if fields.get("OPENWRT").map(String::as_str) != Some("yes") {
            bail!(
                "OpenWrt не найден. Если на роутере установлен Entware, выберите его в списке систем"
            );
        }
        let arch = fields.get("ARCH").cloned().unwrap_or_default();
        let package = packages.iter().find(|p| p.arch == arch);
        let mut checks = vec![];
        let mut add = |label: &str, ok: bool, detail: String| {
            checks.push(Check {
                label: label.into(),
                ok,
                detail,
            })
        };
        add(
            "Доступ администратора",
            fields.get("ROOT").is_some_and(|s| s == "0"),
            if fields.get("ROOT").is_some_and(|s| s == "0") {
                "Подключение к роутеру по SSH".into()
            } else {
                "Для установки нужен доступ root".into()
            },
        );
        let missing = fields
            .get("TOOLS")
            .cloned()
            .unwrap_or_else(|| "нет данных".into());
        let yes = |key: &str| fields.get(key).is_some_and(|v| v == "yes");
        if self.entware {
            let tools = fields.contains_key("TOOLS") && missing.is_empty() && yes("NOBODY");
            add(
                "Системные компоненты",
                tools,
                if !missing.is_empty() {
                    format!("В Entware не хватает команд: {missing}")
                } else if !tools {
                    "В системе нет пользователя nobody".into()
                } else {
                    "Команды Entware доступны".into()
                },
            );
            let firewall = fields.get("FIREWALL").map(String::as_str);
            let queue = yes("QUEUE_MODULES") && matches!(firewall, Some("iptables" | "nft"));
            add(
                "Обработка трафика",
                queue,
                if queue {
                    format!("{} и NFQUEUE доступны", firewall.unwrap_or_default())
                } else {
                    "Не удалось подтвердить поддержку NFQUEUE. На Keenetic проверьте компоненты Netfilter и перезагрузите роутер после их установки.".into()
                },
            );
            let writable = yes("WRITABLE") && !yes("OCCUPIED");
            add(
                "Хранилище Entware",
                writable,
                if writable {
                    "Каталог /opt доступен".into()
                } else {
                    "Проверьте доступ к /opt. Папка Iolit, автозапуск или очередь 200 могут быть заняты".into()
                },
            );
            if package.is_some_and(|p| !p.opt_paths) {
                add(
                    "Совместимость тестовой сборки",
                    yes("LEGACY_PATHS"),
                    if yes("LEGACY_PATHS") {
                        "Системные папки доступны".into()
                    } else {
                        "Для этой системы нужна сборка роутера 0.7.0 с поддержкой /opt".into()
                    },
                );
            }
        } else {
            let manager = fields
                .get("PACKAGE_MANAGER")
                .is_some_and(|s| matches!(s.as_str(), "apk" | "opkg"));
            add(
                "Системные компоненты",
                missing.is_empty() && manager,
                if !missing.is_empty() {
                    format!("Не хватает: {missing}. Нужна сборка OpenWrt с firewall4")
                } else if !manager {
                    "Не найден менеджер пакетов apk или opkg".into()
                } else {
                    "Фаервол и менеджер пакетов доступны".into()
                },
            );
        }
        let installed = fields.get("INSTALLED").cloned();
        let checked = package.map(|p| release::check_version(&p.version, installed.as_deref()));
        let update = matches!(checked, Some(Ok(true)));
        let detail = match &checked {
            Some(Ok(_)) => format!("Iolit {} для {arch}", package.unwrap().version),
            Some(Err(e)) => e.to_string(),
            None if arch.starts_with("mips") => {
                "Для MIPS пока нет сборки Iolit. Сейчас поддерживаются ARM64 и ARMv7".into()
            }
            None => format!("Для {arch} пока нет сборки"),
        };
        add("Сборка Iolit", matches!(checked, Some(Ok(_))), detail);
        if let Some(package) = package {
            let flash = package.unpacked.div_ceil(1024) * 2 + 2048;
            let ram = (package.bytes.len() as u64 + package.unpacked).div_ceil(1024) + 32 * 1024;
            let available_flash = number(&fields, "FLASH_KIB");
            let available_ram = number(&fields, "MEM_KIB").min(number(&fields, "TMP_KIB"));
            add(
                "Место для установки и отката",
                available_flash >= flash,
                format!(
                    "Свободно {} МБ, нужно не менее {} МБ",
                    available_flash / 1024,
                    flash.div_ceil(1024)
                ),
            );
            add(
                "Память для установки",
                available_ram >= ram,
                format!(
                    "Доступно {} МБ, нужно не менее {} МБ",
                    available_ram / 1024,
                    ram.div_ceil(1024)
                ),
            );
        }
        let conflict = fields.get("CONFLICT").cloned().unwrap_or_default();
        add(
            "Другие программы обхода",
            conflict.is_empty(),
            if conflict.is_empty() {
                "Конфликтов не найдено".into()
            } else {
                format!("Сначала остановите {conflict}")
            },
        );
        if !self.entware {
            let offload = fields.get("OFFLOAD").cloned().unwrap_or_default();
            add(
                "Ускорение трафика",
                !offload.contains('1'),
                if offload.contains('1') {
                    "Выключите flow offloading в OpenWrt перед установкой".into()
                } else {
                    "Flow offloading выключен".into()
                },
            );
        }
        let ready = checks.iter().all(|c| c.ok);
        Ok(RouterInfo {
            entware: self.entware,
            address: self.host.to_string(),
            model: fields
                .get("MODEL")
                .cloned()
                .unwrap_or_else(|| "OpenWrt".into()),
            release: fields.get("RELEASE").cloned().unwrap_or_default(),
            arch,
            installed,
            needs_internet: !self.entware && fields.get("QUEUE_MODULES").is_none_or(|v| v != "yes"),
            saved: fields.get("SAVED").is_some_and(|s| s == "yes"),
            available: package.map(|p| p.version.clone()),
            update,
            checks,
            ready,
        })
    }
    pub async fn install(&self, package: &Package) -> Result<()> {
        let remote = if self.entware {
            self.entware_command(&package.hash)
        } else {
            format!("{} sh {}", shell(include_str!("install.sh")), package.hash)
        };
        self.run(&remote, &package.bytes, 600).await.context(
            "Не удалось завершить установку. Проверьте состояние роутера перед повтором",
        )?;
        // Retry only the read after a service restart. Never re-send the installer.
        for delay in [0, 1, 3] {
            tokio::time::sleep(Duration::from_secs(delay)).await;
            if let Ok(status) = self.snapshot().await
                && status["version"] == package.version
            {
                return Ok(());
            }
        }
        bail!(
            "Установка завершилась, но служба не подтвердила новую версию. Повторите проверку роутера"
        )
    }
    pub async fn uninstall(&self, expected: &str) -> Result<()> {
        let snapshot = self.snapshot().await?;
        if snapshot["operation"]["busy"] != false || snapshot["version"] != expected {
            bail!(
                "Служба занята или версия изменилась. Подключитесь снова после завершения проверки"
            );
        }
        let remote = if self.entware {
            self.entware_command("remove")
        } else {
            include_str!("uninstall.sh").to_owned()
        };
        self.run(&remote, &[], 90)
            .await
            .context("Не удалось подтвердить удаление. Подключитесь к роутеру ещё раз")?;
        Ok(())
    }
    pub async fn snapshot(&self) -> Result<serde_json::Value> {
        let raw = self
            .run("/opt/iolit/bin/iolitctl status --json", &[], 20)
            .await?;
        let value: serde_json::Value =
            serde_json::from_str(&raw).context("Не удалось проверить службу Iolit")?;
        if value["ok"] != true {
            bail!("Служба Iolit не отвечает");
        }
        Ok(value["data"].clone())
    }
    pub async fn setup(&self) -> Result<SetupOutcome> {
        if let Err(error) = self
            .run("/opt/iolit/bin/iolitctl select --json", &[], 420)
            .await
        {
            // A failed selection still leaves a readable snapshot with its
            // connectivity results. Do not retry selection or change state.
            if let Ok(snapshot) = self.snapshot().await
                && snapshot["operation"]["busy"] == false
                && snapshot["operation"]["error"].as_str().is_some()
                && internet_check_failed(&snapshot["operation"])
            {
                return selection_outcome(&snapshot);
            }
            return Err(error);
        }
        for _ in 0..180 {
            tokio::time::sleep(Duration::from_secs(2)).await;
            let snapshot = self.snapshot().await?;
            if snapshot["operation"]["busy"] == true {
                continue;
            }
            let mut outcome = selection_outcome(&snapshot)?;
            if outcome.changed {
                self.run("/opt/iolit/bin/iolitctl on", &[], 25).await?;
                if self.snapshot().await?["service"]["running"] != true {
                    bail!("Стратегия выбрана, но обход не запустился");
                }
                outcome.enabled = true;
            }
            // No winner + a notice means the daemon deliberately restored the
            // previous configuration. Do not silently enable or disable it.
            return Ok(outcome);
        }
        bail!("Подбор ещё идёт на роутере. Его можно проверить в управлении роутером")
    }
    pub async fn web_url(&self) -> Result<String> {
        let token = self
            .run(
                if self.entware {
                    "cat /opt/etc/iolit/web-token"
                } else {
                    "cat /etc/iolit/web-token"
                },
                &[],
                15,
            )
            .await?;
        let token = token.trim();
        if token.len() != 64 || !token.bytes().all(|b| b.is_ascii_hexdigit()) {
            bail!("Не удалось получить ссылку управления");
        }
        // The lab exposes the same 8089 port on loopback; home routers use it directly.
        Ok(format!("http://{}:8089/#{token}", self.host))
    }
}
fn shell(script: &str) -> String {
    format!("sh -c '{}'", script.replace('\'', "'\\''"))
}
fn parse_fields(raw: &str) -> BTreeMap<String, String> {
    raw.lines()
        .filter_map(|s| s.split_once('='))
        .map(|(k, v)| (k.into(), v.trim().into()))
        .collect()
}
fn number(fields: &BTreeMap<String, String>, key: &str) -> u64 {
    fields.get(key).and_then(|s| s.parse().ok()).unwrap_or(0)
}
fn ssh_error(stderr: &str) -> &'static str {
    if stderr.contains("REMOTE HOST IDENTIFICATION HAS CHANGED")
        || stderr.contains("Host key verification failed")
    {
        "Изменился ключ роутера. Подключение остановлено: проверьте, не меняли ли роутер или его прошивку"
    } else if stderr.contains("Permission denied") || stderr.contains("Authentication failed") {
        "Пароль не подошёл или вход по SSH запрещён. Проверьте пароль для входа по SSH"
    } else if stderr.contains("timed out")
        || stderr.contains("No route to host")
        || stderr.contains("Network is unreachable")
    {
        "Роутер не отвечает. Подключитесь к его Wi‑Fi или кабелем и проверьте адрес"
    } else if stderr.contains("Connection refused") {
        "Роутер не принимает SSH-подключение. Проверьте порт и доступ по SSH"
    } else if stderr.contains("Bad owner or permissions") {
        "SSH-клиент не может прочитать системные настройки: неверный владелец или права SSH-конфигурации"
    } else {
        "Не удалось выполнить действие на роутере. Проверьте подключение и журнал системы"
    }
}

pub struct Package {
    pub arch: String,
    pub version: String,
    bytes: Vec<u8>,
    pub unpacked: u64,
    hash: String,
    opt_paths: bool,
}
impl Package {
    /// Validate the complete package before any remote mutation.
    pub fn inspect(bytes: &[u8]) -> Result<Self> {
        if bytes.len() > MAX_ARCHIVE {
            bail!("Архив слишком большой");
        }
        let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(bytes));
        let mut files = BTreeMap::new();
        let mut unpacked = 0u64;
        for entry in tar.entries()? {
            let mut entry = entry?;
            let path = entry.path()?.into_owned();
            if !path
                .components()
                .all(|c| matches!(c, std::path::Component::Normal(_)))
                || !path.starts_with("iolit")
            {
                bail!("Небезопасный путь архива");
            }
            if entry.header().entry_type().is_dir() {
                continue;
            }
            if !entry.header().entry_type().is_file() {
                bail!("Ссылки и специальные файлы не разрешены");
            }
            unpacked = unpacked
                .checked_add(entry.size())
                .context("Размер архива")?;
            if unpacked > MAX_UNPACKED {
                bail!("Распакованный архив слишком большой");
            }
            let mut data = Vec::new();
            entry.read_to_end(&mut data)?;
            if files
                .insert(
                    path.strip_prefix("iolit")?.to_string_lossy().to_string(),
                    data,
                )
                .is_some()
            {
                bail!("Повторяющийся путь архива");
            }
        }
        let text = |name: &str| -> Result<&str> {
            std::str::from_utf8(files.get(name).context("Неполный архив")?)
                .context("Некорректные данные архива")
        };
        let arch = text("ARCH")?.trim().to_owned();
        if !matches!(arch.as_str(), "aarch64" | "armv7l") {
            bail!("Неподдерживаемая архитектура архива");
        }
        let version = text("VERSION")?.trim();
        if version.is_empty() || !version.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
            bail!("Некорректная версия");
        }
        let mut covered = std::collections::BTreeSet::new();
        for line in text("SHA256SUMS")?.lines() {
            let (hash, file) = line
                .split_once("  ")
                .context("Некорректный список контрольных сумм")?;
            let file = file.strip_prefix("./").unwrap_or(file);
            let data = files.get(file).context("В архиве отсутствует файл")?;
            if hex::encode(Sha256::digest(data)) != hash || !covered.insert(file) {
                bail!("Контрольные суммы не совпали");
            }
        }
        if files
            .keys()
            .any(|name| name != "SHA256SUMS" && !covered.contains(name.as_str()))
        {
            bail!("Есть файлы без контрольных сумм");
        }
        for required in [
            "install.sh",
            "bin/zapretd",
            "bin/iolitctl",
            "web/index.html",
            "init/iolit.init",
            "runtime/linux/bin/nfqws2",
        ] {
            if !files.contains_key(required) {
                bail!("Неполный архив Iolit");
            }
        }
        Ok(Self {
            arch,
            bytes: bytes.to_vec(),
            version: version.into(),
            unpacked,
            hash: hex::encode(Sha256::digest(bytes)),
            opt_paths: files.contains_key("init/opt-paths-v1"),
        })
    }
}

/// Default gateway only, not a scan of all devices in the network.
pub async fn discover() -> Vec<String> {
    let mut addresses = vec![];
    #[cfg(target_os = "linux")]
    if let Ok(routes) = tokio::fs::read_to_string("/proc/net/route").await {
        for line in routes.lines().skip(1) {
            let columns: Vec<_> = line.split_whitespace().collect();
            if columns.len() > 7
                && columns[1] == "00000000"
                && let Ok(raw) = u32::from_str_radix(columns[2], 16)
            {
                let ip = Ipv4Addr::from(raw.to_le_bytes());
                if ip.is_private() && !addresses.contains(&ip.to_string()) {
                    addresses.push(ip.to_string());
                }
            }
        }
    }
    #[cfg(any(windows, target_os = "macos"))]
    {
        #[cfg(windows)]
        let mut cmd = {
            let mut c = Command::new("route.exe");
            c.args(["print", "-4", "0.0.0.0"]);
            c
        };
        #[cfg(target_os = "macos")]
        let mut cmd = {
            let mut c = Command::new("/sbin/route");
            c.args(["-n", "get", "default"]);
            c
        };
        cmd.kill_on_drop(true);
        if let Ok(Ok(out)) = tokio::time::timeout(Duration::from_secs(5), cmd.output()).await {
            let text = String::from_utf8_lossy(&out.stdout);
            for line in text.lines() {
                #[cfg(windows)]
                let candidate = {
                    let c: Vec<_> = line.split_whitespace().collect();
                    if c.first() == Some(&"0.0.0.0") {
                        c.get(2).copied()
                    } else {
                        None
                    }
                };
                #[cfg(target_os = "macos")]
                let candidate = line.trim().strip_prefix("gateway:").map(str::trim);
                if let Some(ip) = candidate
                    .and_then(|s| s.parse::<Ipv4Addr>().ok())
                    .filter(Ipv4Addr::is_private)
                {
                    addresses.push(ip.to_string());
                }
            }
        }
    }
    addresses
}

/// Invoked before starting Tauri. OpenSSH's askpass child receives only a
/// password prompt; it never starts a second desktop window or uses a shell.
pub fn answer_askpass() -> bool {
    if std::env::var("IOLIT_ROUTER_ASKPASS").as_deref() != Ok("1") {
        return false;
    }
    use std::io::Write;
    if let Ok(password) = std::env::var("IOLIT_ROUTER_PASSWORD") {
        let _ = writeln!(std::io::stdout(), "{password}");
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    pub(super) fn archive(corrupt: bool) -> &'static [u8] {
        let mut files: BTreeMap<&str, Vec<u8>> = BTreeMap::new();
        files.insert("ARCH", b"aarch64\n".to_vec());
        files.insert("VERSION", env!("CARGO_PKG_VERSION").as_bytes().to_vec());
        for file in [
            "install.sh",
            "bin/zapretd",
            "bin/iolitctl",
            "web/index.html",
            "init/iolit.init",
            "runtime/linux/bin/nfqws2",
        ] {
            files.insert(file, b"test".to_vec());
        }
        let manifest = files
            .iter()
            .map(|(name, data)| format!("{}  ./{name}\n", hex::encode(Sha256::digest(data))))
            .collect::<String>();
        files.insert("SHA256SUMS", manifest.into_bytes());
        if corrupt {
            files.insert("install.sh", b"modified".to_vec());
        }
        let mut tar = tar::Builder::new(Vec::new());
        for (file, data) in files {
            let mut header = tar::Header::new_gnu();
            header.set_mode(0o755);
            header.set_size(data.len() as u64);
            header.set_cksum();
            tar.append_data(&mut header, format!("iolit/{file}"), data.as_slice())
                .unwrap();
        }
        let raw = tar.into_inner().unwrap();
        use std::io::Write;
        let mut gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        gzip.write_all(&raw).unwrap();
        Box::leak(gzip.finish().unwrap().into_boxed_slice())
    }
    fn connection(password: &str) -> Connection {
        Connection::new(
            "192.168.1.1",
            22,
            password.into(),
            "/tmp/iolit-test-hosts".into(),
            "/tmp/ask pass".into(),
        )
        .unwrap()
    }
    #[test]
    fn embedded_package_requires_complete_checksums() {
        let package = Package::inspect(archive(false)).unwrap();
        assert_eq!(package.arch, "aarch64");
        assert!(Package::inspect(archive(true)).is_err());
    }
    #[test]
    fn rejects_public_addresses_hostnames_and_shell_injection() {
        for host in [
            "8.8.8.8",
            "router.local",
            "192.168.1.1;id",
            "-oProxyCommand=id",
            "127.0.0.1\nwhoami",
            "0.0.0.0",
        ] {
            assert!(
                Connection::new(host, 22, String::new(), "hosts".into(), "askpass".into()).is_err(),
                "{host}"
            );
        }
        assert!(
            Connection::new(
                "127.0.0.1",
                2222,
                String::new(),
                "hosts".into(),
                "askpass".into()
            )
            .is_ok()
        );
    }
    #[test]
    fn password_never_appears_in_process_arguments() {
        let connection = connection("secret; $(not-a-command)");
        let command = connection.command("id -u");
        let args = command
            .as_std()
            .get_args()
            .map(|a| a.to_string_lossy())
            .collect::<Vec<_>>();
        assert!(args.iter().all(|arg| !arg.contains("secret")));
        assert!(args.contains(&"StrictHostKeyChecking=accept-new".into()));
        assert!(
            !args
                .iter()
                .any(|arg| arg.contains("StrictHostKeyChecking=no"))
        );
        assert!(args.contains(&"PreferredAuthentications=password,keyboard-interactive".into()));
    }
    #[test]
    fn empty_password_does_not_open_an_interactive_prompt() {
        let connection = connection("");
        let command = connection.command("true");
        assert!(
            command
                .as_std()
                .get_args()
                .any(|arg| arg == "BatchMode=yes")
        );
        assert!(
            !command
                .as_std()
                .get_envs()
                .any(|(key, _)| key == "IOLIT_ROUTER_PASSWORD")
        );
    }
    #[test]
    fn ssh_errors_do_not_echo_remote_output_or_password() {
        assert!(!ssh_error("Permission denied: secret").contains("secret"));
        assert!(ssh_error("Host key verification failed").contains("ключ"));
        assert!(ssh_error("Bad owner or permissions").contains("права"));
    }
    #[test]
    fn scripts_do_not_modify_router_network() {
        let probe = include_str!("probe.sh");
        assert!(!probe.contains("uci set"));
        assert!(!probe.contains("uci commit"));
        assert!(!include_str!("install.sh").contains("--force"));
    }
    fn probe() -> String {
        "OPENWRT=yes\nMODEL=Test router\nRELEASE=25.12.6\nARCH=aarch64\nROOT=0\nTOOLS=\nPACKAGE_MANAGER=apk\nFLASH_KIB=100000\nTMP_KIB=200000\nMEM_KIB=200000\nOFFLOAD=\nCONFLICT=\n".into()
    }
    #[test]
    fn preflight_blocks_low_space_conflicts_offload_and_missing_payloads() {
        let connection = connection("");
        let package = Package::inspect(archive(false)).unwrap();
        let packages = [package];
        assert!(connection.check_output(&probe(), &packages).unwrap().ready);
        assert!(!connection.check_output(&probe(), &[]).unwrap().ready);
        for (old, new) in [
            ("FLASH_KIB=100000", "FLASH_KIB=1"),
            ("MEM_KIB=200000", "MEM_KIB=1"),
            ("CONFLICT=", "CONFLICT=nfqws2"),
            ("OFFLOAD=", "OFFLOAD=1"),
            ("TOOLS=", "TOOLS=nft"),
            ("ROOT=0", "ROOT=1000"),
            ("ARCH=aarch64", "ARCH=mips"),
        ] {
            let info = connection
                .check_output(&probe().replace(old, new), &packages)
                .unwrap();
            assert!(!info.ready, "must block {new}");
        }
        assert!(connection.check_output("OPENWRT=no", &packages).is_err());
    }
    #[test]
    fn entware_requires_an_explicit_shell_and_compatible_storage() {
        let c = connection("").with_entware(true);
        let mut package = Package::inspect(archive(false)).unwrap();
        let data = "ENTWARE=yes\nMODEL=Test\nARCH=aarch64\nROOT=0\nTOOLS=\nNOBODY=yes\nFIREWALL=iptables\nQUEUE_MODULES=yes\nWRITABLE=yes\nFLASH_KIB=100000\nTMP_KIB=200000\nMEM_KIB=200000\n";
        assert!(c.check_output(&probe(), &[]).is_err());
        assert!(connection("").check_output(data, &[]).is_err());
        assert!(
            !c.check_output(data, std::slice::from_ref(&package))
                .unwrap()
                .ready
        );
        let legacy = c
            .check_output(
                &format!("{data}LEGACY_PATHS=yes\n"),
                std::slice::from_ref(&package),
            )
            .unwrap();
        assert!(legacy.entware && legacy.ready && !legacy.needs_internet);
        package.opt_paths = true;
        let check = |raw: &str| c.check_output(raw, std::slice::from_ref(&package)).unwrap();
        assert!(check(data).ready);
        assert!(check(&data.replace("iptables", "nft")).ready);
        for field in [
            "NOBODY=yes",
            "FIREWALL=iptables",
            "QUEUE_MODULES=yes",
            "WRITABLE=yes",
            "ARCH=aarch64",
            "TOOLS=",
        ] {
            assert!(!check(&data.replace(field, "")).ready, "{field}");
        }
        assert!(!check(&format!("{data}OCCUPIED=yes\n")).ready);
        assert!(!check(&data.replace("aarch64", "mips")).ready);
        assert!(!c.entware_command("remove").contains("sh iolit/install.sh"));
        assert!(!c.probe().contains("opkg install"));
        let cmd = c.command("/opt/iolit/bin/iolitctl status --json");
        assert_eq!(
            cmd.as_std().get_args().last().unwrap(),
            "IOLIT_ENTWARE=1 /opt/iolit/bin/iolitctl status --json"
        );
    }
    #[test]
    fn only_a_clean_install_can_start_setup_automatically() {
        let c = connection("");
        let packages = [Package::inspect(archive(false)).unwrap()];
        let inspect = |extra: &str| {
            c.check_output(&format!("{}{extra}", probe()), &packages)
                .unwrap()
        };
        let fresh = inspect("");
        assert!(fresh.first_setup(true));
        assert!(fresh.needs_internet);
        assert!(!fresh.first_setup(false));
        assert!(!inspect("QUEUE_MODULES=yes\n").needs_internet);
        for extra in ["SAVED=yes\n", "INSTALLED=0.0.1\n", "FLASH_KIB=1\n"] {
            assert!(!inspect(extra).first_setup(true));
        }
    }

    #[test]
    fn version_controls_install_action() {
        let c = connection("");
        let packages = [Package::inspect(archive(false)).unwrap()];
        let for_version = |v: &str| {
            c.check_output(&format!("{}INSTALLED={v}\n", probe()), &packages)
                .unwrap()
        };
        let same = for_version(env!("CARGO_PKG_VERSION"));
        assert!(same.ready && !same.update);
        let older = for_version("0.0.1");
        assert!(older.ready && older.update);
        assert!(!for_version("999.0.0").ready);
        assert!(!for_version("unknown").ready);
    }
    #[cfg(unix)]
    #[tokio::test]
    async fn uninstall_requires_idle_matching_version_and_keeps_settings() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let runner = dir.path().join("fake-ssh");
        let marker = dir.path().join("requested");
        let mut c = connection("");
        c.runner = Some(runner.clone());
        c.known_hosts = dir.path().join("known_hosts");
        for (busy, expected, allowed) in [
            (true, "0.6.3", false),
            (false, "0.6.4", false),
            (false, "0.6.3", true),
        ] {
            let status =
                serde_json::json!({"ok":true,"data":{"version":"0.6.3","operation":{"busy":busy}}});
            let script = format!(
                r#"#!/bin/sh
for last; do :; done
case "$last" in
  *--purge*) exit 42;;
  *--uninstall*) touch '{}';;
  *'status --json') echo '{status}';;
  *) exit 43;;
esac
"#,
                marker.display()
            );
            std::fs::write(&runner, script).unwrap();
            std::fs::set_permissions(&runner, std::fs::Permissions::from_mode(0o700)).unwrap();
            assert_eq!(c.uninstall(expected).await.is_ok(), allowed);
            assert_eq!(marker.exists(), allowed);
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn ssh_transport_uploads_exact_payload_then_checks_service() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let runner = dir.path().join("fake-ssh");
        // A transport fixture, not a substitute for VM acceptance: no router files touched.
        let script = format!(
            "#!/bin/sh\nfor last; do :; done\ncase \"$last\" in *package.tar.gz*) cat > '{}';; esac\nprintf '%s\\n' '{{\"ok\":true,\"data\":{{\"version\":\"{}\",\"service\":{{\"running\":false}}}}}}'\n",
            dir.path().join("uploaded").display(),
            env!("CARGO_PKG_VERSION")
        );
        std::fs::write(&runner, script).unwrap();
        std::fs::set_permissions(&runner, std::fs::Permissions::from_mode(0o700)).unwrap();
        let mut connection = connection("");
        connection.runner = Some(runner);
        connection.known_hosts = dir.path().join("known_hosts");
        let package = Package::inspect(archive(false)).unwrap();
        connection.install(&package).await.unwrap();
        assert_eq!(
            std::fs::read(dir.path().join("uploaded")).unwrap(),
            package.bytes
        );
    }
    #[test]
    fn direct_connectivity_is_a_success_without_changing_enabled_state() {
        for running in [true, false] {
            let snapshot = serde_json::json!({"service":{"running":running}, "operation":{
                "winner":null, "error":null, "notice":"Все проверенные соединения доступны без обхода. Исходная настройка сохранена."
            }});
            let outcome = selection_outcome(&snapshot).unwrap();
            assert!(!outcome.changed);
            assert_eq!(outcome.enabled, running);
            assert!(outcome.notice.unwrap().contains("без обхода"));
        }
    }
    #[test]
    fn selection_errors_and_missing_results_are_not_successes() {
        for operation in [
            serde_json::json!({"error":"cancelled","notice":"previous notice"}),
            serde_json::json!({"winner":null,"notice":null,"error":null}),
        ] {
            assert!(
                selection_outcome(
                    &serde_json::json!({"service":{"running":true},"operation":operation})
                )
                .is_err()
            );
        }
        let selected = selection_outcome(&serde_json::json!({"service":{"running":false},"operation":{"winner":"general","error":null,"notice":null}})).unwrap();
        assert!(selected.changed);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn successful_no_change_setup_never_sends_enable_command() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let runner = dir.path().join("fake-ssh");
        let calls = dir.path().join("calls");
        let reply = serde_json::json!({"ok":true,"data":{"service":{"running":false},"operation":{"busy":false,"winner":null,"error":null,"notice":"Все проверенные соединения доступны без обхода. Исходная настройка сохранена."}}}).to_string();
        let script = format!(
            "#!/bin/sh\nfor last; do :; done\nprintf '%s\\n' \"$last\" >> '{}'\nprintf '%s\\n' '{}'\n",
            calls.display(),
            reply
        );
        std::fs::write(&runner, script).unwrap();
        std::fs::set_permissions(&runner, std::fs::Permissions::from_mode(0o700)).unwrap();
        let mut connection = connection("");
        connection.runner = Some(runner);
        connection.known_hosts = dir.path().join("known_hosts");
        let outcome = connection.setup().await.unwrap();
        assert!(!outcome.changed);
        assert!(!outcome.enabled);
        let calls = std::fs::read_to_string(calls).unwrap();
        assert!(calls.contains("select --json"));
        assert!(!calls.contains("iolitctl on"));
    }
    #[test]
    fn structured_cli_failure_is_not_an_ssh_failure() {
        let reply =
            br#"{"ok":false,"error":"Selection failed [STRATEGY-NONE]","code":"STRATEGY-NONE"}"#;
        assert_eq!(
            command_failure(Some(1), reply, b""),
            "Selection failed [STRATEGY-NONE]"
        );
        assert!(
            !command_failure(Some(255), reply, b"Connection refused").contains("STRATEGY-NONE")
        );
        assert!(command_failure(Some(255), reply, b"Connection refused").contains("SSH"));
    }
    #[test]
    fn failed_internet_check_gives_connection_guidance() {
        let snapshot = serde_json::json!({"service":{"running":true},"operation":{"busy":false,"winner":null,"error":"No strategy [STRATEGY-NONE]","results":[{"id":"internet","ok":false}]}});
        let error = selection_outcome(&snapshot).err().unwrap().to_string();
        assert!(error.contains("доступа к интернету"));
        assert!(error.contains("STRATEGY-NONE"));
    }
}
