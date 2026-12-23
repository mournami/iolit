//! Unprivileged command-line client for the same daemon API used by the window.
mod art;
mod completions;
mod explain;
mod help;
mod live;
mod man;
mod term;
mod view;

use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::{io::Write, path::PathBuf, process::ExitCode};
use term::{Role, Theme};
use view::Screen;
use zapret_core::{DaemonCommand, DoctorResult, ErrorCode, Operation, Snapshot, ipc};

/// The user stopped the command with Ctrl+C; exit code 130, as a shell does.
#[derive(Debug)]
struct Interrupted;

impl std::fmt::Display for Interrupted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Прервано")
    }
}

impl std::error::Error for Interrupted {}

/// Prints a line, ignoring a closed pipe (`iolitctl status | head`).
fn say(line: impl std::fmt::Display) {
    let _ = writeln!(std::io::stdout().lock(), "{line}");
}

/// What a parsed command line asks for.
#[derive(Debug, PartialEq)]
enum Request {
    Help(Option<String>),
    Version,
    Preview,
    Explain(Option<String>),
    Web,
    /// The completion script for a shell.
    Completions(String),
    Service(Action),
}

/// A request served by the daemon and the screen that shows its answer.
#[derive(Debug, PartialEq)]
enum Action {
    Status,
    On,
    Off,
    Select,
    Repair,
    Check,
    Watch,
    Cancel,
    Doctor,
    Strategies,
    Strategy(String),
    Domains,
    AddDomain(String),
    RemoveDomain(String),
    Youtube(Option<String>),
    Telegram(Option<bool>),
    Auto(Option<bool>),
    Dns(bool),
    Update,
    Logs,
    Report(PathBuf),
}

impl Action {
    fn command(&self) -> DaemonCommand {
        match self {
            Self::Status | Self::Watch | Self::Strategies => DaemonCommand::Snapshot,
            // `run` reads the snapshot first to say which version it installs.
            Self::Update => DaemonCommand::UpdateApp,
            Self::Youtube(None) | Self::Telegram(None) | Self::Auto(None) => {
                DaemonCommand::Snapshot
            }
            Self::On => DaemonCommand::Enable,
            Self::Off => DaemonCommand::Disable,
            Self::Select => DaemonCommand::SelectStrategy,
            Self::Repair => DaemonCommand::RepairStrategy,
            Self::Check => DaemonCommand::Diagnose,
            Self::Cancel => DaemonCommand::CancelOperation,
            Self::Doctor => DaemonCommand::Doctor,
            Self::Strategy(id) => DaemonCommand::SetStrategy {
                strategy_id: id.clone(),
            },
            Self::Domains => DaemonCommand::Domains,
            Self::AddDomain(domain) => DaemonCommand::AddDomain {
                domain: domain.clone(),
            },
            Self::RemoveDomain(domain) => DaemonCommand::RemoveDomain {
                domain: domain.clone(),
            },
            Self::Youtube(Some(mode)) => DaemonCommand::SetYoutubeWs { mode: mode.clone() },
            Self::Telegram(Some(enabled)) => DaemonCommand::SetTelegramProxy { enabled: *enabled },
            Self::Auto(Some(enabled)) => DaemonCommand::SetAutoSwitch { enabled: *enabled },
            Self::Dns(enabled) => DaemonCommand::SetSecureDns { enabled: *enabled },
            Self::Logs => DaemonCommand::Logs,
            Self::Report(_) => DaemonCommand::Report,
        }
    }

    /// Long operations the command waits for, with their title on screen.
    fn waits(&self) -> Option<&'static str> {
        match self {
            Self::Select => Some("Подбираем стратегию"),
            Self::Repair => Some("Чиним то, что сломалось"),
            Self::Check => Some("Проверяем соединения"),
            _ => None,
        }
    }

    /// What Ctrl+C did to the operation.
    fn cancelled(&self) -> &'static str {
        match self {
            Self::Check => "Проверка отменена.",
            _ => SEARCH_CANCELLED,
        }
    }
}

const SEARCH_CANCELLED: &str = "Отменено. Служба вернула настройку, которая была до подбора.";

struct Flags {
    json: bool,
}

