//! Flowseal `.bat` strategy compiler: the only place batch files are parsed.
//!
//! Batch files are read as text and never executed. Only the single
//! `start ... winws.exe <args>` line is used (`winws2.exe` from Flowseal 2.0,
//! the zapret2 engine); everything else is ignored. The output matches the
//! phase-0 Python importer (see the golden fixtures) except for cmd caret
//! escapes, which that importer kept literally: `^!` reached winws as a file
//! name. Unknown or ambiguous syntax is rejected instead of guessed.
//!
//! Flowseal 2.0 strategies also take two settings from `service.bat`
//! (`%YoutubeWSOptions%`, `%YoutubeWSProfile%`). [`ServiceSettings`] reads
//! them, as text too: strategies are compiled in the default mode, and the
//! other modes are listed for [`crate::youtube_ws`].
use crate::{Strategy, strategy::valid_id, youtube_ws};
use anyhow::{Context, Result, bail};
use std::collections::HashSet;

pub const IMPORTED_DESCRIPTION: &str =
    "Импортировано из flowseal; профили игры отключены по умолчанию.";

/// Compile one Flowseal batch file. `file_name` is the bare name, e.g. `general (ALT).bat`.
pub fn compile_batch(file_name: &str, bytes: &[u8]) -> Result<Strategy> {
    compile_batch_with(file_name, bytes, &ServiceSettings::default())
}

/// [`compile_batch`] with the settings of the release's `service.bat`.
pub fn compile_batch_with(
    file_name: &str,
    bytes: &[u8],
    service: &ServiceSettings,
) -> Result<Strategy> {
    let name = file_name
        .strip_suffix(".bat")
        .filter(|stem| !stem.is_empty() && !stem.contains(['/', '\\']))
        .with_context(|| format!("Ожидался файл .bat: {file_name}"))?;
    let text = std::str::from_utf8(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes))
        .with_context(|| format!("{file_name}: файл не в UTF-8"))?;
    let invocation = winws_invocation(text).with_context(|| file_name.to_owned())?;
    // With delayed expansion cmd rewrites `!` again after caret removal.
    if invocation.contains('!') && text.to_ascii_lowercase().contains("enabledelayedexpansion") {
        bail!("{file_name}: «!» при включённом EnableDelayedExpansion не поддерживается");
    }
    let invocation = service
        .expand(&invocation)
        .with_context(|| file_name.to_owned())?;
    let tokens = tokenize(invocation).with_context(|| file_name.to_owned())?;
    let arguments = convert(tokens).with_context(|| file_name.to_owned())?;
    let id = strategy_id(name);
    if !valid_id(&id) {
        bail!("{file_name}: некорректный идентификатор стратегии {id:?}");
    }
    Ok(Strategy {
        id,
        name: name.to_owned(),
        description: IMPORTED_DESCRIPTION.to_owned(),
        supported: true,
        arguments,
    })
}

/// Compile a set of batch files into a catalog: `general` first, then by id.
pub fn compile_catalog<'a>(
    inputs: impl IntoIterator<Item = (&'a str, &'a [u8])>,
) -> Result<Vec<Strategy>> {
    compile_catalog_with(inputs, &ServiceSettings::default())
}

/// [`compile_catalog`] with the settings of the release's `service.bat`.
pub fn compile_catalog_with<'a>(
    inputs: impl IntoIterator<Item = (&'a str, &'a [u8])>,
    service: &ServiceSettings,
) -> Result<Vec<Strategy>> {
    let mut catalog = inputs
        .into_iter()
        .map(|(name, bytes)| compile_batch_with(name, bytes, service))
        .collect::<Result<Vec<_>>>()?;
    let mut ids = HashSet::new();
    if let Some(dup) = catalog.iter().find(|s| !ids.insert(s.id.clone())) {
        bail!("Повторный идентификатор стратегии {}", dup.id);
    }
    if catalog.is_empty() {
        bail!("Нет ни одной стратегии");
    }
    catalog.sort_by(|a, b| (a.id != "general", &a.id).cmp(&(b.id != "general", &b.id)));
    Ok(catalog)
}

/// What Flowseal 2.0's `service.bat` puts into every strategy: the options of
/// the "YouTube WS" profile for googlevideo in the mode a fresh installation
/// gets. Empty for releases without it (1.x).
#[derive(Debug, Default, Clone, PartialEq)]
pub struct ServiceSettings {
    youtube_ws: Option<YoutubeWs>,
}

