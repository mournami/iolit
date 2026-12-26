//! `iolitctl help` and `iolitctl help <команда>`.
use crate::art;
use crate::term::{Role, Theme, pad, wrap};

pub struct Command {
    pub name: &'static str,
    pub usage: &'static str,
    pub short: &'static str,
    pub long: &'static str,
    pub examples: &'static [(&'static str, &'static str)],
}

pub struct Group {
    pub title: &'static str,
    pub commands: &'static [Command],
}

pub const GROUPS: &[Group] = &[
    Group {
        title: "Обход",
        commands: &[
            Command {
                name: "on",
                usage: "on",
                short: "Включить обход",
                long: "Включает обход с выбранной стратегией. При самом первом включении служба \
                       сама подбирает стратегию, и iolitctl показывает, как идёт подбор.",
                examples: &[("iolitctl on", "включить")],
            },
            Command {
                name: "off",
                usage: "off",
                short: "Выключить обход",
                long: "Останавливает движок. Стратегия и свои сайты сохраняются, после \
                       перезагрузки обход останется выключенным.",
                examples: &[("iolitctl off", "выключить")],
            },
            Command {
                name: "status",
                usage: "status",
                short: "Состояние: обход, стратегия, движок и что сломалось",
                long: "Показывает, включён ли обход и сколько он работает, какая стратегия и \
                       версия набора стратегий выбраны, режим видео YouTube и прокси для \
                       Telegram. Если фоновая проверка нашла, что сервис перестал работать, \
                       подсказывает iolitctl repair.",
                examples: &[("iolitctl status", "посмотреть состояние")],
            },
            Command {
                name: "watch",
                usage: "watch",
                short: "Следить за текущей проверкой или подбором",
                long: "Подключается к проверке или подбору, который уже идёт, например \
                       запущенному из окна, и показывает ход. Ctrl+C только перестаёт \
                       следить, подбор в службе продолжится.",
                examples: &[("iolitctl watch", "следить")],
            },
        ],
    },
    Group {
        title: "Стратегии",
        commands: &[
            Command {
                name: "select",
                usage: "select",
                short: "Подобрать стратегию заново, до 3 минут",
                long: "Перебирает стратегии Flowseal, с каждой проверяет YouTube, Discord, \
                       Cloudflare и UDP и останавливается на первой, с которой работает всё. \
                       Если одна стратегия чинит одно, а другая другое, собирает из них \
                       свою. Ctrl+C отменяет подбор, и служба возвращает прежнюю настройку.",
                examples: &[("iolitctl select", "подобрать")],
            },
            Command {
                name: "repair",
                usage: "repair",
                short: "Подобрать заново только для того, что сломалось",
                long: "Фоновая проверка раз в 10 минут смотрит, всё ли работает. Если сервис \
                       отвалился, repair подбирает стратегию только для него, а то, что \
                       работает, не трогает. Если фоновая проверка ещё ничего не заметила, repair \
                       проверяет всё сам. Это кнопка «Починить» в окне.",
                examples: &[("iolitctl repair", "починить")],
            },
            Command {
                name: "strategies",
                usage: "strategies",
                short: "Список стратегий, текущая отмечена ●",
                long: "Показывает идентификаторы и названия стратегий из установленного \
                       набора. Стратегии, которые не подходят этой системе, отмечены ×.",
                examples: &[("iolitctl strategies", "список")],
            },
            Command {
                name: "strategy",
                usage: "strategy <id>",
                short: "Выбрать стратегию вручную",
                long: "Включает стратегию по идентификатору из iolitctl strategies. Если обход \
                       включён, движок перезапустится с ней сразу.",
                examples: &[("iolitctl strategy general", "выбрать general")],
            },
            Command {
                name: "cancel",
                usage: "cancel",
                short: "Прервать проверку или подбор",
                long: "Останавливает подбор, который идёт сейчас. Служба вернёт настройку, \
                       которая была до него.",
                examples: &[("iolitctl cancel", "прервать")],
            },
        ],
    },
    Group {
        title: "Проверки",
        commands: &[
            Command {
                name: "check",
                usage: "check",
                short: "Проверить YouTube, Discord, Cloudflare и UDP",
                long: "Проверяет соединения с текущей настройкой и показывает задержку \
                       каждого. Если включён VPN, пишет, шли проверки через него или мимо.",
                examples: &[("iolitctl check", "проверить")],
            },
            Command {
                name: "doctor",
                usage: "doctor",
                short: "Найти, что ещё мешает обходу",
                long: "Ищет то, что обход сам не исправит: DNS провайдера, который подменяет \
                       адреса, другую программу обхода, занятый WinDivert, nftables и \
                       очередь ядра на Linux. У каждой проблемы есть код и совет.",
                examples: &[("iolitctl doctor", "проверить систему")],
            },
            Command {
                name: "explain",
                usage: "explain [КОД]",
                short: "Что значит код ошибки и что делать",
                long: "Без кода показывает все коды. С кодом объясняет, что случилось и что \
                       делать. Коды одинаковые во всех версиях: если пишете нам, пришлите код.",
                examples: &[
                    ("iolitctl explain", "все коды"),
                    ("iolitctl explain WD-BUSY", "про один код"),
                ],
            },
            Command {
                name: "report",
                usage: "report <файл>",
                short: "Сохранить отчёт для разработчиков",
                long: "Сохраняет в файл отчёт о системе, движке и последних проверках. \
                       IP-адреса и свои сайты в нём скрыты. Файл никуда не отправляется: \
                       приложите его к issue сами.",
                examples: &[("iolitctl report ~/iolit-report.json", "сохранить")],
            },
            Command {
                name: "logs",
                usage: "logs",
                short: "Последние строки журнала движка",
                long: "Показывает последние 80 строк журнала движка. Это сырой журнал: перед тем \
                       как переслать его кому-то, уберите из него свои адреса.",
                examples: &[("iolitctl logs", "журнал")],
            },
        ],
    },
    Group {
        title: "Настройки",
        commands: &[
            Command {
                name: "domains",
                usage: "domains [add|remove]",
                short: "Свои сайты, которых нет во встроенных списках",
                long: "Без аргументов показывает список. add добавляет сайт, remove убирает. \
                       Обход применяется к ним так же, как к сайтам из встроенных списков.",
                examples: &[
                    ("iolitctl domains", "список"),
                    ("iolitctl domains add example.com", "добавить"),
                    ("iolitctl domains remove example.com", "убрать"),
                ],
            },
            Command {
                name: "youtube",
                usage: "youtube [режим]",
                short: "Режим видео YouTube",
                long: "Без аргумента показывает режимы, с аргументом переключает. Если сайт \
                       YouTube открывается, а видео не играет, попробуйте другой режим и \
                       перезапустите браузер. Режим действует на все стратегии.",
                examples: &[("iolitctl youtube", "режимы")],
            },
            Command {
                name: "telegram",
                usage: "telegram [on|off]",
                short: "Прокси для Telegram Desktop",
                long: "Прокси на 127.0.0.1:1443 передаёт трафик Telegram через WebSocket на \
                       шлюзы самого Telegram. Без аргумента показывает состояние и ссылку \
                       tg://proxy, которую нужно открыть на этом компьютере. На роутере \
                       прокси недоступен.",
                examples: &[
                    ("iolitctl telegram on", "включить"),
                    ("iolitctl telegram", "ссылка"),
                ],
            },
            Command {
                name: "auto",
                usage: "auto [on|off]",
                short: "Автопереключение приёмов (эксперимент)",
                long: "Если выбранная стратегия перестала открывать какой-то сайт, движок \
                       сам пробует для этого сайта приёмы других стратегий. Остальные сайты \
                       работают как раньше. Признак неудачи — повторные отправки, сброс \
                       соединения или подмена ответа, поэтому плохая сеть тоже может \
                       переключить приём. Выключено по умолчанию. На Windows переключаются \
                       только TCP-сайты, QUIC и голос Discord остаются на выбранной стратегии.",
                examples: &[
                    ("iolitctl auto on", "включить"),
                    ("iolitctl auto", "состояние"),
                ],
            },
            Command {
                name: "dns",
                usage: "dns on|off",
                short: "Защищённый DNS (Windows 11)",
                long: "Включает DNS через HTTPS для всей системы: Cloudflare, Google или Quad9, \
                       первый, который ответит. Выключение возвращает прежние настройки. В \
                       Linux и OpenWrt DNS настраивается в самой системе.",
                examples: &[("iolitctl dns on", "включить")],
            },
            Command {
                name: "update",
                usage: "update",
                short: "Поставить новую версию программы (Windows)",
                long: "Ставит новую версию, если она вышла. Пока это есть только в Windows: на \
                       Linux и роутере ставьте новый пакет или архив. Установщик проверяется по \
                       подписи, и если новая служба не запустится, вернётся прежняя версия. \
                       Стратегии обновляются сами.",
                examples: &[("iolitctl update", "обновить")],
            },
            Command {
                name: "web",
                usage: "web",
                short: "Ссылка и QR-код страницы роутера",
                long: "Только на роутере с OpenWrt, от root. Печатает ссылку с ключом доступа \
                       и QR-код для телефона. Страница открывается только из домашней сети.",
                examples: &[("iolitctl web", "ссылка")],
            },
            Command {
                name: "preview",
                usage: "preview",
                short: "Показать анимацию кристалла",
                long: "Шесть секунд показывает кристалл, как при проверке соединений. Служба не нужна. \
                       Ctrl+C завершает просмотр. Без цвета или при выводе в файл виден один кадр.",
                examples: &[("iolitctl preview", "посмотреть анимацию")],
            },
            Command {
                name: "completions",
                usage: "completions <shell>",
                short: "Дополнение команд по Tab в bash, zsh и fish",
                long: "Печатает скрипт дополнения для оболочки. Пакеты DEB и RPM ставят его \
                       сами. После установки из архива сохраните скрипт в папку дополнений \
                       и откройте терминал заново. По Tab дополняются команды, коды ошибок, \
                       стратегии, режимы видео и свои сайты.",
                examples: &[
                    (
                        "iolitctl completions bash > ~/.local/share/bash-completion/completions/iolitctl",
                        "bash",
                    ),
                    (
                        "iolitctl completions fish > ~/.config/fish/completions/iolitctl.fish",
                        "fish",
                    ),
                ],
            },
        ],
    },
];