fn switch(word: &str) -> Option<bool> {
    match word {
        "on" => Some(true),
        "off" => Some(false),
        _ => None,
    }
}

fn parse(args: &[String]) -> Result<(Request, Flags)> {
    let flags = Flags {
        json: args.iter().any(|s| s == "--json"),
    };
    let words: Vec<&str> = args
        .iter()
        .map(String::as_str)
        .filter(|s| !matches!(*s, "--json" | "--no-color"))
        .collect();
    let action = Request::Service;
    let request = match words.as_slice() {
        [] | ["help" | "--help" | "-h"] => Request::Help(None),
        ["help", topic] | [topic, "--help" | "-h"] => Request::Help(Some((*topic).into())),
        ["--version" | "-V" | "version"] => Request::Version,
        ["explain" | "codes"] => Request::Explain(None),
        ["explain", code] => Request::Explain(Some((*code).into())),
        ["web"] => Request::Web,
        ["preview"] => Request::Preview,
        ["completions", shell] if completions::script(shell).is_some() => {
            Request::Completions((*shell).into())
        }
        ["status"] => action(Action::Status),
        ["on"] => action(Action::On),
        ["off"] => action(Action::Off),
        ["select"] => action(Action::Select),
        ["repair"] => action(Action::Repair),
        ["check"] => action(Action::Check),
        ["watch"] => action(Action::Watch),
        ["cancel"] => action(Action::Cancel),
        ["doctor"] => action(Action::Doctor),
        ["strategies"] | ["strategy"] => action(Action::Strategies),
        ["strategy", id] => action(Action::Strategy((*id).into())),
        ["domains"] | ["domains", "list"] => action(Action::Domains),
        ["domains", "add", domain] => action(Action::AddDomain((*domain).into())),
        ["domains", "remove" | "rm", domain] => action(Action::RemoveDomain((*domain).into())),
        ["youtube"] => action(Action::Youtube(None)),
        ["youtube", mode] => action(Action::Youtube(Some((*mode).into()))),
        ["telegram"] => action(Action::Telegram(None)),
        ["telegram", state] if switch(state).is_some() => action(Action::Telegram(switch(state))),
        ["auto"] => action(Action::Auto(None)),
        ["auto", state] if switch(state).is_some() => action(Action::Auto(switch(state))),
        ["dns", state] if switch(state).is_some() => {
            action(Action::Dns(switch(state).unwrap_or_default()))
        }
        ["update"] => action(Action::Update),
        ["logs"] => action(Action::Logs),
        ["report", path] => action(Action::Report(PathBuf::from(path))),
        [first, ..] if help::find(first).is_some() => {
            bail!("Не те аргументы у «{first}». Как правильно: iolitctl help {first}")
        }
        [first, ..] => bail!("Нет такой команды: «{first}». Все команды: iolitctl help"),
    };
    Ok((request, flags))
}

async fn snapshot() -> Result<Snapshot> {
    ipc::request_command(DaemonCommand::Snapshot).await
}

/// Waits for a long operation without drawing anything (JSON mode).
async fn wait_quietly() -> Result<Operation> {
    tokio::time::timeout(std::time::Duration::from_secs(300), async {
        loop {
            let snapshot = snapshot().await?;
            if !snapshot.operation.busy {
                if let Some(error) = &snapshot.operation.error {
                    bail!("{error}");
                }
                return Ok(snapshot.operation);
            }
            tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        }
    })
    .await
    .context("Истекло время ожидания. Проверьте состояние: iolitctl status")?
}

fn save_report(path: &std::path::Path, data: &Value) -> Result<()> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(std::path::Path::new("."));
    let mut file =
        tempfile::NamedTempFile::new_in(parent).context("Не удалось создать файл отчёта")?;
    serde_json::to_writer_pretty(&mut file, data)?;
    file.write_all(b"\n")?;
    file.persist(path).context("Не удалось сохранить отчёт")?;
    Ok(())
}

/// Machine answer: the daemon's data for `{"ok": true, "data": …}`.
async fn run_json(action: &Action) -> Result<Value> {
    let mut data: Value = ipc::request_command(action.command()).await?;
    if action.waits().is_some() {
        data = serde_json::to_value(wait_quietly().await?)?;
    }
    if let Action::Report(path) = action {
        save_report(path, &data)?;
        return Ok(json!({ "path": path }));
    }
    Ok(data)
}

