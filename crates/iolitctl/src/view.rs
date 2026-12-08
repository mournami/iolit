//! Human screens. Every function returns lines and prints nothing, so they can
//! be checked in tests.
use crate::explain::explain;
use crate::term::{Role, Theme, pad, truncate, width, wrap};
use zapret_core::{
    DoctorResult, ErrorCode, Operation, ProbeResult, Snapshot, Strategy, codes::marked,
};

/// Widest paragraph; wider lines are tiring to read.
const MEASURE: usize = 74;

pub struct Screen<'a> {
    pub theme: &'a Theme,
    pub columns: usize,
}

impl Screen<'_> {
    fn measure(&self) -> usize {
        self.columns.saturating_sub(4).clamp(32, MEASURE)
    }

    pub fn title(&self, text: &str) -> String {
        format!("  {}", self.theme.bold(Role::Accent, &format!("◆ {text}")))
    }

    fn mark(&self, ok: bool) -> String {
        if ok {
            self.theme.bold(Role::Ok, "✓")
        } else {
            self.theme.bold(Role::Bad, "✗")
        }
    }

    /// A wrapped paragraph under an indent.
    pub fn text(&self, role: Role, indent: usize, text: &str) -> Vec<String> {
        wrap(text, self.measure().saturating_sub(indent).max(24))
            .into_iter()
            .map(|line| format!("{}{}", " ".repeat(indent), self.theme.paint(role, &line)))
            .collect()
    }

    /// `✓ message` or `✗ message`, wrapped.
    pub fn result(&self, ok: bool, message: &str) -> Vec<String> {
        let mut lines = wrap(message, self.measure().saturating_sub(4)).into_iter();
        let first = lines.next().unwrap_or_default();
        let mut out = vec![format!(
            "  {} {}",
            self.mark(ok),
            self.theme.bold(Role::Text, &first)
        )];
        out.extend(lines.map(|line| format!("    {}", self.theme.paint(Role::Text, &line))));
        out
    }

    /// A command the reader can copy.
    pub fn hint(&self, command: &str, purpose: &str) -> String {
        format!(
            "  {}  {}",
            self.theme.paint(Role::Accent, command),
            self.theme.paint(Role::Dim, purpose)
        )
    }

    fn field(&self, name: &str, value: String) -> String {
        format!(
            "  {} {value}",
            self.theme.paint(Role::Label, &pad(name, 11))
        )
    }

    /// A failure with its code and where to read about it.
    pub fn error(&self, error: &str) -> Vec<String> {
        let code = marked(error);
        let message = match code {
            Some(code) => error.replacen(&format!(" [{code}]"), "", 1),
            None => error.into(),
        };
        let mut out = self.result(false, &message);
        if let Some(code) = code {
            out.push(format!(
                "    {}  {}",
                self.theme.badge(code.as_str()),
                self.theme
                    .paint(Role::Dim, &format!("что делать: iolitctl explain {code}"))
            ));
        }
        out
    }

    pub fn status(&self, snapshot: &Snapshot) -> Vec<String> {
        let t = self.theme;
        let service = &snapshot.service;
        let mut out = vec![
            String::new(),
            format!(
                "  {}  {}",
                t.badge("iolit"),
                t.paint(Role::Dim, &snapshot.version)
            ),
            String::new(),
        ];
        let state = if service.running {
            let mut state = t.bold(Role::Ok, "● включён");
            if service.uptime_secs > 0 {
                state += &t.paint(Role::Dim, &format!("  {}", duration(service.uptime_secs)));
            }
            state
        } else {
            t.paint(Role::Dim, "○ выключен")
        };
        out.push(self.field("Обход", state));
        let strategy = match strategy_name(&snapshot.strategies, &service.strategy) {
            "" => t.paint(Role::Dim, "ещё не выбрана"),
            name => t.bold(Role::Text, name),
        };
        out.push(self.field("Стратегия", strategy));
        out.push(self.field("Движок", t.paint(Role::Text, &service.engine)));
        if let Some(version) = &snapshot.bundle.version {
            let mut text = version.clone();
            if let Some(flowseal) = &snapshot.bundle.flowseal {
                text += &format!(" · Flowseal {flowseal}");
            }
            out.push(self.field("Набор", t.paint(Role::Text, &text)));
        }
        if let Some(video) = &snapshot.youtube_ws {
            out.push(self.field("Видео", t.paint(Role::Text, mode_name(&video.mode))));
        }
        if snapshot.auto_switch == Some(true) {
            out.push(self.field("Приёмы", t.paint(Role::Text, "автопереключение")));
        }
        if snapshot.telegram.enabled {
            let text = if snapshot.telegram.running {
                "прокси включён"
            } else {
                "прокси не запустился"
            };
            out.push(self.field("Telegram", t.paint(Role::Text, text)));
        }
        let mut notes = Vec::new();
        for warning in &service.warnings {
            notes.extend(self.note(Role::Warn, "!", warning));
        }
        if let Some(error) = &snapshot.telegram.error {
            notes.extend(self.error(error));
        }
        if !snapshot.health.broken.is_empty() {
            let names: Vec<_> = snapshot
                .health
                .broken
                .iter()
                .map(|id| service_name(id))
                .collect();
            notes.extend(self.note(
                Role::Bad,
                "✗",
                &format!("Перестало работать: {}", names.join(", ")),
            ));
            notes.push(self.hint("iolitctl repair", "починит только это"));
        }
        if let Some(error) = &snapshot.operation.error {
            notes.extend(self.error(error));
        }
        if !notes.is_empty() {
            out.push(String::new());
            out.extend(notes);
        }
        if snapshot.operation.busy {
            out.push(String::new());
            out.extend(self.note(Role::Accent, "…", &snapshot.operation.stage));
            out.push(self.hint("iolitctl watch", "следить за ходом"));
        }
        out.push(String::new());
        out
    }

    fn note(&self, role: Role, sign: &str, text: &str) -> Vec<String> {
        let mut lines = wrap(text, self.measure().saturating_sub(4)).into_iter();
        let first = lines.next().unwrap_or_default();
        let mut out = vec![format!(
            "  {} {}",
            self.theme.bold(role, sign),
            self.theme.paint(role, &first)
        )];
        out.extend(lines.map(|line| format!("    {}", self.theme.paint(role, &line))));
        out
    }

    /// Connection checks as a table with a latency bar.
    pub fn checks(&self, checks: &[ProbeResult]) -> Vec<String> {
        let t = self.theme;
        let name = checks
            .iter()
            .map(|c| c.name.chars().count())
            .max()
            .unwrap_or(0);
        let protocol = checks
            .iter()
            .map(|c| c.protocol.chars().count())
            .max()
            .unwrap_or(0);
        let slowest = checks
            .iter()
            .filter(|c| c.ok)
            .map(|c| c.latency_ms)
            .max()
            .unwrap_or(0);
        let mut out = Vec::new();
        for check in checks {
            let mut line = format!(
                "  {} {}  {}",
                self.mark(check.ok),
                t.paint(Role::Text, &pad(&check.name, name)),
                t.paint(Role::Dim, &pad(&check.protocol, protocol)),
            );
            if check.ok {
                line += &t.paint(Role::Label, &format!("{:>5} мс  ", check.latency_ms));
                line += &t.paint(Role::Accent, &bar(check.latency_ms, slowest, 12));
            } else {
                line += &t.paint(Role::Bad, "  нет ответа");
            }
            out.push(line.trim_end().to_owned());
            if !check.ok && !check.detail.is_empty() {
                out.extend(self.text(Role::Dim, 4, &check.detail));
            }
            if let Some(warning) = &check.warning {
                out.extend(self.text(Role::Warn, 4, warning));
            }
        }
        out
    }

    /// The outcome of a finished check or selection.
    pub fn finished(&self, operation: &Operation, strategies: &[Strategy]) -> Vec<String> {
        let t = self.theme;
        let mut out = vec![String::new()];
        match &operation.winner {
            Some(id) => out.push(format!(
                "  {} {} {}",
                self.mark(true),
                t.bold(Role::Text, "Выбрана стратегия"),
                t.badge(strategy_name(strategies, id))
            )),
            None => out.push(self.title(&operation.stage)),
        }
        if !operation.results.is_empty() {
            out.push(String::new());
            out.extend(self.checks(&operation.results));
        }
        if let Some(notice) = &operation.notice {
            out.push(String::new());
            out.extend(self.text(Role::Label, 2, notice));
        }
        out.push(String::new());
        out
    }

    pub fn doctor(&self, doctor: &DoctorResult) -> Vec<String> {
        let t = self.theme;
        let mut out = vec![String::new(), self.title("Проверка системы"), String::new()];
        let mut problems = 0;
        for check in &doctor.checks {
            let mut line = format!(
                "  {} {}",
                self.mark(check.ok),
                t.paint(Role::Text, &check.name)
            );
            if let Some(code) = check.code {
                line = format!("{}  {}", pad(&line, 42), t.badge(code.as_str()));
            }
            out.push(line);
            if let Some(detail) = &check.detail {
                let role = if check.ok { Role::Dim } else { Role::Warn };
                out.extend(self.text(role, 4, detail));
            }
            if !check.ok {
                problems += 1;
                if let Some(code) = check.code {
                    let action = format!("Что делать: {}", explain(code).action);
                    out.extend(self.text(Role::Label, 4, &action));
                }
            }
        }
        out.push(String::new());
        if problems == 0 {
            out.extend(self.result(true, "Всё в порядке"));
        } else {
            out.extend(self.result(false, &format!("Найдено проблем: {problems}")));
        }
        out.push(String::new());
        out
    }

    pub fn strategies(&self, snapshot: &Snapshot) -> Vec<String> {
        let t = self.theme;
        let mut out = vec![String::new(), self.title("Стратегии"), String::new()];
        let id_width = snapshot
            .strategies
            .iter()
            .map(|s| s.id.chars().count())
            .max()
            .unwrap_or(0)
            .min(32);
        for strategy in &snapshot.strategies {
            let current = strategy.id == snapshot.service.strategy;
            let (sign, role) = if current {
                (t.bold(Role::Ok, "●"), Role::Text)
            } else if strategy.supported {
                (t.paint(Role::Dim, "·"), Role::Accent)
            } else {
                (t.paint(Role::Dim, "×"), Role::Dim)
            };
            let name = if strategy.supported {
                strategy.name.clone()
            } else {
                format!("{} (не подходит этой системе)", strategy.name)
            };
            let room = self.columns.saturating_sub(id_width + 8).max(12);
            out.push(format!(
                "  {sign} {}  {}",
                t.paint(role, &pad(&strategy.id, id_width)),
                t.paint(Role::Dim, &truncate(&name, room))
            ));
        }
        out.push(String::new());
        out.push(self.hint("iolitctl strategy <id>", "выбрать вручную"));
        out.push(self.hint("iolitctl select", "подобрать автоматически"));
        out.push(String::new());
        out
    }

    pub fn domains(&self, domains: &[String]) -> Vec<String> {
        let mut out = vec![String::new(), self.title("Свои сайты"), String::new()];
        if domains.is_empty() {
            out.extend(self.text(Role::Dim, 2, "Пока пусто."));
        }
        for domain in domains {
            out.push(format!(
                "  {} {}",
                self.theme.paint(Role::Label, "·"),
                self.theme.paint(Role::Text, domain)
            ));
        }
        out.push(String::new());
        out.push(self.hint("iolitctl domains add <домен>", "добавить"));
        out.push(String::new());
        out
    }

    pub fn video(&self, snapshot: &Snapshot) -> Vec<String> {
        let t = self.theme;
        let mut out = vec![
            String::new(),
            self.title("Режим видео YouTube"),
            String::new(),
        ];
        let Some(video) = &snapshot.youtube_ws else {
            out.extend(self.text(Role::Dim, 2, "В этом наборе стратегий режимов нет."));
            out.push(String::new());
            return out;
        };
        for mode in &video.modes {
            let sign = if *mode == video.mode {
                t.bold(Role::Ok, "●")
            } else {
                t.paint(Role::Dim, "·")
            };
            let note = if *mode == video.default {
                "  по умолчанию"
            } else {
                ""
            };
            out.push(format!(
                "  {sign} {}{}",
                t.paint(Role::Text, mode),
                t.paint(Role::Dim, note)
            ));
        }
        out.push(String::new());
        out.extend(self.text(
            Role::Dim,
            2,
            "Если сайт открывается, а видео не играет, попробуйте другой режим и \
             перезапустите браузер.",
        ));
        out.push(String::new());
        out.push(self.hint("iolitctl youtube <режим>", "переключить"));
        out.push(String::new());
        out
    }

    pub fn telegram(&self, snapshot: &Snapshot) -> Vec<String> {
        let t = self.theme;
        let proxy = &snapshot.telegram;
        let mut out = vec![
            String::new(),
            self.title("Прокси для Telegram"),
            String::new(),
        ];
        let state = match (proxy.enabled, proxy.running) {
            (true, true) => t.bold(Role::Ok, "● включён"),
            (true, false) => t.bold(Role::Bad, "✗ не запустился"),
            _ => t.paint(Role::Dim, "○ выключен"),
        };
        out.push(self.field("Состояние", state));
        if proxy.running {
            let used = format!(
                "сейчас {} · WebSocket {} · напрямую {} · ошибок {}",
                proxy.active, proxy.websocket, proxy.direct, proxy.failed
            );
            out.push(self.field("Соединения", t.paint(Role::Text, &used)));
        }
        if let Some(error) = &proxy.error {
            out.extend(self.error(error));
        }
        match proxy.own_link() {
            Some(link) if proxy.running => {
                out.push(String::new());
                out.extend(self.text(
                    Role::Dim,
                    2,
                    "Откройте ссылку на этом компьютере. В ней секрет: не пересылайте её.",
                ));
                out.push(format!("  {}", t.paint(Role::Accent, link)));
            }
            _ => {
                out.push(String::new());
                let (command, purpose) = if proxy.enabled {
                    ("iolitctl telegram off", "выключить")
                } else {
                    ("iolitctl telegram on", "включить")
                };
                out.push(self.hint(command, purpose));
            }
        }
        out.push(String::new());
        out
    }

    pub fn auto_switch(&self, snapshot: &Snapshot) -> Vec<String> {
        let t = self.theme;
        let mut out = vec![
            String::new(),
            self.title("Автопереключение приёмов"),
            String::new(),
        ];
        let Some(enabled) = snapshot.auto_switch else {
            out.extend(self.text(
                Role::Dim,
                2,
                "В этом наборе стратегий его нет: нужен свежий набор Flowseal 2.0.",
            ));
            out.push(String::new());
            return out;
        };
        let state = if enabled {
            t.bold(Role::Ok, "● включено")
        } else {
            t.paint(Role::Dim, "○ выключено")
        };
        out.push(self.field("Состояние", state));
        out.push(String::new());
        out.extend(self.text(
            Role::Dim,
            2,
            "Где выбранная стратегия перестала работать, движок пробует для этого \
             сайта приёмы других стратегий. Эксперимент.",
        ));
        out.push(String::new());
        let (command, purpose) = if enabled {
            ("iolitctl auto off", "выключить")
        } else {
            ("iolitctl auto on", "включить")
        };
        out.push(self.hint(command, purpose));
        out.push(String::new());
        out
    }

    pub fn explanation(&self, code: ErrorCode) -> Vec<String> {
        let info = explain(code);
        let mut out = vec![
            String::new(),
            format!(
                "  {}  {}",
                self.theme.badge(code.as_str()),
                self.theme.bold(Role::Accent, info.title)
            ),
            String::new(),
        ];
        out.extend(self.text(Role::Text, 2, info.meaning));
        out.push(String::new());
        out.push(format!("  {}", self.theme.bold(Role::Label, "Что делать")));
        out.extend(self.text(Role::Text, 2, info.action));
        out.push(String::new());
        out
    }

    pub fn codes(&self) -> Vec<String> {
        let mut out = vec![String::new(), self.title("Коды ошибок"), String::new()];
        for code in ErrorCode::ALL {
            out.push(format!(
                "  {} {}",
                self.theme.paint(Role::Accent, &pad(code.as_str(), 16)),
                self.theme.paint(Role::Text, explain(code).title)
            ));
        }
        out.push(String::new());
        out.push(self.hint("iolitctl explain <КОД>", "подробности и что делать"));
        out.push(String::new());
        out
    }

    /// The router page link, with a code a phone camera can open.
    pub fn web(&self, links: &[String]) -> Vec<String> {
        let t = self.theme;
        let mut out = vec![
            String::new(),
            self.title("Веб-интерфейс роутера"),
            String::new(),
        ];
        out.extend(self.text(
            Role::Text,
            2,
            "Откройте в браузере на устройстве из домашней сети:",
        ));
        for link in links {
            out.push(format!("  {}", t.paint(Role::Accent, link)));
        }
        if let Some(first) = links.first() {
            let code = qr(t, first);
            if code
                .first()
                .is_some_and(|line| width(line) + 2 <= self.columns)
            {
                out.push(String::new());
                out.extend(code.into_iter().map(|line| format!("  {line}")));
                out.extend(self.text(Role::Dim, 2, "Или наведите камеру телефона."));
            }
        }
        out.push(String::new());
        out.extend(self.text(
            Role::Warn,
            2,
            "Ссылка содержит ключ доступа: не пересылайте её.",
        ));
        out.push(String::new());
        out
    }
}

