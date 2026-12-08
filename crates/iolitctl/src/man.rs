//! The manual page, `man iolitctl`, built from the same tables as the help
//! and the error explanations, so the three never disagree.
use crate::explain;
use crate::help::{FLAGS, GROUPS};
use zapret_core::ErrorCode;

/// Text for roff: backslashes escaped, and a line may not start with a
/// control character.
fn escape(text: &str) -> String {
    let text = text.replace('\\', "\\e").replace('-', "\\-");
    text.lines()
        .map(|line| {
            if line.starts_with(['.', '\'']) {
                format!("\\&{line}")
            } else {
                line.to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn page() -> String {
    let mut out = vec![
        format!(
            ".TH IOLITCTL 1 \"\" \"Iolit {}\" \"Iolit\"",
            zapret_core::VERSION
        ),
        ".SH НАЗВАНИЕ".into(),
        "iolitctl \\- управление обходом блокировок Iolit из терминала".into(),
        ".SH СИНТАКСИС".into(),
        ".B iolitctl".into(),
        "[\\fB\\-\\-json\\fR] [\\fB\\-\\-no\\-color\\fR] \\fIкоманда\\fR [\\fIаргументы\\fR]"
            .into(),
        ".SH ОПИСАНИЕ".into(),
        escape(
            "iolitctl говорит с той же службой Iolit, что и окно программы. Служба \
             работает от root; обычному пользователю нужно состоять в группе iolit. \
             Подробно о любой команде: iolitctl help <команда>.",
        ),
    ];
    for group in GROUPS {
        out.push(format!(".SH {}", escape(&group.title.to_uppercase())));
        for command in group.commands {
            out.push(".TP".into());
            out.push(format!(".B {}", escape(command.usage)));
            out.push(escape(command.long));
            for (example, about) in command.examples {
                out.push(".IP".into());
                out.push(format!(
                    "\\fB{}\\fR \\(em {}",
                    escape(example),
                    escape(about)
                ));
            }
        }
    }
    out.push(".SH ФЛАГИ".into());
    for (flag, about) in FLAGS {
        out.push(".TP".into());
        out.push(format!(".B {}", escape(flag)));
        out.push(escape(about));
    }
    out.push(".SH ОКРУЖЕНИЕ".into());
    for (name, about) in [
        ("NO_COLOR", "Любое значение отключает цвет."),
        (
            "IOLITCTL_COLOR",
            "never, 16, 256, truecolor или always: глубина цвета вместо определённой по \
             терминалу. always включает цвет и для вывода в файл или программу.",
        ),
        (
            "IOLITCTL_THEME",
            "light для светлого фона терминала. Иначе светлый фон узнаётся по COLORFGBG.",
        ),
        (
            "COLUMNS, LINES",
            "Размер терминала, если его не удалось узнать.",
        ),
    ] {
        out.push(".TP".into());
        out.push(format!(".B {}", escape(name)));
        out.push(escape(about));
    }
    out.push(".SH КОД ВЫХОДА".into());
    for (code, about) in [
        ("0", "Готово."),
        (
            "1",
            "Ошибка; её код в квадратных скобках, расшифровка: iolitctl explain.",
        ),
        ("130", "Прервано через Ctrl+C."),
    ] {
        out.push(".TP".into());
        out.push(format!(".B {code}"));
        out.push(escape(about));
    }
    out.push(".SH КОДЫ ОШИБОК".into());
    for code in ErrorCode::ALL {
        let info = explain::explain(code);
        out.push(".TP".into());
        out.push(format!(".B {}", escape(code.as_str())));
        out.push(escape(&format!("{} {}", info.meaning, info.action)));
    }
    out.push(".SH СМ. ТАКЖЕ".into());
    out.push("https://github.com/mournami/iolit".into());
    out.join("\n") + "\n"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_lists_every_command_and_code() {
        let page = page();
        for command in GROUPS.iter().flat_map(|g| g.commands) {
            assert!(page.contains(&format!(".B {}", escape(command.usage))));
        }
        for code in ErrorCode::ALL {
            assert!(page.contains(&escape(code.as_str())));
        }
        // No text line may start like a roff request.
        for line in page.lines().filter(|l| !l.starts_with('.')) {
            assert!(!line.starts_with('\''), "{line}");
        }
        assert_eq!(escape(".x\\y-z"), "\\&.x\\ey\\-z");
    }
}