fn print(lines: Vec<String>) {
    let mut out = std::io::stdout().lock();
    for line in lines {
        let _ = writeln!(out, "{line}");
    }
}

/// Follows a running operation and shows how it ended. With `cancelled`,
/// Ctrl+C cancels the operation and that text says what it undid.
async fn follow(screen: &Screen<'_>, title: &str, cancelled: Option<&str>) -> Result<()> {
    let outcome = live::Follow {
        theme: screen.theme,
        columns: screen.columns,
        title,
        cancel: cancelled.is_some(),
    }
    .run()
    .await?;
    let state = match outcome {
        live::Outcome::Done(state) => state,
        live::Outcome::Cancelled => {
            print(vec![String::new()]);
            print(screen.result(false, cancelled.unwrap_or(SEARCH_CANCELLED)));
            print(vec![String::new()]);
            return Err(Interrupted.into());
        }
        live::Outcome::Left => {
            print(screen.text(
                Role::Dim,
                2,
                "Перестали следить. Служба продолжает, проверить: iolitctl status",
            ));
            return Ok(());
        }
    };
    if let Some(error) = &state.operation.error {
        let mut lines = vec![String::new(), screen.title(&state.operation.stage)];
        if !state.operation.results.is_empty() {
            lines.push(String::new());
            lines.extend(screen.checks(&state.operation.results));
        }
        lines.push(String::new());
        print(lines);
        bail!("{error}");
    }
    print(screen.finished(&state.operation, &state.strategies));
    Ok(())
}

async fn run(action: Action, screen: &Screen<'_>) -> Result<()> {
    let t = screen.theme;
    match &action {
        Action::Status => print(screen.status(&snapshot().await?)),
        Action::Strategies => print(screen.strategies(&snapshot().await?)),
        Action::Youtube(None) => print(screen.video(&snapshot().await?)),
        Action::Telegram(None) => print(screen.telegram(&snapshot().await?)),
        Action::Auto(None) => print(screen.auto_switch(&snapshot().await?)),
        Action::Watch => {
            let state = snapshot().await?;
            if state.operation.busy {
                follow(screen, "Идёт проверка", None).await?;
            } else if state.operation.stage.is_empty() && state.operation.results.is_empty() {
                print(vec![String::new()]);
                print(screen.text(Role::Dim, 2, "Сейчас ничего не проверяется."));
                print(vec![
                    String::new(),
                    screen.hint("iolitctl check", "проверить соединения"),
                    String::new(),
                ]);
            } else {
                print(vec![String::new()]);
                print(screen.text(
                    Role::Dim,
                    2,
                    "Сейчас ничего не проверяется. Последний результат:",
                ));
                print(screen.finished(&state.operation, &state.strategies));
            }
        }
        Action::Update => {
            let state = snapshot().await?;
            let Some(version) = state.app.available else {
                print(screen.result(true, &format!("Стоит последняя версия, {}", state.version)));
                return Ok(());
            };
            let _: Value = ipc::request_command(action.command()).await?;
            print(screen.result(
                true,
                &format!("Ставим версию {version}. Окно и служба перезапустятся сами."),
            ));
        }
        Action::Doctor => {
            if t.tty {
                print(screen.text(Role::Dim, 2, "Проверяем систему…"));
            }
            let result: DoctorResult = ipc::request_command(action.command()).await?;
            if t.tty {
                // The progress line above gives way to the result.
                print!("\x1b[1F\x1b[2K");
            }
            print(screen.doctor(&result));
        }
        Action::Domains => {
            let domains: Vec<String> = ipc::request_command(action.command()).await?;
            print(screen.domains(&domains));
        }
        Action::Logs => {
            let lines: Vec<String> = ipc::request_command(action.command()).await?;
            if lines.is_empty() {
                print(screen.text(Role::Dim, 2, "Журнал пуст: движок ещё не запускался."));
            }
            print(lines.iter().map(|l| t.paint(Role::Dim, l)).collect());
        }
        Action::Report(path) => {
            let data: Value = ipc::request_command(action.command()).await?;
            save_report(path, &data)?;
            print(screen.result(true, &format!("Отчёт сохранён: {}", path.display())));
            print(screen.text(
                Role::Dim,
                4,
                "IP-адреса и свои сайты в нём скрыты. Приложите файл к issue на GitHub.",
            ));
        }
        _ => {
            let _: Value = ipc::request_command(action.command()).await?;
            if let Some(title) = action.waits() {
                return follow(screen, title, Some(action.cancelled())).await;
            }
            after(action, screen).await?;
        }
    }
    Ok(())
}