/// A QR code of brand violet on white, two modules per character cell.
/// Without colour the polarity would depend on the terminal, so none is drawn.
pub fn qr(theme: &Theme, text: &str) -> Vec<String> {
    use qrcodegen::{QrCode, QrCodeEcc};
    const QUIET: i32 = 3;
    if theme.depth == crate::term::Depth::None {
        return Vec::new();
    }
    let Ok(code) = QrCode::encode_text(text, QrCodeEcc::Low) else {
        return Vec::new();
    };
    let (dark, light) = match theme.depth {
        // Basic terminals have no violet dark enough to scan.
        crate::term::Depth::Ansi16 => ("30".to_owned(), "47".to_owned()),
        _ => (
            theme.sgr(crate::term::BRAND, false),
            theme.sgr((255, 255, 255), true),
        ),
    };
    let size = code.size();
    (-QUIET..size + QUIET)
        .step_by(2)
        .map(|y| {
            let cells: String = (-QUIET..size + QUIET)
                .map(
                    |x| match (code.get_module(x, y), code.get_module(x, y + 1)) {
                        (true, true) => '█',
                        (true, false) => '▀',
                        (false, true) => '▄',
                        (false, false) => ' ',
                    },
                )
                .collect();
            format!("\x1b[{dark};{light}m{cells}\x1b[0m")
        })
        .collect()
}