#[derive(Debug, Clone, PartialEq)]
struct YoutubeWs {
    /// The mode `service.bat` starts with, e.g. `ws-disorder`.
    mode: String,
    /// Every mode `service.bat` offers, the default one among them.
    modes: Vec<YoutubeWsText>,
}

/// The two `service.bat` variables as one mode sets them.
#[derive(Debug, Clone, PartialEq)]
struct YoutubeWsText {
    mode: String,
    /// `%YoutubeWSOptions%`: global options; empty when the mode is `disabled`.
    options: String,
    /// `%YoutubeWSProfile%`: one profile and its `--new`; empty when disabled.
    profile: String,
}

const YOUTUBE_WS_VARS: [&str; 2] = ["%YoutubeWSOptions%", "%YoutubeWSProfile%"];

impl ServiceSettings {
    /// Reads the "YouTube WS" settings from `service.bat` text. Only the
    /// fixed statements below are understood; any other shape is rejected so
    /// that a changed `service.bat` stops the import instead of being guessed.
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let text = std::str::from_utf8(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes))
            .context("service.bat: файл не в UTF-8")?;
        let lines: Vec<&str> = text.lines().map(str::trim).collect();
        if !lines.iter().any(|l| l.contains("YoutubeWS")) {
            return Ok(Self::default());
        }
        let single = |prefix: &str| -> Result<&str> {
            // `set "Name="` lines only reset the variable.
            let mut found = lines
                .iter()
                .filter_map(|l| l.strip_prefix(prefix)?.strip_suffix('"'))
                .filter(|value| !value.is_empty());
            match (found.next(), found.next()) {
                (Some(value), None) => Ok(value),
                _ => bail!("service.bat: ожидалась одна строка «{prefix}…\"»"),
            }
        };
        let mode = single(r#"if not exist "%YoutubeWSFile%" set "YoutubeWSRequestedMode="#)?;
        let mut modes = Vec::new();
        for line in &lines {
            if let Some(rest) = line.strip_prefix("call :youtube_ws_mode ") {
                modes.push(youtube_ws_mode(rest)?);
            }
        }
        let mode = modes
            .iter()
            .map(|(name, _, _)| name.as_str())
            .find(|name| name.eq_ignore_ascii_case(mode))
            .with_context(|| format!("service.bat: нет режима YouTube WS «{mode}»"))?
            .to_owned();
        let texts = modes
            .iter()
            .map(|(name, actions, extra)| youtube_ws_text(&lines, &single, name, actions, extra))
            .collect::<Result<Vec<_>>>()?;
        Ok(Self {
            youtube_ws: Some(YoutubeWs { mode, modes: texts }),
        })
    }

    /// The modes a user may switch between, for `youtube-ws.json`. `None` for
    /// releases without them and when the default mode is `disabled` (there is
    /// then no profile in the strategies to replace).
    pub fn youtube_ws_modes(&self) -> Result<Option<youtube_ws::Modes>> {
        let Some(ws) = &self.youtube_ws else {
            return Ok(None);
        };
        if ws.mode == youtube_ws::DISABLED {
            return Ok(None);
        }
        let arguments = |text: &str| -> Result<Vec<String>> {
            tokenize(text.to_owned())?
                .iter()
                .map(|token| convert_argument(token))
                .collect()
        };
        let modes = ws
            .modes
            .iter()
            .map(|text| {
                let mut profile = arguments(&text.profile)?;
                if !profile.is_empty() && profile.pop().as_deref() != Some("--new") {
                    bail!("service.bat: профиль YouTube WS должен кончаться на --new");
                }
                Ok(youtube_ws::Mode {
                    id: text.mode.clone(),
                    options: arguments(&text.options)?,
                    profile,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        let modes = youtube_ws::Modes {
            schema: 1,
            default: ws.mode.clone(),
            modes,
        };
        modes.validate()?;
        Ok(Some(modes))
    }

    /// The "YouTube WS" mode the strategies were compiled with, if any.
    pub fn youtube_ws_mode(&self) -> Option<&str> {
        self.youtube_ws.as_ref().map(|y| y.mode.as_str())
    }

    /// Replaces the `service.bat` variables in a `winws2` invocation.
    fn expand(&self, invocation: &str) -> Result<String> {
        if !YOUTUBE_WS_VARS.iter().any(|v| invocation.contains(v)) {
            return Ok(invocation.to_owned());
        }
        let Some(ws) = &self.youtube_ws else {
            bail!("Стратегии нужен service.bat с настройкой YouTube WS");
        };
        let text = ws
            .modes
            .iter()
            .find(|text| text.mode == ws.mode)
            .context("service.bat: нет режима YouTube WS по умолчанию")?;
        Ok(invocation
            .replace(YOUTUBE_WS_VARS[0], &text.options)
            .replace(YOUTUBE_WS_VARS[1], &text.profile))
    }
}

/// What `service.bat` puts into its two variables for one mode.
fn youtube_ws_text<'a>(
    lines: &[&'a str],
    single: &dyn Fn(&str) -> Result<&'a str>,
    mode: &str,
    actions: &str,
    extra: &str,
) -> Result<YoutubeWsText> {
    if mode.eq_ignore_ascii_case(youtube_ws::DISABLED) {
        return Ok(YoutubeWsText {
            mode: youtube_ws::DISABLED.into(),
            options: String::new(),
            profile: String::new(),
        });
    }
    if !lines.contains(&r#"if /i "%YoutubeWSMode%"=="disabled" exit /b 0"#) {
        bail!("service.bat: не найдено отключение YouTube WS");
    }
    let mut options = single(r#"set "YoutubeWSOptions="#)?.to_owned();
    if !extra.is_empty() {
        if !lines.contains(
            &r#"if defined YoutubeWSExtra set "YoutubeWSOptions=%YoutubeWSOptions% %YoutubeWSExtra%""#,
        ) {
            bail!("service.bat: не найдено добавление YoutubeWSExtra");
        }
        options = format!("{options} {extra}");
    }
    let profile = single(r#"set "YoutubeWSProfile="#)?;
    if profile.matches("%YoutubeWSActions%").count() != 1 {
        bail!("service.bat: в профиле YouTube WS ожидалось одно %YoutubeWSActions%");
    }
    let profile = profile.replace("%YoutubeWSActions%", actions);
    // service.bat runs winws2 from bin and names its Lua files from there.
    let local = |text: &str| text.replace(r#"@"..\lua\"#, r#"@"%LUA%"#);
    Ok(YoutubeWsText {
        mode: mode.to_owned(),
        options: local(&options),
        profile: local(&profile),
    })
}

/// `<name> ["<actions>" ["<extra>"]]` after `call :youtube_ws_mode`.
fn youtube_ws_mode(rest: &str) -> Result<(String, String, String)> {
    let (name, mut rest) = rest.split_once(' ').unwrap_or((rest, ""));
    if name.is_empty() || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
        bail!("service.bat: некорректный режим YouTube WS «{name}»");
    }
    let mut values = Vec::new();
    loop {
        rest = rest.trim_start();
        if rest.is_empty() {
            break;
        }
        let quoted = rest
            .strip_prefix('"')
            .and_then(|r| r.split_once('"'))
            .with_context(|| format!("service.bat: режим YouTube WS «{name}» не в кавычках"))?;
        values.push(quoted.0.to_owned());
        rest = quoted.1;
    }
    if values.len() > 2
        || values
            .iter()
            .any(|v| v.contains(['%', '^', '&', '|', '<', '>']))
    {
        bail!("service.bat: неизвестный синтаксис режима YouTube WS «{name}»");
    }
    values.resize(2, String::new());
    let extra = values.pop().unwrap_or_default();
    let actions = values.pop().unwrap_or_default();
    Ok((name.to_owned(), actions, extra))
}

/// Serialized `strategies.json`: two-space indent, UTF-8, trailing newline.
pub fn catalog_json(catalog: &[Strategy]) -> Result<String> {
    Ok(serde_json::to_string_pretty(catalog)? + "\n")
}

/// The argument text of the single `start ... winws.exe` line, after joining `^` continuations.
fn winws_invocation(text: &str) -> Result<String> {
    // An escaped caret before a line break is not a continuation.
    if text.contains("^^\n") || text.contains("^^\r\n") {
        bail!("Неоднозначный перенос строки после ^^");
    }
    // cmd drops CR when reading; `^` escapes the line feed, so the command
    // goes on with the next line. If that line is empty, its own line feed is
    // the escaped character and the command goes on after it (Flowseal 2.0
    // separates groups of options this way). A line of spaces ends it.
    let joined = text
        .replace("\r\n", "\n")
        .replace("^\n\n", " ")
        .replace("^\n", " ");
    let mut found = None;
    for line in joined.split('\n') {
        let line = line.trim_start();
        let lower = line.to_ascii_lowercase();
        let Some(after) = lower.strip_prefix("start") else {
            continue;
        };
        if !after.starts_with(char::is_whitespace) {
            continue;
        }
        let Some(args) = arguments_after_winws(line, &lower) else {
            continue;
        };
        if found.replace(args.to_owned()).is_some() {
            bail!("Больше одного запуска winws.exe");
        }
    }
    found.context("Не найден запуск winws.exe")
}

fn arguments_after_winws<'a>(line: &'a str, lower: &str) -> Option<&'a str> {
    let mut from = "start".len();
    while let Some((offset, exe)) = ["winws.exe", "winws2.exe"]
        .iter()
        .filter_map(|exe| Some((lower[from..].find(exe)?, *exe)))
        .min()
    {
        let mut end = from + offset + exe.len();
        if line[end..].starts_with('"') {
            end += 1;
        }
        let rest = &line[end..];
        if rest.starts_with(char::is_whitespace) {
            let args = rest.trim_start();
            if !args.trim_end().is_empty() {
                return Some(args);
            }
        }
        from = end;
    }
    None
}

/// Whitespace-separated tokens with cmd quoting: `"..."` groups text and the
/// quotes are dropped; outside quotes `^` makes the next character literal.
/// Command separators and redirections are not arguments and are rejected.
fn tokenize(text: String) -> Result<Vec<String>> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    let mut started = false;
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                quoted = !quoted;
                started = true;
            }
            '^' if !quoted => match chars.next() {
                Some('"') => bail!("Экранированная кавычка в аргументах winws"),
                Some(escaped) => {
                    current.push(escaped);
                    started = true;
                }
                None => bail!("Символ ^ в конце аргументов winws"),
            },
            '&' | '|' | '<' | '>' if !quoted => {
                bail!("Неизвестный синтаксис: символ {c} вне кавычек")
            }
            c if c.is_whitespace() && !quoted => {
                if started {
                    tokens.push(std::mem::take(&mut current));
                    started = false;
                }
            }
            c => {
                current.push(c);
                started = true;
            }
        }
    }
    if quoted {
        bail!("Незакрытая кавычка в аргументах winws");
    }
    if started {
        tokens.push(current);
    }
    Ok(tokens)
}