pub const FLAGS: &[(&str, &str)] = &[
    (
        "--json",
        "Ответ в JSON для скриптов: {\"ok\": …, \"data\": …}",
    ),
    ("--no-color", "Без цвета и анимации. Ещё NO_COLOR=1"),
    (
        "-h, --help",
        "Справка. help <команда> рассказывает подробнее",
    ),
    ("-V, --version", "Версия"),
];

pub fn find(name: &str) -> Option<&'static Command> {
    GROUPS
        .iter()
        .flat_map(|g| g.commands)
        .find(|c| c.name == name)
}

/// The header: the logo with the name and one line about the program.
fn header(theme: &Theme, lines: &[String]) -> Vec<String> {
    if !theme.tty {
        return lines.iter().map(|l| format!("  {l}")).collect();
    }
    let rows = 11;
    let logo = art::logo(theme, rows, None);
    let top = (rows - lines.len().min(rows)) / 2;
    logo.into_iter()
        .enumerate()
        .map(|(i, art)| {
            let text = i.checked_sub(top).and_then(|j| lines.get(j));
            let line = format!("  {art}   {}", text.map_or("", String::as_str));
            line.trim_end().to_owned()
        })
        .collect()
}

pub fn overview(theme: &Theme, columns: usize) -> Vec<String> {
    let t = theme;
    let mut out = vec![String::new()];
    out.extend(header(
        t,
        &[
            format!(
                "{}  {}",
                t.badge("iolit"),
                t.paint(Role::Dim, zapret_core::VERSION)
            ),
            String::new(),
            t.paint(Role::Text, "Управление обходом блокировок из терминала."),
            t.paint(Role::Dim, "Окно и iolitctl работают с одной службой."),
        ],
    ));
    out.push(String::new());
    out.push(format!(
        "  {} {} {}",
        t.paint(Role::Dim, "Запуск:"),
        t.bold(Role::Accent, "iolitctl"),
        t.paint(Role::Text, "[--json] <команда>")
    ));
    let usage = GROUPS
        .iter()
        .flat_map(|g| g.commands)
        .map(|c| c.usage.chars().count())
        .max()
        .unwrap_or(0)
        + 3;
    let room = columns.saturating_sub(usage + 4).max(20);
    for group in GROUPS {
        out.push(String::new());
        out.push(format!("  {}", t.bold(Role::Label, group.title)));
        for command in group.commands {
            let mut short = wrap(command.short, room).into_iter();
            out.push(format!(
                "    {}{}",
                t.paint(Role::Accent, &pad(command.usage, usage)),
                t.paint(Role::Text, &short.next().unwrap_or_default())
            ));
            for line in short {
                out.push(format!(
                    "    {}{}",
                    " ".repeat(usage),
                    t.paint(Role::Text, &line)
                ));
            }
        }
    }
    out.push(String::new());
    out.push(format!("  {}", t.bold(Role::Label, "Флаги")));
    for (flag, text) in FLAGS {
        out.push(format!(
            "    {}{}",
            t.paint(Role::Accent, &pad(flag, usage)),
            t.paint(Role::Text, text)
        ));
    }
    out.push(String::new());
    out.push(format!("  {}", t.bold(Role::Label, "С чего начать")));
    for (command, text) in [
        ("iolitctl on", "включить, в первый раз подберёт стратегию"),
        ("iolitctl status", "что сейчас происходит"),
        ("iolitctl doctor", "если не работает"),
        ("iolitctl help select", "подробно о любой команде"),
    ] {
        out.push(format!(
            "    {}{}",
            t.paint(Role::Accent, &pad(command, usage)),
            t.paint(Role::Dim, text)
        ));
    }
    out.push(String::new());
    out.push(format!(
        "  {}",
        t.paint(
            Role::Dim,
            &format!(
                "Коды ошибок: iolitctl explain · {}",
                zapret_core::repository::HOME
            )
        )
    ));
    out.push(String::new());
    out
}

