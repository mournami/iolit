//! Unprivileged command-line client for the same daemon API used by the window.
use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::{io::Write, path::PathBuf, time::Duration};
use zapret_core::{DaemonCommand, DoctorResult, Operation, Snapshot, ipc};

const USAGE: &str = "iolitctl [--json] <команда>
  status                 Состояние службы и текущей операции
  on | off               Включить или выключить обход
  select                 Подобрать стратегию и дождаться результата
  check                  Проверить соединения и дождаться результата
  doctor                 Найти проблемы с окружением
  strategy <id>          Выбрать стратегию
  domains list           Показать пользовательские домены
  domains add <домен>     Добавить домен
  domains remove <домен>  Удалить домен
  report <файл>          Сохранить диагностический отчёт
  web                    Ссылка на веб-интерфейс роутера (нужен root)
  --help | --version";

struct Options {
    command: DaemonCommand,
    report: Option<PathBuf>,
    json: bool,
}

fn parse(args: &[String]) -> Result<Options> {
    let json = args.iter().any(|s| s == "--json");
    let args: Vec<_> = args
        .iter()
        .filter(|s| *s != "--json")
        .map(String::as_str)
        .collect();
    let mut report = None;
    let command = match args.as_slice() {
        ["status"] => DaemonCommand::Snapshot,
        ["on"] => DaemonCommand::Enable,
        ["off"] => DaemonCommand::Disable,
        ["select"] => DaemonCommand::SelectStrategy,
        ["check"] => DaemonCommand::Diagnose,
        ["doctor"] => DaemonCommand::Doctor,
        ["strategy", id] => DaemonCommand::SetStrategy {
            strategy_id: (*id).into(),
        },
        ["domains", "list"] => DaemonCommand::Domains,
        ["domains", "add", domain] => DaemonCommand::AddDomain {
            domain: (*domain).into(),
        },
        ["domains", "remove", domain] => DaemonCommand::RemoveDomain {
            domain: (*domain).into(),
        },
        ["report", path] => {
            report = Some(PathBuf::from(path));
            DaemonCommand::Report
        }
        _ => bail!("{USAGE}"),
    };
    Ok(Options {
        command,
        report,
        json,
    })
}

async fn operation() -> Result<Value> {
    tokio::time::timeout(Duration::from_secs(240), async {
        loop {
            let snapshot: Snapshot = ipc::request_command(DaemonCommand::Snapshot).await?;
            if !snapshot.operation.busy {
                if let Some(error) = &snapshot.operation.error {
                    bail!("{error}");
                }
                return Ok(serde_json::to_value(snapshot.operation)?);
            }
            tokio::time::sleep(Duration::from_millis(300)).await;
        }
    })
    .await
    .context("Истекло время ожидания. Проверьте состояние через iolitctl status.")?
}

async fn execute(options: &Options) -> Result<Value> {
    let mut data: Value = ipc::request_command(options.command.clone()).await?;
    if matches!(
        options.command,
        DaemonCommand::SelectStrategy | DaemonCommand::Diagnose
    ) {
        data = operation().await?;
    }
    if let Some(path) = &options.report {
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(std::path::Path::new("."));
        let mut file =
            tempfile::NamedTempFile::new_in(parent).context("Не удалось создать файл отчёта")?;
        serde_json::to_writer_pretty(&mut file, &data)?;
        file.write_all(b"\n")?;
        file.persist(path).context("Не удалось сохранить отчёт")?;
        return Ok(json!({"path":path}));
    }
    Ok(data)
}