pub fn strategy_name<'a>(strategies: &'a [Strategy], id: &'a str) -> &'a str {
    strategies
        .iter()
        .find(|s| s.id == id)
        .map_or(id, |s| s.name.as_str())
}

pub fn service_name(id: &str) -> &str {
    match id {
        "internet" => "Интернет",
        "youtube" => "YouTube",
        "discord" => "Discord",
        "cloudflare" => "Cloudflare",
        "udp" => "UDP",
        other => other,
    }
}

fn mode_name(mode: &str) -> &str {
    if mode == "disabled" {
        "выключен"
    } else {
        mode
    }
}

pub fn duration(seconds: u64) -> String {
    match (seconds / 86400, seconds / 3600 % 24, seconds / 60 % 60) {
        (0, 0, 0) => format!("{seconds} с"),
        (0, 0, m) => format!("{m} мин"),
        (0, h, m) => format!("{h} ч {m} мин"),
        (d, h, _) => format!("{d} д {h} ч"),
    }
}

/// A bar proportional to `value / full`, in eighths of a column.
fn bar(value: u64, full: u64, columns: u64) -> String {
    const PARTS: [char; 7] = ['▏', '▎', '▍', '▌', '▋', '▊', '▉'];
    if full == 0 {
        return String::new();
    }
    let eighths = (value * columns * 8 / full).max(1);
    let mut out = "█".repeat((eighths / 8) as usize);
    if !eighths.is_multiple_of(8) {
        out.push(PARTS[(eighths % 8 - 1) as usize]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::term::Depth;
    use serde_json::json;

    fn plain() -> Theme {
        Theme {
            depth: Depth::None,
            light: false,
            tty: false,
        }
    }

    fn snapshot() -> Snapshot {
        serde_json::from_value(json!({
            "version": "9.9.9",
            "service": {
                "installed": true, "running": true, "platform": "linux", "engine": "nfqws2",
                "strategy": "alt", "uptime_secs": 3720,
                "capabilities": {"tcp": true, "udp": true, "ipv6": false, "packet_injection": true},
                "warnings": [], "packets": 0, "modified_packets": 0, "errors": 0
            },
            "strategies": [
                {"id": "alt", "name": "General (ALT)", "description": "", "supported": true}
            ],
            "operation": {"busy": false, "stage": "", "current": 0, "total": 0, "results": []},
            "health": {"checked_at": 1, "broken": ["youtube"]}
        }))
        .unwrap()
    }

    #[test]
    fn status_names_the_strategy_and_offers_a_repair() {
        let theme = plain();
        let text = Screen {
            theme: &theme,
            columns: 80,
        }
        .status(&snapshot())
        .join("\n");
        assert!(text.contains("● включён  1 ч 2 мин"));
        assert!(text.contains("General (ALT)"));
        assert!(text.contains("Перестало работать: YouTube"));
        assert!(text.contains("iolitctl repair"));
        assert!(!text.contains('\x1b'));
    }

    #[test]
    fn errors_show_their_code_apart() {
        let theme = plain();
        let screen = Screen {
            theme: &theme,
            columns: 80,
        };
        let text = screen.error("Порт 1443 занят [TG-PORT]").join("\n");
        assert!(text.starts_with("  ✗ Порт 1443 занят\n"));
        assert!(text.contains("[TG-PORT]  что делать: iolitctl explain TG-PORT"));
    }

    #[test]
    fn qr_is_drawn_only_in_colour() {
        let colour = Theme {
            depth: Depth::Full,
            light: false,
            tty: true,
        };
        let code = qr(&colour, "http://192.168.1.1:8089/#00");
        assert!(code.len() > 10);
        assert!(code.iter().all(|line| width(line) == width(&code[0])));
        assert!(qr(&plain(), "x").is_empty());
    }

    #[test]
    fn bars_and_durations() {
        assert_eq!(bar(10, 10, 4), "████");
        assert_eq!(bar(1, 100, 4), "▏");
        assert_eq!(duration(59), "59 с");
        assert_eq!(duration(90061), "1 д 1 ч");
    }
}
