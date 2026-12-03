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
                println!(
                    "{} · {}",
                    check.name,
                    if check.ok { "OK" } else { "проблема" }
                );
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