/// What a quick change did, read from the service's state after it.
async fn after(action: Action, screen: &Screen<'_>) -> Result<()> {
    let state = snapshot().await?;
    let name = || view::strategy_name(&state.strategies, &state.service.strategy).to_owned();
    match action {
        Action::On if state.operation.busy => {
            print(vec![String::new()]);
            print(screen.text(
                Role::Label,
                2,
                "Первое включение: служба сама подберёт стратегию.",
            ));
            return follow(screen, "Подбираем стратегию", Some(SEARCH_CANCELLED)).await;
        }
        Action::On => print(screen.result(true, &format!("Обход включён · {}", name()))),
        Action::Off => print(screen.result(true, "Обход выключен")),
        Action::Cancel => print(screen.result(
            true,
            "Отменяем. Служба вернёт настройку, которая была до подбора.",
        )),
        Action::Strategy(_) => {
            print(screen.result(true, &format!("Стратегия выбрана: {}", name())))
        }
        Action::AddDomain(domain) => print(screen.result(true, &format!("Добавлен {domain}"))),
        Action::RemoveDomain(domain) => print(screen.result(true, &format!("Убран {domain}"))),
        Action::Youtube(_) => print(screen.video(&state)),
        Action::Telegram(_) => print(screen.telegram(&state)),
        Action::Auto(_) => print(screen.auto_switch(&state)),
        Action::Dns(true) => print(screen.result(true, "Защищённый DNS включён")),
        Action::Dns(false) => {
            print(screen.result(true, "Защищённый DNS выключен, прежние настройки вернулись"))
        }
        _ => print(screen.result(true, "Готово")),
    }
    Ok(())
}