pub fn command(theme: &Theme, columns: usize, command: &Command) -> Vec<String> {
    let t = theme;
    let measure = columns.saturating_sub(4).clamp(32, 74);
    let mut out = vec![
        String::new(),
        format!(
            "  {} {}",
            t.bold(Role::Accent, "◆ iolitctl"),
            t.bold(Role::Accent, command.usage)
        ),
        String::new(),
    ];
    out.extend(
        wrap(command.long, measure)
            .into_iter()
            .map(|line| format!("  {}", t.paint(Role::Text, &line))),
    );
    out.push(String::new());
    out.push(format!("  {}", t.bold(Role::Label, "Примеры")));
    let width = command
        .examples
        .iter()
        .map(|(e, _)| e.chars().count())
        .max()
        .unwrap_or(0)
        + 3;
    for (example, text) in command.examples {
        out.push(format!(
            "    {}{}",
            t.paint(Role::Accent, &pad(example, width)),
            t.paint(Role::Dim, text)
        ));
    }
    out.push(String::new());
    // Shell scripts and terminal animations have no JSON output.
    if !matches!(command.name, "completions" | "preview") {
        out.push(format!(
            "  {}",
            t.paint(
                Role::Dim,
                "Добавьте --json, чтобы получить ответ для скрипта."
            )
        ));
        out.push(String::new());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::term::Depth;

    #[test]
    fn every_command_has_a_page_and_a_line_in_the_overview() {
        let theme = Theme {
            depth: Depth::None,
            light: false,
            tty: false,
        };
        let text = overview(&theme, 100).join("\n");
        for command in GROUPS.iter().flat_map(|g| g.commands) {
            assert!(text.contains(command.usage), "{}", command.name);
            assert!(find(command.name).is_some());
            assert!(!command.examples.is_empty());
        }
    }
}