fn human(command: &DaemonCommand, data: Value) -> Result<()> {
    match command {
        DaemonCommand::Snapshot => {
            let snapshot: Snapshot = serde_json::from_value(data)?;
            let s = snapshot.service;
            println!(
                "Iolit {}\nОбход {}\nДвижок {}\nСтратегия {}",
                snapshot.version,
                if s.running {
                    "включён"
                } else {
                    "выключен"
                },
                s.engine,
                s.strategy
            );
            for warning in s.warnings {
                println!("{warning}");
            }
            if snapshot.operation.busy {
                println!("{}", snapshot.operation.stage);
            }
            if let Some(error) = snapshot.operation.error {
                println!("{error}");
            }
        }
        DaemonCommand::SelectStrategy | DaemonCommand::Diagnose => {
            let op: Operation = serde_json::from_value(data)?;
            println!("{}", op.stage);
            for check in op.results {
                println!(
                    "{} · {} · {} мс · {}",
                    check.name,
                    check.protocol,
                    check.latency_ms,
                    if check.ok {
                        "доступно"
                    } else {
                        "ошибка"
                    }
                );
                if !check.detail.is_empty() {
                    println!("{}", check.detail);
                }
                if let Some(warning) = check.warning {
                    println!("{warning}");
                }
            }
            if let Some(winner) = op.winner {
                println!("Выбрана стратегия {winner}");
            }
            if let Some(notice) = op.notice {
                println!("{notice}");
            }
        }
        DaemonCommand::Doctor => {
            let doctor: DoctorResult = serde_json::from_value(data)?;
            for check in doctor.checks {
                match check.code {
                    Some(code) => println!("{} · проблема [{code}]", check.name),
                    None if check.ok => println!("{} · OK", check.name),
                    None => println!("{} · проблема", check.name),
                }
                if let Some(detail) = check.detail {
                    println!("{detail}");
                }
            }
        }
        DaemonCommand::Domains => {
            for domain in serde_json::from_value::<Vec<String>>(data)? {
                println!("{domain}");
            }
        }
        DaemonCommand::Enable => println!("Обход включён"),
        DaemonCommand::Disable => println!("Обход выключен"),
        DaemonCommand::Report => {
            println!("Отчёт сохранён в {}", data["path"].as_str().unwrap_or(""))
        }
        _ => println!("Готово"),
    }
    Ok(())
}

/// Links to the router's web interface, one per home network address. The
/// token goes in the fragment, which the browser never sends to the server.
fn web_links() -> Result<Vec<String>> {
    let token_file = std::path::Path::new(zapret_core::LINUX_DATA).join(zapret_core::WEB_TOKEN);
    let token = std::fs::read_to_string(&token_file)
        .context("Веб-интерфейс не запущен или нет прав: запустите от root на роутере")?;
    let output = std::process::Command::new("ip")
        .args(["-4", "-o", "addr", "show"])
        .output()
        .context("Не удалось узнать адреса роутера")?;
    let links = home_addresses(&String::from_utf8_lossy(&output.stdout))
        .into_iter()
        .map(|ip| format!("http://{ip}:{}/#{}", zapret_core::WEB_PORT, token.trim()))
        .collect::<Vec<_>>();
    if links.is_empty() {
        bail!("У роутера нет адреса в домашней сети");
    }
    Ok(links)
}

/// Private IPv4 addresses from `ip -4 -o addr show`, without loopback.
fn home_addresses(text: &str) -> Vec<std::net::Ipv4Addr> {
    text.lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            words.find(|w| *w == "inet")?;
            words.next()?.split('/').next()?.parse().ok()
        })
        .filter(|ip: &std::net::Ipv4Addr| ip.is_private() && !ip.is_loopback())
        .collect()
}

#[tokio::main]
async fn main() -> std::process::ExitCode {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if args == ["--help"] || args == ["-h"] || args.is_empty() {
        println!("{USAGE}");
        return std::process::ExitCode::SUCCESS;
    }
    if args == ["--version"] {
        println!("iolitctl {}", zapret_core::VERSION);
        return std::process::ExitCode::SUCCESS;
    }
    if args == ["web"] {
        return match web_links() {
            Ok(links) => {
                println!("Откройте в браузере на устройстве из домашней сети:");
                for link in links {
                    println!("  {link}");
                }
                println!("Ссылка содержит ключ доступа: не пересылайте её.");
                std::process::ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("{error:#}");
                std::process::ExitCode::FAILURE
            }
        };
    }
    let json_mode = args.iter().any(|s| s == "--json");
    let result = async {
        let options = parse(&args)?;
        let data = execute(&options).await?;
        if options.json {
            println!("{}", json!({"ok":true, "data":data}));
        } else {
            human(&options.command, data)?;
        }
        Ok::<_, anyhow::Error>(())
    }
    .await;
    match result {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            if json_mode {
                println!("{}", json!({"ok":false, "error":format!("{error:#}")}));
            } else {
                eprintln!("{error:#}");
            }
            std::process::ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn web_links_use_home_addresses_only() {
        let text = "1: lo    inet 127.0.0.1/8 scope host lo\n4: br-lan    inet 192.168.1.1/24 brd 192.168.1.255 scope global br-lan\n5: wan    inet 100.70.3.4/10 scope global wan\n6: wan6    inet 85.1.2.3/24 scope global wan6\n";
        assert_eq!(
            home_addresses(text),
            vec!["192.168.1.1".parse::<std::net::Ipv4Addr>().unwrap()]
        );
    }
}