/// Links to the router's web interface, one per home network address. The
/// token goes in the fragment, which the browser never sends to the server.
fn web_links() -> Result<Vec<String>> {
    let token_file = std::path::Path::new(zapret_core::unix_data()).join(zapret_core::WEB_TOKEN);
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

fn explained(code: ErrorCode) -> Value {
    let info = explain::explain(code);
    json!({"code": code, "title": info.title, "meaning": info.meaning, "action": info.action})
}

async fn handle(request: Request, flags: &Flags, screen: &Screen<'_>) -> Result<()> {
    let t = screen.theme;
    match request {
        Request::Help(None) => print(help::overview(t, screen.columns)),
        Request::Help(Some(topic)) => match help::find(&topic) {
            Some(command) => print(help::command(t, screen.columns, command)),
            None => bail!("Нет такой команды: «{topic}». Все команды: iolitctl help"),
        },
        Request::Preview if flags.json => bail!("Предпросмотр доступен без --json"),
        Request::Preview => live::preview(t).await?,
        Request::Version => say(format!("iolitctl {}", zapret_core::VERSION)),
        Request::Explain(None) if flags.json => {
            let codes: Vec<Value> = ErrorCode::ALL.into_iter().map(explained).collect();
            say(json!({"ok": true, "data": codes}));
        }
        Request::Explain(None) => print(screen.codes()),
        Request::Explain(Some(text)) => {
            let code = explain::parse(&text).with_context(|| {
                format!("Нет такого кода: «{text}». Все коды: iolitctl explain")
            })?;
            if flags.json {
                say(json!({"ok": true, "data": explained(code)}));
            } else {
                print(screen.explanation(code));
            }
        }
        Request::Completions(shell) => {
            let script = completions::script(&shell).unwrap_or_default();
            let _ = std::io::stdout().lock().write_all(script.as_bytes());
        }
        Request::Web => {
            let links = web_links()?;
            if flags.json {
                say(json!({"ok": true, "data": links}));
            } else {
                print(screen.web(&links));
            }
        }
        Request::Service(action) if flags.json => {
            let data = run_json(&action).await?;
            say(json!({"ok": true, "data": data}));
        }
        Request::Service(action) => run(action, screen).await?,
    }
    Ok(())
}

#[tokio::main]
async fn main() -> ExitCode {
    let args: Vec<_> = std::env::args().skip(1).collect();
    // The manual page, built into the Linux packages.
    if args.first().is_some_and(|a| a == "__man") {
        let _ = std::io::stdout().lock().write_all(man::page().as_bytes());
        return ExitCode::SUCCESS;
    }
    // Asked by the shell completion scripts while the user types.
    if args.first().is_some_and(|a| a == "__complete") {
        let lines = completions::lines(&completions::candidates(&args[1..]).await);
        let _ = std::io::stdout().lock().write_all(lines.as_bytes());
        return ExitCode::SUCCESS;
    }
    let json_mode = args.iter().any(|s| s == "--json");
    let no_color = args.iter().any(|s| s == "--no-color");
    let theme = Theme::detect(no_color);
    let columns = term::size().0;
    let screen = Screen {
        theme: &theme,
        columns,
    };
    let result = async {
        let (request, flags) = parse(&args)?;
        handle(request, &flags, &screen).await
    }
    .await;
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) if error.is::<Interrupted>() => ExitCode::from(130),
        Err(error) => {
            let text = format!("{error:#}");
            if json_mode {
                let code = zapret_core::codes::marked(&text);
                say(json!({"ok": false, "error": text, "code": code}));
            } else {
                let theme = Theme::detect_stderr(no_color);
                let screen = Screen {
                    theme: &theme,
                    columns,
                };
                let mut err = std::io::stderr().lock();
                for line in screen.error(&text) {
                    let _ = writeln!(err, "{line}");
                }
            }
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(line: &str) -> Vec<String> {
        line.split_whitespace().map(str::to_owned).collect()
    }

    fn action(line: &str) -> Action {
        match parse(&words(line)).unwrap().0 {
            Request::Service(action) => action,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn web_links_use_home_addresses_only() {
        let text = "1: lo    inet 127.0.0.1/8 scope host lo\n4: br-lan    inet 192.168.1.1/24 brd 192.168.1.255 scope global br-lan\n5: wan    inet 100.70.3.4/10 scope global wan\n6: wan6    inet 85.1.2.3/24 scope global wan6\n";
        assert_eq!(
            home_addresses(text),
            vec!["192.168.1.1".parse::<std::net::Ipv4Addr>().unwrap()]
        );
    }

    #[test]
    fn commands_parse_and_keep_their_wire_form() {
        let request = |line: &str| parse(&words(line)).unwrap().0;
        assert_eq!(request("preview"), Request::Preview);
        assert_eq!(action("on --json"), Action::On);
        assert_eq!(request("help select"), Request::Help(Some("select".into())));
        assert_eq!(
            request("select --help"),
            Request::Help(Some("select".into()))
        );
        assert_eq!(
            request("explain wd-busy"),
            Request::Explain(Some("wd-busy".into()))
        );
        assert_eq!(action("telegram on"), Action::Telegram(Some(true)));
        assert_eq!(action("auto off"), Action::Auto(Some(false)));
        assert_eq!(action("domains list"), Action::Domains);
        assert_eq!(action("strategy"), Action::Strategies);
        // Scripts in the repository rely on these.
        assert!(matches!(action("check").command(), DaemonCommand::Diagnose));
        assert!(matches!(
            action("update").command(),
            DaemonCommand::UpdateApp
        ));
        assert!(matches!(
            action("report /tmp/r.json").command(),
            DaemonCommand::Report
        ));
        assert!(matches!(
            action("domains add a.example").command(),
            DaemonCommand::AddDomain { .. }
        ));
        let wrong = parse(&words("on unexpected")).err().unwrap().to_string();
        assert!(wrong.contains("iolitctl help on"));
        assert!(parse(&words("dns maybe")).is_err());
        assert!(parse(&words("frobnicate")).is_err());
    }
}