fn convert(tokens: Vec<String>) -> Result<Vec<String>> {
    let mut profiles: Vec<Vec<String>> = vec![Vec::new()];
    for token in tokens {
        if token == "--new" {
            profiles.push(Vec::new());
        } else {
            profiles.last_mut().expect("never empty").push(token);
        }
    }
    let mut out = Vec::new();
    for profile in profiles {
        if profile.is_empty() {
            bail!("Пустой профиль между --new");
        }
        // Game profiles depend on service.bat state; they stay disabled by default.
        if profile.iter().any(|a| {
            a.starts_with("--filter-tcp=%GameFilter") || a.starts_with("--filter-udp=%GameFilter")
        }) {
            continue;
        }
        if !out.is_empty() {
            out.push("--new".to_owned());
        }
        for arg in profile {
            out.push(convert_argument(&arg)?);
        }
    }
    if out.is_empty() {
        bail!("Нет аргументов winws после фильтрации");
    }
    Ok(out)
}

fn convert_argument(arg: &str) -> Result<String> {
    // `--lua-init=@%LUA%x.lua` becomes `--lua-init=@@lua/x.lua`: winws2's own
    // `@` (a file, not Lua text) before our bundle-relative path.
    let converted = strip_game_filter(arg)
        .replace("%BIN%", "@bin/")
        .replace("%LISTS%", "@lists/")
        .replace("%LUA%", "@lua/")
        .replace('\\', "/");
    if converted.contains('%') || !converted.starts_with("--") {
        bail!("Неизвестный синтаксис: {arg}");
    }
    let flag = converted[2..].split('=').next().unwrap_or_default();
    if flag.is_empty()
        || !flag
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    {
        bail!("Недопустимый аргумент: {arg}");
    }
    Ok(converted)
}

/// Remove `%GameFilterTCP%` / `%GameFilterUDP%` and one comma right before each.
fn strip_game_filter(arg: &str) -> String {
    let mut out = arg.to_owned();
    for var in ["%GameFilterTCP%", "%GameFilterUDP%"] {
        while let Some(pos) = out.find(var) {
            let start = if out[..pos].ends_with(',') {
                pos - 1
            } else {
                pos
            };
            out.replace_range(start..pos + var.len(), "");
        }
    }
    out
}

fn strategy_id(name: &str) -> String {
    let lower = name.to_lowercase();
    let mut id = String::new();
    for c in lower.chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            id.push(c);
        } else if !id.ends_with('-') {
            id.push('-');
        }
    }
    id.trim_matches('-').to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bat(body: &str) -> Vec<u8> {
        format!("@echo off\r\nset \"BIN=%~dp0bin\\\"\r\n{body}\r\n").into_bytes()
    }

    #[test]
    fn joins_continuations_quotes_and_profiles() {
        let s = compile_batch(
            "general (ALT 2).bat",
            &bat("start \"zapret: %~n0\" /min \"%BIN%winws.exe\" --wf-tcp=80,%GameFilterTCP% ^\r\n--filter-tcp=80 --hostlist=\"%LISTS%list general.txt\" --new ^\r\n--filter-tcp=%GameFilterTCP% --dpi-desync=fake --new --dpi-desync-fake-tls=\"%BIN%tls.bin\""),
        )
        .unwrap();
        assert_eq!(s.id, "general-alt-2");
        assert_eq!(s.name, "general (ALT 2)");
        assert_eq!(
            s.arguments,
            [
                "--wf-tcp=80",
                "--filter-tcp=80",
                "--hostlist=@lists/list general.txt",
                "--new",
                "--dpi-desync-fake-tls=@bin/tls.bin",
            ]
        );
    }

    #[test]
    fn caret_escapes_follow_cmd_rules() {
        let s = compile_batch(
            "general (FAKE TLS AUTO).bat",
            &bat("start \"\" /min \"%BIN%winws.exe\" --dpi-desync-fake-tls=0x00000000 --dpi-desync-fake-tls=^! ^\r\n--x=a^^b --hostlist=\"%LISTS%a^b.txt\" --y=\"a&b\""),
        )
        .unwrap();
        assert_eq!(
            s.arguments,
            [
                "--dpi-desync-fake-tls=0x00000000",
                "--dpi-desync-fake-tls=!",
                "--x=a^b",
                "--hostlist=@lists/a^b.txt",
                "--y=a&b",
            ]
        );
    }

    #[test]
    fn rejects_unknown_or_ambiguous_syntax() {
        for (case, body) in [
            ("no winws", "start notepad.exe --x=1"),
            (
                "unknown variable",
                "start \"\" winws.exe --hostlist=%USERPROFILE%\\x",
            ),
            ("bare word", "start \"\" winws.exe --x=1 & del x"),
            ("uppercase flag", "start \"\" winws.exe --Wf-tcp=80"),
            ("open quote", "start \"\" winws.exe --hostlist=\"x"),
            ("ampersand", "start \"\" winws.exe --x=1&calc"),
            ("pipe", "start \"\" winws.exe --x=1|more"),
            ("redirect", "start \"\" winws.exe --x=1>out.txt"),
            ("escaped quote", "start \"\" winws.exe --x=^\"1"),
            (
                "escaped caret before line break",
                "start \"\" winws.exe --x=1^^\r\n--y=2",
            ),
            (
                "delayed expansion",
                "setlocal EnableDelayedExpansion\r\nstart \"\" winws.exe --dpi-desync-fake-tls=^!",
            ),
            (
                "empty profile",
                "start \"\" winws.exe --x=1 --new --new --y=2",
            ),
            (
                "two launches",
                "start \"\" winws.exe --x=1\r\nstart \"\" winws.exe --y=1",
            ),
        ] {
            assert!(compile_batch("general.bat", &bat(body)).is_err(), "{case}");
        }
        // A caret at the very end of the file escapes nothing.
        assert!(compile_batch("general.bat", b"start \"\" winws.exe --x=1 ^").is_err());
        assert!(compile_batch("general.cmd", &bat("start \"\" winws.exe --x=1")).is_err());
        assert!(compile_batch("../general.bat", &bat("start \"\" winws.exe --x=1")).is_err());
    }

    const SERVICE: &str = "@echo off\r\n\
        :youtube_ws_status\r\n\
        set \"YoutubeWSOptions=\"\r\n\
        set \"YoutubeWSProfile=\"\r\n\
        if not exist \"%YoutubeWSFile%\" set \"YoutubeWSRequestedMode=ws-b\"\r\n\
        call :youtube_ws_mode disabled\r\n\
        call :youtube_ws_mode ws-a \"--lua-desync=a\"\r\n\
        call :youtube_ws_mode ws-b \"--lua-desync=b:pos=1\" \"--blob=gz:0x00\"\r\n\
        if /i \"%YoutubeWSMode%\"==\"disabled\" exit /b 0\r\n\
        set \"YoutubeWSOptions=--wf-tcp-empty=1 --lua-init=@\"..\\lua\\ws.lua\"\"\r\n\
        if defined YoutubeWSExtra set \"YoutubeWSOptions=%YoutubeWSOptions% %YoutubeWSExtra%\"\r\n\
        set \"YoutubeWSProfile=--name=WS --filter-tcp=443 %YoutubeWSActions% --new\"\r\n";

    #[test]
    fn winws2_lines_lua_and_youtube_ws_settings() {
        let service = ServiceSettings::parse(SERVICE.as_bytes()).unwrap();
        assert_eq!(service.youtube_ws_mode(), Some("ws-b"));
        let s = compile_batch_with(
            "general.bat",
            &bat("start \"zapret: %~n0\" /min \"%BIN%winws2.exe\" --wf-tcp-out=443,%GameFilterTCP% %YoutubeWSOptions% ^\r\n\r\n--lua-init=@\"%LUA%lib.lua\" ^\r\n\r\n%YoutubeWSProfile% ^\r\n--name=\"Domain TLS\" --filter-tcp=443 --lua-desync=fake:blob=tls_google"),
            &service,
        )
        .unwrap();
        assert_eq!(
            s.arguments,
            [
                "--wf-tcp-out=443",
                "--wf-tcp-empty=1",
                "--lua-init=@@lua/ws.lua",
                "--blob=gz:0x00",
                "--lua-init=@@lua/lib.lua",
                "--name=WS",
                "--filter-tcp=443",
                "--lua-desync=b:pos=1",
                "--new",
                "--name=Domain TLS",
                "--filter-tcp=443",
                "--lua-desync=fake:blob=tls_google",
            ]
        );
        assert_eq!(
            crate::strategy::windows_engine(&s),
            crate::strategy::WindowsEngine::Winws2
        );
    }

    #[test]
    fn youtube_ws_needs_a_known_service_bat() {
        let line = bat("start \"\" \"%BIN%winws2.exe\" %YoutubeWSOptions% --x=1");
        // Without service.bat the variables are unknown.
        assert!(compile_batch("general.bat", &line).is_err());
        // Disabled by default: both variables are empty.
        let disabled = SERVICE.replace("RequestedMode=ws-b", "RequestedMode=disabled");
        let service = ServiceSettings::parse(disabled.as_bytes()).unwrap();
        assert_eq!(
            compile_batch_with("general.bat", &line, &service)
                .unwrap()
                .arguments,
            ["--x=1"]
        );
        for broken in [
            SERVICE.replace("RequestedMode=ws-b", "RequestedMode=ws-x"),
            SERVICE.replace("%YoutubeWSActions% ", ""),
            SERVICE.replace(
                "call :youtube_ws_mode ws-a \"--lua-desync=a\"",
                "call :youtube_ws_mode ws-a --lua-desync=a",
            ),
            SERVICE.replace("if defined YoutubeWSExtra", "rem"),
            format!("{SERVICE}set \"YoutubeWSProfile=--x --new\"\r\n"),
        ] {
            assert!(
                ServiceSettings::parse(broken.as_bytes()).is_err(),
                "{broken}"
            );
        }
        // 1.x service.bat files have no such settings.
        assert_eq!(
            ServiceSettings::parse(b"@echo off\r\n").unwrap(),
            ServiceSettings::default()
        );
    }

    #[test]
    fn only_one_empty_line_continues_a_command() {
        // Two empty lines end the command; a line of spaces too.
        for body in [
            "start \"\" winws.exe --x=1 ^\r\n\r\n\r\n--y=2",
            "start \"\" winws.exe --x=1 ^\r\n  \r\n--y=2",
        ] {
            let s = compile_batch("general.bat", &bat(body)).unwrap();
            assert_eq!(s.arguments, ["--x=1"], "{body:?}");
        }
    }

    #[test]
    fn catalog_puts_general_first_and_rejects_duplicates() {
        let line = bat("start \"\" winws.exe --x=1");
        let catalog = compile_catalog([
            ("general (ALT).bat", line.as_slice()),
            ("general.bat", line.as_slice()),
        ])
        .unwrap();
        assert_eq!(catalog[0].id, "general");
        assert_eq!(catalog[1].id, "general-alt");
        assert!(
            compile_catalog([
                ("general (ALT).bat", line.as_slice()),
                ("general ALT.bat", line.as_slice()),
            ])
            .is_err()
        );
    }
}
